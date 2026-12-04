import { describe, expect, it } from 'vitest';
import { isPaletteShortcut, matchScore, moveSelection, rankActions, type PaletteAction } from './paletteLogic.ts';

const action = (id: string, group: string, title: string): PaletteAction => ({ id, group, title, run: () => undefined });

describe('matchScore', () => {
  it('prefers a word start over a substring over scattered letters', () => {
    const wordStart = matchScore('Zoom in', 'in');
    const substring = matchScore('Settings', 'in');
    const scattered = matchScore('Settings', 'stg');
    expect(wordStart).not.toBeNull();
    expect(substring).not.toBeNull();
    expect(scattered).not.toBeNull();
    expect(wordStart!).toBeLessThan(substring!);
    expect(substring!).toBeLessThan(scattered!);
  });

  it('ignores case and does not match missing letters', () => {
    expect(matchScore('Memory', 'MEM')).toBe(0);
    expect(matchScore('Memory', 'mx')).toBeNull();
    expect(matchScore('anything', '  ')).toBe(0);
  });
});

describe('rankActions', () => {
  const actions = [action('a', 'Go to', 'Usage'), action('b', 'Settings', 'Memory'), action('c', 'View', 'Reset zoom'), action('d', 'Settings', 'Add-ons')];

  it('keeps the original order for an empty query and applies the limit', () => {
    expect(rankActions(actions, '', 3).map((entry) => entry.id)).toEqual(['a', 'b', 'c']);
  });

  it('matches by title first and by group as a fallback', () => {
    expect(rankActions(actions, 'zoom', 10).map((entry) => entry.id)).toEqual(['c']);
    expect(rankActions(actions, 'settings', 10).map((entry) => entry.id)).toEqual(['b', 'd']);
    expect(rankActions(actions, 'mem', 10).map((entry) => entry.id)).toEqual(['b']);
  });
});

describe('keys', () => {
  it('opens on Ctrl+K or Cmd+K only', () => {
    const keys = { key: 'k', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
    expect(isPaletteShortcut({ ...keys, ctrlKey: true })).toBe(true);
    expect(isPaletteShortcut({ ...keys, metaKey: true, key: 'K' })).toBe(true);
    expect(isPaletteShortcut(keys)).toBe(false);
    expect(isPaletteShortcut({ ...keys, ctrlKey: true, shiftKey: true })).toBe(false);
  });

  it('wraps the selection at both ends', () => {
    expect(moveSelection(0, -1, 4)).toBe(3);
    expect(moveSelection(3, 1, 4)).toBe(0);
    expect(moveSelection(2, 8, 4)).toBe(2);
    expect(moveSelection(0, 1, 0)).toBe(0);
  });
});
