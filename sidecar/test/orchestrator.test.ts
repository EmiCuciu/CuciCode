import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { OrchestrationContext, TimelineEvent } from '@cucicode/protocol';
import { PipelineEngine, type Executors, type RepoInfo, type RunState } from '../src/orchestration/engine.ts';
import { Orchestrator } from '../src/orchestration/orchestrator.ts';
import { parsePipeline } from '../src/orchestration/pipelineDef.ts';
import { RunStore } from '../src/orchestration/runStore.ts';

type ProposalEvent = Extract<TimelineEvent, { kind: 'pipeline_proposal' }>;

const settle = async (): Promise<void> => {
  for (let index = 0; index < 100; index += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
};

const monorepo: RepoInfo = {
  path: '/w/shop',
  name: 'shop',
  components: [
    { id: 'shop-api', kind: 'backend', stack: 'java-maven', path: 'backend' },
    { id: 'shop-web', kind: 'frontend', stack: 'angular', path: 'frontend' },
  ],
  branches: { base: 'development', protected: ['main'], hotfixBase: null, naming: null },
  sections: ['branches', 'components'],
};

function fakeExecutors(overrides: Partial<Executors> = {}): Executors {
  return {
    pluginName: 'kit',
    tempDir: '/tmp',
    repos: async () => [monorepo],
    script: async () => ({ output: 'ok', exitCode: 0 }),
    agent: async () => ({ ok: true, report: 'done', result: null }),
    ensureBranch: async () => {},
    changedFiles: async () => [],
    fileDiff: async () => '',
    exists: () => true,
    writeSummary: () => '/tmp/s.md',
    writeFile: () => '/tmp/f.json',
    ...overrides,
  };
}

describe('branching in a monorepo', () => {
  it('creates the run branch once when parallel agents reach the same repo', async () => {
    let creating = 0;
    let concurrent = 0;
    const ensureBranch = vi.fn(async () => {
      creating += 1;
      concurrent = Math.max(concurrent, creating);
      await new Promise((resolve) => setTimeout(resolve, 5));
      creating -= 1;
    });
    const def = parsePipeline({
      name: 'build',
      stages: [
        { id: 'branch', branch: { name: 'chore/both' } },
        { id: 'implement', for_each: 'changed_components', agent_by_kind: { backend: 'backend-dev', frontend: 'frontend-dev' } },
      ],
    });
    const executors = fakeExecutors({ ensureBranch, changedFiles: async () => ['backend/a.java', 'frontend/b.ts'] });
    const statuses: string[] = [];
    const engine = new PipelineEngine(() => executors, () => {}, (view) => statuses.push(view.status), () => {});
    engine.setDefs([def]);
    engine.start({ pipeline: 'build', projectPath: '/w', chatId: 'c', inputs: {}, scope: [monorepo.path], mode: 'normal' });
    for (let index = 0; index < 200 && statuses.at(-1) !== 'done'; index += 1) {
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    expect(ensureBranch).toHaveBeenCalledTimes(1);
    expect(concurrent).toBe(1);
    expect(statuses.at(-1)).toBe('done');
  });

  it('aborts the running work when the run is stopped', async () => {
    const signals: AbortSignal[] = [];
    const def = parsePipeline({ name: 'slow', stages: [{ id: 'plan', agent: 'planner', scope: 'product' }] });
    const executors = fakeExecutors({
      agent: (request) =>
        new Promise((resolve) => {
          signals.push(request.signal);
          request.signal.addEventListener('abort', () => resolve({ ok: false, report: 'aborted', result: null }));
        }),
    });
    const engine = new PipelineEngine(() => executors, () => {}, () => {}, () => {});
    engine.setDefs([def]);
    const run = engine.start({ pipeline: 'slow', projectPath: '/w', chatId: 'c', inputs: {}, scope: [monorepo.path], mode: 'normal' });
    await settle();
    engine.stop(run.id);
    expect(signals[0]?.aborted).toBe(true);
  });
});

describe('orchestrator', () => {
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
    repos: [monorepo.path],
    mode: 'normal',
    pipelines: [
      {
        file: 'pipelines/ship.yaml',
        definition: { name: 'ship', title: 'Ship', inputs: { title: { label: 'Title', required: true } }, stages: [{ id: 'commit', script: 'scripts/commit.py' }] },
      },
    ],
  };

  function harness() {
    const root = mkdtempSync(join(tmpdir(), 'cucicode-runs-'));
    roots.push(root);
    const events: TimelineEvent[] = [];
    const added: string[] = [];
    const cancelled: string[] = [];
    const instance = new Orchestrator({
      emit: (_chatId, event) => events.push(event),
      log: () => {},
      canUseTool: () => async () => ({ behavior: 'allow', updatedInput: {} }),
      cancelApprovals: (owner) => cancelled.push(owner),
      addChatContext: (_chatId, text) => added.push(text),
      askUser: async () => true,
      root,
      executors: () => fakeExecutors(),
    });
    const proposals = (): ProposalEvent[] => events.filter((event): event is ProposalEvent => event.kind === 'pipeline_proposal');
    const lastId = (): string => proposals().at(-1)?.proposal.proposalId ?? '';
    return { instance, added, cancelled, proposals, lastId };
  }

  it('starts a proposed pipeline only when the user accepts, and tells the chat the outcome', async () => {
    const h = harness();
    const answer = h.instance.propose('/w', '/w', context, 'ship', { title: 'NEX-1: move field' }, null);
    expect(h.proposals().map((event) => event.outcome)).toEqual(['pending']);
    const view = h.instance.respondProposal({ projectPath: '/w', orchestration: context, proposalId: h.lastId(), accept: true });
    expect(view?.pipeline).toBe('ship');
    await expect(answer).resolves.toContain('started "Ship"');
    await settle();
    expect(h.proposals().map((event) => event.outcome)).toEqual(['pending', 'started']);
    expect(h.added.at(-1)).toContain('Ship finished');
    expect(h.cancelled).toContain(`pipeline:${view?.id ?? ''}`);
  });

  it('closes a declined proposal, a failed start and a closed chat', async () => {
    const h = harness();
    const declined = h.instance.propose('/w', '/w', context, 'ship', { title: 'x' }, null);
    h.instance.respondProposal({ projectPath: '/w', orchestration: context, proposalId: h.lastId(), accept: false });
    await expect(declined).resolves.toContain('declined');

    const failing = h.instance.propose('/w', '/w', context, 'ship', {}, null);
    expect(() => h.instance.respondProposal({ projectPath: '/w', orchestration: context, proposalId: h.lastId(), accept: true })).toThrow(/needs Title/);
    await expect(failing).resolves.toContain('Not started');

    const orphaned = h.instance.propose('/w', '/w', context, 'ship', { title: 'y' }, null);
    h.instance.cancelChat('/w');
    await expect(orphaned).resolves.toContain('chat closed');
    expect(h.proposals().map((event) => event.outcome)).toEqual(['pending', 'declined', 'pending', 'declined', 'pending', 'declined']);
    await expect(h.instance.propose('/w', '/w', context, 'ghost', {}, null)).rejects.toThrow(/no pipeline "ghost"/);
  });
});

describe('run store', () => {
  it('keeps runs per project across restarts', () => {
    const root = mkdtempSync(join(tmpdir(), 'cucicode-store-'));
    const run = { id: 'r1', createdAt: 1, status: 'done' } as RunState;
    new RunStore(root, 'C:\\Work\\Shop').save([run]);
    expect(new RunStore(root, 'c:/work/shop').load()).toEqual([run]);
    expect(new RunStore(root, 'C:\\Work\\Other').load()).toEqual([]);
    rmSync(root, { recursive: true, force: true });
  });
});
