import { describe, expect, it } from 'vitest';
import { MODEL_GROUPS } from './modelsLogic.ts';

describe('MODEL_GROUPS', () => {
  it('lists the Claude, OpenCode and NVIDIA NIM groups, none empty', () => {
    expect(MODEL_GROUPS.map((group) => group.title)).toEqual(['Claude (Claude Code subscription)', 'OpenCode · free', 'NVIDIA NIM']);
    expect(MODEL_GROUPS.every((group) => group.models.length > 0)).toBe(true);
  });

  it('never repeats a model id', () => {
    const ids = MODEL_GROUPS.flatMap((group) => group.models.map((model) => model.id)).filter((id) => id !== null);
    expect(new Set(ids).size).toBe(ids.length);
  });
});
