import { describe, expect, it } from 'vitest';
import { assistantName, chatDefaultChoice, hasProviderChoice, providerChoiceValue, readProviderChoice, runIndicator, sessionProvider, swapModels } from './providerLogic.ts';

describe('runIndicator', () => {
  it('names the provider while the session starts, then shows the work and waits', () => {
    expect(runIndicator('idle', null, true, 'opencode')).toEqual({ label: 'Starting OpenCode…', waiting: false });
    expect(runIndicator('running', null, false, 'claude')).toEqual({ label: 'Working…', waiting: false });
    expect(runIndicator('running', 'Compacting', false, 'claude')).toEqual({ label: 'Compacting…', waiting: false });
    expect(runIndicator('requires_action', null, false, 'claude')).toEqual({ label: 'Waiting for you', waiting: true });
    expect(runIndicator('idle', null, false, 'claude')).toBeNull();
  });
});

describe('readProviderChoice', () => {
  it('is Claude when nothing is stored', () => {
    expect(readProviderChoice({})).toEqual({ provider: 'claude', model: undefined });
  });

  it('reads OpenCode and its model', () => {
    expect(readProviderChoice({ chatProvider: { provider: 'opencode', model: 'opencode/big-pickle' } })).toEqual({ provider: 'opencode', model: 'opencode/big-pickle' });
  });

  it('treats an unknown provider as Claude', () => {
    expect(readProviderChoice({ chatProvider: { provider: 'other', model: '' } })).toEqual({ provider: 'claude', model: undefined });
  });
});

describe('providerChoiceValue', () => {
  it('leaves out a missing model', () => {
    expect(providerChoiceValue({ provider: 'claude', model: undefined })).toEqual({ provider: 'claude' });
    expect(providerChoiceValue({ provider: 'opencode', model: 'opencode/big-pickle' })).toEqual({ provider: 'opencode', model: 'opencode/big-pickle' });
  });
});

describe('swapModels', () => {
  it('puts the model in use aside and brings the other back', () => {
    expect(swapModels({ model: 'opus', asideModel: 'opencode/big-pickle' })).toEqual({ model: 'opencode/big-pickle', asideModel: 'opus' });
  });
});

describe('assistantName', () => {
  it('follows the provider', () => {
    expect(assistantName('opencode')).toBe('OpenCode');
    expect(assistantName('claude')).toBe('Claude');
  });
});

describe('sessionProvider', () => {
  it('tells OpenCode sessions apart by their id', () => {
    expect(sessionProvider('ses_abc')).toBe('opencode');
    expect(sessionProvider('0b5c975e-1111')).toBe('claude');
  });
});

describe('the app default for chats', () => {
  it('applies only when the project has not chosen a provider, and only for an OpenCode model', () => {
    expect(hasProviderChoice({ chatProvider: { provider: 'claude' } })).toBe(true);
    expect(hasProviderChoice({})).toBe(false);
    expect(chatDefaultChoice({ chatDefault: { provider: 'opencode', model: 'nvidia/z-ai/glm-5.3-flash' } })).toEqual({ provider: 'opencode', model: 'nvidia/z-ai/glm-5.3-flash' });
    expect(chatDefaultChoice({ chatDefault: { provider: 'claude', model: 'opus' } })).toBeNull();
    expect(chatDefaultChoice({})).toBeNull();
  });
});
