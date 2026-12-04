import { useRef, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { useLayout } from '../../state/layout.ts';
import { PANEL_LIMITS, RESIZE_KEY_STEP, type PanelId } from '../../state/layoutLogic.ts';

function ResizeHandle({ id, side, label }: { id: PanelId; side: 'left' | 'right'; label: string }) {
  const width = useLayout((state) => state.panels[id].width);
  const setWidth = useLayout((state) => state.setWidth);
  const resetWidth = useLayout((state) => state.resetWidth);
  const drag = useRef<{ x: number; width: number } | null>(null);
  const grow = side === 'left' ? 1 : -1;

  const onPointerDown = (event: PointerEvent<HTMLDivElement>): void => {
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, width };
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>): void => {
    if (drag.current) {
      setWidth(id, drag.current.width + (event.clientX - drag.current.x) * grow);
    }
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>): void => {
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>): void => {
    if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
      event.preventDefault();
      setWidth(id, width + (event.key === 'ArrowRight' ? RESIZE_KEY_STEP : -RESIZE_KEY_STEP) * grow);
    }
  };

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={`Resize ${label}`}
      aria-valuenow={width}
      aria-valuemin={PANEL_LIMITS[id].min}
      aria-valuemax={PANEL_LIMITS[id].max}
      tabIndex={0}
      title="Drag to resize, double-click to reset"
      className={`absolute top-0 bottom-0 z-10 w-1.5 cursor-col-resize hover:bg-accent/40 focus:bg-accent/40 focus:outline-none ${side === 'left' ? '-right-0.5' : '-left-0.5'}`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={() => resetWidth(id)}
      onKeyDown={onKeyDown}
    />
  );
}

/** A side panel the user can resize by dragging its inner edge, and hide to a thin strip that brings it back. */
export function SidePanel({ id, side, label, children }: { id: PanelId; side: 'left' | 'right'; label: string; children: ReactNode }) {
  const panel = useLayout((state) => state.panels[id]);
  const togglePanel = useLayout((state) => state.togglePanel);
  if (panel.hidden) {
    return (
      <button
        type="button"
        title={`Show ${label}`}
        aria-label={`Show ${label}`}
        className={`w-5 shrink-0 border-line bg-panel text-muted hover:bg-raised hover:text-fg ${side === 'left' ? 'border-r' : 'border-l'}`}
        onClick={() => togglePanel(id)}
      >
        {side === 'left' ? '›' : '‹'}
      </button>
    );
  }
  return (
    <div className="relative flex shrink-0" style={{ width: panel.width }}>
      {children}
      <ResizeHandle id={id} side={side} label={label} />
    </div>
  );
}

/** A section whose header folds its content away; the choice is remembered per section. */
export function Collapsible({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  const collapsed = useLayout((state) => state.collapsed[id] === true);
  const toggleSection = useLayout((state) => state.toggleSection);
  return (
    <div className="border-b border-line p-3">
      <button type="button" aria-expanded={!collapsed} className="flex w-full items-center gap-1 font-mono text-[11px] tracking-wide text-muted uppercase hover:text-fg" onClick={() => toggleSection(id)}>
        <span aria-hidden="true">{collapsed ? '▸' : '▾'}</span>
        {title}
      </button>
      {!collapsed && <div className="mt-2">{children}</div>}
    </div>
  );
}
