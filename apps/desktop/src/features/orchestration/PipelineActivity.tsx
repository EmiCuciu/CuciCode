import { useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import type { RunView, RunWaiting, StageStatus } from '@cucicode/protocol';
import { Markdown } from '../chat/Markdown.tsx';
import { CommentCards, PostedComments } from './CommentCards.tsx';
import { activitySummary, CONTINUE_INSTRUCTIONS, isActive, PANE_DEFAULT_MAX_HEIGHT, paneHeight, runLabel, runsOfChat, shownStages, stageActivity, stageMeta, stepCount } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';
import { ReportDialog } from './ReportDialog.tsx';

const STATUS_MARK: Record<StageStatus, { mark: string; tone: string }> = {
  pending: { mark: '○', tone: 'text-muted' },
  running: { mark: '◐', tone: 'text-accent' },
  done: { mark: '✓', tone: 'text-ok' },
  skipped: { mark: '↷', tone: 'text-muted' },
  failed: { mark: '✕', tone: 'text-bad' },
  waiting: { mark: '⏸', tone: 'text-warn' },
};
const RUN_TONE: Record<RunView['status'], string> = { running: 'text-accent', waiting: 'text-warn', done: 'text-ok', failed: 'text-bad', stopped: 'text-muted' };
const button = 'rounded px-3 py-1';

function ReportTools({ stageId, onExpand, onExport }: { stageId: string; onExpand: () => void; onExport: () => void }) {
  const tool = 'rounded px-2 py-0.5 text-[12px] text-muted hover:bg-bg hover:text-fg';
  return (
    <div className="flex justify-end gap-2">
      <button type="button" className={tool} title={`Show the whole ${stageId} in a large view`} onClick={onExpand}>Expand</button>
      <button type="button" className={tool} title={`Save the whole ${stageId} as a Markdown file`} onClick={onExport}>Export (.md)</button>
    </div>
  );
}

function Waiting({ projectId, run, waiting }: { projectId: string; run: RunView; waiting: RunWaiting }) {
  const answer = useOrchestration((state) => state.answer);
  const resume = useOrchestration((state) => state.resume);
  const exportReport = useOrchestration((state) => state.exportReport);
  const [sent, setSent] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [askingAgain, setAskingAgain] = useState(false);
  const [values, setValues] = useState<Record<string, string>>(() => (waiting.kind === 'ask' ? Object.fromEntries(waiting.fields.map((field) => [field.name, field.value])) : {}));
  const send = (value: Parameters<typeof answer>[2]): void => {
    if (sent) {
      return;
    }
    setSent(true);
    void answer(projectId, run.id, value);
  };
  const resumeWhereStopped = (): void => {
    if (sent) {
      return;
    }
    setSent(true);
    void resume(projectId, run.id, CONTINUE_INSTRUCTIONS);
  };
  return (
    <fieldset disabled={sent} className="mt-2 rounded border border-warn/50 bg-raised p-2 disabled:opacity-60">
      {waiting.kind === 'gate' && (
        <>
          <div className="mb-1 flex items-center gap-2">
            <span className="flex-1 text-warn">Approve {waiting.stageId} before the run goes on?</span>
            {waiting.report && <ReportTools stageId={waiting.stageId} onExpand={() => setExpanded(true)} onExport={() => void exportReport(run, waiting.stageId, waiting.report)} />}
          </div>
          {waiting.report && <div className="max-h-80 overflow-y-auto rounded border border-line bg-bg p-2"><Markdown text={waiting.report} /></div>}
          {expanded && waiting.report && (
            <ReportDialog title={`${runLabel(run)}: ${waiting.stageId}`} report={waiting.report} onExport={() => void exportReport(run, waiting.stageId, waiting.report)} onClose={() => setExpanded(false)} />
          )}
          <div className="mt-2 flex gap-2">
            <button type="button" className={`${button} bg-ok/20 text-ok hover:bg-ok/30`} onClick={() => send({ kind: 'gate', approve: true })}>Approve</button>
            <button type="button" className={`${button} bg-bad/20 text-bad hover:bg-bad/30`} onClick={() => send({ kind: 'gate', approve: false })}>Stop the run</button>
          </div>
        </>
      )}
      {waiting.kind === 'confirm' && (
        <>
          <div className="mb-1 text-warn">{askingAgain && waiting.again ? waiting.again : waiting.text}</div>
          {waiting.report && <div className="max-h-60 overflow-y-auto rounded border border-line bg-bg p-2"><Markdown text={waiting.report} /></div>}
          {askingAgain ? (
            <div className="mt-2 flex gap-2">
              <button type="button" className={`${button} bg-bad/20 text-bad hover:bg-bad/30`} onClick={() => send({ kind: 'confirm', yes: true })}>Yes, I'm sure</button>
              <button type="button" className={`${button} bg-raised text-fg hover:bg-bg`} onClick={() => setAskingAgain(false)}>Cancel</button>
            </div>
          ) : (
            <div className="mt-2 flex gap-2">
              <button type="button" className={`${button} bg-ok/20 text-ok hover:bg-ok/30`} onClick={() => (waiting.again ? setAskingAgain(true) : send({ kind: 'confirm', yes: true }))}>Yes</button>
              <button type="button" className={`${button} bg-raised text-fg hover:bg-bg`} onClick={() => send({ kind: 'confirm', yes: false })}>{waiting.skippable ? 'No, skip this step' : 'No, stop the run'}</button>
            </div>
          )}
        </>
      )}
      {waiting.kind === 'ask' && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            send({ kind: 'ask', values });
          }}
        >
          <div className="mb-1 text-warn">{waiting.title}</div>
          {waiting.fields.map((field) => (
            <label key={field.name} className="mb-1 block">
              {field.label}
              {field.required && <span className="text-bad"> *</span>}
              <input
                required={field.required}
                className="mt-0.5 w-full rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent"
                value={values[field.name] ?? ''}
                onChange={(event) => setValues((current) => ({ ...current, [field.name]: event.target.value }))}
              />
            </label>
          ))}
          <button type="submit" className={`${button} mt-1 bg-accent/20 text-accent hover:bg-accent/30`}>Continue</button>
        </form>
      )}
      {waiting.kind === 'edit' && (
        <>
          {waiting.report && <div className="mb-2 max-h-60 overflow-y-auto rounded border border-line bg-bg p-2"><Markdown text={waiting.report} /></div>}
          <CommentCards waiting={waiting} onSend={(comments) => send({ kind: 'edit', comments })} />
        </>
      )}
      {waiting.kind === 'failed' && (
        <>
          <pre className="max-h-60 overflow-auto font-mono text-[12px] whitespace-pre-wrap text-bad">{waiting.text}</pre>
          <div className="mt-2 flex gap-2">
            <button type="button" className={`${button} bg-accent/20 text-accent hover:bg-accent/30`} onClick={resumeWhereStopped}>Resume where it stopped</button>
            <button type="button" className={`${button} bg-raised text-fg hover:bg-bg`} onClick={() => send({ kind: 'failed', action: 'retry' })}>Retry the stage</button>
            <button type="button" className={`${button} bg-raised text-fg hover:bg-bg`} onClick={() => send({ kind: 'failed', action: 'skip' })}>Skip it</button>
            <button type="button" className={`${button} bg-bad/20 text-bad hover:bg-bad/30`} onClick={() => send({ kind: 'failed', action: 'stop' })}>Stop the run</button>
          </div>
        </>
      )}
    </fieldset>
  );
}

function Stage({ run, stage }: { run: RunView; stage: RunView['stages'][number] }) {
  const exportReport = useOrchestration((state) => state.exportReport);
  const [open, setOpen] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const mark = STATUS_MARK[stage.status];
  return (
    <li>
      <button type="button" className="flex w-full items-baseline gap-2 text-left" disabled={!stage.report} onClick={() => setOpen(!open)}>
        <span className={`font-mono ${mark.tone}`} aria-label={stage.status}>{mark.mark}</span>
        <span className={stage.status === 'skipped' ? 'text-muted' : ''}>{stage.id}</span>
        {stage.items.length > 0 && (
          <span className="font-mono text-[11px] text-muted">
            {stage.items.map((item) => `${STATUS_MARK[item.status].mark} ${item.key}`).join('  ')}
          </span>
        )}
        {stage.note && <span className="truncate text-[11px] text-muted">{stage.note.split('\n')[0]}</span>}
        {stageMeta(stage) && <span className="shrink-0 font-mono text-[11px] text-muted" title="Time it ran, its agents' turns and their cost at API prices">{stageMeta(stage)}</span>}
        {stepCount(stage.steps) && <span className="shrink-0 font-mono text-[11px] text-accent" title="Tool calls its agents have made so far">{stepCount(stage.steps)}</span>}
        {stage.report && <span className="ml-auto font-mono text-[11px] text-muted">{open ? 'hide report' : 'report'}</span>}
      </button>
      {stageActivity(stage).length > 0 && (
        <div className="ml-5 font-mono text-[11px] text-muted" title={activitySummary(stage)}>
          {stageActivity(stage).map((line) => (
            <div key={line} className="truncate">{line}</div>
          ))}
        </div>
      )}
      {open && stage.report && (
        <div className="mt-1 ml-5">
          <ReportTools stageId={stage.id} onExpand={() => setExpanded(true)} onExport={() => void exportReport(run, stage.id, stage.report)} />
          <div className="max-h-80 overflow-y-auto rounded border border-line bg-bg p-2 select-text"><Markdown text={stage.report} /></div>
        </div>
      )}
      {expanded && stage.report && (
        <ReportDialog title={`${runLabel(run)}: ${stage.id}`} report={stage.report} onExport={() => void exportReport(run, stage.id, stage.report)} onClose={() => setExpanded(false)} />
      )}
    </li>
  );
}

/** A pipeline run as a live block in the conversation, like a subagent's thread in the terminal. */
function Resume({ projectId, run }: { projectId: string; run: RunView }) {
  const resume = useOrchestration((state) => state.resume);
  const [instructions, setInstructions] = useState('');
  const [sent, setSent] = useState(false);
  return (
    <form
      className="mt-2 flex gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        setSent(true);
        void resume(projectId, run.id, instructions);
      }}
    >
      <input
        value={instructions}
        disabled={sent}
        aria-label="Instructions for the next agent"
        placeholder="Optional: what the next agent should do differently"
        className="flex-1 rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent"
        onChange={(event) => setInstructions(event.target.value)}
      />
      <button type="submit" disabled={sent} className={`${button} bg-accent/20 text-accent hover:bg-accent/30 disabled:opacity-40`}>
        Resume
      </button>
    </form>
  );
}

function RunBlock({ projectId, run }: { projectId: string; run: RunView }) {
  const stop = useOrchestration((state) => state.stop);
  const dismiss = useOrchestration((state) => state.dismiss);
  return (
    <div className="rounded border border-accent/40 bg-panel p-3">
      <div className="flex items-center gap-2">
        <span className="font-mono text-[11px] tracking-wide text-accent uppercase">pipeline</span>
        <span className="font-semibold">{run.chatTitle || run.title}</span>
        {run.branch && <span className="font-mono text-[11px] text-muted">{run.branch}</span>}
        <span className={`font-mono text-[11px] ${RUN_TONE[run.status]}`}>{run.status}</span>
        <span className="flex-1" />
        {isActive(run) ? (
          <button type="button" className="text-[12px] text-muted hover:text-bad" onClick={() => void stop(projectId, run.id)}>stop</button>
        ) : (
          <button type="button" className="text-[12px] text-muted hover:text-fg" onClick={() => void dismiss(projectId, run.id)}>remove</button>
        )}
      </div>
      <ol className="mt-2 flex flex-col gap-0.5">
        {shownStages(run.stages).map((stage) => (
          <Stage key={stage.id} run={run} stage={stage} />
        ))}
      </ol>
      {run.waiting && <Waiting key={`${run.waiting.kind}:${run.waiting.stageId}`} projectId={projectId} run={run} waiting={run.waiting} />}
      {run.steer && <div className="mt-2 text-[12px] text-muted">Waiting for the next agent: {run.steer}</div>}
      {run.posted && run.posted.length > 0 && <PostedComments posted={run.posted} />}
      {run.error && <div className="mt-2 text-bad">{run.error}</div>}
      {(run.status === 'failed' || run.status === 'stopped') && <Resume key={run.updatedAt} projectId={projectId} run={run} />}
    </div>
  );
}

function Proposals({ projectId, chatId }: { projectId: string; chatId: string }) {
  const proposals = useOrchestration((state) => state.proposals);
  const overview = useOrchestration((state) => state.projects[projectId]?.overview ?? null);
  const openForm = useOrchestration((state) => state.openForm);
  const respond = useOrchestration((state) => state.respondProposal);
  const open = Object.values(proposals).filter((entry) => entry.chatId === chatId && entry.outcome === 'pending');
  return (
    <>
      {open.map(({ proposal }) => {
        const title = overview?.catalog.pipelines.find((pipeline) => pipeline.name === proposal.pipeline)?.title ?? proposal.pipeline;
        return (
          <div key={proposal.proposalId} className="rounded border border-accent/60 bg-raised p-3">
            <span className="font-mono text-[11px] tracking-wide text-accent uppercase">pipeline proposed</span>
            <div className="mt-1">Claude proposes to run <span className="font-semibold">{title}</span>.</div>
            <pre className="mt-1 max-h-40 overflow-auto font-mono text-[12px] whitespace-pre-wrap text-muted">{JSON.stringify(proposal.inputs, null, 2)}</pre>
            <div className="mt-2 flex gap-2">
              <button
                type="button"
                className={`${button} bg-ok/20 text-ok hover:bg-ok/30`}
                onClick={() => openForm(projectId, { kind: 'pipeline', pipeline: proposal.pipeline, repo: proposal.repo, proposalId: proposal.proposalId, given: proposal.inputs })}
              >
                Review and start
              </button>
              <button type="button" className={`${button} bg-bad/20 text-bad hover:bg-bad/30`} onClick={() => void respond(proposal.proposalId, false)}>Decline</button>
            </div>
          </div>
        );
      })}
    </>
  );
}

/** The pipeline runs and proposals of one chat, in a pane above its transcript whose lower edge can be dragged. */
export function PipelineActivity({ projectId, chatId }: { projectId: string; chatId: string }) {
  const runsById = useOrchestration((state) => state.projects[projectId]?.runs);
  const proposals = useOrchestration((state) => state.proposals);
  const runs = useMemo(() => runsOfChat(runsById ?? {}, chatId), [runsById, chatId]);
  const pane = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState<number | null>(null);
  const proposed = Object.values(proposals).some((entry) => entry.chatId === chatId && entry.outcome === 'pending');
  if (runs.length === 0 && !proposed) {
    return null;
  }
  const startDrag = (event: ReactPointerEvent<HTMLDivElement>) => {
    const startY = event.clientY;
    const startHeight = pane.current?.getBoundingClientRect().height ?? 0;
    event.currentTarget.setPointerCapture(event.pointerId);
    const move = (moved: PointerEvent) => setHeight(paneHeight(startHeight + moved.clientY - startY, window.innerHeight));
    const stop = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', stop);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', stop);
  };
  return (
    <div className="relative shrink-0 border-b border-line">
      <div ref={pane} className="overflow-y-auto px-4 py-2" style={height === null ? { maxHeight: PANE_DEFAULT_MAX_HEIGHT } : { height }}>
        <div className="mx-auto flex max-w-4xl flex-col gap-2">
          {runs.map((run) => (
            <RunBlock key={run.id} projectId={projectId} run={run} />
          ))}
          <Proposals projectId={projectId} chatId={chatId} />
        </div>
      </div>
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize the pipeline pane"
        className="absolute inset-x-0 -bottom-1 h-2 cursor-row-resize hover:bg-accent/30"
        onPointerDown={startDrag}
      />
    </div>
  );
}
