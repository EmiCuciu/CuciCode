import { create } from 'zustand';
import { clampWidth, clampZoom, defaultLayout, parseLayout, stepZoom, type Layout, type PanelId } from './layoutLogic.ts';

export const LAYOUT_KEY = 'cucicode.layout';

interface LayoutState extends Layout {
  zoomBy: (direction: 1 | -1) => void;
  resetZoom: () => void;
  setWidth: (panel: PanelId, width: number) => void;
  resetWidth: (panel: PanelId) => void;
  togglePanel: (panel: PanelId) => void;
  toggleSection: (id: string) => void;
}

function save(layout: Layout): void {
  localStorage.setItem(LAYOUT_KEY, JSON.stringify({ zoom: layout.zoom, panels: layout.panels, collapsed: layout.collapsed }));
}

/** Zoom, side panel widths and visibility, and collapsed sections; kept on this machine like the theme. */
export const useLayout = create<LayoutState>((set, get) => {
  const update = (change: Partial<Layout>): void => {
    set(change);
    save(get());
  };
  const panel = (id: PanelId, change: Partial<Layout['panels'][PanelId]>): void => update({ panels: { ...get().panels, [id]: { ...get().panels[id], ...change } } });
  return {
    ...parseLayout(localStorage.getItem(LAYOUT_KEY)),
    zoomBy: (direction) => update({ zoom: stepZoom(get().zoom, direction) }),
    resetZoom: () => update({ zoom: clampZoom(1) }),
    setWidth: (id, width) => panel(id, { width: clampWidth(id, width) }),
    resetWidth: (id) => panel(id, { width: defaultLayout().panels[id].width }),
    togglePanel: (id) => panel(id, { hidden: !get().panels[id].hidden }),
    toggleSection: (id) => {
      const collapsed = { ...get().collapsed };
      if (collapsed[id]) {
        delete collapsed[id];
      } else {
        collapsed[id] = true;
      }
      update({ collapsed });
    },
  };
});
