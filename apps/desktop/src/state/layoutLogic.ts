export type PanelId = 'projects' | 'inspector';

export interface PanelLimits {
  initial: number;
  min: number;
  max: number;
}

export interface PanelState {
  width: number;
  hidden: boolean;
}

export interface Layout {
  zoom: number;
  panels: Record<PanelId, PanelState>;
  collapsed: Record<string, boolean>;
}

export const ZOOM_MIN = 0.5;
export const ZOOM_MAX = 2;
export const ZOOM_STEP = 0.1;
export const RESIZE_KEY_STEP = 16;

export const PANEL_LIMITS: Record<PanelId, PanelLimits> = {
  projects: { initial: 240, min: 160, max: 480 },
  inspector: { initial: 320, min: 220, max: 640 },
};

const PANEL_IDS = Object.keys(PANEL_LIMITS) as PanelId[];

export function clampZoom(value: number): number {
  const rounded = Math.round(value * 100) / 100;
  return Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, rounded));
}

/** The zoom one step in or out, landing on whole steps so repeated presses never drift. */
export function stepZoom(zoom: number, direction: 1 | -1): number {
  return clampZoom(Math.round(zoom / ZOOM_STEP + direction) * ZOOM_STEP);
}

export function clampWidth(panel: PanelId, width: number): number {
  const limits = PANEL_LIMITS[panel];
  return Math.round(Math.min(limits.max, Math.max(limits.min, width)));
}

export function defaultLayout(): Layout {
  return {
    zoom: 1,
    panels: Object.fromEntries(PANEL_IDS.map((id) => [id, { width: PANEL_LIMITS[id].initial, hidden: false }])) as Record<PanelId, PanelState>,
    collapsed: {},
  };
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
}

/** A saved layout made safe: unknown or out-of-range values fall back to the defaults. */
export function parseLayout(raw: string | null): Layout {
  const defaults = defaultLayout();
  if (!raw) {
    return defaults;
  }
  let value: Record<string, unknown>;
  try {
    value = record(JSON.parse(raw));
  } catch {
    return defaults;
  }
  const panels = record(value.panels);
  const collapsed = record(value.collapsed);
  return {
    zoom: typeof value.zoom === 'number' && Number.isFinite(value.zoom) ? clampZoom(value.zoom) : defaults.zoom,
    panels: Object.fromEntries(
      PANEL_IDS.map((id) => {
        const saved = record(panels[id]);
        const width = typeof saved.width === 'number' && Number.isFinite(saved.width) ? clampWidth(id, saved.width) : defaults.panels[id].width;
        return [id, { width, hidden: saved.hidden === true }];
      }),
    ) as Record<PanelId, PanelState>,
    collapsed: Object.fromEntries(Object.entries(collapsed).filter((entry): entry is [string, boolean] => entry[1] === true)),
  };
}
