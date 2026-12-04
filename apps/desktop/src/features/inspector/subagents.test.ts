import { describe, expect, it } from 'vitest';
import type { SubagentEvent } from '@cucicode/protocol';
import type { DisplayEvent } from '../../state/timeline.ts';
import { subagentsOf, subagentTotals } from './subagents.ts';

const subagent = (taskId: string, status: SubagentEvent['status'], usage: SubagentEvent['usage']): SubagentEvent => ({
  id: taskId,
  ts: null,
  category: 'subagents' as SubagentEvent['category'],
  parentToolUseId: null,
  kind: 'subagent',
  phase: status === 'running' ? 'progress' : 'finished',
  taskId,
  toolUseId: null,
  description: `task ${taskId}`,
  subagentType: 'Explore',
  status,
  summary: null,
  usage,
});

describe('subagents', () => {
  it('lists one row per task, newest first', () => {
    const events = [subagent('a', 'running', null), subagent('b', 'completed', null), subagent('a', 'completed', { totalTokens: 10, toolUses: 1, durationMs: 5 })] as DisplayEvent[];
    expect(subagentsOf(events).map((entry) => `${entry.taskId}:${entry.status}`)).toEqual(['b:completed', 'a:completed']);
  });

  it('adds up what they used', () => {
    const totals = subagentTotals([subagent('a', 'completed', { totalTokens: 1200, toolUses: 4, durationMs: 3000 }), subagent('b', 'running', { totalTokens: 300, toolUses: 1, durationMs: 500 }), subagent('c', 'failed', null)]);
    expect(totals).toEqual({ count: 3, running: 1, tokens: 1500, toolUses: 5, durationMs: 3500 });
  });
});
