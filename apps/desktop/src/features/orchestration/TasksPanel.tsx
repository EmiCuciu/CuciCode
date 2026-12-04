import { useEffect, useMemo, useState } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { RunView } from '@cucicode/protocol';
import { filterTasks, isActive, pipelinesForTask, sortTasks, taskInputs } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';
import type { TrackerTask } from './types.ts';

const NO_RUNS: Record<string, RunView> = {};

function TaskRun({ run, onOpen }: { run: RunView; onOpen: () => void }) {
  const current = run.stages.find((stage) => stage.status === 'running' || stage.status === 'waiting');
  const tone = isActive(run) ? 'text-accent' : run.status === 'done' ? 'text-ok' : run.status === 'failed' ? 'text-bad' : 'text-muted';
  return (
    <button type="button" className={`font-mono text-[11px] hover:underline ${tone}`} title="Open the run's chat" onClick={onOpen}>
      {isActive(run) ? `${run.status}${current ? ` · ${current.id}` : ''}` : run.status === 'done' && run.branch ? `done · ${run.branch}` : run.status}
    </button>
  );
}

function TaskRow({ task, run, onRun, onOpen }: { task: TrackerTask; run: RunView | null; onRun: () => void; onOpen: (run: RunView) => void }) {
  const bug = task.kind === 'bug';
  return (
    <li className="border-t border-line px-3 py-2 first:border-t-0">
      <div className="flex items-baseline gap-2">
        <button type="button" className="font-mono text-[12px] text-accent hover:underline" title="Open in the tracker" disabled={!task.url} onClick={() => void openUrl(task.url)}>
          {task.id}
        </button>
        <span className={`rounded px-1 font-mono text-[10px] ${bug ? 'bg-bad/15 text-bad' : 'bg-accent/15 text-accent'}`}>{bug ? 'bug' : 'feature'}</span>
        <span className="flex-1" />
        {run && <TaskRun run={run} onOpen={() => onOpen(run)} />}
        {(!run || !isActive(run)) && (
          <button type="button" className="rounded border border-accent/60 px-2 py-0.5 text-[12px] text-accent hover:bg-accent/10" onClick={onRun}>
            Run
          </button>
        )}
      </div>
      <div className="mt-0.5">{task.title}</div>
      <div className="font-mono text-[11px] text-muted">
        {[task.state, task.assignee || 'unassigned'].filter(Boolean).join(' · ')}
      </div>
    </li>
  );
}

/** The project's open tracker tasks, listed by the plugin's `tasks` script; Run opens the pipeline for that ticket. */
export function TasksPanel({ projectId, onOpenRun }: { projectId: string; onOpenRun: (run: RunView) => void }) {
  const source = useOrchestration((state) => state.projects[projectId]?.overview?.manifest.tasks ?? null);
  const tasks = useOrchestration((state) => state.projects[projectId]?.tasks);
  const runs = useOrchestration((state) => state.projects[projectId]?.runs ?? NO_RUNS);
  const loadTasks = useOrchestration((state) => state.loadTasks);
  const openForm = useOrchestration((state) => state.openForm);
  const [mineOnly, setMineOnly] = useState(true);
  const [search, setSearch] = useState('');

  useEffect(() => {
    if (source && !tasks?.at) {
      void loadTasks(projectId);
    }
  }, [projectId, source, tasks?.at, loadTasks]);

  const visible = useMemo(() => sortTasks(filterTasks(tasks?.items ?? [], mineOnly, search)), [tasks?.items, mineOnly, search]);
  if (!source) {
    return <div className="p-3 text-muted">The team plugin lists no tasks.</div>;
  }
  const latestRun = (task: TrackerTask): RunView | null =>
    Object.values(runs)
      .filter((run) => run.inputs?.[source.input] === task.id)
      .sort((left, right) => right.createdAt - left.createdAt)[0] ?? null;
  const run = (task: TrackerTask): void => {
    const choice = pipelinesForTask(source, task);
    if (choice) {
      openForm(projectId, { kind: 'pipeline', pipeline: choice.pipeline, repo: null, proposalId: null, given: taskInputs(source, task), alternatives: choice.alternatives });
    }
  };
  const tab = (active: boolean): string => `rounded px-2 py-0.5 text-[12px] ${active ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`;
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center gap-1 px-3 py-2">
        <button type="button" className={tab(mineOnly)} aria-pressed={mineOnly} onClick={() => setMineOnly(true)}>
          Mine
        </button>
        <button type="button" className={tab(!mineOnly)} aria-pressed={!mineOnly} onClick={() => setMineOnly(false)}>
          All
        </button>
        <span className="flex-1" />
        <button type="button" disabled={tasks?.loading} className="text-[12px] text-muted hover:text-fg disabled:opacity-40" onClick={() => void loadTasks(projectId)}>
          {tasks?.loading ? 'loading…' : 'reload'}
        </button>
      </div>
      <input value={search} placeholder="Search tasks" aria-label="Search tasks" className="mx-3 mb-2 rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent" onChange={(event) => setSearch(event.target.value)} />
      {tasks?.error && <div className="px-3 pb-2 text-[12px] text-warn">{tasks.error}</div>}
      <ul className="flex-1 overflow-y-auto">
        {visible.map((task) => (
          <TaskRow key={task.id} task={task} run={latestRun(task)} onRun={() => run(task)} onOpen={onOpenRun} />
        ))}
        {!tasks?.loading && visible.length === 0 && <li className="px-3 text-muted">{mineOnly ? 'Nothing assigned to you.' : 'No open tasks.'}</li>}
      </ul>
    </div>
  );
}
