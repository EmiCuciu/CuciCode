import type { SubagentEvent } from '@cucicode/protocol';
import type { DisplayEvent } from '../../state/timeline.ts';

export interface SubagentTotals {
  count: number;
  running: number;
  tokens: number;
  toolUses: number;
  durationMs: number;
}

const AGENT_TASK = 'local_agent';
const TASK_LABELS: Record<string, string> = {
  local_bash: 'bash',
  monitor: 'monitor',
  local_workflow: 'workflow',
  mcp_task: 'mcp',
};

/** Whether a background task is a subagent rather than a shell command, monitor or workflow; CLIs that do not say count as subagents. */
export function isAgentTask(task: Pick<SubagentEvent, 'taskType'>): boolean {
  return task.taskType === null || task.taskType === AGENT_TASK;
}

/** The word a background task is shown with: `subagent` for agents, `bash` for shell commands, and so on. */
export function taskLabel(task: Pick<SubagentEvent, 'taskType'>): string {
  return isAgentTask(task) ? 'subagent' : TASK_LABELS[task.taskType ?? ''] ?? 'task';
}

/** The subagents a chat started, newest first, one row per task; shell commands and other background tasks are left out. */
export function subagentsOf(events: DisplayEvent[]): SubagentEvent[] {
  const latest = new Map<string, SubagentEvent>();
  for (const event of events) {
    if (event.kind === 'subagent' && isAgentTask(latest.get(event.taskId) ?? event)) {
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
