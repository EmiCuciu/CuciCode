import type { RelationKind, TicketEdge, TicketNode } from '../../bridge/bindings.ts';

type Placed = Pick<TicketNode, 'id' | 'layer' | 'row'>;
type Placement = { nodes: readonly Placed[] };

export const NODE_WIDTH = 230;
export const NODE_HEIGHT = 66;
export const LAYER_GAP = 96;
export const ROW_GAP = 22;
export const MARGIN = 24;
const CURVE_PULL = 0.45;

export interface Point {
  x: number;
  y: number;
}

/** The top-left corner of a ticket's box: its layer is the column, its row the place in the column. */
export function nodeOrigin(node: Pick<TicketNode, 'layer' | 'row'>): Point {
  return { x: MARGIN + node.layer * (NODE_WIDTH + LAYER_GAP), y: MARGIN + node.row * (NODE_HEIGHT + ROW_GAP) };
}

/** The size the graph needs, margins included. */
export function canvasSize(graph: Placement): { width: number; height: number } {
  let width = 0;
  let height = 0;
  for (const node of graph.nodes) {
    const origin = nodeOrigin(node);
    width = Math.max(width, origin.x + NODE_WIDTH);
    height = Math.max(height, origin.y + NODE_HEIGHT);
  }
  return { width: width + MARGIN, height: height + MARGIN };
}

/** Where an edge's arrow starts and ends: facing edges of the two boxes, top and bottom when they share a column. */
export function edgeEnds(graph: Placement, edge: Pick<TicketEdge, 'from' | 'to'>): { from: Point; to: Point } | null {
  const source = graph.nodes.find((node) => node.id === edge.from);
  const target = graph.nodes.find((node) => node.id === edge.to);
  if (!source || !target) {
    return null;
  }
  const a = nodeOrigin(source);
  const b = nodeOrigin(target);
  const middle = NODE_HEIGHT / 2;
  if (target.layer > source.layer) {
    return { from: { x: a.x + NODE_WIDTH, y: a.y + middle }, to: { x: b.x, y: b.y + middle } };
  }
  if (target.layer === source.layer) {
    const center = NODE_WIDTH / 2;
    return target.row > source.row
      ? { from: { x: a.x + center, y: a.y + NODE_HEIGHT }, to: { x: b.x + center, y: b.y } }
      : { from: { x: a.x + center, y: a.y }, to: { x: b.x + center, y: b.y + NODE_HEIGHT } };
  }
  return { from: { x: a.x, y: a.y + middle }, to: { x: b.x + NODE_WIDTH, y: b.y + middle } };
}

/** The SVG path of an edge: a curve that leaves and enters its boxes straight. */
export function edgePath(from: Point, to: Point): string {
  const horizontal = Math.abs(to.x - from.x) > 0;
  const pull = Math.max(Math.abs(to.x - from.x), Math.abs(to.y - from.y)) * CURVE_PULL;
  if (horizontal) {
    const direction = to.x >= from.x ? 1 : -1;
    return `M ${from.x} ${from.y} C ${from.x + pull * direction} ${from.y}, ${to.x - pull * direction} ${to.y}, ${to.x} ${to.y}`;
  }
  const direction = to.y >= from.y ? 1 : -1;
  return `M ${from.x} ${from.y} C ${from.x} ${from.y + pull * direction}, ${to.x} ${to.y - pull * direction}, ${to.x} ${to.y}`;
}

export const MIN_SCALE = 0.2;
export const MAX_SCALE = 2.5;
export const ZOOM_STEP = 1.2;
const WHEEL_NOTCH = 100;

/** How the graph sits in its viewport: shifted by x, y screen pixels and scaled by scale. */
export interface Camera {
  x: number;
  y: number;
  scale: number;
}

export const NATURAL: Camera = { x: 0, y: 0, scale: 1 };

/** Moved by a drag of dx, dy screen pixels. */
export function panned(camera: Camera, dx: number, dy: number): Camera {
  return { ...camera, x: camera.x + dx, y: camera.y + dy };
}

/** Zoomed by factor around the viewport point anchor, which stays over the same part of the graph. */
export function zoomed(camera: Camera, factor: number, anchor: Point): Camera {
  const scale = Math.min(MAX_SCALE, Math.max(MIN_SCALE, camera.scale * factor));
  const ratio = scale / camera.scale;
  return { x: anchor.x - (anchor.x - camera.x) * ratio, y: anchor.y - (anchor.y - camera.y) * ratio, scale };
}

/** The zoom factor for a wheel movement of deltaY pixels: down zooms out, up zooms in. */
export function wheelFactor(deltaY: number): number {
  return ZOOM_STEP ** (-deltaY / WHEEL_NOTCH);
}

/** The camera that shows the whole graph in the viewport, centred, never above natural size. */
export function fitting(size: { width: number; height: number }, viewport: { width: number; height: number }): Camera {
  if (size.width <= 0 || size.height <= 0 || viewport.width <= 0 || viewport.height <= 0) {
    return NATURAL;
  }
  const scale = Math.min(1, Math.max(MIN_SCALE, Math.min(viewport.width / size.width, viewport.height / size.height)));
  return { x: (viewport.width - size.width * scale) / 2, y: (viewport.height - size.height * scale) / 2, scale };
}

/** What a ticket's colour says: blocked by something unfinished, ready to start, done, only related to others, or in progress. */
export type Tone = 'blocked' | 'ready' | 'done' | 'related' | 'settled';

/** The colour category of node within graph. */
export function tone(graph: { nodes: readonly Pick<TicketNode, 'id' | 'stage'>[]; edges: readonly TicketEdge[] }, node: Pick<TicketNode, 'id' | 'stage' | 'ready'>): Tone {
  const done = (id: string) => graph.nodes.some((other) => other.id === id && other.stage === 'done');
  if (node.stage !== 'done' && graph.edges.some((edge) => edge.kind === 'blocks' && edge.to === node.id && !done(edge.from))) {
    return 'blocked';
  }
  if (node.ready) {
    return 'ready';
  }
  if (node.stage === 'done') {
    return 'done';
  }
  return graph.edges.some((edge) => edge.kind === 'related' && (edge.from === node.id || edge.to === node.id)) ? 'related' : 'settled';
}

/** The words written on an edge, read from its source to its target. */
export const EDGE_LABEL: Record<RelationKind, string> = { blocks: 'blocks', subtask: 'contains', related: 'related' };

/** The middle of the line between two points, where its label goes. */
export function midpoint(from: Point, to: Point): Point {
  return { x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 };
}

const MOUSE_WHEEL_NOTCH = 120;

/** Whether a wheel event comes from a mouse wheel rather than a touchpad: whole notches on one axis. */
export function isMouseWheel(event: { deltaX: number; deltaMode: number; wheelDeltaY?: number }): boolean {
  if (event.deltaMode !== 0) {
    return true;
  }
  const notches = event.wheelDeltaY ?? 0;
  return event.deltaX === 0 && notches !== 0 && notches % MOUSE_WHEEL_NOTCH === 0;
}
