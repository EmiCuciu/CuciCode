import { type PointerEvent, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { commands, type RelationKind, type TicketFilter, type TicketGraph, type TicketNode } from '../../bridge/bindings.ts';
import { useApp } from '../../state/store.ts';
import { type Camera, canvasSize, cardHeight, centredOn, searchStatus, searchTickets, CHIP_GAP, CHIP_ROW, EDGE_LABEL, EDGE_LABEL_INCOMING, edgeRoutes, fitting, graphLabels, graphStates, isMouseWheel, NATURAL, neighbourhood, NODE_WIDTH, nodeOrigin, panned, routePath, statusLine, toggled, type Tone, tone, unfinishedStates, wheelFactor, ZOOM_STEP, zoomed } from './ticketGraphLogic.ts';

const TONE_COLOR: Record<Tone, string> = { blocked: 'var(--color-bad)', ready: 'var(--color-ok)', done: 'var(--color-accent)', related: 'var(--color-warn)', settled: 'var(--color-muted)' };
const EDGE_TONE: Record<RelationKind, string> = { blocks: 'var(--color-bad)', subtask: 'var(--color-fg)', related: 'var(--color-warn)' };
const TONES: [Tone, string, string][] = [
  ['blocked', 'Blocked', 'waits for a ticket that is not done'],
  ['ready', 'Ready', 'open, nothing unfinished blocks it: it can start now'],
  ['done', 'Done', 'implemented or finished'],
  ['related', 'Related', 'in progress, linked to others only as related'],
  ['settled', 'In progress', 'being worked on, nothing blocks it'],
];
const LABEL_MIN_SCALE = 0.45;
const MIDDLE_BUTTON = 1;
const LEFT_BUTTON = 0;
const DIMMED = 0.2;
const chosenFilters = new Map<string, TicketFilter>();

type Loaded = { kind: 'loading' } | { kind: 'graph'; graph: TicketGraph } | { kind: 'failed'; error: string };

const CONTROL = 'rounded border border-line bg-panel px-2 py-0.5 hover:bg-raised';

function TicketBox({ node, kind, clickable, dimmed, selected, height, onHover }: { node: TicketNode; kind: Tone; clickable: boolean; dimmed: boolean; selected: boolean; height: number; onHover: (id: string | null) => void }) {
  const origin = nodeOrigin(node, height);
  const color = TONE_COLOR[kind];
  return (
    <button
      type="button"
      title={node.url ? `Open ${node.id}` : node.title}
      aria-disabled={!node.url || !clickable}
      onClick={() => node.url && clickable && void openUrl(node.url).catch(() => undefined)}
      onPointerEnter={() => onHover(node.id)}
      onPointerLeave={() => onHover(null)}
      className={`absolute overflow-hidden rounded bg-raised py-1.5 pr-2 pl-3 text-left border-[1.5px] ${node.url ? 'hover:bg-panel' : 'cursor-default'} ${clickable ? '' : 'pointer-events-none'} ${selected ? 'ring-2 ring-accent ring-offset-2 ring-offset-bg' : ''}`}
      style={{ left: origin.x, top: origin.y, width: NODE_WIDTH, height, borderColor: color, borderStyle: node.draft ? 'dashed' : 'solid', opacity: dimmed ? DIMMED : 1 }}
    >
      <span className="absolute top-0 bottom-0 left-0 w-1" style={{ background: color }} />
      <span className="flex gap-2 text-[11px]">
        <span className="shrink-0 font-semibold">{node.id}</span>
        <span className="min-w-0 truncate text-muted">{statusLine(node)}</span>
      </span>
      <span className="line-clamp-2 text-[12px]">{node.title}</span>
      {node.labels.length > 0 && (
        <span className="flex flex-wrap" style={{ gap: CHIP_GAP }}>
          {node.labels.map((label) => (
            <span key={label} className="max-w-full truncate rounded bg-panel px-1.5 text-[10px] text-muted" style={{ height: CHIP_ROW - CHIP_GAP, lineHeight: `${CHIP_ROW - CHIP_GAP}px` }}>
              {label}
            </span>
          ))}
        </span>
      )}
    </button>
  );
}

function Graph({ graph, camera, clickable, pinned, onUnpin }: { graph: TicketGraph; camera: Camera; clickable: boolean; pinned: string | null; onUnpin: () => void }) {
  const [hovered, setHovered] = useState<string | null>(null);
  const lit = hovered ?? pinned;
  const { width, height } = canvasSize(graph);
  const routes = useMemo(() => edgeRoutes(graph, graph.edges), [graph]);
  const boxHeight = cardHeight(graph);
  const focus = lit !== null && graph.nodes.some((node) => node.id === lit) ? lit : null;
  const near = useMemo(() => (focus === null ? null : neighbourhood(graph.edges, focus)), [graph, focus]);
  const touches = (edge: TicketGraph['edges'][number]) => focus !== null && (edge.from === focus || edge.to === focus);
  const edgeOpacity = (edge: TicketGraph['edges'][number]) => (focus === null ? 0.75 : touches(edge) ? 1 : DIMMED);
  return (
    <div className="absolute top-0 left-0" style={{ width, height, transform: `translate(${camera.x}px, ${camera.y}px) scale(${camera.scale})`, transformOrigin: '0 0' }}>
      <svg className="absolute top-0 left-0" width={width} height={height}>
        <defs>
          {(Object.keys(EDGE_TONE) as RelationKind[]).map((kind) => (
            <marker key={kind} id={`arrow-${kind}`} viewBox="0 0 10 10" refX="10" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M 0 0 L 10 5 L 0 10 z" fill={EDGE_TONE[kind]} />
            </marker>
          ))}
        </defs>
        {graph.edges.map((edge, index) => {
          const route = routes[index];
          return route ? (
            <path
              key={`${edge.from}-${edge.to}-${edge.kind}`}
              d={routePath(route)}
              fill="none"
              stroke={EDGE_TONE[edge.kind]}
              strokeOpacity={edgeOpacity(edge)}
              strokeWidth={touches(edge) ? 2.4 : 1.6}
              strokeDasharray={edge.kind === 'related' ? '5 5' : undefined}
              markerEnd={edge.kind === 'related' ? undefined : `url(#arrow-${edge.kind})`}
            />
          ) : null;
        })}
        {camera.scale >= LABEL_MIN_SCALE &&
          graph.edges.map((edge, index) => {
            const route = routes[index];
            if (!route) {
              return null;
            }
            const label = focus !== null && edge.to === focus && edge.from !== focus ? EDGE_LABEL_INCOMING[edge.kind] : EDGE_LABEL[edge.kind];
            return (
              <text
                key={`label-${edge.from}-${edge.to}-${edge.kind}`}
                x={route.label.x}
                y={route.label.y}
                textAnchor="middle"
                dominantBaseline="middle"
                fontSize={10}
                fill={EDGE_TONE[edge.kind]}
                opacity={focus === null || touches(edge) ? 1 : DIMMED}
                stroke="var(--color-bg)"
                strokeWidth={4}
                paintOrder="stroke"
              >
                {label}
              </text>
            );
          })}
      </svg>
      {graph.nodes.map((node) => (
        <TicketBox key={node.id} node={node} kind={tone(graph, node)} clickable={clickable} dimmed={near !== null && !near.has(node.id)} selected={node.id === pinned} height={boxHeight} onHover={(id) => {
            if (id !== null && pinned !== null && id !== pinned) {
              onUnpin();
            }
            setHovered((current) => (id === null && current !== node.id ? current : id));
          }}
        />
      ))}
    </div>
  );
}

/** What each box colour means, for the screens that draw tickets. */
export function ToneLegend() {
  return (
    <div className="flex flex-wrap gap-4 text-[11px]">
      {TONES.map(([kind, name, meaning]) => (
        <span key={kind} className="flex items-center gap-1">
          <span className="inline-block size-2.5 rounded-sm" style={{ background: TONE_COLOR[kind] }} />
          <span className="font-semibold">{name}</span> <span className="text-muted">{meaning}</span>
        </span>
      ))}
    </div>
  );
}

/** A ticket graph that pans with the wheel held, a touchpad or the Pan button, and zooms with the wheel or its buttons; it fits itself when `fitKey` changes. */
export function GraphCanvas({ graph, fitKey, target = null, onUnpin = () => undefined }: { graph: TicketGraph; fitKey: string; target?: string | null; onUnpin?: () => void }) {
  const [camera, setCamera] = useState<Camera>(NATURAL);
  const [panning, setPanning] = useState(false);
  const [dragging, setDragging] = useState(false);
  const viewport = useRef<HTMLDivElement>(null);
  const lastPointer = useRef<{ x: number; y: number } | null>(null);
  const graphRef = useRef(graph);
  useEffect(() => {
    graphRef.current = graph;
  }, [graph]);

  const fit = useCallback(() => {
    const box = viewport.current;
    if (box) {
      setCamera(fitting(canvasSize(graphRef.current), { width: box.clientWidth, height: box.clientHeight }));
    }
  }, []);
  useEffect(fit, [fit, fitKey]);
  useEffect(() => {
    const box = viewport.current;
    const node = graphRef.current.nodes.find((item) => item.id === target);
    if (box && node) {
      const height = cardHeight(graphRef.current);
      const origin = nodeOrigin(node, height);
      setCamera((current) => centredOn(current, { x: origin.x + NODE_WIDTH / 2, y: origin.y + height / 2 }, { width: box.clientWidth, height: box.clientHeight }));
    }
  }, [target]);

  const zoomAtCenter = (factor: number) => {
    const box = viewport.current;
    setCamera((current) => zoomed(current, factor, { x: (box?.clientWidth ?? 0) / 2, y: (box?.clientHeight ?? 0) / 2 }));
  };

  const startDrag = (event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== MIDDLE_BUTTON && !(panning && event.button === LEFT_BUTTON)) {
      return;
    }
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    lastPointer.current = { x: event.clientX, y: event.clientY };
    setDragging(true);
  };
  const drag = (event: PointerEvent<HTMLDivElement>) => {
    const last = lastPointer.current;
    if (!last) {
      return;
    }
    lastPointer.current = { x: event.clientX, y: event.clientY };
    setCamera((current) => panned(current, event.clientX - last.x, event.clientY - last.y));
  };
  const endDrag = () => {
    lastPointer.current = null;
    setDragging(false);
  };
  return (
    <div className="relative min-h-0 flex-1">
      <div
        ref={viewport}
        className={`absolute inset-0 overflow-hidden ${dragging ? 'cursor-grabbing' : panning ? 'cursor-grab' : ''}`}
        onWheel={(event) => {
          const native = event.nativeEvent as WheelEvent & { wheelDeltaY?: number };
          if (!event.ctrlKey && !isMouseWheel({ deltaX: event.deltaX, deltaMode: event.deltaMode, wheelDeltaY: native.wheelDeltaY })) {
            setCamera((current) => panned(current, -event.deltaX, -event.deltaY));
            return;
          }
          const bounds = event.currentTarget.getBoundingClientRect();
          const anchor = { x: event.clientX - bounds.left, y: event.clientY - bounds.top };
          setCamera((current) => zoomed(current, wheelFactor(event.deltaY), anchor));
        }}
        onMouseDown={(event) => event.button === MIDDLE_BUTTON && event.preventDefault()}
        onPointerDown={startDrag}
        onPointerMove={drag}
        onPointerUp={endDrag}
        onPointerCancel={endDrag}
      >
        <Graph graph={graph} camera={camera} clickable={!panning} pinned={target} onUnpin={onUnpin} />
      </div>
      <div className="absolute top-2 right-2 flex items-center gap-1 text-[12px]">
        <button type="button" title="Drag the graph with the left button; dragging with the wheel held works without it" aria-pressed={panning} className={`${CONTROL} ${panning ? 'text-fg' : ''}`} onClick={() => setPanning((value) => !value)}>
          Pan
        </button>
        <button type="button" aria-label="Zoom out" className={CONTROL} onClick={() => zoomAtCenter(1 / ZOOM_STEP)}>
          −
        </button>
        <span className="w-11 text-center text-muted">{Math.round(camera.scale * 100)}%</span>
        <button type="button" aria-label="Zoom in" className={CONTROL} onClick={() => zoomAtCenter(ZOOM_STEP)}>
          +
        </button>
        <button type="button" className={CONTROL} onClick={fit}>
          Fit
        </button>
      </div>
    </div>
  );
}

/** The selected project's tickets from its tracker as a graph of what blocks, contains or relates to what. */
export function TicketGraphView() {
  const project = useApp((state) => state.projects.find((item) => item.id === state.activeProjectId) ?? null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<Loaded>({ kind: 'loading' });
  const projectPath = project?.path ?? null;

  const load = useCallback(() => {
    if (!projectPath) {
      return;
    }
    setLoaded({ kind: 'loading' });
    commands
      .ticketGraph(projectPath, chosen)
      .then((graph) => setLoaded({ kind: 'graph', graph }))
      .catch((error: unknown) => setLoaded({ kind: 'failed', error: String(error) }));
  }, [projectPath, chosen]);

  useEffect(() => setChosen(null), [projectPath]);
  useEffect(load, [load]);

  const graph = loaded.kind === 'graph' ? loaded.graph : null;
  const filterKey = graph ? `${projectPath ?? ''}|${graph.tracker}|${graph.project?.id ?? ''}` : '';
  const [filter, setFilter] = useState<TicketFilter | null>(null);
  useEffect(() => setFilter(graph ? (chosenFilters.get(filterKey) ?? { states: unfinishedStates(graph), labels: [] }) : null), [graph, filterKey]);
  const [shown, setShown] = useState<TicketGraph | null>(null);
  useEffect(() => {
    if (!graph || !filter) {
      setShown(null);
      return;
    }
    let current = true;
    commands
      .filterTicketGraph(graph, filter)
      .then((filtered) => current && setShown(filtered))
      .catch(() => current && setShown(graph));
    return () => {
      current = false;
    };
  }, [graph, filter]);
  const [search, setSearch] = useState('');
  const [matchIndex, setMatchIndex] = useState(0);
  const [unpinned, setUnpinned] = useState(false);
  const matches = useMemo(() => (shown ? searchTickets(shown.nodes, search) : []), [shown, search]);
  const current = matches.length === 0 ? null : matches[Math.min(matchIndex, matches.length - 1)];
  const status = searchStatus(search, matches.length, Math.min(matchIndex, Math.max(0, matches.length - 1)));
  const findText = (text: string) => {
    setSearch(text);
    setMatchIndex(0);
    setUnpinned(false);
  };
  const step = (by: number) => {
    if (matches.length > 0) {
      setMatchIndex((index) => (index + by + matches.length) % matches.length);
      setUnpinned(false);
    }
  };
  const choose = (value: string, kind: keyof TicketFilter) => {
    if (!filter) {
      return;
    }
    const next = toggled(filter, value, kind);
    chosenFilters.set(filterKey, next);
    setFilter(next);
  };
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
        <div className="flex items-center gap-3">
          <h1 className="text-base font-semibold">Ticket graph</h1>
          <span className="text-[12px] text-muted">{graph ? `${graph.tracker} · ${graph.project?.name ?? project?.name ?? ''}` : (project?.name ?? '')}</span>
          <span className="flex-1" />
          {graph && filter && graph.nodes.length > 0 && <FilterMenu graph={graph} filter={filter} onToggle={choose} />}
          {graph && graph.nodes.length > 0 && (
            <input
              type="search"
              value={search}
              placeholder="Find a ticket"
              aria-label="Find a ticket"
              className="w-44 rounded border border-line bg-panel px-2 py-0.5 text-[12px]"
              onChange={(event) => findText(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') {
                  event.preventDefault();
                  step(event.shiftKey ? -1 : 1);
                } else if (event.key === 'Escape') {
                  findText('');
                }
              }}
            />
          )}
          {status && <span className="text-[12px] text-muted">{status}</span>}
          <button type="button" className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" disabled={!projectPath || loaded.kind === 'loading'} onClick={load}>
            Refresh
          </button>
        </div>
        {graph && <ProjectChips graph={graph} onChoose={setChosen} />}
        <ToneLegend />
      </div>
      {!projectPath && <div className="p-4 text-muted">Select a project to see how its tickets link.</div>}
      {projectPath && loaded.kind === 'loading' && <div className="p-4 text-muted">Reading the tickets…</div>}
      {loaded.kind === 'failed' && <div className="p-4 text-bad">{loaded.error}</div>}
      {graph && graph.nodes.length === 0 && <div className="p-4 text-muted">The project has no tickets.</div>}
      {graph && graph.nodes.length > 0 && shown && shown.nodes.length === 0 && <div className="p-4 text-muted">No ticket matches the filter.</div>}
      {graph && shown && shown.nodes.length > 0 && <GraphCanvas graph={shown} fitKey={`${graph.tracker}:${graph.project?.id ?? ''}`} target={unpinned ? null : current} onUnpin={() => setUnpinned(true)} />}
    </div>
  );
}

function FilterMenu({ graph, filter, onToggle }: { graph: TicketGraph; filter: TicketFilter; onToggle: (value: string, kind: keyof TicketFilter) => void }) {
  const groups: [keyof TicketFilter, string, string[]][] = [
    ['states', 'States', graphStates(graph)],
    ['labels', 'Labels', graphLabels(graph)],
  ];
  return (
    <details className="relative">
      <summary className="cursor-pointer list-none rounded border border-line px-2 py-0.5 hover:bg-raised">Filter</summary>
      <div className="absolute right-0 z-10 mt-1 flex max-h-96 w-64 flex-col gap-2 overflow-auto rounded border border-line bg-panel p-2 text-[12px] shadow">
        {groups
          .filter(([, , values]) => values.length > 0)
          .map(([kind, heading, values]) => (
            <fieldset key={kind} className="flex flex-col gap-0.5">
              <legend className="text-muted">{heading}</legend>
              {values.map((value) => (
                <label key={value} className="flex items-center gap-2">
                  <input type="checkbox" checked={filter[kind].includes(value)} onChange={() => onToggle(value, kind)} />
                  <span className="truncate">{value}</span>
                </label>
              ))}
            </fieldset>
          ))}
      </div>
    </details>
  );
}

/** The tracker's projects to pick from, when it has more than one. */
export function ProjectChips({ graph, onChoose }: { graph: TicketGraph; onChoose: (id: string) => void }) {
  if (graph.projects.length < 2) {
    return null;
  }
  return (
    <div className="flex flex-wrap gap-1">
      {graph.projects.map((item) => (
        <button key={item.id} type="button" aria-current={graph.project?.id === item.id} className={`rounded px-2 py-0.5 text-[12px] ${graph.project?.id === item.id ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`} onClick={() => onChoose(item.id)}>
          {item.name}
        </button>
      ))}
    </div>
  );
}
