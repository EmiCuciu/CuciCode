import type { SubagentEvent } from '@cucicode/protocol';
import type { DisplayEvent } from '../../state/timeline.ts';

export interface SubagentTotals {
  count: number;
  running: number;
  tokens: number;
  toolUses: number;
  durationMs: number;
}

/** The subagents a chat started, newest first, one row per task. */
export function subagentsOf(events: DisplayEvent[]): SubagentEvent[] {
  const latest = new Map<string, SubagentEvent>();
  for (const event of events) {
    if (event.kind === 'subagent') {
      latest.set(event.taskId, event);
    }
  }
  return [...latest.values()].reverse();
}

/** What the chat's subagents used together; running ones count with what they reported so far. */
export function subagentTotals(subagents: SubagentEvent[]): SubagentTotals {
  return subagents.reduce<SubagentTotals>(
    (totals, subagent) => ({
      count: totals.count + 1,
      running: totals.running + (subagent.status === 'running' ? 1 : 0),
      tokens: totals.tokens + (subagent.usage?.totalTokens ?? 0),
      toolUses: totals.toolUses + (subagent.usage?.toolUses ?? 0),
      durationMs: totals.durationMs + (subagent.usage?.durationMs ?? 0),
    }),
    { count: 0, running: 0, tokens: 0, toolUses: 0, durationMs: 0 },
  );
}
