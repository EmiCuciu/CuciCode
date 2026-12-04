import { useMemo, useState } from 'react';
import { useNav } from '../../state/nav.ts';
import { useApp } from '../../state/store.ts';
import { inboxItems, useWorkflow, type CenterView } from './workflowStore.ts';
import { useOrchestration } from '../orchestration/orchestrationStore.ts';
import { isRunChat, projectOfChat } from '../orchestration/orchestrationLogic.ts';

const MAIN: CenterView = { kind: 'main' };

function chatView(projectId: string, chatId: string): CenterView {
  if (chatId === projectId) {
    return MAIN;
  }
  if (isRunChat(chatId)) {
    return { kind: 'chat', chatId };
  }
  return { kind: 'worker', storyId: chatId.slice(projectId.length + '::'.length) };
}

/** Items waiting for the user: pipeline approvals and failures, and permission requests in any open chat. */
export function Inbox() {
  const projects = useApp((state) => state.projects);
  const chats = useApp((state) => state.chats);
  const selectProject = useApp((state) => state.selectProject);
  const workflows = useWorkflow((state) => state.projects);
  const setView = useWorkflow((state) => state.setView);
  const teamPlugin = useOrchestration((state) => state.projects);
  const proposals = useOrchestration((state) => state.proposals);
  const [open, setOpen] = useState(false);

  const items = useMemo(() => {
    const pipeline = inboxItems(workflows, projects);
    const permissions = Object.entries(chats)
      .filter(([, chat]) => chat.timeline.runState === 'requires_action')
      .map(([chatId]) => {
        const projectId = projectOfChat(projects.map((project) => project.id), chatId) ?? chatId;
        const project = projects.find((candidate) => candidate.id === projectId);
        const view = chatView(projectId, chatId);
        const text = view.kind === 'worker' ? `${view.storyId}: the worker is asking for permission` : view.kind === 'chat' ? 'A pipeline chat is asking for permission' : 'The main thread is asking for permission';
        return { projectId, projectName: project?.name ?? projectId, view, text };
      });
    const name = (projectId: string): string => projects.find((candidate) => candidate.id === projectId)?.name ?? projectId;
    const runs = Object.entries(teamPlugin).flatMap(([projectId, entry]) =>
      Object.values(entry.runs)
        .filter((run) => run.status === 'waiting')
        .map((run) => ({ projectId, projectName: name(projectId), view: chatView(projectId, run.chatId), text: `${run.chatTitle || run.title}: waiting for you at ${run.waiting?.stageId ?? 'a step'}` })),
    );
    const proposed = Object.values(proposals)
      .filter((entry) => entry.outcome === 'pending')
      .map((entry) => ({ entry, projectId: projectOfChat(projects.map((project) => project.id), entry.chatId) }))
      .filter((found): found is { entry: (typeof found)['entry']; projectId: string } => found.projectId !== null)
      .map(({ entry, projectId }) => ({ projectId, projectName: name(projectId), view: chatView(projectId, entry.chatId), text: 'Claude proposes a pipeline' }));
    const workflow = pipeline.map((item) => ({ projectId: item.projectId, projectName: item.projectName, view: item.storyId ? ({ kind: 'worker', storyId: item.storyId } as CenterView) : MAIN, text: item.text }));
    return [...permissions, ...runs, ...proposed, ...workflow];
  }, [workflows, projects, chats, teamPlugin, proposals]);

  const go = (projectId: string, view: CenterView): void => {
    useNav.getState().go('projects');
    void selectProject(projectId);
    setView(projectId, view);
    setOpen(false);
  };

  return (
    <div className="relative">
      <button
        type="button"
        aria-expanded={open}
        className={`rounded border px-2 py-0.5 text-[11px] ${items.length > 0 ? 'border-warn/70 text-warn' : 'border-line text-muted hover:text-fg'}`}
        onClick={() => setOpen(!open)}
      >
        Inbox{items.length > 0 ? ` · ${items.length} waiting for you` : ''}
      </button>
      {open && (
        <div className="absolute top-full right-0 z-20 mt-1 w-96 rounded border border-line bg-panel p-2 shadow-lg">
          {items.length === 0 && <div className="text-muted">Nothing is waiting for you.</div>}
          {items.map((item, index) => (
            <button key={index} type="button" className="block w-full rounded px-2 py-1 text-left hover:bg-raised" onClick={() => go(item.projectId, item.view)}>
              <div className="font-mono text-[11px] text-muted">{item.projectName}</div>
              <div>{item.text}</div>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
