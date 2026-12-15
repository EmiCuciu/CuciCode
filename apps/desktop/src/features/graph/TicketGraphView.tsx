import { type PointerEvent, useCallback, useEffect, useRef, useState } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { commands, type RelationKind, type TicketGraph, type TicketNode, type TicketStage } from '../../bridge/bindings.ts';
import { useApp } from '../../state/store.ts';
import { type Camera, canvasSize, edgeEnds, edgePath, fitting, NATURAL, NODE_HEIGHT, NODE_WIDTH, nodeOrigin, panned, wheelFactor, ZOOM_STEP, zoomed } from './ticketGraphLogic.ts';

const STAGE_TONE: Record<TicketStage, string> = { open: 'var(--color-muted)', started: 'var(--color-warn)', done: 'var(--color-ok)' };
const EDGE_TONE: Record<RelationKind, string> = { blocks: 'var(--color-fg)', subtask: 'var(--color-accent)', related: 'var(--color-muted)' };
const LEGEND: [string, string][] = [
  ['Blocks', 'solid arrow'],
  ['Sub-task', 'arrow from the parent'],
  ['Related', 'dashed line'],
  ['Ready', 'outlined: nothing open blocks it'],
  ['Move', 'wheel zooms, drag with the wheel held or with Pan on'],
];
const MIDDLE_BUTTON = 1;
const LEFT_BUTTON = 0;

type Loaded = { kind: 'loading' } | { kind: 'graph'; graph: TicketGraph } | { kind: 'failed'; error: string };

function TicketBox({ node, clickable }: { node: TicketNode; clickable: boolean }) {
  const origin = nodeOrigin(node);
  const tone = STAGE_TONE[node.stage];
  return (
    <button
      type="button"
      title={node.url ? `Open ${node.id}` : node.title}
      disabled={!node.url || !clickable}
      onClick={() => node.url && void openUrl(node.url).catch(() => undefined)}
      className={`absolute overflow-hidden rounded bg-raised py-1.5 pr-2 pl-3 text-left ${node.ready ? 'border-2 border-accent' : 'border border-line'} enabled:hover:bg-panel ${clickable ? '' : 'pointer-events-none'}`}
      style={{ left: origin.x, top: origin.y, width: NODE_WIDTH, height: NODE_HEIGHT }}
    >
      <span className="absolute top-0 bottom-0 left-0 w-1" style={{ background: tone }} />
      <span className="flex gap-2 text-[11px]">
        <span className="font-semibold">{node.id}</span>
        <span style={{ color: tone }}>{node.state}</span>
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
      </svg>
      {graph.nodes.map((node) => (
        <TicketBox key={node.id} node={node} clickable={clickable} />
      ))}
    </div>
  );
}

/** The selected project's tickets from its tracker as a graph of what blocks, contains or relates to what. */
export function TicketGraphView() {
  const project = useApp((state) => state.projects.find((item) => item.id === state.activeProjectId) ?? null);
  const [chosen, setChosen] = useState<string | null>(null);
  const [loaded, setLoaded] = useState<Loaded>({ kind: 'loading' });
  const projectPath = project?.path ?? null;
  const [camera, setCamera] = useState<Camera>(NATURAL);
  const [panning, setPanning] = useState(false);
  const [dragging, setDragging] = useState(false);
  const viewport = useRef<HTMLDivElement>(null);
  const lastPointer = useRef<{ x: number; y: number } | null>(null);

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
  const hasGraph = !!graph && graph.nodes.length > 0;

  const fit = useCallback(() => {
    const box = viewport.current;
    if (graph && box) {
      setCamera(fitting(canvasSize(graph), { width: box.clientWidth, height: box.clientHeight }));
    }
  }, [graph]);
  useEffect(fit, [fit]);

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
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
        <div className="flex items-center gap-3">
          <h1 className="text-base font-semibold">Ticket graph</h1>
          <span className="text-[12px] text-muted">{graph ? `${graph.tracker} · ${graph.project?.name ?? project?.name ?? ''}` : (project?.name ?? '')}</span>
          <span className="flex-1" />
          <button type="button" title="Drag the graph with the left button; dragging with the wheel held works without it" aria-pressed={panning} className={`rounded border border-line px-2 py-0.5 disabled:opacity-40 ${panning ? 'bg-raised text-fg' : 'hover:bg-raised'}`} disabled={!hasGraph} onClick={() => setPanning((value) => !value)}>
            Pan
          </button>
          <button type="button" aria-label="Zoom out" className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" disabled={!hasGraph} onClick={() => zoomAtCenter(1 / ZOOM_STEP)}>
            −
          </button>
          <span className="w-11 text-center text-[12px] text-muted">{Math.round(camera.scale * 100)}%</span>
          <button type="button" aria-label="Zoom in" className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" disabled={!hasGraph} onClick={() => zoomAtCenter(ZOOM_STEP)}>
            +
          </button>
          <button type="button" className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" disabled={!hasGraph} onClick={fit}>
            Fit
          </button>
          <button type="button" className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" disabled={!projectPath || loaded.kind === 'loading'} onClick={load}>
            Refresh
          </button>
        </div>
        {graph && graph.projects.length > 1 && (
          <div className="flex flex-wrap gap-1">
            {graph.projects.map((item) => (
              <button key={item.id} type="button" aria-current={graph.project?.id === item.id} className={`rounded px-2 py-0.5 text-[12px] ${graph.project?.id === item.id ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`} onClick={() => setChosen(item.id)}>
                {item.name}
              </button>
            ))}
          </div>
        )}
        <div className="flex flex-wrap gap-4 text-[11px]">
          {LEGEND.map(([name, meaning]) => (
            <span key={name}>
              <span className="font-semibold">{name}</span> <span className="text-muted">{meaning}</span>
            </span>
          ))}
        </div>
      </div>
      <div
        ref={viewport}
        className={`relative min-h-0 flex-1 overflow-hidden ${dragging ? 'cursor-grabbing' : panning ? 'cursor-grab' : ''}`}
        onWheel={(event) => {
          if (!hasGraph) {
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
        {!projectPath && <div className="p-4 text-muted">Select a project to see how its tickets link.</div>}
        {projectPath && loaded.kind === 'loading' && <div className="p-4 text-muted">Reading the tickets…</div>}
        {loaded.kind === 'failed' && <div className="p-4 text-bad">{loaded.error}</div>}
        {graph && graph.nodes.length === 0 && <div className="p-4 text-muted">The project has no open tickets.</div>}
        {graph && hasGraph && <Graph graph={graph} camera={camera} clickable={!panning} />}
      </div>
    </div>
  );
}
