import type { RelationKind, TicketEdge, TicketFilter, TicketGraph, TicketNode } from '../../bridge/bindings.ts';

type Placed = Pick<TicketNode, 'id' | 'layer' | 'row'> & { labels?: readonly string[] };
type Placement = { nodes: readonly Placed[] };

export const NODE_WIDTH = 230;
export const NODE_HEIGHT = 66;
export const LAYER_GAP = 96;
export const ROW_GAP = 22;
export const MARGIN = 24;
const CURVE_PULL = 0.45;
export const CHIP_ROW = 18;
export const CHIP_GAP = 4;
const BOX_INSET = 20;
const CHIP_CHAR_WIDTH = 6;
const CHIP_PADDING = 10;

export interface Point {
  x: number;
  y: number;
}

/** How many rows a box's label chips wrap onto, estimated from their length. */
export function labelRows(labels: readonly string[]): number {
  const room = NODE_WIDTH - BOX_INSET;
  let rows = 0;
  let used = room;
  for (const label of labels) {
    const width = Math.min(label.length * CHIP_CHAR_WIDTH + CHIP_PADDING, room);
    if (used + CHIP_GAP + width > room) {
      rows += 1;
      used = width;
    } else {
      used += CHIP_GAP + width;
    }
  }
  return rows;
}

/** The height of every box of the graph: tall enough for the ticket with the most rows of labels. */
export function cardHeight(graph: Placement): number {
  return NODE_HEIGHT + Math.max(0, ...graph.nodes.map((node) => labelRows(node.labels ?? []))) * CHIP_ROW;
}

/** The top-left corner of a ticket's box when boxes are height tall: its layer is the column, its row the place in the column. */
export function nodeOrigin(node: Pick<TicketNode, 'layer' | 'row'>, height: number = NODE_HEIGHT): Point {
  return { x: MARGIN + node.layer * (NODE_WIDTH + LAYER_GAP), y: MARGIN + node.row * (height + ROW_GAP) };
}

/** The size the graph needs, margins included. */
export function canvasSize(graph: Placement): { width: number; height: number } {
  const box = cardHeight(graph);
  let width = 0;
  let height = 0;
  for (const node of graph.nodes) {
    const origin = nodeOrigin(node, box);
    width = Math.max(width, origin.x + NODE_WIDTH);
    height = Math.max(height, origin.y + box);
  }
  return { width: width + MARGIN, height: height + MARGIN };
}

/** Every state of the graph's tickets, unfinished ones first, each once. */
export function graphStates(graph: Pick<TicketGraph, 'nodes' | 'states'>): string[] {
  const all = stateList(graph);
  return [...all.filter((state) => !state.finished), ...all.filter((state) => state.finished)].map((state) => state.name);
}

/** The states shown until the user picks others: every state that is not finished. */
export function unfinishedStates(graph: Pick<TicketGraph, 'nodes' | 'states'>): string[] {
  return stateList(graph)
    .filter((state) => !state.finished)
    .map((state) => state.name);
}

const stateList = (graph: Pick<TicketGraph, 'nodes' | 'states'>): { name: string; finished: boolean }[] => {
  const found = [...(graph.states ?? [])];
  for (const node of graph.nodes) {
    if (!found.some((state) => state.name === node.state)) {
      found.push({ name: node.state, finished: node.stage === 'done' });
    }
  }
  return found;
};

/** Every label of the graph's tickets, sorted, each once. */
export function graphLabels(graph: Pick<TicketGraph, 'nodes'>): string[] {
  return [...new Set(graph.nodes.flatMap((node) => node.labels))].sort();
}

/** The filter with value added when it is missing, removed when it is there. */
export function toggled(filter: TicketFilter, value: string, kind: keyof TicketFilter): TicketFilter {
  const chosen = filter[kind];
  return { ...filter, [kind]: chosen.includes(value) ? chosen.filter((item) => item !== value) : [...chosen, value] };
}

type Side = 'left' | 'right' | 'top' | 'bottom';
const LANE_SPREAD = ROW_GAP - 6;
const UNASSIGNED = 'Unassigned';
const STATUS_SEPARATOR = ' · ';

/** The line an edge follows: from start through the waypoints to end, with its label at label. */
export interface EdgeRoute {
  start: Point;
  waypoints: Point[];
  end: Point;
  label: Point;
}

function sides(source: Placed, target: Placed): [Side, Side] {
  if (target.layer > source.layer) {
    return ['right', 'left'];
  }
  if (target.layer === source.layer) {
    return target.row > source.row ? ['bottom', 'top'] : ['top', 'bottom'];
  }
  return ['left', 'right'];
}

function anchor(node: Placed, height: number, side: Side, [slot, count]: [number, number]): Point {
  const origin = nodeOrigin(node, height);
  const share = (slot + 1) / (count + 1);
  switch (side) {
    case 'left':
      return { x: origin.x, y: origin.y + height * share };
    case 'right':
      return { x: origin.x + NODE_WIDTH, y: origin.y + height * share };
    case 'top':
      return { x: origin.x + NODE_WIDTH * share, y: origin.y };
    case 'bottom':
      return { x: origin.x + NODE_WIDTH * share, y: origin.y + height };
  }
}

function laneOf(source: Placed, target: Placed): number {
  return target.row < source.row ? source.row : source.row + 1;
}

function compareKeys(left: number[], right: number[]): number {
  for (let index = 0; index < left.length; index += 1) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) {
      return difference;
    }
  }
  return 0;
}

function slots(groups: Map<string, { key: number[]; edge: number }[]>): Map<number, [number, number]> {
  const placed = new Map<number, [number, number]>();
  for (const members of groups.values()) {
    members.sort((left, right) => compareKeys(left.key, right.key));
    members.forEach((member, slot) => placed.set(member.edge, [slot, members.length]));
  }
  return placed;
}

function push(groups: Map<string, { key: number[]; edge: number }[]>, group: string, key: number[], edge: number): void {
  const members = groups.get(group) ?? [];
  members.push({ key, edge });
  groups.set(group, members);
}

/**
 * The route of every edge, in the order of graph.edges; null for an edge whose end is not in the graph. Edges sharing
 * a side of a box each get their own point on it, ordered by where their other end sits, and an edge that skips
 * layers runs through the free band between two rows instead of behind the boxes it passes.
 */
export function edgeRoutes(graph: Placement, edges: readonly Pick<TicketEdge, 'from' | 'to'>[]): (EdgeRoute | null)[] {
  const ends = edges.map((edge) => {
    const source = graph.nodes.find((node) => node.id === edge.from);
    const target = graph.nodes.find((node) => node.id === edge.to);
    return source && target ? { source, target } : null;
  });
  const leaving = new Map<string, { key: number[]; edge: number }[]>();
  const entering = new Map<string, { key: number[]; edge: number }[]>();
  const lanes = new Map<string, { key: number[]; edge: number }[]>();
  ends.forEach((pair, index) => {
    if (!pair) {
      return;
    }
    const [fromSide, toSide] = sides(pair.source, pair.target);
    push(leaving, `${pair.source.id}\u0000${fromSide}`, [pair.target.row, pair.target.layer, index], index);
    push(entering, `${pair.target.id}\u0000${toSide}`, [pair.source.row, pair.source.layer, index], index);
    if (pair.target.layer > pair.source.layer + 1) {
      push(lanes, String(laneOf(pair.source, pair.target)), [pair.source.layer, pair.target.layer, pair.target.row, index], index);
    }
  });
  const [leavingSlots, enteringSlots, laneSlots] = [slots(leaving), slots(entering), slots(lanes)];
  const height = cardHeight(graph);
  return ends.map((pair, index) => {
    if (!pair) {
      return null;
    }
    const { source, target } = pair;
    const [fromSide, toSide] = sides(source, target);
    const start = anchor(source, height, fromSide, leavingSlots.get(index) ?? [0, 1]);
    const end = anchor(target, height, toSide, enteringSlots.get(index) ?? [0, 1]);
    const lane = laneSlots.get(index);
    if (!lane) {
      return { start, waypoints: [], end, label: midpoint(start, end) };
    }
    const [slot, count] = lane;
    const y = MARGIN + laneOf(source, target) * (height + ROW_GAP) - ROW_GAP / 2 - LANE_SPREAD / 2 + (LANE_SPREAD * (slot + 1)) / (count + 1);
    const first = { x: nodeOrigin(source, height).x + NODE_WIDTH + LAYER_GAP / 2, y };
    const last = { x: nodeOrigin(target, height).x - LAYER_GAP / 2, y };
    return { start, waypoints: [first, last], end, label: midpoint(first, last) };
  });
}

/** The SVG path of a route: curves that leave and arrive level between side-by-side points and never reach past them. */
export function routePath(route: EdgeRoute): string {
  const points = [route.start, ...route.waypoints, route.end];
  const [first] = points;
  if (!first) {
    return '';
  }
  let path = `M ${first.x} ${first.y}`;
  for (let index = 1; index < points.length; index += 1) {
    const a = points[index - 1] as Point;
    const b = points[index] as Point;
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    if (dx !== 0) {
      const pull = Math.min(Math.max(Math.abs(dx), Math.abs(dy)) * CURVE_PULL, Math.abs(dx)) * Math.sign(dx);
      path += ` C ${a.x + pull} ${a.y}, ${b.x - pull} ${b.y}, ${b.x} ${b.y}`;
    } else {
      const pull = Math.abs(dy) * CURVE_PULL * Math.sign(dy);
      path += ` C ${a.x} ${a.y + pull}, ${b.x} ${b.y - pull}, ${b.x} ${b.y}`;
    }
  }
  return path;
}

/** The ticket id and every ticket linked to it either way. */
export function neighbourhood(edges: readonly Pick<TicketEdge, 'from' | 'to'>[], id: string): Set<string> {
  const near = new Set([id]);
  for (const edge of edges) {
    if (edge.from === id) {
      near.add(edge.to);
    } else if (edge.to === id) {
      near.add(edge.from);
    }
  }
  return near;
}

/** The line under a ticket's id: its state and who it is assigned to, or Unassigned; a new draft story shows only its state. */
export function statusLine(node: Pick<TicketNode, 'state' | 'draft' | 'url' | 'assignees'>): string {
  if (node.draft && !node.url) {
    return node.state;
  }
  const who = node.assignees && node.assignees.length > 0 ? node.assignees.join(', ') : UNASSIGNED;
  return `${node.state}${STATUS_SEPARATOR}${who}`;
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

/** Below this zoom a card is too small to read, so going to a ticket zooms back to natural size. */
export const READABLE_SCALE = 0.6;

/** The camera with the graph point target in the middle of the viewport, at the same zoom unless it is below READABLE_SCALE. */
export function centredOn(camera: Camera, target: Point, viewport: { width: number; height: number }): Camera {
  const scale = camera.scale < READABLE_SCALE ? 1 : camera.scale;
  return { x: viewport.width / 2 - target.x * scale, y: viewport.height / 2 - target.y * scale, scale };
}

const naturalKey = (id: string): [string, number] => {
  const prefix = id.replace(/\d+$/, '');
  const digits = id.slice(prefix.length);
  return [prefix.toLowerCase(), digits === '' ? -1 : Number(digits)];
};

/** The ids of the tickets text finds, best first: the exact id (ignoring case), then ids starting with it in natural order (NEX-7 before NEX-70), then tickets of someone whose full or short name contains it, then titles containing it. Blank text finds none; the same order as the core's search. */
export function searchTickets(nodes: readonly Pick<TicketNode, 'id' | 'title' | 'assignees' | 'assigneeNames'>[], text: string): string[] {
  const wanted = text.trim().toLowerCase();
  if (wanted === '') {
    return [];
  }
  const rank = (node: Pick<TicketNode, 'id' | 'title' | 'assignees' | 'assigneeNames'>): number | null => {
    const id = node.id.toLowerCase();
    const number = id.replace(/^\D+/, '');
    if (id === wanted || number === wanted) {
      return 0;
    }
    if (id.startsWith(wanted) || number.startsWith(wanted)) {
      return 1;
    }
    if ([...(node.assignees ?? []), ...(node.assigneeNames ?? [])].some((name) => name.toLowerCase().includes(wanted))) {
      return 2;
    }
    return node.title.toLowerCase().includes(wanted) ? 3 : null;
  };
  return nodes
    .flatMap((node) => {
      const found = rank(node);
      return found === null ? [] : [{ found, key: naturalKey(node.id), id: node.id }];
    })
    .sort((a, b) => a.found - b.found || a.key[0].localeCompare(b.key[0]) || a.key[1] - b.key[1] || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
    .map((match) => match.id);
}

/** What the search box says beside it: nothing while it is empty, "No ticket" when nothing matches, else "n of m". */
export function searchStatus(text: string, count: number, index: number): string | null {
  if (text.trim() === '') {
    return null;
  }
  return count === 0 ? 'No ticket' : `${index + 1} of ${count}`;
}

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

/** The words on an edge as the ticket at one of its ends reads it: what it does when the edge leaves it, what is done to it when the edge enters it. */
export const EDGE_LABEL_INCOMING: Record<RelationKind, string> = { blocks: 'blocked by', subtask: 'part of', related: 'related' };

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
