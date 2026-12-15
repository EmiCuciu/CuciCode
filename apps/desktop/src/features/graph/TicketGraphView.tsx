import { type PointerEvent, useCallback, useEffect, useRef, useState } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { commands, type RelationKind, type TicketGraph, type TicketNode } from '../../bridge/bindings.ts';
import { useApp } from '../../state/store.ts';
import { type Camera, canvasSize, EDGE_LABEL, edgeEnds, isMouseWheel, midpoint, type Tone, tone, edgePath, fitting, NATURAL, NODE_HEIGHT, NODE_WIDTH, nodeOrigin, panned, wheelFactor, ZOOM_STEP, zoomed } from './ticketGraphLogic.ts';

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

type Loaded = { kind: 'loading' } | { kind: 'graph'; graph: TicketGraph } | { kind: 'failed'; error: string };

const CONTROL = 'rounded border border-line bg-panel px-2 py-0.5 hover:bg-raised';

function TicketBox({ node, kind, clickable }: { node: TicketNode; kind: Tone; clickable: boolean }) {
  const origin = nodeOrigin(node);
  const color = TONE_COLOR[kind];
  return (
    <button
      type="button"
      title={node.url ? `Open ${node.id}` : node.title}
      disabled={!node.url || !clickable}
      onClick={() => node.url && void openUrl(node.url).catch(() => undefined)}
      className={`absolute overflow-hidden rounded bg-raised py-1.5 pr-2 pl-3 text-left border-[1.5px] enabled:hover:bg-panel ${clickable ? '' : 'pointer-events-none'}`}
      style={{ left: origin.x, top: origin.y, width: NODE_WIDTH, height: NODE_HEIGHT, borderColor: color, borderStyle: node.draft ? 'dashed' : 'solid' }}
    >
      <span className="absolute top-0 bottom-0 left-0 w-1" style={{ background: color }} />
      <span className="flex gap-2 text-[11px]">
        <span className="font-semibold">{node.id}</span>
        <span className="text-muted">{node.state}</span>
      </span>
      <span className="line-clamp-2 text-[12px]">{node.title}</span>
    </button>
  );
}

function Graph({ graph, camera, clickable }: { graph: TicketGraph; camera: Camera; clickable: boolean }) {
  const { width, height } = canvasSize(graph);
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
        {graph.edges.map((edge) => {
          const ends = edgeEnds(graph, edge);
          return ends ? (
            <path
              key={`${edge.from}-${edge.to}-${edge.kind}`}
              d={edgePath(ends.from, ends.to)}
              fill="none"
              stroke={EDGE_TONE[edge.kind]}
              strokeOpacity={0.75}
              strokeWidth={1.6}
              strokeDasharray={edge.kind === 'related' ? '5 5' : undefined}
              markerEnd={edge.kind === 'related' ? undefined : `url(#arrow-${edge.kind})`}
            />
          ) : null;
        })}
        {camera.scale >= LABEL_MIN_SCALE &&
          graph.edges.map((edge) => {
            const ends = edgeEnds(graph, edge);
            if (!ends) {
              return null;
            }
            const at = midpoint(ends.from, ends.to);
            return (
              <text key={`label-${edge.from}-${edge.to}-${edge.kind}`} x={at.x} y={at.y} textAnchor="middle" dominantBaseline="middle" fontSize={10} fill={EDGE_TONE[edge.kind]} stroke="var(--color-bg)" strokeWidth={4} paintOrder="stroke">
                {EDGE_LABEL[edge.kind]}
              </text>
            );
          })}
      </svg>
      {graph.nodes.map((node) => (
        <TicketBox key={node.id} node={node} kind={tone(graph, node)} clickable={clickable} />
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
export function GraphCanvas({ graph, fitKey }: { graph: TicketGraph; fitKey: string }) {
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
        <Graph graph={graph} camera={camera} clickable={!panning} />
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
  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
        <div className="flex items-center gap-3">
          <h1 className="text-base font-semibold">Ticket graph</h1>
          <span className="text-[12px] text-muted">{graph ? `${graph.tracker} · ${graph.project?.name ?? project?.name ?? ''}` : (project?.name ?? '')}</span>
          <span className="flex-1" />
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
      {graph && graph.nodes.length === 0 && <div className="p-4 text-muted">The project has no open tickets.</div>}
      {graph && graph.nodes.length > 0 && <GraphCanvas graph={graph} fitKey={`${graph.tracker}:${graph.project?.id ?? ''}`} />}
    </div>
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
