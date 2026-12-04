import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react';
import { useLayout } from '../../state/layout.ts';
import { SETTINGS_TAB_LABEL, SETTINGS_TABS, useNav } from '../../state/nav.ts';
import { useApp } from '../../state/store.ts';
import { SECTIONS } from '../layout/LeftRail.tsx';
import { orderedCommands } from '../orchestration/orchestrationLogic.ts';
import { useOrchestration } from '../orchestration/orchestrationStore.ts';
import { isPaletteShortcut, moveSelection, rankActions, type PaletteAction } from './paletteLogic.ts';

const PALETTE_LIMIT = 50;
const PAGE_STEP = 8;

function useActions(onToggleTheme: () => void): PaletteAction[] {
  const projects = useApp((state) => state.projects);
  const activeId = useApp((state) => state.activeProjectId);
  const overview = useOrchestration((state) => (activeId ? (state.projects[activeId]?.overview ?? null) : null));
  const panels = useLayout((state) => state.panels);

  return useMemo(() => {
    const nav = useNav.getState();
    const layout = useLayout.getState();
    const actions: PaletteAction[] = [];
    if (activeId && overview) {
      for (const command of orderedCommands(overview.manifest.commands)) {
        actions.push({
          id: `plugin:${command.id}`,
          group: overview.plugin.name,
          title: command.label,
          hint: command.kind,
          run: () => {
            nav.go('projects');
            useOrchestration.getState().chooseCommand(activeId, command);
          },
        });
      }
    }
    for (const section of SECTIONS) {
      actions.push({ id: `go:${section.id}`, group: 'Go to', title: section.label, run: () => nav.go(section.id) });
    }
    for (const tab of SETTINGS_TABS) {
      actions.push({ id: `settings:${tab}`, group: 'Settings', title: SETTINGS_TAB_LABEL[tab], run: () => nav.openSettings(tab) });
    }
    for (const project of projects) {
      actions.push({
        id: `project:${project.id}`,
        group: 'Open project',
        title: project.name,
        hint: project.id === activeId ? 'current' : project.path,
        run: () => {
          nav.go('projects');
          void useApp.getState().selectProject(project.id);
        },
      });
    }
    actions.push(
      { id: 'project:new', group: 'Project', title: 'New project', run: () => nav.setCreatingProject(true) },
      { id: 'usage:tips', group: 'Usage', title: 'Tips to spend less', run: nav.showUsageTips },
      { id: 'view:theme', group: 'View', title: 'Switch light / dark theme', run: onToggleTheme },
      { id: 'view:projects', group: 'View', title: panels.projects.hidden ? 'Show the projects panel' : 'Hide the projects panel', run: () => layout.togglePanel('projects') },
      { id: 'view:inspector', group: 'View', title: panels.inspector.hidden ? 'Show the inspector' : 'Hide the inspector', run: () => layout.togglePanel('inspector') },
      { id: 'view:zoom-in', group: 'View', title: 'Zoom in', hint: 'Ctrl +', run: () => layout.zoomBy(1) },
      { id: 'view:zoom-out', group: 'View', title: 'Zoom out', hint: 'Ctrl -', run: () => layout.zoomBy(-1) },
      { id: 'view:zoom-reset', group: 'View', title: 'Reset zoom', hint: 'Ctrl 0', run: layout.resetZoom },
    );
    return actions;
  }, [projects, activeId, overview, panels, onToggleTheme]);
}

/** Ctrl+K: one searchable list of the app's actions and the active project's team plugin commands. */
export function CommandPalette({ onToggleTheme }: { onToggleTheme: () => void }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  const actions = useActions(onToggleTheme);
  const shown = useMemo(() => (open ? rankActions(actions, query, PALETTE_LIMIT) : []), [open, actions, query]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent): void => {
      if (isPaletteShortcut(event)) {
        event.preventDefault();
        setOpen((current) => {
          if (!current) {
            returnFocus.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
          }
          return !current;
        });
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, []);

  useEffect(() => {
    if (open) {
      setQuery('');
      setSelected(0);
      input.current?.focus();
    } else {
      returnFocus.current?.focus();
      returnFocus.current = null;
    }
  }, [open]);

  useEffect(() => {
    setSelected(0);
  }, [query]);

  useEffect(() => {
    document.getElementById(`palette-option-${selected}`)?.scrollIntoView({ block: 'nearest' });
  }, [selected]);

  if (!open) {
    return null;
  }

  const close = (): void => setOpen(false);
  const runAction = (action: PaletteAction | undefined): void => {
    if (!action) {
      return;
    }
    close();
    action.run();
  };
  const onKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>): void => {
    const steps: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, PageDown: PAGE_STEP, PageUp: -PAGE_STEP };
    if (event.key in steps) {
      event.preventDefault();
      setSelected((current) => moveSelection(current, steps[event.key] ?? 0, shown.length));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      runAction(shown[selected]);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      close();
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/40 pt-[12vh]" onMouseDown={close}>
      <div role="dialog" aria-modal="true" aria-label="Command palette" className="w-[36rem] max-w-[95vw] overflow-hidden rounded border border-line bg-panel shadow-xl" onMouseDown={(event) => event.stopPropagation()}>
        <input
          ref={input}
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-options"
          aria-activedescendant={shown.length > 0 ? `palette-option-${selected}` : undefined}
          aria-label="Search commands"
          placeholder="Type a command, a setting or a project…"
          className="w-full border-b border-line bg-bg px-3 py-2 outline-none"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={onKeyDown}
        />
        <ul id="palette-options" role="listbox" aria-label="Commands" className="max-h-[50vh] overflow-y-auto py-1">
          {shown.map((action, index) => (
            <li
              key={action.id}
              id={`palette-option-${index}`}
              role="option"
              aria-selected={index === selected}
              className={`flex cursor-pointer items-baseline gap-2 px-3 py-1 ${index === selected ? 'bg-raised text-fg' : ''}`}
              onMouseMove={() => setSelected(index)}
              onClick={() => runAction(action)}
            >
              <span className="text-[11px] text-muted">{action.group}</span>
              <span className="min-w-0 flex-1 truncate">{action.title}</span>
              {action.hint && <span className="truncate font-mono text-[11px] text-muted">{action.hint}</span>}
            </li>
          ))}
          {shown.length === 0 && <li className="px-3 py-2 text-muted">Nothing matches "{query}".</li>}
        </ul>
        <div className="border-t border-line px-3 py-1 text-[11px] text-muted">↑ ↓ to move · Enter to run · Esc to close</div>
      </div>
    </div>
  );
}
