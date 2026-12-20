import { describe, expect, it } from 'vitest';
import { filterOptions, labelOf, moveIndex } from './searchSelectLogic.ts';

const OPTIONS = [
  { value: '', label: 'As set for this pipeline' },
  { value: 'claude|opus', label: 'Claude · Opus' },
  { value: 'opencode|nvidia/kimi', label: 'NVIDIA NIM · Kimi K3.1 Pro' },
  { value: 'opencode|nvidia/nemotron', label: 'NVIDIA NIM · Nemotron 3 Ultra' },
];

describe('filterOptions', () => {
  it('returns everything for an empty or blank query', () => {
    expect(filterOptions(OPTIONS, '')).toHaveLength(OPTIONS.length);
    expect(filterOptions(OPTIONS, '   ')).toHaveLength(OPTIONS.length);
  });

  it('matches case-insensitively on every word, in any order', () => {
    expect(filterOptions(OPTIONS, 'NEMO ultra').map((option) => option.label)).toEqual(['NVIDIA NIM · Nemotron 3 Ultra']);
    expect(filterOptions(OPTIONS, 'nim').map((option) => option.value)).toEqual(['opencode|nvidia/kimi', 'opencode|nvidia/nemotron']);
  });

  it('returns nothing when a word matches no label', () => {
    expect(filterOptions(OPTIONS, 'opus kimi')).toEqual([]);
  });
});

describe('labelOf', () => {
  it('prefers the option label, then the raw value, then the fallback', () => {
    expect(labelOf(OPTIONS, 'claude|opus', 'none')).toBe('Claude · Opus');
    expect(labelOf(OPTIONS, 'gone', 'none')).toBe('gone');
    expect(labelOf([], '', 'none')).toBe('none');
  });
});

describe('moveIndex', () => {
  it('stops at both ends and copes with an empty list', () => {
    expect(moveIndex(0, -1, 3)).toBe(0);
    expect(moveIndex(2, 1, 3)).toBe(2);
    expect(moveIndex(1, 1, 3)).toBe(2);
    expect(moveIndex(0, 1, 0)).toBe(0);
  });
});
