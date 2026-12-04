import { useLayout } from '../../state/layout.ts';
import type { PanelId } from '../../state/layoutLogic.ts';

const PANELS: { id: PanelId; label: string }[] = [
  { id: 'projects', label: 'Projects' },
  { id: 'inspector', label: 'Inspector' },
];

/** Zoom out, reset and in for the whole app (Ctrl -, Ctrl 0, Ctrl +). */
export function ZoomControls() {
  const zoom = useLayout((state) => state.zoom);
  const zoomBy = useLayout((state) => state.zoomBy);
  const resetZoom = useLayout((state) => state.resetZoom);
  const button = 'px-1.5 text-muted hover:text-fg';
  return (
    <div className="flex items-center rounded border border-line font-mono text-[11px]" role="group" aria-label="Zoom">
      <button type="button" className={button} title="Zoom out (Ctrl -)" aria-label="Zoom out" onClick={() => zoomBy(-1)}>
        −
      </button>
      <button type="button" className={`${button} min-w-10`} title="Reset zoom (Ctrl 0)" onClick={resetZoom}>
        {Math.round(zoom * 100)}%
      </button>
      <button type="button" className={button} title="Zoom in (Ctrl +)" aria-label="Zoom in" onClick={() => zoomBy(1)}>
        +
      </button>
    </div>
  );
}

/** Show or hide the Projects list and the Inspector beside the chat. */
export function PanelToggles() {
  const panels = useLayout((state) => state.panels);
  const togglePanel = useLayout((state) => state.togglePanel);
  return (
    <div className="flex items-center gap-1" role="group" aria-label="Panels">
      {PANELS.map((panel) => (
        <button
          key={panel.id}
          type="button"
          aria-pressed={!panels[panel.id].hidden}
          title={`${panels[panel.id].hidden ? 'Show' : 'Hide'} ${panel.label}`}
          className={`rounded border border-line px-2 py-0.5 text-[11px] ${panels[panel.id].hidden ? 'text-muted hover:text-fg' : 'bg-raised text-fg'}`}
          onClick={() => togglePanel(panel.id)}
        >
          {panel.label}
        </button>
      ))}
    </div>
  );
}
