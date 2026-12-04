import { describe, expect, it } from 'vitest';
import { useNav } from '../../state/nav.ts';
import { USAGE_TIPS } from './usageTips.ts';

describe('usage tips', () => {
  it('have unique ids and text', () => {
    expect(new Set(USAGE_TIPS.map((tip) => tip.id)).size).toBe(USAGE_TIPS.length);
    expect(USAGE_TIPS.every((tip) => tip.title.trim() && tip.body.trim())).toBe(true);
  });

  it('open on the Tips tab from Projects, and on the figures from elsewhere', () => {
    useNav.getState().showUsageTips();
    expect(useNav.getState()).toMatchObject({ section: 'usage', usageTab: 'tips' });
    useNav.getState().go('usage');
    expect(useNav.getState().usageTab).toBe('figures');
  });
});
