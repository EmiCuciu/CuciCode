import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import type { RunView } from '@cucicode/protocol';
import { ACTIVITY_EMIT_MS, allowedTarget, branchName, PipelineEngine, type AgentRequest, type Executors, type RepoInfo, type RunState } from '../src/orchestration/engine.ts';
import { catalog, parsePipeline } from '../src/orchestration/pipelineDef.ts';
import { fill, fillArgs } from '../src/orchestration/template.ts';
import { argEnv, launcherMissing, runScript, scriptLaunches } from '../src/orchestration/scripts.ts';
import { pipelineToolDescription } from '../src/orchestration/pipelineTool.ts';
import { stepLine, STEP_TEXT_MAX } from '../src/orchestration/stepLine.ts';
import { STAGE_PERMISSION_MODE, stageOptions } from '../src/orchestration/executors.ts';

const ONBOARDING = parsePipeline({
  name: 'onboarding',
  title: 'Onboard a repo',
  stages: [
    { id: 'refresh', script: 'scripts/refresh.py' },
    {
      id: 'branches',
      ask: { title: 'Branch flow', prefill: 'refresh.proposed_branches', fields: { base: { label: 'Base', required: true }, protected: { label: 'Protected', required: true } } },
      skip_if_set: 'branches',
    },
    { id: 'save-branches', script: 'scripts/set-branches.py', args: '{{branches}}' },
    { id: 'branch', branch: { name: 'chore/onboarding' } },
    { id: 'conventions', run_if_script: 'scripts/rules-missing.py', skill: 'project-conventions' },
    { id: 'pr', script: 'scripts/open-pr.py', args: { title: 'chore: onboard', description_file: '{{summary}}' }, confirm: { text: 'Push?', unless_mode: 'full-auto' } },
  ],
});

const SHIP = parsePipeline({
  name: 'ship-ticket',
  title: 'Ship a ticket',
  inputs: { ticket: { label: 'Ticket', required: true }, requirement: { label: 'Requirement', type: 'text', required: true } },
  stages: [
    { id: 'branch', branch: { ticket: '{{inputs.ticket}}' } },
    {
      id: 'plan',
      agent: 'planner',
      scope: 'product',
      prompt: 'Plan {{inputs.ticket}}: {{inputs.requirement}}',
      result: { title: 'string', components: { array: 'component' } },
      gate: 'approve',
    },
    { id: 'implement', for_each: 'plan.components', agent_by_kind: { backend: 'backend-dev', frontend: 'frontend-dev' }, prompt: 'Build {{component.id}}. {{plan.report}}' },
    { id: 'verify', for_each: 'plan.components', script: 'scripts/run-tests.py', args: { component: '{{component.id}}' }, on_fail: { fix_with: 'implement', max_rounds: 2 } },
    {
      id: 'review',
      for_each: 'plan.components',
      review: { always: ['code-reviewer'], when: { 'ui-reviewer': ['scripts/ui-changed.js'] } },
      on_blocking: { fix_with: 'implement', max_rounds: 1 },
    },
  ],
});

const REVIEW = parsePipeline({
  name: 'review-pr',
  title: 'Review a PR',
  report: 'review',
  inputs: { pr: { label: 'Pull request', type: 'pick', source: 'scripts/list-prs.py', required: true } },
  stages: [
    { id: 'checkout', per: 'project', script: 'scripts/pr-checkout.py', args: { prs: '{{inputs.pr}}' } },
    { id: 'review', targets: 'checkout.targets', review: { always: ['code-reviewer'], when: { 'ui-reviewer': ['scripts/ui-changed.js'] } }, on_blocking: 'report' },
    {
      id: 'comment',
      run_if: 'review.has_comments',
      script: 'scripts/pr-comment.py',
      args: { comments_file: '{{json_file:review.comments}}' },
      per: 'project',
      confirm: { text: 'Post these findings on the PRs?', show: 'review', skippable: true, again: 'Post them on the PR now?' },
    },
    { id: 'cleanup', per: 'project', script: 'scripts/pr-cleanup.py' },
  ],
});

const api: RepoInfo = {
  path: '/w/api',
  name: 'api',
  components: [{ id: 'api', kind: 'backend', stack: 'java-maven', path: '.' }],
  branches: { base: 'development', protected: ['main'], hotfixBase: 'main', naming: null },
  sections: ['branches', 'components'],
};
const web: RepoInfo = {
  path: '/w/web',
  name: 'web',
  components: [{ id: 'web', kind: 'frontend', stack: 'angular', path: '.' }],
  branches: { base: 'development', protected: ['main'], hotfixBase: null, naming: null },
  sections: ['components'],
};

type AgentFn = (request: AgentRequest) => Promise<{ ok: boolean; report: string; result: Record<string, unknown> | null }>;

function harness(options: { repos: RepoInfo[]; script: Executors['script']; agent: AgentFn }) {
  const views: RunView[] = [];
  const ended = vi.fn();
  const executors = {
    pluginName: 'kit',
    tempDir: '/tmp',
    repos: async (scope: string[]) => options.repos.filter((repo) => scope.includes(repo.path)),
    script: vi.fn(options.script),
    agent: vi.fn(options.agent),
    ensureBranch: vi.fn(async () => {}),
    changedFiles: vi.fn(async () => ['src/a.ts']),
    fileDiff: vi.fn(async () => '@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n'),
    exists: vi.fn(() => true),
    writeSummary: vi.fn(() => '/tmp/summary.md'),
    writeFile: vi.fn((_id: string, name: string) => `/tmp/${name}`),
  };
  const engine = new PipelineEngine(() => executors, () => {}, (view) => views.push(view), ended);
  engine.setDefs([ONBOARDING, SHIP, REVIEW]);
  const last = (): RunView => {
    const view = views.at(-1);
    if (!view) {
      throw new Error('no run view yet');
    }
    return view;
  };
  const settle = async (): Promise<void> => {
    for (let index = 0; index < 100; index += 1) {
      await new Promise((resolve) => setImmediate(resolve));
    }
  };
  const agentCalls = (): AgentRequest[] => executors.agent.mock.calls.map(([request]) => request);
  return { engine, x: executors, last, settle, ended, agentCalls, views };
}

const start = (pipeline: string, scope: string[], mode: string, inputs: Record<string, string> = {}) => ({ pipeline, projectPath: '/w', chatId: 'c', inputs, scope, mode });

describe('pipeline engine', () => {
  it('onboards a repo: refresh, ask prefilled, save, branch, skip rules, confirm the PR', async () => {
    const h = harness({
      repos: [web],
      script: async ({ script }) =>
        script === 'scripts/refresh.py'
          ? { output: JSON.stringify({ proposed_branches: { base: 'development', protected: ['development', 'main'] } }), exitCode: 0 }
          : script === 'scripts/rules-missing.py'
            ? { output: 'false', exitCode: 0 }
            : { output: 'ok', exitCode: 0 },
      agent: async () => ({ ok: true, report: '', result: null }),
    });
    const run = h.engine.start(start('onboarding', [web.path], 'normal'));
    await h.settle();
    expect(h.last().waiting).toMatchObject({ kind: 'ask', fields: [{ name: 'base', value: 'development' }, { name: 'protected', value: 'development,main' }] });

    h.engine.answer(run.id, { kind: 'ask', values: { base: 'development', protected: 'development,main' } });
    await h.settle();
    expect(h.x.script).toHaveBeenCalledWith(expect.objectContaining({ repo: web.path, script: 'scripts/set-branches.py', args: { base: 'development', protected: 'development,main' }, env: { ORCH_REPOS: JSON.stringify([web.path]) } }));
    expect(h.last().stages.find((stage) => stage.id === 'conventions')?.status).toBe('skipped');
    expect(h.last().waiting).toMatchObject({ kind: 'confirm', text: 'Push?' });

    h.engine.answer(run.id, { kind: 'confirm', yes: true });
    await h.settle();
    expect(h.x.ensureBranch).toHaveBeenCalledWith(web.path, 'chore/onboarding', 'development', false);
    expect(h.x.script).toHaveBeenLastCalledWith(
      expect.objectContaining({
        repo: web.path,
        script: 'scripts/open-pr.py',
        args: { title: 'chore: onboard', description_file: '/tmp/summary.md' },
        env: { ORCH_REPOS: JSON.stringify([web.path]) },
      }),
    );
    const description = String((h.x.writeSummary.mock.calls.at(-1) as unknown[] | undefined)?.[2]);
    expect(description.split('\n').length).toBeLessThanOrEqual(10);
    expect(description).not.toContain('###');
    expect(description).not.toContain('Opened by the CuciCode pipeline engine');
    expect(h.last().status).toBe('done');
    expect(h.ended).toHaveBeenCalledWith(expect.anything(), expect.stringContaining('Onboard a repo finished on chore/onboarding'));
  });

  it('skips a set branch flow and confirms nothing in full auto', async () => {
    const h = harness({ repos: [api], script: async () => ({ output: 'true', exitCode: 0 }), agent: async () => ({ ok: true, report: 'rules written', result: null }) });
    h.engine.start(start('onboarding', [api.path], 'full-auto'));
    await h.settle();
    expect(h.last().stages.find((stage) => stage.id === 'branches')?.status).toBe('skipped');
    expect(h.x.agent).toHaveBeenCalledWith(expect.objectContaining({ agent: null, prompt: '/kit:project-conventions', chatId: 'c' }));
    expect(h.last().status).toBe('done');
  });

  it('shows a long report whole in the run view', async () => {
    const long = 'finding\n'.repeat(2_000);
    const h = harness({ repos: [api], script: async () => ({ exitCode: 0, output: 'true' }), agent: async () => ({ ok: true, report: long, result: { title: 'Export', components: ['api'] } }) });
    h.engine.start(start('ship-ticket', ['/w/api'], 'normal', { ticket: 'NEX-1', requirement: 'Export' }));
    await h.settle();
    expect(h.last().stages.find((stage) => stage.id === 'plan')?.report).toBe(long);
  });

  it('ships a ticket: plan gate, parallel implement per kind, a fix round on failing tests and on blocking review', async () => {
    let testRuns = 0;
    let reviews = 0;
    const agent: AgentFn = async (request) => {
      if (request.agent === 'kit:planner') {
        return { ok: true, report: 'Plan: api + web.', result: { title: 'Export orders', components: ['api', 'web'] } };
      }
      if (request.agent === 'kit:code-reviewer' || request.agent === 'kit:ui-reviewer') {
        reviews += 1;
        return { ok: true, report: '', result: { blocking: request.agent === 'kit:code-reviewer' && reviews === 1, findings: 'null check missing' } };
      }
      return { ok: true, report: `built ${request.cwd}`, result: null };
    };
    const h = harness({
      repos: [api, web],
      script: async ({ script, args }) => {
        if (script === 'scripts/run-tests.py' && args.component === 'api') {
          testRuns += 1;
          return { output: 'FAIL', exitCode: testRuns === 1 ? 1 : 0 };
        }
        if (script === 'scripts/ui-changed.js') {
          return { output: 'false', exitCode: 0 };
        }
        return { output: 'PASS', exitCode: 0 };
      },
      agent,
    });
    const run = h.engine.start(start('ship-ticket', [api.path, web.path], 'normal', { ticket: 'NEX-142', requirement: 'Export orders as CSV' }));
    await h.settle();
    expect(h.last()).toMatchObject({ status: 'waiting', waiting: { kind: 'gate', report: 'Plan: api + web.' }, branch: 'feature/NEX-142-export-orders-as-csv' });
    expect(h.x.agent).toHaveBeenCalledWith(
      expect.objectContaining({ agent: 'kit:planner', readOnly: true, additional: [web.path], schema: expect.objectContaining({ required: ['title', 'components'] }) }),
    );
    expect(h.x.ensureBranch).not.toHaveBeenCalled();

    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    const agents = h.agentCalls().map((request) => request.agent);
    expect(agents).toEqual(expect.arrayContaining(['kit:backend-dev', 'kit:frontend-dev']));
    expect(h.x.ensureBranch).toHaveBeenCalledWith(api.path, 'feature/NEX-142-export-orders-as-csv', 'development', false);
    expect(h.agentCalls().some((request) => request.agent === 'kit:backend-dev' && request.prompt.includes('This failed'))).toBe(true);
    expect(h.agentCalls().some((request) => request.prompt.includes('Reviewers found blocking problems'))).toBe(true);
    expect(h.last().status).toBe('done');
  });

  it("shows what a running stage's agent is doing and its step count, throttled, and clears both when the stage ends", async () => {
    const seen: { building: AgentRequest | null } = { building: null };
    let finish: () => void = () => {};
    const agent: AgentFn = async (request) => {
      if (request.agent === 'kit:planner') {
        return { ok: true, report: 'Plan', result: { title: 'Export', components: ['api'] } };
      }
      if (request.agent === 'kit:backend-dev') {
        seen.building = request;
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
      }
      return { ok: true, report: 'built', result: null };
    };
    const h = harness({ repos: [api], script: async () => ({ output: 'PASS', exitCode: 0 }), agent });
    const run = h.engine.start(start('ship-ticket', [api.path], 'normal', { ticket: 'NEX-1', requirement: 'Export' }));
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    const implement = (view: RunView) => view.stages.find((stage) => stage.id === 'implement');
    expect(implement(h.engine.find(run.id))).toMatchObject({ status: 'running', activity: null, steps: 0 });

    vi.useFakeTimers();
    const shown = h.views.length;
    seen.building?.activity?.('Read src/A.java');
    seen.building?.activity?.('Write src/B.java');
    expect(h.views.length).toBe(shown);
    vi.advanceTimersByTime(ACTIVITY_EMIT_MS);
    vi.useRealTimers();
    expect(h.views.length).toBe(shown + 1);
    expect(implement(h.last())).toMatchObject({ activity: 'Write src/B.java', steps: 2 });

    finish();
    await h.settle();
    expect(h.engine.find(run.id).stages.every((stage) => stage.activity === null && stage.steps === 0)).toBe(true);
  });

  it('switches a repo one branch at a time, even across runs', async () => {
    const TINY = parsePipeline({ name: 'tiny', title: 'Tiny', stages: [{ id: 'branch', branch: { name: 'chore/x' } }, { id: 'work', script: 'scripts/work.py' }] });
    const h = harness({ repos: [api], script: async () => ({ output: 'ok', exitCode: 0 }), agent: async () => ({ ok: true, report: '', result: null }) });
    h.engine.setDefs([TINY]);
    const releases: (() => void)[] = [];
    let inFlight = 0;
    let most = 0;
    h.x.ensureBranch.mockImplementation(async () => {
      inFlight += 1;
      most = Math.max(most, inFlight);
      await new Promise<void>((resolve) => releases.push(resolve));
      inFlight -= 1;
    });
    const first = h.engine.start(start('tiny', [api.path], 'normal'));
    await h.settle();
    expect(h.x.ensureBranch).toHaveBeenCalledTimes(1);
    h.engine.stop(first.id);
    h.engine.start(start('tiny', [api.path], 'normal'));
    await h.settle();
    expect(h.x.ensureBranch).toHaveBeenCalledTimes(1);
    releases.shift()?.();
    await h.settle();
    expect(h.x.ensureBranch).toHaveBeenCalledTimes(2);
    expect(most).toBe(1);
    releases.shift()?.();
  });

  it('waits on a failure and retries when asked', async () => {
    let fail = true;
    const h = harness({ repos: [api], script: async () => ({ output: 'boom', exitCode: fail ? 2 : 0 }), agent: async () => ({ ok: true, report: '', result: null }) });
    const run = h.engine.start(start('onboarding', [api.path], 'full-auto'));
    await h.settle();
    expect(h.last().waiting).toMatchObject({ kind: 'failed', stageId: 'refresh' });
    fail = false;
    h.engine.answer(run.id, { kind: 'failed', action: 'retry' });
    await h.settle();
    expect(h.last().status).toBe('done');
  });

  it('stops at a failure when asked and can then forget the run', async () => {
    const h = harness({ repos: [api], script: async () => ({ output: 'boom', exitCode: 2 }), agent: async () => ({ ok: true, report: '', result: null }) });
    const run = h.engine.start(start('onboarding', [api.path], 'full-auto'));
    await h.settle();
    expect(() => h.engine.dismiss(run.id)).toThrow(/Stop the run/);
    h.engine.answer(run.id, { kind: 'failed', action: 'stop' });
    expect(h.last().status).toBe('stopped');
    h.engine.dismiss(run.id);
    expect(h.engine.list()).toEqual([]);
  });

  it('refuses a second run on the same repo, and asks for required inputs', async () => {
    const h = harness({ repos: [api], script: async () => ({ output: '', exitCode: 2 }), agent: async () => ({ ok: true, report: '', result: null }) });
    h.engine.start(start('onboarding', [api.path], 'normal'));
    await h.settle();
    expect(() => h.engine.start(start('onboarding', [api.path], 'normal'))).toThrow(/still running in api/);
    expect(() => h.engine.start(start('ship-ticket', [web.path], 'normal'))).toThrow(/needs Ticket/);
  });

  it('offers again the stage that was running when the app closed', () => {
    const saved = {
      id: 'r',
      pipeline: 'onboarding',
      title: 'Onboard',
      projectPath: '/w',
      chatId: 'c',
      inputs: {},
      scope: ['/w/api'],
      mode: 'normal',
      status: 'running',
      index: 0,
      stages: { refresh: { status: 'running', report: '', result: null, note: null, items: [] } },
      branch: null,
      branched: [],
      waiting: null,
      error: null,
      createdAt: 0,
      updatedAt: 0,
    } as RunState;
    const engine = new PipelineEngine(() => ({}) as Executors, () => {}, () => {}, () => {}, [saved]);
    engine.setDefs([ONBOARDING]);
    expect(engine.list()[0]).toMatchObject({ status: 'waiting', waiting: { kind: 'failed', stageId: 'refresh' } });
  });

  it('reviews only targets of the run repos, in the repo or the temporary folder', () => {
    expect(allowedTarget({ repo: '/w/web', dir: '/tmp/orch-review/web-12' }, ['/w/web'], '/tmp')).toBe(true);
    expect(allowedTarget({ repo: '/w/web', dir: '/w/web/sub' }, ['/w/web'], '/tmp')).toBe(true);
    expect(allowedTarget({ repo: '/w/web', dir: '/home/me/Downloads/other' }, ['/w/web'], '/tmp')).toBe(false);
    expect(allowedTarget({ repo: '/elsewhere', dir: '/tmp/x' }, ['/w/web'], '/tmp')).toBe(false);
    expect(allowedTarget({ repo: '/w/web', dir: '/tmp/../w/other' }, ['/w/web'], '/tmp')).toBe(false);
  });

  it("names branches from the repo's pattern", () => {
    expect(branchName('NEX-142', 'Export orders as CSV, quickly please now')).toBe('feature/NEX-142-export-orders-as-csv-quickly-please');
    expect(branchName(null, 'fix the cart')).toBe('chore/fix-the-cart');
    expect(branchName('NEX-7', 'x', { ticket: 'feat/{ticket}-{slug}' })).toBe('feat/7-x');
  });

  it('reviews a PR in its worktree, reports findings without failing, and posts them only when you agree', async () => {
    const target = { repo: web.path, dir: '/tmp/orch-review/web-12', base: 'origin/development', label: 'web #12', pr: '12', context: 'Ticket NEX-142: Move the email field.' };
    const h = harness({
      repos: [web, api],
      script: async ({ script }) =>
        script === 'scripts/pr-checkout.py'
          ? { output: JSON.stringify({ targets: [target] }), exitCode: 0 }
          : script === 'scripts/ui-changed.js'
            ? { output: 'true', exitCode: 0 }
            : { output: 'ok', exitCode: 0 },
      agent: async (request) => ({
        ok: true,
        report: '',
        result: { blocking: request.agent === 'kit:code-reviewer', findings: `${request.agent} findings`, comments: [{ file: 'src/a.ts', line: 3, text: 'Null check missing', blocking: true }] },
      }),
    });
    const run = h.engine.start(start('review-pr', [web.path, api.path], 'full-auto', { pr: 'web#12' }));
    await h.settle();

    expect(h.x.changedFiles).toHaveBeenCalledWith(target.dir, target.base);
    expect(h.x.script).toHaveBeenCalledWith(
      expect.objectContaining({
        repo: target.dir,
        script: 'scripts/ui-changed.js',
        args: { component: 'web' },
        env: { ORCH_REPOS: JSON.stringify([web.path, api.path]), BASE_REF: 'origin/development' },
      }),
    );
    expect(h.agentCalls().map((request) => [request.agent, request.cwd.replace(/\\/g, '/'), request.readOnly])).toEqual([
      ['kit:code-reviewer', target.dir, true],
      ['kit:ui-reviewer', target.dir, true],
    ]);
    expect(h.agentCalls()[0]?.prompt).toContain('Ticket NEX-142: Move the email field.');
    expect(h.last().stages.find((stage) => stage.id === 'review')).toMatchObject({ status: 'done', note: '2 findings, some blocking' });
    expect(h.last().waiting).toMatchObject({ kind: 'confirm', stageId: 'comment', skippable: true, again: 'Post them on the PR now?' });

    h.engine.answer(run.id, { kind: 'confirm', yes: false });
    await h.settle();
    expect(h.last().status).toBe('done');
    expect(h.x.script).not.toHaveBeenCalledWith(expect.objectContaining({ script: 'scripts/pr-comment.py' }));
    expect(h.x.script).toHaveBeenCalledWith(expect.objectContaining({ script: 'scripts/pr-cleanup.py' }));
    expect(h.ended.mock.calls.at(-1)?.[1]).toContain('kit:code-reviewer findings');
  });

  it('hands the findings to the posting script as a file when you agree', async () => {
    const target = { repo: web.path, dir: '/tmp/w', base: 'origin/development', label: 'web #12', pr: '12', context: '' };
    const h = harness({
      repos: [web],
      script: async ({ script }) => (script === 'scripts/pr-checkout.py' ? { output: JSON.stringify({ targets: [target] }), exitCode: 0 } : { output: 'false', exitCode: 0 }),
      agent: async () => ({ ok: true, report: '', result: { blocking: false, findings: 'one nit', comments: [{ file: 'src/a.ts', line: 0, text: 'Nit', blocking: false }] } }),
    });
    const run = h.engine.start(start('review-pr', [web.path], 'normal', { pr: 'web#12' }));
    await h.settle();
    h.engine.answer(run.id, { kind: 'confirm', yes: true });
    await h.settle();
    expect(h.x.writeFile).toHaveBeenCalledWith(
      run.id,
      'comment-comments_file.json',
      JSON.stringify([{ id: 'c1', repo: web.path, pr: '12', file: 'src/a.ts', line: 0, text: 'Nit', blocking: false, reviewer: 'code-reviewer', excerpt: null }]),
    );
    expect(h.x.script).toHaveBeenCalledWith(expect.objectContaining({ script: 'scripts/pr-comment.py', args: { comments_file: '/tmp/comment-comments_file.json' } }));
  });
});

describe('pipeline definitions', () => {
  it('refuses stages the engine cannot run, naming the problem', () => {
    expect(() => parsePipeline({ name: 'x', stages: [{ id: 's', script: '../outside.py' }] })).toThrow(/inside the plugin/);
    expect(() => parsePipeline({ name: 'x', stages: [{ id: 's', script: 'a.py', agent: 'b' }] })).toThrow(/exactly one/);
    expect(() => parsePipeline({ name: 'x', report: 'nope', stages: [{ id: 's', script: 's.py' }] })).toThrow(/report names "nope"/);
    expect(() => parsePipeline({ name: 'x', stages: [{ id: 's', script: 's.py', on_fail: { fix_with: 'ghost' } }] })).toThrow(/isn't a stage/);
    expect(() => parsePipeline({ name: 'x', inputs: { a: { type: 'pick' } }, stages: [{ id: 's', script: 's.py' }] })).toThrow(/a pick needs source/);
  });

  it('lists good pipelines and reports broken files', () => {
    const result = catalog([
      { file: 'pipelines/ship.yaml', definition: { name: 'ship', title: 'Ship', stages: [{ id: 'commit', script: 'scripts/commit.py' }] } },
      { file: 'pipelines/broken.yaml', error: 'not valid YAML' },
    ]);
    expect(result.pipelines).toEqual([{ name: 'ship', title: 'Ship', description: '', inputs: [], stages: ['commit'] }]);
    expect(result.problems).toEqual(['pipelines/broken.yaml: not valid YAML']);
  });
});

describe('templates and scripts', () => {
  const scope = { inputs: { ticket: 'NEX-1', empty: '' }, stages: { plan: { report: 'the plan', result: { title: 'T', components: ['a', 'b'] } } }, component: { id: 'api', kind: 'backend', stack: 'java', path: '.' } };

  it('fills placeholders, fallbacks and whole results', () => {
    expect(fill('{{inputs.ticket}} {{plan.title}} {{plan.components}} {{component.id}}', scope)).toBe('NEX-1 T a, b api');
    expect(fill('{{inputs.empty|none}}', scope)).toBe('none');
    expect(fillArgs('{{plan}}', scope)).toEqual({ title: 'T', components: 'a, b' });
  });

  it('starts scripts with the right interpreter and passes arguments as ARG_ variables', () => {
    expect(scriptLaunches('/p/scripts/a.py', 'win32', () => null).map((launch) => launch.file)).toEqual(['py', 'python3', 'python']);
    expect(scriptLaunches('/p/scripts/a.py', 'linux', () => null)[0]).toEqual({ file: 'python3', args: ['/p/scripts/a.py'] });
    expect(scriptLaunches('/p/scripts/a.js', 'win32', () => null, '/opt/node')).toEqual([{ file: '/opt/node', args: ['/p/scripts/a.js'] }]);
    expect(() => scriptLaunches('/p/hooks/a.sh', 'win32', () => null)).toThrow(/Git Bash/);
    expect(argEnv({ component: 'api', hotfix: true })).toEqual({ ARG_COMPONENT: 'api', ARG_HOTFIX: 'true' });
  });

  it('describes the pipelines to the chat agent', () => {
    const text = pipelineToolDescription([{ name: 'bugfix', title: 'Fix a bug', description: 'One component.', inputs: [{ name: 'bug', label: 'Bug', type: 'text', placeholder: '', required: true, default: '', pick: null }], stages: [] }]);
    expect(text).toContain('- bugfix: One component. Inputs: bug (text): Bug.');
  });
});

describe('safety checks', () => {
  it('passes only plain refs to git', async () => {
    const { checkRef } = await import('../src/orchestration/repos.ts');
    expect(checkRef('development')).toBe('development');
    expect(checkRef('origin/feature/NEX-1-x')).toBe('origin/feature/NEX-1-x');
    for (const bad of ['', '--output=x', 'a..b', 'a b', 'a\b', 'a:b', 'a\u0001']) {
      expect(() => checkRef(bad), bad).toThrow();
    }
  });

  it('drops reserved names from a plugin context but keeps PATH for the shim', async () => {
    const { allowedPluginEnv } = await import('../src/orchestration/reservedEnv.ts');
    expect(allowedPluginEnv({ LINEAR_API_KEY: 'k', ANTHROPIC_BASE_URL: 'x', CLAUDE_CODE_USE_BEDROCK: '1', NODE_OPTIONS: 'y', CUCICODE_GITHUB_TOKEN: 't', Path: 'p' })).toEqual({ LINEAR_API_KEY: 'k', Path: 'p' });
  });

  it('refuses plugin scripts of unknown types', () => {
    expect(() => scriptLaunches('/p/bin/tool.exe', 'win32', () => null)).toThrow(/only .py/);
  });

  it("won't branch over uncommitted changes a run didn't make, except onboarding's repo.json and rules", async () => {
    const { strayChanges } = await import('../src/orchestration/repos.ts');
    const porcelain = [' M pom.xml', '?? .claude/repo.json', '?? .claude/rules/java.md', 'R  old.ts -> src/new.ts', '?? "a b.txt"'].join('\n');
    expect(strayChanges(porcelain)).toEqual(['pom.xml', 'src/new.ts', 'a b.txt']);
    expect(strayChanges('')).toEqual([]);
  });

  it('runs stages in auto mode, keeps read-only stages without edit tools, and still asks through the permission cards', () => {
    const context = { pluginName: 'kit', pluginPath: '/p', loadExplicitly: true, env: {}, context: '', repos: [], mode: 'normal', pipelines: [] };
    const request: AgentRequest = { runId: 'r', chatId: 'c', stageId: 'plan', agent: 'kit:planner', prompt: 'x', cwd: '/w/api', additional: [], readOnly: true, schema: null, model: null, resume: null, signal: new AbortController().signal };
    const canUseTool = vi.fn();
    const readOnly = stageOptions(context, request, canUseTool, () => {});
    const editing = stageOptions(context, { ...request, readOnly: false }, canUseTool, () => {});
    expect(STAGE_PERMISSION_MODE).toBe('auto');
    expect([readOnly.permissionMode, editing.permissionMode]).toEqual(['auto', 'auto']);
    expect(readOnly.disallowedTools).toEqual(expect.arrayContaining(['Edit', 'Write', 'MultiEdit', 'NotebookEdit']));
    expect(editing.disallowedTools).toEqual(['AskUserQuestion']);
    expect(readOnly.canUseTool).toBe(canUseTool);
  });

  it("describes each tool call of a stage's agent in one short line", () => {
    const cwd = join(tmpdir(), 'repo');
    expect(stepLine('Read', { file_path: join(cwd, 'src', 'a.ts') }, cwd)).toBe('Read src/a.ts');
    expect(stepLine('Edit', { file_path: join(tmpdir(), 'other', 'b.ts') }, cwd)).toBe(`Edit ${join(tmpdir(), 'other', 'b.ts').replace(/\\/g, '/')}`);
    expect(stepLine('Bash', { command: 'mvn   test\n -q', description: 'Run the tests' }, cwd)).toBe('Bash: mvn test -q');
    expect(stepLine('Grep', { pattern: 'TODO' }, cwd)).toBe('Grep: TODO');
    expect(stepLine('mcp__plugin_kit_codegraph__codegraph_explore', { query: 'AuthService' }, cwd)).toBe('codegraph_explore: AuthService');
    expect(stepLine('TodoWrite', { todos: [] }, cwd)).toBe('TodoWrite');
    expect(stepLine('Bash', { command: 'x'.repeat(500) }, cwd)).toHaveLength(STEP_TEXT_MAX);
  });

  it("treats Windows' Store python stub as a missing interpreter, so the next one is tried", () => {
    expect(launcherMissing('ENOENT', 'linux')).toBe(true);
    expect(launcherMissing(9009, 'win32')).toBe(true);
    expect(launcherMissing(9009, 'linux')).toBe(false);
    expect(launcherMissing(1, 'win32')).toBe(false);
  });

  it.runIf(process.platform === 'win32')('stopping a run also ends the processes its script started', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'cucicode-stop-'));
    const marker = join(dir, 'grandchild-finished');
    const grandchild = `setTimeout(() => require('fs').writeFileSync(${JSON.stringify(marker)}, 'x'), 1500)`;
    writeFileSync(join(dir, 'parent.cjs'), `require('child_process').spawn(process.execPath, ['-e', ${JSON.stringify(grandchild)}], { stdio: 'inherit' }); setTimeout(() => {}, 5000);`);
    const controller = new AbortController();
    setTimeout(() => controller.abort(), 400);
    const result = await runScript(dir, 'parent.cjs', dir, {}, 10_000, controller.signal);
    await new Promise((resolve) => setTimeout(resolve, 2000));
    expect(result.output).toContain('stopped with the run');
    expect(existsSync(marker)).toBe(false);
    rmSync(dir, { recursive: true, force: true });
  });
});
