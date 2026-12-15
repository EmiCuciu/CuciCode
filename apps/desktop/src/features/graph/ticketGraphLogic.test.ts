import { describe, expect, it } from 'vitest';
import { canvasSize, isMouseWheel, midpoint, tone, edgeEnds, edgePath, fitting, LAYER_GAP, MARGIN, MAX_SCALE, NODE_HEIGHT, NODE_WIDTH, nodeOrigin, panned, ROW_GAP, wheelFactor, zoomed } from './ticketGraphLogic.ts';

const node = (id: string, layer: number, row: number) => ({ id, layer, row });

describe('ticket graph layout', () => {
  const graph = { nodes: [node('A', 0, 0), node('B', 1, 1), node('C', 1, 0)] };

  it('puts boxes in columns by layer and rows by row', () => {
    expect(nodeOrigin(node('B', 1, 1))).toEqual({ x: MARGIN + NODE_WIDTH + LAYER_GAP, y: MARGIN + NODE_HEIGHT + ROW_GAP });
    expect(canvasSize(graph)).toEqual({ width: 2 * MARGIN + 2 * NODE_WIDTH + LAYER_GAP, height: 2 * MARGIN + 2 * NODE_HEIGHT + ROW_GAP });
  });

  it('joins facing edges, and top to bottom within a column', () => {
    expect(edgeEnds(graph, { from: 'A', to: 'B' })).toEqual({
      from: { x: MARGIN + NODE_WIDTH, y: MARGIN + NODE_HEIGHT / 2 },
      to: { x: MARGIN + NODE_WIDTH + LAYER_GAP, y: MARGIN + NODE_HEIGHT + ROW_GAP + NODE_HEIGHT / 2 },
    });
    const sameColumn = edgeEnds(graph, { from: 'C', to: 'B' });
    expect(sameColumn && sameColumn.from.y < sameColumn.to.y).toBe(true);
    expect(edgeEnds(graph, { from: 'A', to: 'Z' })).toBeNull();
  });

  it('draws a curve between the ends', () => {
    expect(edgePath({ x: 0, y: 0 }, { x: 100, y: 0 })).toBe('M 0 0 C 45 0, 55 0, 100 0');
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
