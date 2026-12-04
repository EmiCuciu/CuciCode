import { describe, expect, it } from 'vitest';
import { DEFAULT_PROTECTED_BRANCHES, resolveConfig } from './config.ts';

describe('branch guard settings', () => {
  it('protect the usual branches by default', () => {
    const config = resolveConfig(undefined, undefined);
    expect(config.git.protectedBranches).toEqual(DEFAULT_PROTECTED_BRANCHES);
    expect(config.git.branchGuard).toBe('block');
  });

  it('take the personal layer over the shared one and ignore invalid values', () => {
    const config = resolveConfig({ git: { protectedBranches: ['main', 'release'], branchGuard: 'off' } }, { git: { branchGuard: 'sometimes' } });
    expect(config.git.protectedBranches).toEqual(['main', 'release']);
    expect(config.git.branchGuard).toBe('off');
    expect(resolveConfig(undefined, { git: { branchGuard: 'block' } }).git.branchGuard).toBe('block');
  });
});
