import { useEffect, useMemo, useRef } from 'react';
import type { EventCategory } from '@cucicode/protocol';
import { selectChat, useApp } from '../../state/store.ts';
import { emptyTimeline } from '../../state/timeline.ts';
import { runIndicator } from '../../state/providerLogic.ts';
import { TerminalPane } from '../terminal/TerminalPane.tsx';
import { useTerminal } from '../terminal/terminalStore.ts';
import { StoryDiffView } from '../workflow/StoryDiffView.tsx';
import { useWorkflow, viewChatId, type CenterView } from '../workflow/workflowStore.ts';
import { useAppSettings } from '../settings/appSettingsStore.ts';
import { MessageTimeContext } from './MessageTime.tsx';
import { Composer } from './Composer.tsx';
import { Markdown } from './Markdown.tsx';
import { ChatIdContext, Rows } from './EventRow.tsx';
import { FilterChips } from './FilterChips.tsx';
import { PipelineActivity } from '../orchestration/PipelineActivity.tsx';
import { PluginBar } from '../orchestration/PluginBar.tsx';
import { useOrchestration } from '../orchestration/orchestrationStore.ts';
import { isRunChat, runChatTabs } from '../orchestration/orchestrationLogic.ts';
import type { RunView } from '@cucicode/protocol';
import { isStoryChat } from '../stories/storiesLogic.ts';

const NO_HIDDEN: EventCategory[] = [];
const MAIN: CenterView = { kind: 'main' };
const NO_RUNS: Record<string, RunView> = {};

function ViewTabs({ projectId, view }: { projectId: string; view: CenterView }) {
  const run = useWorkflow((state) => state.projects[projectId]?.run ?? null);
  const worktrees = useWorkflow((state) => state.projects[projectId]?.worktrees);
  const setView = useWorkflow((state) => state.setView);
  const runsById = useOrchestration((state) => state.projects[projectId]?.runs ?? NO_RUNS);
  const openRunChat = useOrchestration((state) => state.openRunChat);
  const runTabs = useMemo(() => runChatTabs(Object.values(runsById), view.kind === 'chat' ? view.chatId : null), [runsById, view]);
  const storyIds = useMemo(() => {
    const ids = new Set((worktrees ?? []).map((worktree) => worktree.storyId));
    for (const story of Object.values(run?.stories ?? {})) {
      if (story.stage !== 'queued' && story.stage !== 'merged') {
        ids.add(story.id);
      }
    }
    return [...ids].sort();
  }, [run, worktrees]);
  if (storyIds.length === 0 && runTabs.length === 0) {
    return null;
  }
  const tab = (active: boolean): string => `rounded px-2 py-1 font-mono text-[12px] ${active ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`;
  return (
    <div className="flex flex-wrap items-center gap-1 border-b border-line px-3 py-1">
      <button type="button" className={tab(view.kind === 'main')} onClick={() => setView(projectId, MAIN)}>
        main thread
      </button>
      {storyIds.map((storyId) => (
        <span key={storyId} className="flex items-center">
          <button type="button" className={tab(view.kind === 'worker' && view.storyId === storyId)} title="The worker's own session, in the story's worktree" onClick={() => setView(projectId, { kind: 'worker', storyId })}>
            {storyId}
          </button>
          <button type="button" className={tab(view.kind === 'diff' && view.storyId === storyId)} title="What this story changed" onClick={() => setView(projectId, { kind: 'diff', storyId })}>
            diff
          </button>
        </span>
      ))}
      {runTabs.map((run) => (
        <button key={run.chatId} type="button" className={tab(view.kind === 'chat' && view.chatId === run.chatId)} title="This pipeline's own chat" onClick={() => openRunChat(projectId, run)}>
          {run.chatTitle || run.title}
        </button>
      ))}
    </div>
  );
}

function emptyText(projectId: string, chatId: string): string {
  if (chatId === projectId) {
    return 'Start a conversation, or pick a session on the right to continue it.';
  }
  if (isStoryChat(chatId)) {
    return 'Ask for stories here. The agent reads and rewrites the document above; nothing reaches the tracker until you press Publish.';
  }
  if (isRunChat(chatId)) {
    return "This pipeline's progress shows here. Ask about it below; the agent sees only this run.";
  }
  return 'This worker has not started in this app session. Its work is in the diff tab.';
}

export function Conversation({ projectId, chatId }: { projectId: string; chatId: string }) {
  const chat = useApp(selectChat(chatId));
  const hiddenList = useApp((state) => state.hiddenCategories[projectId] ?? NO_HIDDEN);
  const hidden = useMemo(() => new Set(hiddenList), [hiddenList]);
  const timeline = chat?.timeline ?? emptyTimeline;
  const indicator = runIndicator(timeline.runState, timeline.status, chat?.opening ?? false, chat?.provider ?? 'claude');
  const timestampFormat = useAppSettings((state) => state.settings.chat.timestamps);
  const loadAppSettings = useAppSettings((state) => state.load);
  const bottom = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void loadAppSettings();
  }, [loadAppSettings]);

  useEffect(() => {
    bottom.current?.scrollIntoView({ block: 'end' });
  }, [timeline.events.length, timeline.draft?.text.length]);

  return (
    <>
      {chatId === projectId && <PluginBar projectId={projectId} />}
      <FilterChips projectId={projectId} hidden={hidden} />
      <PipelineActivity projectId={projectId} chatId={chatId} />
      <div className="flex-1 overflow-y-auto px-4 py-3">
        <div className="mx-auto flex max-w-4xl flex-col gap-2">
          {timeline.events.length === 0 && timeline.draft === null && (
            <div className="mt-16 text-center text-muted">
              {emptyText(projectId, chatId)}
            </div>
          )}
          <ChatIdContext.Provider value={chatId}>
            <MessageTimeContext.Provider value={timestampFormat}>
              <Rows timeline={timeline} parentToolUseId={null} hidden={hidden} />
            </MessageTimeContext.Provider>
          </ChatIdContext.Provider>
          {timeline.draft && !hidden.has('thinking') && timeline.draft.thinking && (
            <div className="border-l-2 border-line pl-3 text-muted whitespace-pre-wrap">{timeline.draft.thinking}</div>
          )}
          {timeline.draft && timeline.draft.text && <Markdown text={timeline.draft.text} />}
          {indicator && (
            <div className={`flex items-center gap-2 text-[12px] ${indicator.waiting ? 'text-warn' : 'text-muted'}`}>
              {!indicator.waiting && <span className="inline-block h-3 w-3 animate-spin rounded-full border-2 border-muted border-t-transparent" />}
              {indicator.label}
            </div>
          )}
          <div ref={bottom} />
        </div>
      </div>
      <Composer key={chatId} projectId={projectId} chatId={chatId} chat={chat} />
    </>
  );
}

export function ChatView({ projectId }: { projectId: string }) {
  const view = useWorkflow((state) => state.projects[projectId]?.view ?? MAIN);
  const terminalOpen = useTerminal((state) => state.open);
  const cwd = useApp((state) => state.projects.find((project) => project.id === projectId)?.path ?? null);
  return (
    <section className="flex min-w-0 flex-1 flex-col">
      <ViewTabs projectId={projectId} view={view} />
      {view.kind === 'diff' ? (
        <StoryDiffView projectId={projectId} storyId={view.storyId} />
      ) : (
        <Conversation key={viewChatId(projectId, view)} projectId={projectId} chatId={viewChatId(projectId, view)} />
      )}
      {terminalOpen && cwd && <TerminalPane key={projectId} projectId={projectId} cwd={cwd} />}
    </section>
  );
}
