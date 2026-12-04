import { describe, expect, it } from 'vitest';
import type { RunView } from '@cucicode/protocol';
import {
  componentIds,
  fillPrompt,
  filterPick,
  initialValues,
  missingRequired,
  missingSecrets,
  notOnboarded,
  orderedCommands,
  parseOptions,
  parsePickGroups,
  pipelineFields,
  projectOfChat,
  runsOfChat,
  sessionText,
} from './orchestrationLogic.ts';
import type { OrchestrationOverview, PluginCommand } from './types.ts';

const command = (patch: Partial<PluginCommand>): PluginCommand => ({ id: 'x', label: 'X', kind: 'skill', target: 'x', prompt: null, args: [], confirm: null, ...patch });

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
    problems: [],
  },
  repos: [
    { path: '/w/api', name: 'api', onboarded: true, components: ['api', 'shared'] },
    { path: '/w/web', name: 'web', onboarded: false, components: [] },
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
});
