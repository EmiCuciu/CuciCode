import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { OrchestrationContext, RunView, RunWaiting } from '@cucicode/protocol';
import { diffExcerpt } from '../src/orchestration/diffExcerpt.ts';
import { chatTitle, PipelineEngine, resultInText, type AgentOutcome, type AgentRequest, type Executors, type RepoInfo, type RunState } from '../src/orchestration/engine.ts';
import { Orchestrator } from '../src/orchestration/orchestrator.ts';
import { parsePipeline } from '../src/orchestration/pipelineDef.ts';
import { KEPT_RUNS, RunStore } from '../src/orchestration/runStore.ts';

const SHIP_SOURCE = {
  name: 'ship-ticket',
  title: 'Ship a ticket',
  inputs: { ticket: { label: 'Ticket', required: true }, requirement: { label: 'Requirement', type: 'text', required: true }, target: { label: 'Target branch' } },
  stages: [
    { id: 'branch', branch: { ticket: '{{inputs.ticket}}', from: '{{inputs.target}}' } },
    { id: 'plan', agent: 'planner', scope: 'product', prompt: 'Plan {{inputs.ticket}}: {{inputs.requirement}}', result: { title: 'string', components: { array: 'component' } }, gate: 'approve' },
    { id: 'implement', for_each: 'plan.components', agent_by_kind: { backend: 'backend-dev', frontend: 'frontend-dev' }, require_changes: true, prompt: 'Build {{component.id}}. {{plan.report}}' },
    { id: 'verify', for_each: 'plan.components', script: 'scripts/run-tests.py', args: { component: '{{component.id}}' }, on_fail: { fix_with: 'implement', max_rounds: 2 } },
    { id: 'review', for_each: 'plan.components', review: { always: ['code-reviewer'], when: { 'ui-reviewer': ['scripts/ui-changed.js'] } }, on_blocking: { fix_with: 'implement', max_rounds: 1 } },
  ],
};
const SHIP = parsePipeline(SHIP_SOURCE);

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
      confirm: { text: 'Post these findings on the PRs?', show: 'review', edit: 'review.comments', skippable: true },
    },
    { id: 'cleanup', per: 'project', script: 'scripts/pr-cleanup.py' },
  ],
});

const FIX = parsePipeline({
  name: 'fix-pr-comments',
  title: 'Fix PR comments',
  inputs: { pr: { label: 'Pull request', type: 'pick', source: 'scripts/list-prs.py', required: true } },
  stages: [
    { id: 'comments', per: 'project', script: 'scripts/pr-comments.py', args: { prs: '{{inputs.pr}}' } },
    { id: 'picked', per: 'project', script: 'scripts/pr-picked.py', args: { comments_file: '{{json_file:comments.comments}}' }, confirm: { text: 'Pick the comments to fix', edit: 'comments.comments', purpose: 'fix' } },
  ],
});

const api: RepoInfo = { path: '/w/api', name: 'api', components: [{ id: 'api', kind: 'backend', stack: 'java-maven', path: '.' }], branches: { base: 'development', protected: ['main'], hotfixBase: 'main', naming: null }, sections: ['branches', 'components'] };
const web: RepoInfo = { path: '/w/web', name: 'web', components: [{ id: 'web', kind: 'frontend', stack: 'angular', path: '.' }], branches: { base: 'development', protected: ['main'], hotfixBase: null, naming: null }, sections: ['components'] };

type AgentFn = (request: AgentRequest) => Promise<AgentOutcome>;

function harness(options: { repos: RepoInfo[]; script: Executors['script']; agent: AgentFn }) {
  const views: RunView[] = [];
  const ended = vi.fn();
  const x = {
    pluginName: 'kit',
    tempDir: '/tmp',
    repos: async (scope: string[]) => options.repos.filter((repo) => scope.includes(repo.path)),
    script: vi.fn(options.script),
    agent: vi.fn(options.agent),
    ensureBranch: vi.fn(async (_repo: string, _name: string, _from: string | null, _strict: boolean) => {}),
    changedFiles: vi.fn(async (_repo: string, _base: string | null): Promise<string[]> => ['src/a.ts']),
    fileDiff: vi.fn(async () => '@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n'),
    exists: vi.fn((_path: string) => true),
    writeSummary: vi.fn(() => '/tmp/summary.md'),
    writeFile: vi.fn((_id: string, name: string, _text: string) => `/tmp/${name}`),
  };
  const engine = new PipelineEngine(() => x, () => {}, (view) => views.push(view), ended);
  engine.setDefs([SHIP, REVIEW, FIX]);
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
  const calls = (): AgentRequest[] => x.agent.mock.calls.map(([request]) => request);
  return { engine, x, last, settle, ended, calls };
}

const planner: AgentFn = async (request) =>
  request.agent === 'kit:planner'
    ? { ok: true, report: 'Plan', result: { title: 'Revoke', components: ['api'] } }
    : request.agent === 'kit:code-reviewer'
      ? { ok: true, report: '', result: { blocking: false, findings: '' } }
      : { ok: true, report: 'built', result: null };

const ship = (h: ReturnType<typeof harness>, inputs: Record<string, string> = {}) =>
  h.engine.start({ pipeline: 'ship-ticket', projectPath: '/w', chatId: 'c', inputs: { ticket: 'NEX-610', requirement: 'Revoke tokens', ...inputs }, scope: [api.path], mode: 'normal' });

const pass = async () => ({ output: 'PASS', exitCode: 0 });

describe('diff excerpts', () => {
  const DIFF = 'diff --git a/src/a.ts b/src/a.ts\n--- a/src/a.ts\n+++ b/src/a.ts\n@@ -1,4 +1,5 @@\n import x;\n-const a = 1;\n+const a = 2;\n+const b = 3;\n export { a };\n // end\n@@ -20,2 +21,3 @@ function f() {\n   return 1;\n+  // never\n }\n\\ No newline at end of file\n';

  it('finds the hunk holding the line, with old and new numbers', () => {
    const excerpt = diffExcerpt(DIFF, 3);
    expect(excerpt?.inDiff).toBe(true);
    expect(excerpt?.lines[excerpt.focus]).toEqual({ kind: '+', old: null, new: 3, text: 'const b = 3;' });
    expect(excerpt?.lines.map((line) => line.kind).join('')).toBe(' -++  ');
    expect(excerpt?.lines[1]).toEqual({ kind: '-', old: 2, new: null, text: 'const a = 1;' });
    const second = diffExcerpt(DIFF, 22);
    expect(second?.lines[second.focus]?.text).toBe('  // never');
    expect(second?.lines).toHaveLength(3);
  });

  it('marks a line outside the change, and has nothing for the file as a whole', () => {
    expect(diffExcerpt(DIFF, 10)).toEqual({ lines: [], focus: -1, inDiff: false });
    expect(diffExcerpt('', 4)).toEqual({ lines: [], focus: -1, inDiff: false });
    expect(diffExcerpt(DIFF, 0)).toBeNull();
  });

  it('clips a long hunk around the line', () => {
    const body = Array.from({ length: 200 }, (_, index) => `+l${index + 1}`).join('\n');
    const excerpt = diffExcerpt(`@@ -0,0 +1,200 @@\n${body}\n`, 100);
    expect(excerpt?.lines).toHaveLength(61);
    expect(excerpt?.lines[excerpt.focus]?.new).toBe(100);
  });
});

describe('pipeline definitions of the current contract', () => {
  it('reads require_changes, model, branch from, confirm edit and purpose', () => {
    const fix = FIX.stages[1];
    expect(fix?.confirm).toEqual({ text: 'Pick the comments to fix', unlessMode: null, show: null, edit: 'comments.comments', skippable: false, purpose: 'fix' });
    expect(SHIP.stages[0]).toMatchObject({ kind: 'branch', from: '{{inputs.target}}' });
    expect(SHIP.stages[2]).toMatchObject({ requireChanges: true, model: null });
    expect(parsePipeline({ name: 'x', stages: [{ id: 'plan', agent: 'planner', model: 'sonnet', quiet: true }] }).stages[0]).toMatchObject({ model: 'sonnet', quiet: true });
  });

  it('refuses an edit list that is not <stage>.<key>', () => {
    expect(() => parsePipeline({ name: 'x', stages: [{ id: 's', script: 's.py', confirm: { edit: 'nope.comments' } }] })).toThrow(/edits "nope.comments"/);
    expect(() => parsePipeline({ name: 'x', stages: [{ id: 's', script: 's.py', confirm: { edit: 's' } }] })).toThrow(/edits "s"/);
  });
});

describe('comment cards', () => {
  it('shows each PR finding with the diff around its line before anything is posted', async () => {
    const target = { repo: web.path, dir: '/tmp/orch-review/web-12', base: 'origin/development', label: 'web #12', pr: '12', context: '' };
    const h = harness({
      repos: [web],
      script: async ({ script }) => (script === 'scripts/pr-checkout.py' ? { output: JSON.stringify({ targets: [target] }), exitCode: 0 } : script === 'scripts/ui-changed.js' ? { output: 'true', exitCode: 0 } : { output: 'ok', exitCode: 0 }),
      agent: async (request) => ({ ok: true, report: '', result: { blocking: request.agent === 'kit:code-reviewer', findings: `${request.agent} findings`, comments: [{ file: 'src/a.ts', line: 3, text: 'Null check missing', blocking: true }] } }),
    });
    const run = h.engine.start({ pipeline: 'review-pr', projectPath: '/w', chatId: 'c', inputs: { pr: 'web#12' }, scope: [web.path], mode: 'full-auto' });
    await h.settle();
    const waiting = h.last().waiting as Extract<RunWaiting, { kind: 'edit' }>;
    expect(waiting).toMatchObject({ kind: 'edit', stageId: 'comment', skippable: true });
    expect(waiting.report).toContain('kit:code-reviewer findings');
    expect(waiting.comments.map((comment) => [comment.id, comment.repoName, comment.pr, comment.file, comment.line, comment.reviewer])).toEqual([
      ['c1', 'web', '12', 'src/a.ts', 3, 'code-reviewer'],
      ['c2', 'web', '12', 'src/a.ts', 3, 'ui-reviewer'],
    ]);
    expect(h.x.fileDiff).toHaveBeenCalledWith(target.dir, target.base, 'src/a.ts');
    expect(waiting.comments[0]?.excerpt).toMatchObject({ inDiff: true, focus: 2 });

    h.engine.answer(run.id, { kind: 'edit', comments: null });
    await h.settle();
    expect(h.last().status).toBe('done');
    expect(h.last().stages.find((stage) => stage.id === 'comment')).toMatchObject({ status: 'skipped', note: 'skipped: nothing sent' });
    expect(h.x.script).not.toHaveBeenCalledWith(expect.objectContaining({ script: 'scripts/pr-comment.py' }));
  });

  it('posts only the findings kept, as edited, and shows what became of each', async () => {
    const target = { repo: web.path, dir: '/tmp/w', base: 'origin/development', label: 'web #12', pr: '12', context: '' };
    const posted = { results: [{ id: 'c2', ok: true, url: 'https://example.invalid/pr/12#comment-9' }, { id: 'c3', ok: false, error: 'line not in the diff' }] };
    const h = harness({
      repos: [web],
      script: async ({ script }) =>
        script === 'scripts/pr-checkout.py'
          ? { output: JSON.stringify({ targets: [target] }), exitCode: 0 }
          : script === 'scripts/pr-comment.py'
            ? { output: `Posted 1 comment.\nRefused 1.\n${JSON.stringify(posted)}`, exitCode: 0 }
            : { output: 'false', exitCode: 0 },
      agent: async () => ({
        ok: true,
        report: '',
        result: {
          blocking: false,
          findings: 'nits',
          comments: [
            { file: 'src/a.ts', line: 0, text: 'Nit', blocking: false },
            { file: 'src/a.ts', line: 3, text: 'Name it better', blocking: false },
            { file: 'src/a.ts', line: 40, text: 'Old code', blocking: false },
          ],
        },
      }),
    });
    const run = h.engine.start({ pipeline: 'review-pr', projectPath: '/w', chatId: 'c', inputs: { pr: 'web#12' }, scope: [web.path], mode: 'normal' });
    await h.settle();
    const waiting = h.last().waiting as Extract<RunWaiting, { kind: 'edit' }>;
    expect(waiting.comments.map((comment) => comment.excerpt?.inDiff ?? null)).toEqual([null, true, false]);

    h.engine.answer(run.id, { kind: 'edit', comments: [{ id: 'c2', text: 'Call it total ', blocking: true }, { id: 'c3', text: 'Old code', blocking: false }] });
    await h.settle();
    const written = h.x.writeFile.mock.calls.find((call) => call[1] === 'comment-comments_file.json')?.[2] ?? '[]';
    expect((JSON.parse(written) as Record<string, unknown>[]).map((comment) => [comment.id, comment.text, comment.blocking, comment.inline ?? true])).toEqual([
      ['c2', 'Call it total', true, true],
      ['c3', 'Old code', false, false],
    ]);
    expect(h.last().status).toBe('done');
    expect(h.last().posted?.map((entry) => [entry.draft.id, entry.draft.text, entry.result])).toEqual([
      ['c2', 'Call it total', { ok: true, url: 'https://example.invalid/pr/12#comment-9' }],
      ['c3', 'Old code', { ok: false, error: 'line not in the diff' }],
    ]);
    expect(h.ended.mock.calls.at(-1)?.[1]).not.toContain('"results"');
  });

  it('stops on a PR whose checkout is gone instead of reviewing nothing', async () => {
    const target = { repo: web.path, dir: '/tmp/orch-review/web-12', base: 'origin/development', label: 'web #12', pr: '12', context: '' };
    const h = harness({
      repos: [web],
      script: async ({ script }) => (script === 'scripts/pr-checkout.py' ? { output: JSON.stringify({ targets: [target] }), exitCode: 0 } : { output: 'ok', exitCode: 0 }),
      agent: async () => ({ ok: true, report: '', result: { blocking: false, findings: '', comments: [] } }),
    });
    h.x.exists.mockReturnValue(false);
    h.engine.start({ pipeline: 'review-pr', projectPath: '/w', chatId: 'c', inputs: { pr: 'web#12' }, scope: [web.path], mode: 'full-auto' });
    await h.settle();
    expect(h.last().waiting).toMatchObject({ kind: 'failed', stageId: 'review', text: expect.stringContaining("web #12's checkout") });
    expect(h.x.agent).not.toHaveBeenCalled();
  });

  it("hands on only the PR comments picked for fixing, as edited, from the script's whole output", async () => {
    const comments = [
      { id: 'web#12/7', repo: web.path, pr: '12', file: 'src/a.ts', line: 3, text: 'Rename this', blocking: false, reviewer: 'Ana', diff: '@@ -1,3 +1,4 @@\n a\n b\n+c\n d\n' },
      { id: 'web#12/8', repo: web.path, pr: '12', file: '', line: 0, text: 'Add a test', blocking: false, reviewer: 'Bo' },
    ];
    const h = harness({
      repos: [web],
      script: async ({ script }) =>
        script === 'scripts/pr-comments.py'
          ? { output: '… (cut)\nweb #12: 2 open comments.', stdout: `web #12: 2 open comments.\n${JSON.stringify({ comments })}`, exitCode: 0 }
          : { output: '{"components":["web"]}', exitCode: 0 },
      agent: async () => ({ ok: true, report: '', result: null }),
    });
    const run = h.engine.start({ pipeline: 'fix-pr-comments', projectPath: '/w', chatId: 'c', inputs: { pr: 'web#12' }, scope: [web.path], mode: 'normal' });
    await h.settle();
    const waiting = h.last().waiting as Extract<RunWaiting, { kind: 'edit' }>;
    expect(waiting).toMatchObject({ kind: 'edit', stageId: 'picked', purpose: 'fix' });
    expect(waiting.comments.map((comment) => [comment.reviewer, comment.excerpt?.inDiff ?? null])).toEqual([['Ana', true], ['Bo', null]]);

    h.engine.answer(run.id, { kind: 'edit', comments: [{ id: 'web#12/7', text: 'Rename this to total', blocking: false }] });
    await h.settle();
    const written = h.x.writeFile.mock.calls.find((call) => call[1] === 'picked-comments_file.json')?.[2] ?? '[]';
    expect((JSON.parse(written) as Record<string, unknown>[]).map((comment) => [comment.id, comment.text])).toEqual([['web#12/7', 'Rename this to total']]);
    expect(h.last().status).toBe('done');
    expect(h.last().posted).toBeUndefined();
  });

  it('stops at the pick when the comments never came, instead of asking a plain yes', async () => {
    const h = harness({ repos: [web], script: async () => ({ output: 'web #12: 2 open comments.', exitCode: 0 }), agent: async () => ({ ok: true, report: '', result: null }) });
    h.engine.start({ pipeline: 'fix-pr-comments', projectPath: '/w', chatId: 'c', inputs: { pr: 'web#12' }, scope: [web.path], mode: 'normal' });
    await h.settle();
    expect(h.last().waiting).toMatchObject({ kind: 'failed', stageId: 'picked', text: expect.stringContaining('comments.comments is missing') });
  });
});

describe('running the current contract', () => {
  it('pauses on an error around a stage (a git switch) instead of ending the run, and runs it again once fixed', async () => {
    const h = harness({ repos: [api], script: pass, agent: planner });
    let blocked = true;
    h.x.ensureBranch.mockImplementation(async () => {
      if (blocked) {
        throw new Error('git switch failed: Your local changes would be overwritten: src/A.java');
      }
    });
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.last()).toMatchObject({ status: 'waiting', waiting: { kind: 'failed', stageId: 'implement', text: expect.stringContaining('src/A.java') } });
    expect(h.ended).not.toHaveBeenCalled();
    blocked = false;
    h.engine.answer(run.id, { kind: 'failed', action: 'retry' });
    await h.settle();
    expect(h.last().status).toBe('done');
  });

  it('starts from the target branch when one is chosen, and measures and scripts against it', async () => {
    const h = harness({ repos: [api], script: pass, agent: planner });
    const run = ship(h, { ticket: 'NEX-142', requirement: 'Export orders', target: 'feature/improvements' });
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.x.ensureBranch).toHaveBeenCalledWith(api.path, 'feature/NEX-142-export-orders', 'feature/improvements', true);
    expect(h.x.changedFiles).toHaveBeenCalledWith(api.path, 'feature/improvements');
    expect(h.x.agent).toHaveBeenCalledWith(expect.objectContaining({ agent: 'kit:code-reviewer', prompt: expect.stringContaining('against feature/improvements') }));
    expect(h.x.script).toHaveBeenCalledWith(expect.objectContaining({ script: 'scripts/run-tests.py', env: expect.objectContaining({ ORCH_BASE: 'feature/improvements' }) }));
    expect(h.last()).toMatchObject({ branch: 'feature/NEX-142-export-orders', target: 'feature/improvements' });
  });

  it('asks the planner only for the run components, and refuses one no repo.json lists', async () => {
    const h = harness({ repos: [api], script: pass, agent: async (request) => (request.agent === 'kit:planner' ? { ok: true, report: 'Plan', result: { title: 'T', components: ['api', 'billing'] } } : planner(request)) });
    ship(h);
    await h.settle();
    expect(h.x.agent).toHaveBeenCalledWith(expect.objectContaining({ agent: 'kit:planner', schema: expect.objectContaining({ properties: expect.objectContaining({ components: { type: 'array', items: expect.objectContaining({ enum: ['api'] }) } }) }) }));
    expect(h.last().waiting).toMatchObject({ kind: 'failed', stageId: 'plan', text: expect.stringContaining('named billing') });
  });

  it('takes a result written as JSON in the text, asks the session once more for a missing one, and stops without one', async () => {
    const text = 'The plan.\n\n```json\n{ "title": "Questionnaires", "components": ["api"] }\n```';
    expect(resultInText(text, ['title', 'components'])).toEqual({ title: 'Questionnaires', components: ['api'] });
    expect(resultInText('The plan.', ['title'])).toBeNull();

    const again = harness({
      repos: [api],
      script: pass,
      agent: async (request) => (request.agent === 'kit:planner' ? (request.resume ? { ok: true, report: '', result: { title: 'Q', components: ['api'] } } : { ok: true, report: 'The plan.', result: null, sessionId: 'plan-1' }) : planner(request)),
    });
    ship(again);
    await again.settle();
    expect(again.x.agent).toHaveBeenCalledWith(expect.objectContaining({ agent: 'kit:planner', resume: 'plan-1', readOnly: true, prompt: expect.stringContaining('```json') }));
    expect(again.last().waiting).toMatchObject({ kind: 'gate', stageId: 'plan' });

    const none = harness({ repos: [api], script: pass, agent: async (request) => (request.agent === 'kit:planner' ? { ok: true, report: 'The plan.', result: null } : planner(request)) });
    ship(none);
    await none.settle();
    expect(none.last()).toMatchObject({ status: 'waiting', waiting: { kind: 'failed', stageId: 'plan', text: expect.stringContaining("didn't return its structured result") } });
  });

  it('stops at a stage whose components no repo.json lists, instead of passing it as nothing to do', async () => {
    const repos = [api];
    const h = harness({ repos, script: pass, agent: planner });
    const run = ship(h);
    await h.settle();
    repos[0] = { ...api, components: [] };
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.last()).toMatchObject({ status: 'waiting', waiting: { kind: 'failed', text: expect.stringContaining('names api, which no .claude/repo.json in the run lists') } });
  });

  it('stops when an implementer changes nothing, with its reason, instead of testing', async () => {
    const reason = "I didn't implement it: NEX-618 isn't merged.";
    const h = harness({ repos: [api], script: pass, agent: async (request) => (request.agent === 'kit:backend-dev' ? { ok: true, report: reason, result: null } : planner(request)) });
    h.x.changedFiles.mockResolvedValue([]);
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.last()).toMatchObject({ status: 'waiting', waiting: { kind: 'failed', stageId: 'implement', text: expect.stringContaining('NEX-618') } });
    expect(h.x.script).not.toHaveBeenCalledWith(expect.objectContaining({ script: 'scripts/run-tests.py' }));
  });

  it('sends no fix round for a failure the machine caused (exit 3)', async () => {
    const h = harness({ repos: [api], script: async ({ script }) => (script === 'scripts/run-tests.py' ? { output: 'Docker is not reachable', exitCode: 3 } : { output: 'PASS', exitCode: 0 }), agent: planner });
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.last()).toMatchObject({ status: 'waiting', waiting: { kind: 'failed', stageId: 'verify', text: expect.stringContaining('Docker') } });
    expect(h.calls().filter((request) => request.agent === 'kit:backend-dev')).toHaveLength(1);
  });

  it('resumes the implementer for a fix round with only what failed, and counts time, turns and cost', async () => {
    let tests = 0;
    const agent: AgentFn = async (request) => (request.agent === 'kit:backend-dev' ? { ok: true, report: 'built', result: null, sessionId: 'sess-1', turns: 10, cost: 0.5 } : planner(request));
    const h = harness({ repos: [api], script: async ({ script }) => (script === 'scripts/run-tests.py' ? { output: 'FAIL x', exitCode: ++tests === 1 ? 1 : 0 } : { output: 'PASS', exitCode: 0 }), agent });
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    const dev = h.calls().filter((request) => request.agent === 'kit:backend-dev');
    expect(dev).toHaveLength(2);
    expect(dev[0]?.resume).toBeNull();
    expect(dev[1]).toMatchObject({ resume: 'sess-1', prompt: expect.stringMatching(/^This failed/) });
    const stages = h.engine.find(run.id).stages;
    expect(stages.find((stage) => stage.id === 'implement')).toMatchObject({ turns: 10, cost: 0.5 });
    expect(stages.find((stage) => stage.id === 'verify')).toMatchObject({ turns: 10, cost: 0.5 });
    expect(stages.every((stage) => typeof stage.ms === 'number')).toBe(true);
  });

  it('runs an agent stage on the model it names', async () => {
    const h = harness({ repos: [api], script: pass, agent: planner });
    h.engine.setDefs([parsePipeline({ ...SHIP_SOURCE, stages: SHIP_SOURCE.stages.map((stage) => (stage.id === 'plan' ? { ...stage, model: 'sonnet' } : stage)) })]);
    ship(h);
    await h.settle();
    expect(h.x.agent).toHaveBeenCalledWith(expect.objectContaining({ agent: 'kit:planner', model: 'sonnet' }));
  });

  it('keeps the stages it started with when the plugin updates mid-run', async () => {
    const h = harness({ repos: [api], script: pass, agent: planner });
    const run = ship(h);
    await h.settle();
    h.engine.setDefs([parsePipeline({ ...SHIP_SOURCE, stages: SHIP_SOURCE.stages.filter((stage) => stage.id !== 'review') })]);
    expect(h.last().stages.map((stage) => stage.id)).toContain('review');
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.x.agent).toHaveBeenCalledWith(expect.objectContaining({ agent: 'kit:code-reviewer' }));
    expect(h.last().status).toBe('done');
  });

  it('names the run chat after its ticket and records when it ended', async () => {
    expect(chatTitle('Ship a ticket', { ticket: 'NEX-142', requirement: 'x' })).toBe('NEX-142 · Ship a ticket');
    expect(chatTitle('Fix PR comments', { pr: 'web#12' })).toBe('Fix PR comments');
    expect(chatTitle('Review', { pr: 'WEB-12' })).toBe('WEB-12 · Review');
    const h = harness({ repos: [api], script: pass, agent: planner });
    const run = ship(h);
    await h.settle();
    expect(h.last()).toMatchObject({ chatTitle: 'NEX-610 · Ship a ticket', repos: [api.path], scope: [api.path], endedAt: null, inputs: { ticket: 'NEX-610' } });
    h.engine.stop(run.id);
    expect(h.last().endedAt).toEqual(expect.any(Number));
  });
});

describe('resuming a pipeline', () => {
  it('resumes a failed run at the stage it ended on, without repeating finished ones', async () => {
    let failTests = true;
    const h = harness({ repos: [api], script: async ({ script }) => ({ output: 'FAIL', exitCode: script === 'scripts/run-tests.py' && failTests ? 1 : 0 }), agent: planner });
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.last().waiting).toMatchObject({ kind: 'failed', stageId: 'verify' });
    h.engine.answer(run.id, { kind: 'failed', action: 'stop' });
    await h.settle();
    expect(h.last().status).toBe('stopped');
    const planned = h.calls().filter((request) => request.agent === 'kit:planner').length;
    failTests = false;
    h.engine.resume(run.id);
    await h.settle();
    expect(h.last().status).toBe('done');
    expect(h.last().endedAt).toEqual(expect.any(Number));
    expect(h.calls().filter((request) => request.agent === 'kit:planner')).toHaveLength(planned);
  });

  it('refuses to resume a run that finished, or one whose repos another run is using', async () => {
    const h = harness({ repos: [api], script: pass, agent: planner });
    const first = ship(h);
    await h.settle();
    h.engine.stop(first.id);
    const second = ship(h);
    await h.settle();
    expect(() => h.engine.resume(first.id)).toThrow(/is running in api/);
    h.engine.answer(second.id, { kind: 'gate', approve: true });
    await h.settle();
    expect(h.last().status).toBe('done');
    expect(() => h.engine.resume(second.id)).toThrow(/only a failed or stopped run/);
  });

  it("tells the chat why a stage failed, and retries it with the user's instructions inside the agent's own session", async () => {
    const reason = "I didn't implement it: NEX-618 isn't merged.";
    let changed: string[] = [];
    const h = harness({ repos: [api], script: pass, agent: async (request) => (request.agent === 'kit:backend-dev' ? { ok: true, report: reason, result: null, sessionId: 'dev-1' } : planner(request)) });
    h.x.changedFiles.mockImplementation(async () => changed);
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    const status = h.engine.describe(run.id);
    expect(status).toContain('- plan: done');
    expect(status).toContain('- implement: waiting');
    expect(status).toContain('Paused: ');
    expect(status).toContain("implement's report:");
    expect(status).toContain(reason);
    const brief = h.engine.brief(run.id);
    expect(brief.startsWith(status)).toBe(true);
    expect(brief).toContain("plan's report:\nPlan");

    expect(() => h.engine.resume(run.id, 'x')).toThrow(/only a failed or stopped run/);
    changed = ['src/A.java'];
    h.engine.retry(run.id, 'Stub the NEX-618 client for now.');
    await h.settle();
    const dev = h.calls().filter((request) => request.agent === 'kit:backend-dev');
    expect(dev[1]).toMatchObject({ resume: 'dev-1', prompt: expect.stringContaining('Stub the NEX-618 client for now.') });
    expect(dev[1]?.prompt).not.toContain('Build api');
    expect(h.last().status).toBe('done');
    expect(() => h.engine.retry(run.id)).toThrow(/isn't paused on a failed stage/);
  });

  it('gives instructions once to the next agent, here the fix round', async () => {
    let tests = 0;
    const h = harness({ repos: [api], script: async ({ script }) => (script === 'scripts/run-tests.py' ? { output: 'FAIL x', exitCode: ++tests <= 4 ? 1 : 0 } : { output: 'PASS', exitCode: 0 }), agent: planner });
    const run = ship(h);
    await h.settle();
    h.engine.answer(run.id, { kind: 'gate', approve: true });
    await h.settle();
    h.engine.answer(run.id, { kind: 'failed', action: 'stop' });
    await h.settle();
    h.engine.resume(run.id, 'The flaky test is OrderIT; fix its clock.');
    expect(h.engine.describe(run.id)).toContain('Instructions waiting for the next agent: The flaky test is OrderIT');
    await h.settle();
    const fixes = h.calls().filter((request) => request.agent === 'kit:backend-dev' && request.prompt.includes('This failed'));
    expect(fixes.at(-1)?.prompt).toContain('The flaky test is OrderIT');
    expect(fixes.filter((request) => request.prompt.includes('OrderIT'))).toHaveLength(1);
    expect(h.last().status).toBe('done');
  });

  it('runs a run saved without its pipeline on the current one, from its first unfinished stage', async () => {
    const saved = {
      id: 'old',
      pipeline: 'ship-ticket',
      title: 'Ship a ticket',
      projectPath: '/w',
      chatId: 'c',
      inputs: { ticket: 'NEX-1', requirement: 'x' },
      scope: [api.path],
      mode: 'normal',
      status: 'stopped',
      index: 7,
      stages: { branch: { status: 'done', report: '', result: null, note: null, items: [] } },
      branch: null,
      branched: [],
      waiting: null,
      error: null,
      createdAt: 0,
      updatedAt: 0,
    } as RunState;
    const engine = new PipelineEngine(() => harness({ repos: [api], script: pass, agent: planner }).x, () => {}, () => {}, () => {}, [saved]);
    engine.setDefs([SHIP]);
    expect(engine.list()[0]).toMatchObject({ id: 'old', endedAt: 0, steer: null, stages: expect.arrayContaining([expect.objectContaining({ id: 'plan', ms: 0, turns: 0, cost: 0, quiet: false })]) });
    engine.resume('old');
    expect(engine.find('old').stages.find((stage) => stage.id === 'plan')?.status).not.toBe('done');
  });
});

describe('chat tools and the resume command', () => {
  const roots: string[] = [];
  afterEach(() => {
    for (const root of roots.splice(0)) {
      rmSync(root, { recursive: true, force: true });
    }
  });

  const context: OrchestrationContext = {
    pluginName: 'kit',
    pluginPath: '/plugin',
    loadExplicitly: false,
    env: {},
    context: '',
    repos: [api.path],
    mode: 'normal',
    pipelines: [{ file: 'pipelines/ship.yaml', definition: { name: 'ship', title: 'Ship', stages: [{ id: 'tests', script: 'scripts/run-tests.py' }] } }],
  };

  function orchestrator(allow: boolean, exitCode: () => number) {
    const root = mkdtempSync(join(tmpdir(), 'cucicode-parity-'));
    roots.push(root);
    const asked: { title: string; description: string | null }[] = [];
    const instance = new Orchestrator({
      emit: () => {},
      log: () => {},
      canUseTool: () => async () => ({ behavior: 'allow', updatedInput: {} }),
      cancelApprovals: () => {},
      addChatContext: () => {},
      askUser: async (_chatId, request) => {
        asked.push({ title: request.title, description: request.description });
        return allow;
      },
      root,
      executors: () => ({ ...harness({ repos: [api], script: async () => ({ output: 'tests', exitCode: exitCode() }), agent: planner }).x }),
    });
    return { instance, asked };
  }

  it('reports a chat run without asking, and resumes only after the user agrees', async () => {
    let code = 1;
    const declined = orchestrator(false, () => code);
    const view = declined.instance.start({ projectPath: '/w', chatId: 'chat-1', pipeline: 'ship', inputs: {}, orchestration: context });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(declined.instance.chatStatus('chat-1', '/w', context, null)).toContain('- tests: waiting');
    expect(() => declined.instance.chatStatus('chat-2', '/w', context, null)).toThrow(/No pipeline has run in this chat/);
    const answer = await declined.instance.chatResume('chat-1', '/w', context, 'Use the H2 profile.', null, new AbortController().signal);
    expect(answer).toContain('did not resume');
    expect(declined.asked).toEqual([{ title: 'Retry Ship at tests?', description: 'With these instructions for the next agent: Use the H2 profile.' }]);

    const agreed = orchestrator(true, () => code);
    const run = agreed.instance.start({ projectPath: '/w', chatId: 'chat-1', pipeline: 'ship', inputs: {}, orchestration: context });
    await new Promise((resolve) => setTimeout(resolve, 20));
    agreed.instance.stop({ projectPath: '/w', runId: run.id, orchestration: context });
    code = 0;
    expect(await agreed.instance.chatResume('chat-1', '/w', context, '', null, new AbortController().signal)).toContain('Resumed Ship');
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(agreed.instance.list('/w', context).find((item) => item.id === run.id)?.status).toBe('done');
    expect(view.chatId).toBe('chat-1');
  });

  it('resumes a stopped run through pipeline.resume', async () => {
    let code = 1;
    const h = orchestrator(true, () => code);
    const run = h.instance.start({ projectPath: '/w', chatId: '/w::run:1', pipeline: 'ship', inputs: {}, orchestration: context });
    await new Promise((resolve) => setTimeout(resolve, 20));
    h.instance.stop({ projectPath: '/w', runId: run.id, orchestration: context });
    code = 0;
    expect(h.instance.resume({ projectPath: '/w', runId: run.id, instructions: 'again', orchestration: context }).status).toBe('running');
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(h.instance.list('/w', context)[0]?.status).toBe('done');
    expect(h.asked).toEqual([]);
  });
});

describe('run store limits', () => {
  it('keeps the newest KEPT_RUNS runs', () => {
    const root = mkdtempSync(join(tmpdir(), 'cucicode-store-'));
    const runs = Array.from({ length: KEPT_RUNS + 5 }, (_, index) => ({ id: `r${index}`, createdAt: index, status: 'done' }) as RunState);
    const store = new RunStore(root, '/w');
    store.save(runs);
    const loaded = store.load();
    expect(KEPT_RUNS).toBe(300);
    expect(loaded).toHaveLength(KEPT_RUNS);
    expect(loaded[0]?.id).toBe(`r${KEPT_RUNS + 4}`);
    rmSync(root, { recursive: true, force: true });
  });
});
