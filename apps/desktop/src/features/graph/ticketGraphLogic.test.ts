import { describe, expect, it } from 'vitest';
import { canvasSize, cardHeight, centredOn, READABLE_SCALE, searchStatus, searchTickets, CHIP_ROW, edgeRoutes, fitting, graphLabels, graphStates, isMouseWheel, labelRows, LAYER_GAP, MARGIN, MAX_SCALE, midpoint, neighbourhood, NODE_HEIGHT, NODE_WIDTH, nodeOrigin, panned, routePath, ROW_GAP, statusLine, toggled, tone, unfinishedStates, wheelFactor, zoomed } from './ticketGraphLogic.ts';

const node = (id: string, layer: number, row: number) => ({ id, layer, row });

describe('ticket graph layout', () => {
  const graph = { nodes: [node('A', 0, 0), node('B', 1, 1), node('C', 1, 0)] };

  it('puts boxes in columns by layer and rows by row', () => {
    expect(nodeOrigin(node('B', 1, 1))).toEqual({ x: MARGIN + NODE_WIDTH + LAYER_GAP, y: MARGIN + NODE_HEIGHT + ROW_GAP });
    expect(canvasSize(graph)).toEqual({ width: 2 * MARGIN + 2 * NODE_WIDTH + LAYER_GAP, height: 2 * MARGIN + 2 * NODE_HEIGHT + ROW_GAP });
  });

  it('joins facing edges, and top to bottom within a column', () => {
    const [blocks, sameColumn, missing] = edgeRoutes(graph, [
      { from: 'A', to: 'B' },
      { from: 'C', to: 'B' },
      { from: 'A', to: 'Z' },
    ]);
    expect(blocks?.start).toEqual({ x: MARGIN + NODE_WIDTH, y: MARGIN + NODE_HEIGHT / 2 });
    expect(blocks?.end).toEqual({ x: MARGIN + NODE_WIDTH + LAYER_GAP, y: MARGIN + NODE_HEIGHT + ROW_GAP + NODE_HEIGHT / 2 });
    expect(sameColumn && sameColumn.start.y < sameColumn.end.y).toBe(true);
    expect(missing).toBeNull();
  });

  it('gives edges their own points and runs long ones between the rows', () => {
    const wide = { nodes: [node('A', 0, 0), node('B', 0, 1), node('M', 1, 0), node('Z', 2, 0)] };
    const edges = [
      { from: 'A', to: 'Z' },
      { from: 'B', to: 'Z' },
      { from: 'M', to: 'Z' },
    ];
    const routes = edgeRoutes(wide, edges).filter((route) => route !== null);
    expect(new Set(routes.map((route) => route.end.y)).size).toBe(3);
    const long = routes.filter((route) => route.waypoints.length > 0);
    expect(long).toHaveLength(2);
    for (const point of long.flatMap((route) => route.waypoints)) {
      expect(point.y < MARGIN || point.y > MARGIN + NODE_HEIGHT).toBe(true);
    }
    expect(routePath({ start: { x: 0, y: 0 }, waypoints: [], end: { x: 100, y: 0 }, label: { x: 50, y: 0 } })).toBe('M 0 0 C 45 0, 55 0, 100 0');
    expect(neighbourhood(edges, 'M')).toEqual(new Set(['M', 'Z']));
  });

  it('shows who a ticket is assigned to, and only the state for a new draft', () => {
    expect(statusLine({ state: 'Todo', draft: false, url: 'u', assignees: ['Ana', 'Emi'] })).toBe('Todo · Ana, Emi');
    expect(statusLine({ state: 'Todo', draft: false, url: 'u', assignees: [] })).toBe('Todo · Unassigned');
    expect(statusLine({ state: 'Draft', draft: true, url: null, assignees: [] })).toBe('Draft');
  });
});

describe('ticket graph camera', () => {
  it('keeps the point under the pointer while zooming, within the limits', () => {
    const camera = { x: 10, y: 20, scale: 1 };
    const next = zoomed(camera, 2, { x: 110, y: 70 });
    expect(next.x + 100 * next.scale).toBeCloseTo(110);
    expect(next.y + 50 * next.scale).toBeCloseTo(70);
    expect(zoomed(camera, 100, { x: 0, y: 0 }).scale).toBe(MAX_SCALE);
    expect(panned(camera, 5, -5)).toEqual({ x: 15, y: 15, scale: 1 });
    expect(wheelFactor(100)).toBeLessThan(1);
    expect(wheelFactor(-100)).toBeGreaterThan(1);
  });

  it('fits the whole graph, centred and never enlarged', () => {
    expect(fitting({ width: 400, height: 100 }, { width: 200, height: 200 })).toEqual({ x: 0, y: 75, scale: 0.5 });
    expect(fitting({ width: 100, height: 100 }, { width: 1000, height: 1000 }).scale).toBe(1);
  });
});

describe('ticket tone', () => {
  it('colours a ticket by what holds it up', () => {
    const nodes = [
      { id: 'D', stage: 'done' as const, ready: false },
      { id: 'R', stage: 'open' as const, ready: true },
      { id: 'S', stage: 'started' as const, ready: false },
      { id: 'B', stage: 'open' as const, ready: false },
      { id: 'X', stage: 'open' as const, ready: false },
    ];
    const edges = [
      { from: 'R', to: 'B', kind: 'blocks' as const },
      { from: 'D', to: 'X', kind: 'blocks' as const },
      { from: 'S', to: 'X', kind: 'related' as const },
    ];
    expect(nodes.map((node) => tone({ nodes, edges }, node))).toEqual(['done', 'ready', 'related', 'blocked', 'related']);
    expect(midpoint({ x: 0, y: 0 }, { x: 10, y: 20 })).toEqual({ x: 5, y: 10 });
  });
});

describe('wheel source', () => {
  it('tells a mouse wheel from a touchpad', () => {
    expect(isMouseWheel({ deltaX: 0, deltaMode: 0, wheelDeltaY: -120 })).toBe(true);
    expect(isMouseWheel({ deltaX: 0, deltaMode: 1 })).toBe(true);
    expect(isMouseWheel({ deltaX: 0, deltaMode: 0, wheelDeltaY: -7 })).toBe(false);
    expect(isMouseWheel({ deltaX: 3, deltaMode: 0, wheelDeltaY: 120 })).toBe(false);
  });
});

describe('filter and labels', () => {
  const ticket = (id: string, state: string, stage: 'open' | 'done', labels: string[]) => ({ id, state, stage, labels });
  const nodes = [ticket('A', 'Done', 'done', []), ticket('B', 'Todo', 'open', ['Release 27/3', 'AuthorizationRework']), ticket('C', 'Testable', 'done', [])];

  it('offers unfinished states first and shows them until others are picked', () => {
    expect(graphStates({ nodes } as never)).toEqual(['Todo', 'Done', 'Testable']);
    expect(unfinishedStates({ nodes } as never)).toEqual(['Todo']);
    const states = [{ name: 'Backlog', finished: false }, { name: 'Todo', finished: false }, { name: 'Done', finished: true }];
    expect(graphStates({ nodes, states } as never)).toEqual(['Backlog', 'Todo', 'Done', 'Testable']);
    expect(unfinishedStates({ nodes, states } as never)).toEqual(['Backlog', 'Todo']);
    expect(graphLabels({ nodes } as never)).toEqual(['AuthorizationRework', 'Release 27/3']);
    const filter = toggled({ states: ['Todo'], labels: [] }, 'Done', 'states');
    expect(filter.states).toEqual(['Todo', 'Done']);
    expect(toggled(filter, 'Todo', 'states').states).toEqual(['Done']);
  });

  it('grows the boxes to fit their label chips', () => {
    expect(labelRows([])).toBe(0);
    expect(labelRows(['AuthorizationRework', 'Release 27/3'])).toBe(1);
    const long = Array.from({ length: 6 }, (_, index) => `AuthorizationRework${index}`);
    const placed = { nodes: [{ id: 'A', layer: 0, row: 0, labels: long }, { id: 'B', layer: 0, row: 1 }] };
    expect(cardHeight(placed)).toBe(NODE_HEIGHT + labelRows(long) * CHIP_ROW);
    expect(nodeOrigin(placed.nodes[1] as never, cardHeight(placed)).y).toBe(MARGIN + cardHeight(placed) + ROW_GAP);
  });
});

describe('search', () => {
  it('finds the exact id, then ids in natural order, then titles', () => {
    const nodes = [
      { id: 'NEX-70', title: 'NEX-70' },
      { id: 'WEB-3', title: 'Fix nex-7 regression' },
      { id: 'NEX-712', title: 'NEX-712' },
      { id: 'NEX-7', title: 'NEX-7' },
      { id: 'NEX-8', title: 'NEX-8' },
    ];
    expect(searchTickets(nodes, ' nex-7 ')).toEqual(['NEX-7', 'NEX-70', 'NEX-712', 'WEB-3']);
    expect(searchTickets(nodes, 'NEX-')).toEqual(['NEX-7', 'NEX-8', 'NEX-70', 'NEX-712']);
    expect(searchTickets(nodes, '7')).toEqual(['NEX-7', 'NEX-70', 'NEX-712', 'WEB-3']);
    expect(searchTickets(nodes, '70')).toEqual(['NEX-70']);
    expect(searchTickets(nodes, '  ')).toEqual([]);
    expect(searchStatus('nex', 0, 0)).toBe('No ticket');
    expect(searchStatus('nex', 4, 1)).toBe('2 of 4');
    expect(searchStatus(' ', 4, 0)).toBeNull();
  });

  it('finds a person\'s tickets by full, first, last or short name', () => {
    const nodes = [
      { id: 'NEX-1', title: 'a', assignees: ['Tudor I'], assigneeNames: ['Tudor Ivancea'] },
      { id: 'NEX-2', title: 'b', assignees: ['Paraschiv'], assigneeNames: ['Tudor Paraschiv'] },
      { id: 'NEX-9', title: 'Ask Tudor', assignees: [], assigneeNames: [] },
    ];
    expect(searchTickets(nodes, 'tudor')).toEqual(['NEX-1', 'NEX-2', 'NEX-9']);
    expect(searchTickets(nodes, 'tudor i')).toEqual(['NEX-1']);
  });

  it('centres the found ticket and zooms in only when it is too small', () => {
    const close = centredOn({ x: 5, y: 5, scale: 1.5 }, { x: 100, y: 40 }, { width: 800, height: 600 });
    expect(close).toEqual({ x: 250, y: 240, scale: 1.5 });
    expect(centredOn({ x: 0, y: 0, scale: READABLE_SCALE / 2 }, { x: 100, y: 40 }, { width: 800, height: 600 })).toEqual({ x: 300, y: 260, scale: 1 });
  });
});
