import { describe, expect, it } from 'vitest';
import { assistantName, providerChoiceValue, readProviderChoice, sessionProvider, swapModels } from './providerLogic.ts';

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
