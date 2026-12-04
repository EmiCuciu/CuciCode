import { useMemo } from 'react';
import type { RunView, StageStatus } from '@cucicode/protocol';
import { activitySummary, historyOrder, isActive, runDuration, runLabel } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';

const NO_RUNS: Record<string, RunView> = {};
const STAGE_TONE: Record<StageStatus, string> = {
  pending: 'bg-raised',
  running: 'bg-accent animate-pulse',
  waiting: 'bg-warn',
  done: 'bg-ok',
  skipped: 'bg-line',
  failed: 'bg-bad',
};
const RUN_TONE: Record<RunView['status'], string> = { running: 'text-accent', waiting: 'text-warn', done: 'text-ok', failed: 'text-bad', stopped: 'text-muted' };

function StageBar({ run }: { run: RunView }) {
  return (
    <div className="mt-1 flex gap-0.5" aria-label="stages">
      {run.stages.map((stage) => (
        <span key={stage.id} title={`${stage.id}: ${stage.status}`} className={`h-1.5 flex-1 rounded-sm ${STAGE_TONE[stage.status]}`} />
      ))}
    </div>
  );
}

/** The project's pipeline history: running and waiting runs first, then the rest, newest first. */
export function PipelinesPanel({ projectId, onOpenRun }: { projectId: string; onOpenRun: (run: RunView) => void }) {
  const runsById = useOrchestration((state) => state.projects[projectId]?.runs ?? NO_RUNS);
  const stop = useOrchestration((state) => state.stop);
  const resume = useOrchestration((state) => state.resume);
  const runs = useMemo(() => historyOrder(Object.values(runsById)), [runsById]);
  if (runs.length === 0) {
    return <div className="p-3 text-muted">No pipeline has run in this project yet.</div>;
  }
  return (
    <ul className="flex-1 overflow-y-auto">
      {runs.map((run) => {
        const current = run.stages.find((stage) => stage.status === 'running' || stage.status === 'waiting' || stage.status === 'failed');
        return (
          <li key={run.id} className="border-t border-line px-3 py-2 first:border-t-0">
            <div className="flex items-baseline gap-2">
              <span className="min-w-0 flex-1 truncate font-medium" title={runLabel(run)}>
                {runLabel(run)}
              </span>
              <span className={`font-mono text-[11px] ${RUN_TONE[run.status]}`}>{run.status}</span>
            </div>
            <StageBar run={run} />
            {current?.status === 'running' && activitySummary(current) && (
              <div className="mt-1 truncate font-mono text-[11px] text-accent" title={activitySummary(current)}>
                {activitySummary(current)}
              </div>
            )}
            <div className="mt-1 font-mono text-[11px] text-muted">
              {[current ? `${current.status === 'failed' ? 'failed at' : 'at'} ${current.id}` : null, run.branch, new Date(run.createdAt).toLocaleString(), runDuration(run)].filter(Boolean).join(' · ')}
            </div>
            <div className="mt-1 flex gap-2 text-[12px]">
              <button type="button" className="text-accent hover:underline" onClick={() => onOpenRun(run)}>
                Open chat
              </button>
              {isActive(run) && (
                <button type="button" className="text-muted hover:text-bad" onClick={() => void stop(projectId, run.id)}>
                  Stop
                </button>
              )}
              {(run.status === 'failed' || run.status === 'stopped') && (
                <button type="button" className="text-muted hover:text-fg" onClick={() => void resume(projectId, run.id, '')}>
                  Resume
                </button>
              )}
            </div>
          </li>
        );
      })}
    </ul>
  );
}
