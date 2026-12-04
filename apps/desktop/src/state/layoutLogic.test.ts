import { describe, expect, it } from 'vitest';
import { clampWidth, defaultLayout, PANEL_LIMITS, parseLayout, stepZoom, ZOOM_MAX, ZOOM_MIN } from './layoutLogic.ts';

describe('zoom', () => {
  it('steps in whole steps and stays in range', () => {
    expect(stepZoom(1, 1)).toBe(1.1);
    expect(stepZoom(1.1, -1)).toBe(1);
    expect(stepZoom(1.05, 1)).toBe(1.2);
    expect(stepZoom(ZOOM_MAX, 1)).toBe(ZOOM_MAX);
    expect(stepZoom(ZOOM_MIN, -1)).toBe(ZOOM_MIN);
  });
});

describe('panel widths', () => {
  it('clamp to the panel limits', () => {
    expect(clampWidth('projects', 10)).toBe(PANEL_LIMITS.projects.min);
    expect(clampWidth('inspector', 5000)).toBe(PANEL_LIMITS.inspector.max);
    expect(clampWidth('projects', 300.4)).toBe(300);
  });
});

describe('parseLayout', () => {
  it('falls back to the defaults for missing or broken data', () => {
    expect(parseLayout(null)).toEqual(defaultLayout());
    expect(parseLayout('{not json')).toEqual(defaultLayout());
    expect(parseLayout('[1,2]')).toEqual(defaultLayout());
  });

  it('keeps valid values and repairs the rest', () => {
    const layout = parseLayout(JSON.stringify({ zoom: 9, panels: { projects: { width: 300, hidden: true }, inspector: { width: 'wide' } }, collapsed: { context: true, sessions: 'yes' } }));
    expect(layout.zoom).toBe(ZOOM_MAX);
    expect(layout.panels.projects).toEqual({ width: 300, hidden: true });
    expect(layout.panels.inspector).toEqual({ width: PANEL_LIMITS.inspector.initial, hidden: false });
    expect(layout.collapsed).toEqual({ context: true });
  });
});
