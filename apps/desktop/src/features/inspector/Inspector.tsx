import { useMemo, useState } from 'react';
import type { RunView, SessionSummary } from '@cucicode/protocol';
import { selectChat, useApp } from '../../state/store.ts';
import { totalTokens } from '../../state/timeline.ts';
import { PipelinePanel } from '../workflow/PipelinePanel.tsx';
import { WorktreesPanel } from '../workflow/WorktreesPanel.tsx';
import { useOrchestration } from '../orchestration/orchestrationStore.ts';
import { Collapsible } from '../layout/SidePanel.tsx';
import { runLabel } from '../orchestration/orchestrationLogic.ts';
import { useWorkflow, viewChatId, type CenterView } from '../workflow/workflowStore.ts';
import { subagentsOf, subagentTotals } from './subagents.ts';
import { useThreadFocus } from '../chat/threadFocus.ts';
import { ContextCost } from './ContextCost.tsx';
import { sessionProvider } from '../../state/providerLogic.ts';

const MAIN: CenterView = { kind: 'main' };
const NO_RUNS: Record<string, RunView> = {};

function useViewedChat(projectId: string): { chatId: string; label: string } {
  const view = useWorkflow((state) => state.projects[projectId]?.view ?? MAIN);
  const runs = useOrchestration((state) => state.projects[projectId]?.runs ?? NO_RUNS);
  const chatId = viewChatId(projectId, view);
  if (view.kind === 'worker' || view.kind === 'diff') {
    return { chatId, label: view.storyId };
  }
  if (view.kind === 'chat') {
    const run = Object.values(runs).find((entry) => entry.chatId === chatId);
    return { chatId, label: run ? runLabel(run) : 'pipeline chat' };
  }
  return { chatId, label: 'main thread' };
}

function formatDuration(ms: number): string {
  const seconds = Math.round(ms / 1000);
  return seconds < 60 ? `${seconds}s` : `${Math.floor(seconds / 60)}m ${seconds % 60}s`;
}

function Subagents({ chatId }: { chatId: string }) {
  const events = useApp((state) => state.chats[chatId]?.timeline.events);
  const subagents = useMemo(() => subagentsOf(events ?? []), [events]);
  const focusThread = useThreadFocus((focus) => focus.focus);
  if (subagents.length === 0) {
    return null;
  }
  const totals = subagentTotals(subagents);
  return (
    <Section title={`Subagents (${totals.count}${totals.running > 0 ? `, ${totals.running} running` : ''})`} id="subagents">
      <div className="mb-2 font-mono text-[11px] text-muted">
        {totals.tokens.toLocaleString()} tokens · {totals.toolUses} tool uses · {formatDuration(totals.durationMs)}
      </div>
      <ul className="flex flex-col gap-1">
        {subagents.map((subagent) => (
          <li key={subagent.taskId} className="text-[12px]">
            <button
              type="button"
              className="flex w-full items-baseline gap-2 rounded text-left hover:bg-raised disabled:cursor-default disabled:hover:bg-transparent"
              disabled={subagent.toolUseId === null}
              title={subagent.toolUseId === null ? subagent.description : 'Show what it is doing in the chat'}
              onClick={() => subagent.toolUseId && focusThread(subagent.toolUseId)}
            >
              <span className={subagent.status === 'running' ? 'text-accent' : subagent.status === 'completed' ? 'text-ok' : 'text-bad'}>●</span>
              <span className="min-w-0 flex-1 truncate" title={subagent.description}>
                {subagent.description || subagent.subagentType || subagent.taskId}
              </span>
              {subagent.subagentType && <span className="shrink-0 font-mono text-[11px] text-muted">{subagent.subagentType}</span>}
            </button>
            {subagent.usage && (
              <div className="pl-4 font-mono text-[11px] text-muted">
                {subagent.usage.totalTokens.toLocaleString()} tokens · {subagent.usage.toolUses} tools · {formatDuration(subagent.usage.durationMs)}
              </div>
            )}
          </li>
        ))}
      </ul>
      <div className="mt-2 text-[11px] text-muted">Each subagent has its own context; only its final answer enters this chat.</div>
    </Section>
  );
}
import { PipelinesPanel } from '../orchestration/PipelinesPanel.tsx';
import { TasksPanel } from '../orchestration/TasksPanel.tsx';

type Drawer = 'tasks' | 'pipelines' | 'sessions';
const DRAWERS: { id: Drawer; label: string }[] = [
  { id: 'tasks', label: 'Tasks' },
  { id: 'pipelines', label: 'Pipelines' },
  { id: 'sessions', label: 'Sessions' },
];

const NO_SESSIONS: SessionSummary[] = [];

function Section({ title, id, children }: { title: string; id?: string; children: React.ReactNode }) {
  return (
    <Collapsible id={`inspector:${id ?? title}`} title={title}>
      {children}
    </Collapsible>
  );
}

function ContextMeter({ chatId, label }: { chatId: string; label: string }) {
  const chat = useApp(selectChat(chatId));
  const send = useApp((state) => state.send);
  const context = chat?.info?.context ?? null;
  const running = chat !== null && chat.timeline.runState !== 'idle';
  const percentage = context ? Math.min(100, Math.round(context.percentage)) : 0;
  return (
    <Section title={`Context · ${label}`} id="context">
      <div className="h-2 overflow-hidden rounded bg-raised">
        <div className={`h-full ${percentage > 80 ? 'bg-warn' : 'bg-accent'}`} style={{ width: `${percentage}%` }} />
      </div>
      <div className="mt-1 font-mono text-[11px] text-muted">
        {context ? `${context.usedTokens.toLocaleString()} / ${context.maxTokens.toLocaleString()} tokens (${percentage}%)` : 'Known after the first turn'}
      </div>
      <ContextCost chatId={chatId} info={chat?.info ?? null} />
      <div className="mt-2 flex gap-2">
        <button type="button" disabled={!chat?.open || running} className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" onClick={() => void send(chatId, '/compact', [], false)}>
          Compact
        </button>
        <button type="button" disabled={!chat?.open || running} className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" onClick={() => void send(chatId, '/clear', [], false)}>
          Clear
        </button>
      </div>
    </Section>
  );
}

function LastTurn({ chatId }: { chatId: string }) {
  const result = useApp((state) => state.chats[chatId]?.timeline.lastResult ?? null);
  if (!result) {
    return null;
  }
  const tokens = totalTokens(result);
  return (
    <Section title="Last turn" id="last-turn">
      <div className="grid grid-cols-2 gap-x-3 font-mono text-[11px]">
        <span className="text-muted">input</span>
        <span>{tokens.input.toLocaleString()}</span>
        <span className="text-muted">output</span>
        <span>{tokens.output.toLocaleString()}</span>
        <span className="text-muted">cache read</span>
        <span>{tokens.cacheRead.toLocaleString()}</span>
        <span className="text-muted">cache write</span>
        <span>{tokens.cacheWrite.toLocaleString()}</span>
      </div>
      <div className="mt-1 text-[11px] text-muted">Includes subagents. Models: {Object.keys(result.modelUsage).join(', ')}</div>
    </Section>
  );
}

function SessionItem({ projectId, session, active }: { projectId: string; session: SessionSummary; active: boolean }) {
  const view = useApp((state) => state.viewSession);
  const rename = useApp((state) => state.renameSession);
  const remove = useApp((state) => state.deleteSession);
  const [editing, setEditing] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [title, setTitle] = useState(session.title);
  const opencode = sessionProvider(session.sessionId) === 'opencode';

  if (editing) {
    return (
      <form
        className="px-3 py-1"
        onSubmit={(event) => {
          event.preventDefault();
          if (title.trim()) {
            void rename(projectId, session.sessionId, title.trim());
          }
          setEditing(false);
        }}
      >
        <input autoFocus value={title} className="w-full rounded border border-accent bg-bg px-1 py-0.5 outline-none" onChange={(event) => setTitle(event.target.value)} onBlur={() => setEditing(false)} />
      </form>
    );
  }
  return (
    <div className={`group px-3 py-1.5 ${active ? 'bg-raised' : 'hover:bg-raised/50'}`}>
      <button type="button" className="block w-full truncate text-left" title={session.firstPrompt ?? session.title} onClick={() => void view(projectId, session.sessionId)}>
        {session.title || session.firstPrompt || session.sessionId}
      </button>
      <div className="flex gap-2 font-mono text-[11px] text-muted">
        <span>{new Date(session.lastModified).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' })}</span>
        {session.gitBranch && <span>{session.gitBranch}</span>}
        {opencode && <span>OpenCode</span>}
        <span className="flex-1" />
        {confirming ? (
          <>
            <button type="button" className="text-bad" onClick={() => void remove(projectId, session.sessionId)}>
              delete permanently
            </button>
            <button type="button" onClick={() => setConfirming(false)}>
              cancel
            </button>
          </>
        ) : (
          <span className="hidden gap-2 group-hover:flex">
            {!opencode && (
              <button type="button" className="hover:text-fg" onClick={() => setEditing(true)}>
                rename
              </button>
            )}
            <button type="button" className="hover:text-bad" onClick={() => setConfirming(true)}>
              delete
            </button>
          </span>
        )}
      </div>
    </div>
  );
}

function Sessions({ projectId }: { projectId: string }) {
  const sessions = useApp((state) => state.sessions[projectId] ?? NO_SESSIONS);
  const chat = useApp(selectChat(projectId));
  const newSession = useApp((state) => state.newSession);
  const [search, setSearch] = useState('');
  const currentId = chat?.timeline.init?.sessionId ?? chat?.resumeSessionId ?? null;
  const needle = search.trim().toLowerCase();
  const visible = sessions.filter((session) => `${session.title} ${session.firstPrompt ?? ''}`.toLowerCase().includes(needle));
  return (
    <div className="flex min-h-64 flex-1 flex-col">
      <div className="flex items-center gap-2 p-3 pb-2">
        <span className="font-mono text-[11px] tracking-wide text-muted uppercase">Sessions ({sessions.length})</span>
        <span className="flex-1" />
        <button type="button" className="rounded border border-line px-2 py-0.5 hover:bg-raised" onClick={() => void newSession(projectId)}>
          New
        </button>
      </div>
      <input
        value={search}
        placeholder="Filter by title or first prompt"
        className="mx-3 mb-2 rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent"
        onChange={(event) => setSearch(event.target.value)}
      />
      <div className="flex-1 overflow-y-auto">
        {visible.map((session) => (
          <SessionItem key={session.sessionId} projectId={projectId} session={session} active={session.sessionId === currentId} />
        ))}
        {visible.length === 0 && <div className="px-3 text-muted">No sessions.</div>}
      </div>
    </div>
  );
}

function TeamDrawer({ projectId }: { projectId: string }) {
  const openRunChat = useOrchestration((state) => state.openRunChat);
  const [drawer, setDrawer] = useState<Drawer>('pipelines');
  const tab = (active: boolean): string => `rounded px-2 py-0.5 text-[12px] ${active ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`;
  return (
    <div className="flex min-h-64 flex-1 flex-col">
      <div role="tablist" className="flex gap-1 border-b border-line px-3 py-2">
        {DRAWERS.map((entry) => (
          <button key={entry.id} type="button" role="tab" aria-selected={drawer === entry.id} className={tab(drawer === entry.id)} onClick={() => setDrawer(entry.id)}>
            {entry.label}
          </button>
        ))}
      </div>
      {drawer === 'tasks' && <TasksPanel projectId={projectId} onOpenRun={(run) => openRunChat(projectId, run)} />}
      {drawer === 'pipelines' && <PipelinesPanel projectId={projectId} onOpenRun={(run) => openRunChat(projectId, run)} />}
      {drawer === 'sessions' && <Sessions projectId={projectId} />}
    </div>
  );
}

export function Inspector({ projectId }: { projectId: string }) {
  const teamPlugin = useOrchestration((state) => state.projects[projectId]?.overview ?? null);
  const viewed = useViewedChat(projectId);
  return (
    <aside className="flex w-full min-w-0 flex-col overflow-y-auto border-l border-line bg-panel">
      {teamPlugin === null && (
        <>
          <PipelinePanel projectId={projectId} />
          <WorktreesPanel projectId={projectId} />
        </>
      )}
      <ContextMeter chatId={viewed.chatId} label={viewed.label} />
      <LastTurn chatId={viewed.chatId} />
      <Subagents chatId={viewed.chatId} />
      {teamPlugin === null ? <Sessions projectId={projectId} /> : <TeamDrawer projectId={projectId} />}
    </aside>
  );
}
