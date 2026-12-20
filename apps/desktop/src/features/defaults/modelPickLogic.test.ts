import { describe, expect, it } from 'vitest';
import { listedPipelines, modelOptions, optionsWith, pickFromKey, pickKey, readChatDefault, readPipelineModels, shownDefault, withPipelineModel } from './modelPickLogic.ts';

describe('pick keys', () => {
  it('round-trips a pick through the picker value the Rust core also writes', () => {
    expect(pickKey({ provider: 'opencode', model: 'nvidia/moonshotai/kimi-k3.1-pro' })).toBe('opencode|nvidia/moonshotai/kimi-k3.1-pro');
    expect(pickFromKey('opencode|nvidia/moonshotai/kimi-k3.1-pro')).toEqual({ provider: 'opencode', model: 'nvidia/moonshotai/kimi-k3.1-pro' });
    expect(pickFromKey('claude|')).toEqual({ provider: 'claude' });
    expect(pickFromKey('')).toBeNull();
  });
});

describe('modelOptions', () => {
  it('lists Claude, the stored free OpenCode models and the NVIDIA NIM models in one list', () => {
    const user = { opencodeModels: [{ value: 'opencode/big-pickle', name: 'Big Pickle' }, { value: 'nvidia/z-ai/glm-5.3-flash', name: 'GLM 5.3 Flash' }] };
    const names = modelOptions(user).map((entry) => entry.name);
    expect(names[0]).toBe('Claude · Default');
    expect(names).toContain('OpenCode · free · Big Pickle');
    expect(names).toContain('NVIDIA NIM · Kimi K3.1 Pro');
    expect(names.filter((name) => name.includes('GLM 5.3 Flash'))).toEqual(['NVIDIA NIM · GLM 5.3 Flash']);
  });

  it('keeps a stored pick no option stands for', () => {
    const options = optionsWith(modelOptions({}), { provider: 'opencode', model: 'opencode/gone' });
    expect(options.at(-1)?.name).toBe('opencode/gone');
  });
});

describe('stored picks', () => {
  it('reads pipeline models and the chat default, skipping broken entries', () => {
    const user = { pipelineModels: { 'ship-issue': { provider: 'opencode', model: 'nvidia/moonshotai/kimi-k3.1-pro' }, broken: { model: 'x' } }, chatDefault: { provider: 'opencode' } };
    expect(readPipelineModels(user)).toEqual({ 'ship-issue': { provider: 'opencode', model: 'nvidia/moonshotai/kimi-k3.1-pro' } });
    expect(readChatDefault(user)).toEqual({ provider: 'opencode' });
  });

  it('sets and clears one pipeline model', () => {
    const set = withPipelineModel({}, 'review-pr', { provider: 'claude', model: 'haiku' });
    expect(set).toEqual({ 'review-pr': { provider: 'claude', model: 'haiku' } });
    expect(withPipelineModel(set, 'review-pr', null)).toEqual({});
  });

  it('shows the OpenCode default before the Claude model setting', () => {
    expect(shownDefault({ provider: 'opencode', model: 'opencode/big-pickle' }, 'opus')).toEqual({ provider: 'opencode', model: 'opencode/big-pickle' });
    expect(shownDefault(null, 'opus')).toEqual({ provider: 'claude', model: 'opus' });
    expect(shownDefault(null, null)).toBeNull();
  });

  it("lists the plugin's pipelines, then the other ones that have a model", () => {
    expect(listedPipelines([{ name: 'ship', title: 'Ship' }], { old: { provider: 'claude' } })).toEqual([
      { name: 'ship', title: 'Ship' },
      { name: 'old', title: 'old' },
    ]);
  });
});
