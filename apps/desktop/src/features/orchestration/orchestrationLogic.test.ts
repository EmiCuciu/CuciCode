import { describe, expect, it } from 'vitest';
import type { RunView } from '@cucicode/protocol';
import {
  postedStatus,
  activitySummary,
  componentIds,
  reportFileName,
  reportMarkdown,
  stageActivity,
  stepCount,
  fillPrompt,
  filterPick,
  initialValues,
  missingRequired,
  missingSecrets,
  notOnboarded,
  orderedCommands,
  paneHeight,
  parseOptions,
  parsePickGroups,
  pipelineFields,
  projectOfChat,
  repoDetails,
  runChatId,
  runChatTabs,
  isRunChat,
  runsOfChat,
  sessionText,
  visibleSettings,
  workRepos,
} from './orchestrationLogic.ts';
import type { OrchestrationOverview, PluginCommand, PluginSetting, RepoState } from './types.ts';

const command = (patch: Partial<PluginCommand>): PluginCommand => ({ id: 'x', label: 'X', kind: 'skill', target: 'x', prompt: null, args: [], confirm: null, ...patch });

const repo = (patch: Partial<RepoState>): RepoState => ({
  path: '/w/x',
  name: 'x',
  onboarded: false,
  components: [],
  git: true,
  included: true,
  added: false,
  stacks: [],
  base: null,
  protected: [],
  hotfixBase: null,
  ...patch,
});

const setting = (patch: Partial<PluginSetting>): PluginSetting => ({
  id: 'x',
  label: 'X',
  type: 'select',
  options: [],
  default: '',
  env: null,
  help: '',
  placeholder: '',
  context: false,
  optionsScript: null,
  when: {},
  ...patch,
});

const overview: OrchestrationOverview = {
  plugin: { name: 'nexttech-toolkit', version: '0.4.0', path: '/p', source: 'installed', loadExplicitly: false },
  manifest: {
    commands: [],
    settings: [],
    secrets: [
      { env: 'LINEAR_API_KEY', label: 'Linear API key', help: '', url: null, masked: true },
      { env: 'BITBUCKET_EMAIL', label: 'Atlassian email', help: '', url: null, masked: false },
    ],
    derived: [],
    onboarding: 'onboarding',
    pipelines: [],
    tasks: null,
    prs: null,
    mockups: null,
    problems: [],
  },
  repos: [
    repo({ path: '/w/api', name: 'api', onboarded: true, components: ['api', 'shared'] }),
    repo({ path: '/w/web', name: 'web' }),
    repo({ path: '/w/mobile', name: 'mobile', included: false, components: ['mobile'] }),
    repo({ path: '/w/designs', name: 'designs', git: false, included: false }),
  ],
  values: {},
  secretsSet: ['BITBUCKET_EMAIL'],
  mode: 'normal',
  catalog: { pipelines: [], problems: [] },
};

describe('plugin commands', () => {
  it('turns skill and agent commands into chat messages', () => {
    const skill = command({ kind: 'skill', target: 'commit-and-pr', args: [{ name: 'title', label: 'Title', type: 'line', placeholder: '', required: false }] });
    expect(sessionText('kit', skill, { title: 'NEX-1: fix' })).toBe('/kit:commit-and-pr NEX-1: fix');
    expect(sessionText('kit', skill, {})).toBe('/kit:commit-and-pr');
    const agent = command({ kind: 'agent', target: 'code-reviewer', prompt: 'Review {{args.scope}}.' });
    expect(sessionText('kit', agent, { scope: 'the branch' })).toBe('Use the kit:code-reviewer agent for this:\n\nReview the branch.');
    expect(fillPrompt('{{ args.missing }}!', {})).toBe('!');
  });

  it('lists pipelines first', () => {
    const ordered = orderedCommands([command({ id: 'a', kind: 'script' }), command({ id: 'b', kind: 'pipeline' }), command({ id: 'c', kind: 'skill' })]);
    expect(ordered.map((item) => item.id)).toEqual(['b', 'c', 'a']);
  });

  it('checks required fields but never a toggle', () => {
    const fields = pipelineFields({
      name: 'bugfix',
      title: 'Fix a bug',
      description: '',
      stages: [],
      inputs: [
        { name: 'bug', label: 'Bug', type: 'text', placeholder: '', required: true, default: '' },
        { name: 'hotfix', label: 'Hotfix', type: 'toggle', placeholder: '', required: true, default: false },
      ].map((input) => ({ ...input, pick: null })) as never,
    });
    const values = initialValues(fields, { bug: '' });
    expect(values).toEqual({ bug: '', hotfix: false });
    expect(missingRequired(fields, values)).toBe('Bug');
    expect(missingRequired(fields, { ...values, bug: 'cart is empty' })).toBeNull();
  });
});

describe('script answers', () => {
  it('reads options and picker groups, skipping entries without a value', () => {
    expect(parseOptions({ options: [{ value: 'ENG', label: 'Engineering' }, { label: 'no value' }, { value: 'OPS' }] })).toEqual([
      { value: 'ENG', label: 'Engineering' },
      { value: 'OPS', label: 'OPS' },
    ]);
    expect(parseOptions(null)).toEqual([]);
    const groups = parsePickGroups({ groups: [{ id: 'mine', label: 'Assigned to me', items: [{ value: 'NEX-1', label: 'Fix cart', detail: 'Todo', fill: { requirement: 'Fix the cart' } }, {}] }] });
    expect(groups).toEqual([{ id: 'mine', label: 'Assigned to me', items: [{ value: 'NEX-1', label: 'Fix cart', detail: 'Todo', fill: { requirement: 'Fix the cart' } }] }]);
    expect(filterPick(groups, 'cart')[0]?.items).toHaveLength(1);
    expect(filterPick(groups, 'nothing')[0]?.items).toHaveLength(0);
  });
});

describe('project state', () => {
  it('finds repos to onboard, components and missing keys', () => {
    expect(notOnboarded(overview).map((repo) => repo.name)).toEqual(['web']);
    expect(notOnboarded({ ...overview, manifest: { ...overview.manifest, onboarding: null } })).toEqual([]);
    expect(componentIds(overview)).toEqual(['api', 'shared']);
    expect(missingSecrets(overview)).toEqual(['Linear API key']);
  });

  it('works only in the git repos the user kept', () => {
    expect(workRepos(overview).map((item) => item.name)).toEqual(['api', 'web']);
    expect(workRepos(null)).toEqual([]);
  });

  it('describes a repo by its branch flow and component stacks', () => {
    const onboarded = repo({ base: 'development', protected: ['main', 'development'], hotfixBase: 'main', components: ['svc', 'ui'], stacks: ['java-maven', ''] });
    expect(repoDetails(onboarded)).toEqual(['base development · protected main, development · hotfix from main', 'components: svc (java-maven), ui']);
    expect(repoDetails(repo({}))).toEqual([]);
  });

  it('shows the settings of the chosen tracker only', () => {
    const settings = [
      setting({ id: 'tracker', options: ['linear', 'kaneo'], default: 'linear' }),
      setting({ id: 'linear-team', when: { tracker: 'linear' } }),
      setting({ id: 'kaneo-project', when: { tracker: 'kaneo' } }),
      setting({ id: 'orphan', when: { missing: 'x' } }),
    ];
    const withSettings = (values: OrchestrationOverview['values']): OrchestrationOverview => ({ ...overview, manifest: { ...overview.manifest, settings }, values });
    expect(visibleSettings(withSettings({})).map((item) => item.id)).toEqual(['tracker', 'linear-team']);
    expect(visibleSettings(withSettings({ tracker: 'kaneo' })).map((item) => item.id)).toEqual(['tracker', 'kaneo-project']);
  });

  it("keeps a chat's runs in the order they started", () => {
    const run = (id: string, chatId: string, createdAt: number) => ({ id, chatId, createdAt }) as RunView;
    const runs = { b: run('b', 'p', 2), a: run('a', 'p', 1), c: run('c', 'other', 0) };
    expect(runsOfChat(runs, 'p').map((item) => item.id)).toEqual(['a', 'b']);
  });

  it('finds the project of a main or worker chat', () => {
    expect(projectOfChat(['p1', 'p2'], 'p2')).toBe('p2');
    expect(projectOfChat(['p1', 'p2'], 'p1::S-3')).toBe('p1');
    expect(projectOfChat(['p1'], 'other')).toBeNull();
  });

  describe('stage reports and activity', () => {
    it('names an exported report after the ticket, else the pipeline, and the stage', () => {
      expect(reportFileName({ pipeline: 'ship-ticket', inputs: { ticket: ' NEX-142 ' } }, 'plan')).toBe('NEX-142-plan.md');
      expect(reportFileName({ pipeline: 'onboarding', inputs: { ticket: '' } }, 'plan')).toBe('onboarding-plan.md');
      expect(reportFileName({ pipeline: 'ship', inputs: { ticket: 'a/b:c' } }, 'de sign')).toBe('a-b-c-de-sign.md');
      expect(reportFileName({ pipeline: '', inputs: {} }, '')).toBe('report.md');
    });

    it('exports a report under a heading naming the run and the stage', () => {
      expect(reportMarkdown({ chatTitle: 'NEX-142 · Ship a ticket', title: 'Ship a ticket' }, 'plan', '\n## Plan\n- a\n\n')).toBe('# NEX-142 · Ship a ticket: plan\n\n## Plan\n- a\n');
    });

    it("shows a running stage's agents and its steps", () => {
      expect(stageActivity({ activity: 'api: Read src/A.java\nweb: Bash: npm test' })).toEqual(['api: Read src/A.java', 'web: Bash: npm test']);
      expect(stageActivity({ activity: null })).toEqual([]);
      expect(stepCount(0)).toBe('');
      expect(stepCount(1)).toBe('1 step');
      expect(stepCount(12)).toBe('12 steps');
      expect(activitySummary({ activity: 'Read src/a.ts', steps: 12 })).toBe('Read src/a.ts · 12 steps');
      expect(activitySummary({ activity: null, steps: 0 })).toBe('');
    });
  });

  describe('run chats', () => {
    const run = (id: string, chatId: string, status: RunView['status'], createdAt: number) => ({ id, chatId, status, createdAt }) as RunView;

    it('tells a run chat from the main chat and worker chats', () => {
      const chatId = runChatId('p1', 'k1');
      expect(isRunChat(chatId)).toBe(true);
      expect(isRunChat('p1')).toBe(false);
      expect(isRunChat('p1::S1')).toBe(false);
      expect(projectOfChat(['p1'], chatId)).toBe('p1');
    });

    it('shows a tab for each active run chat and the open one, active first, once each', () => {
      const runs = [
        run('a', runChatId('p1', 'a'), 'done', 1),
        run('b', runChatId('p1', 'b'), 'running', 2),
        run('c', runChatId('p1', 'c'), 'done', 3),
        run('d', 'p1', 'running', 4),
        run('e', runChatId('p1', 'b'), 'waiting', 5),
      ];
      expect(runChatTabs(runs, runChatId('p1', 'a')).map((entry) => entry.id)).toEqual(['e', 'a']);
      expect(runChatTabs(runs, null).map((entry) => entry.id)).toEqual(['e']);
    });
  });
});

describe('paneHeight', () => {
  it('keeps the dragged height between the minimum and the room the chat leaves', () => {
    expect(paneHeight(300, 1000)).toBe(300);
    expect(paneHeight(10, 1000)).toBe(80);
    expect(paneHeight(990, 1000)).toBe(780);
    expect(paneHeight(500, 200)).toBe(80);
  });
});

describe('postedStatus', () => {
  it('says a skipped duplicate is already on the PR and by whom', () => {
    expect(postedStatus({ ok: true, url: 'https://x/1', duplicate: 'Ana Pop' })).toEqual({ label: 'already on the PR (Ana Pop)', tone: 'muted' });
    expect(postedStatus({ ok: true, url: 'https://x/2' })).toEqual({ label: 'posted', tone: 'ok' });
    expect(postedStatus({ ok: false, error: 'line not in the diff' })).toEqual({ label: 'refused', tone: 'bad' });
    expect(postedStatus(null)).toEqual({ label: 'no answer', tone: 'muted' });
  });
});
