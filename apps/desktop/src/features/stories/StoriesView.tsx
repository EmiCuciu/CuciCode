import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent } from 'react';
import { commands, type DraftStory, type StoriesPreview, type TicketGraph } from '../../bridge/bindings.ts';
import { sidecar } from '../../bridge/tauri.ts';
import { useApp } from '../../state/store.ts';
import { Conversation } from '../chat/ChatView.tsx';
import { Markdown } from '../chat/Markdown.tsx';
import { GraphCanvas, ProjectChips } from '../graph/TicketGraphView.tsx';
import { joinSections, splitSections, newSection, sectionOfLine, sectionStarts, sectionTitle, paneShare, caretLine, hasBlocking, insertSuggestion, lineOffset, outcomeText, parseIds, pickableTickets, sectionsToSave, storyAtLine, storyChatId, suggestions, typedReference, withLoaded } from './storiesLogic.ts';
import { useStories } from './storiesStore.ts';

const PREVIEW_DELAY_MS = 250;
const DRAFT_SYNC_DELAY_MS = 400;
const SAVE_DELAY_MS = 500;
const PICKER_ID = 'stories-ticket-picker';
const REPORT_VISIBLE_MS = 6000;
const NO_SECTIONS: string[] = [];
const EMPTY_GRAPH: TicketGraph = { tracker: '', project: null, projects: [], nodes: [], edges: [] };
const PLACEHOLDER = `## S1 [BE] Short title
labels: backend, release-1
blocks: S2

### Why
...

## S2 [FE] Another story
blocked by: S1
parent: NEX-12`;
const BUTTON = 'rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40';

type Tab = 'preview' | 'graph';
type Axis = 'x' | 'y';

function Divider({ axis, label, onDrag }: { axis: Axis; label: string; onDrag: (event: PointerEvent<HTMLDivElement>) => void }) {
  const dragging = useRef(false);
  return (
    <div
      role="separator"
      aria-orientation={axis === 'x' ? 'vertical' : 'horizontal'}
      aria-label={label}
      className={`shrink-0 bg-line hover:bg-accent/40 ${axis === 'x' ? 'w-1 cursor-col-resize' : 'h-1 cursor-row-resize'}`}
      onPointerDown={(event) => {
        dragging.current = true;
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => dragging.current && onDrag(event)}
      onPointerUp={(event) => {
        dragging.current = false;
        event.currentTarget.releasePointerCapture(event.pointerId);
      }}
    />
  );
}

function links(story: DraftStory): [string, string[]][] {
  const all: [string, string[]][] = [
    ['blocks', story.blocks],
    ['blocked by', story.blockedBy],
    ['parent', story.parent ? [story.parent] : []],
    ['related', story.related],
  ];
  return all.filter(([, ids]) => ids.length > 0);
}

function StoryPreview({ stories }: { stories: DraftStory[] }) {
  if (stories.length === 0) {
    return <div className="p-4 text-muted">Stories you write on the left show here.</div>;
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
      {stories.map((story) => (
        <article key={`${story.id}-${story.line}`} className={`flex flex-col gap-1 rounded border border-line p-3 ${story.new ? 'border-dashed' : ''}`}>
          <div className="flex items-baseline gap-2">
            <span className={`font-semibold ${story.new ? 'text-accent' : ''}`}>{story.id}</span>
            <span className="font-semibold">{story.title}</span>
          </div>
          {story.labels.length > 0 && (
            <div className="flex flex-wrap gap-1 text-[11px]">
              {story.labels.map((label) => (
                <span key={label} className="rounded border border-line bg-raised px-1.5">
                  {label}
                </span>
              ))}
            </div>
          )}
          {links(story).map(([name, ids]) => (
            <div key={name} className="text-[11px]">
              <span className="text-muted">{name}:</span> {ids.join(', ')}
            </div>
          ))}
          <Markdown text={story.body} />
        </article>
      ))}
    </div>
  );
}

/** Write Stories: one Markdown document of stories, checked and drawn over the project's tickets, written with an agent and published to the tracker. */
export function StoriesView() {
  const project = useApp((state) => state.projects.find((item) => item.id === state.activeProjectId) ?? null);
  const configureChat = useApp((state) => state.configureChat);
  const loadSessions = useApp((state) => state.loadSessions);
  const viewChatSession = useApp((state) => state.viewChatSession);
  const projectId = project?.id ?? null;
  const projectPath = project?.path ?? null;
  const stored = useStories((state) => (projectId ? (state.sections[projectId] ?? NO_SECTIONS) : NO_SECTIONS));
  const setSections = useStories((state) => state.setSections);
  const setDocument = useStories((state) => state.setDocument);
  const restore = useStories((state) => state.restore);
  const restored = useStories((state) => (projectId ? (state.restored[projectId] ?? false) : false));
  const publishedText = useStories((state) => (projectId ? (state.published[projectId] ?? null) : null));
  const markPublished = useStories((state) => state.markPublished);
  const latestStorySession = useApp((state) => (projectId ? (state.storySessions[projectId]?.[0] ?? null) : null));
  const storyChat = useApp((state) => (projectId ? (state.chats[storyChatId(projectId)] ?? null) : null));
  const resumed = useRef(new Set<string>());
  const sections = stored.length > 0 ? stored : [''];
  const text = useMemo(() => joinSections(sections), [sections]);
  const [active, setActive] = useState(0);
  const current = Math.min(active, sections.length - 1);
  const section = sections[current] ?? '';
  const [chosen, setChosen] = useState<string | null>(null);
  const [base, setBase] = useState<TicketGraph>(EMPTY_GRAPH);
  const [baseError, setBaseError] = useState<string | null>(null);
  const [preview, setPreview] = useState<StoriesPreview | null>(null);
  const [tab, setTab] = useState<Tab>('preview');
  const [ids, setIds] = useState('');
  const [picked, setPicked] = useState('');
  const [busy, setBusy] = useState(false);
  const [caret, setCaret] = useState(0);
  const [split, setSplit] = useState(0.5);
  const [workShare, setWorkShare] = useState(0.6);
  const columns = useRef<HTMLDivElement>(null);
  const rows = useRef<HTMLDivElement>(null);
  const [report, setReport] = useState<string[]>([]);
  useEffect(() => {
    if (report.length === 0) {
      return;
    }
    const timer = setTimeout(() => setReport([]), REPORT_VISIBLE_MS);
    return () => clearTimeout(timer);
  }, [report]);
  const editor = useRef<HTMLTextAreaElement>(null);
  const chatId = projectId ? storyChatId(projectId) : null;

  useEffect(() => {
    if (chatId) {
      configureChat(chatId, { storyWriter: true, cwd: projectPath });
    }
  }, [chatId, projectPath, configureChat]);

  useEffect(() => {
    if (projectId && projectPath) {
      restore(projectId, projectPath).catch((error: unknown) => setReport([String(error)]));
      void loadSessions(projectId);
    }
  }, [projectId, projectPath, restore, loadSessions]);

  useEffect(() => {
    const untouched = !storyChat || (!storyChat.open && storyChat.resumeSessionId === null && storyChat.timeline.events.length === 0);
    if (chatId && projectPath && latestStorySession && untouched && !resumed.current.has(chatId)) {
      resumed.current.add(chatId);
      void viewChatSession(chatId, projectPath, latestStorySession.sessionId);
    }
  }, [chatId, projectPath, latestStorySession, storyChat, viewChatSession]);

  useEffect(() => {
    if (!projectPath || !restored) {
      return;
    }
    const timer = setTimeout(() => {
      commands.storiesSave(projectPath, sectionsToSave(stored, joinSections(stored), publishedText)).catch((error: unknown) => setReport([String(error)]));
    }, SAVE_DELAY_MS);
    return () => clearTimeout(timer);
  }, [projectPath, restored, stored, publishedText]);

  const loadBase = useCallback(() => {
    if (!projectPath) {
      return;
    }
    commands
      .ticketGraph(projectPath, chosen)
      .then((graph) => {
        setBase(graph);
        setBaseError(null);
      })
      .catch((error: unknown) => {
        setBase(EMPTY_GRAPH);
        setBaseError(String(error));
      });
  }, [projectPath, chosen]);
  useEffect(() => setChosen(null), [projectPath]);
  useEffect(loadBase, [loadBase]);

  useEffect(() => {
    const timer = setTimeout(() => {
      commands
        .storiesPreview(base, text)
        .then(setPreview)
        .catch(() => undefined);
    }, PREVIEW_DELAY_MS);
    return () => clearTimeout(timer);
  }, [base, text]);

  useEffect(() => {
    if (!chatId) {
      return;
    }
    const timer = setTimeout(() => void sidecar('stories.setDraft', { chatId, text }).catch(() => undefined), DRAFT_SYNC_DELAY_MS);
    return () => clearTimeout(timer);
  }, [chatId, text]);

  if (!projectId || !projectPath || !chatId) {
    return <div className="flex flex-1 items-center justify-center text-muted">Select a project to write its stories.</div>;
  }

  const starts = sectionStarts(sections);
  const inTab = (line: number) => sectionOfLine(starts, line).index === current;
  const allProblems = preview?.draft.problems ?? [];
  const problems = allProblems.filter((problem) => inTab(problem.line)).map((problem) => ({ ...problem, line: sectionOfLine(starts, problem.line).line }));
  const blockedTabs = new Set(allProblems.filter((problem) => problem.blocking).map((problem) => sectionOfLine(starts, problem.line).index));
  const tabStories = (preview?.draft.stories ?? []).filter((story) => inTab(story.line));
  const setSection = (value: string) => setSections(projectId, sections.map((item, index) => (index === current ? value : item)));
  const openTab = (index: number) => {
    setActive(index);
    setCaret(0);
  };
  const newStory = () => {
    const heading = newSection(text);
    if (section.trim().length === 0) {
      setSection(heading);
    } else {
      setSections(projectId, [...sections, heading]);
      setActive(sections.length);
    }
    setCaret(heading.length);
    requestAnimationFrame(() => {
      editor.current?.focus();
      editor.current?.setSelectionRange(heading.length, heading.length);
    });
  };
  const closeStory = (index: number) => {
    setSections(projectId, sections.filter((_, position) => position !== index));
    if (index < current || current === sections.length - 1) {
      setActive(Math.max(0, current - 1));
    }
  };
  const here = caretLine(section, caret);
  const typed = typedReference(here.line, here.column);
  const offered = typed === null ? [] : suggestions(typed, storyAtLine(section, here.index), preview?.draft.stories ?? [], base.nodes);
  const accept = (id: string) => {
    const next = insertSuggestion(section, caret, id);
    setSection(next.text);
    setCaret(next.caret);
    requestAnimationFrame(() => {
      editor.current?.focus();
      editor.current?.setSelectionRange(next.caret, next.caret);
    });
  };
  const run = (work: () => Promise<void>) => {
    setBusy(true);
    work()
      .catch((error: unknown) => setReport([String(error)]))
      .finally(() => setBusy(false));
  };
  const loadIds = (wanted: string[]) =>
    run(async () => {
      const loaded = await commands.storiesLoad(projectPath, base.project?.id ?? chosen, wanted);
      setActive(text.trim().length === 0 ? 0 : sections.length);
      setDocument(projectId, withLoaded(text, loaded));
      setIds('');
      setReport([]);
    });
  const load = () => loadIds(parseIds(ids));
  const openIds = (preview?.draft.stories ?? []).map((story) => story.id);
  const pickable = pickableTickets(base.nodes, openIds);
  const pick = (value: string) => {
    const ticket = pickable.find((node) => node.id === value);
    setPicked(ticket ? '' : value);
    if (ticket) {
      loadIds([ticket.id]);
    }
  };
  const publish = () =>
    run(async () => {
      const outcome = await commands.storiesPublish(projectPath, base.project?.id ?? chosen, text);
      setDocument(projectId, outcome.document);
      markPublished(projectId, outcome.error ? null : joinSections(splitSections(outcome.document)));
      setReport([outcomeText(outcome)]);
      loadBase();
    });
  const goToLine = (line: number) => {
    const area = editor.current;
    if (area) {
      const at = lineOffset(section, line);
      area.focus();
      area.setSelectionRange(at, at);
    }
  };

  return (
    <div className="flex min-w-0 flex-1 flex-col">
      <div className="flex flex-col gap-2 border-b border-line px-4 py-3">
        <div className="flex items-center gap-3">
          <h1 className="text-base font-semibold">Write Stories</h1>
          <span className="text-[12px] text-muted">{base.tracker ? `${base.tracker} · ${base.project?.name ?? project?.name ?? ''}` : (project?.name ?? '')}</span>
          <span className="flex-1" />
          <input
            value={ids}
            onChange={(event) => setIds(event.target.value)}
            placeholder="NEX-12, NEX-14"
            aria-label="Ticket ids to load"
            className="w-44 rounded border border-line bg-panel px-2 py-0.5 text-[12px]"
          />
          <button type="button" className={BUTTON} disabled={busy || parseIds(ids).length === 0} onClick={load}>
            Load tickets
          </button>
          <input
            list={PICKER_ID}
            value={picked}
            onChange={(event) => pick(event.target.value)}
            placeholder="Find a ticket…"
            aria-label="Find a ticket to load"
            disabled={busy || pickable.length === 0}
            className="w-52 rounded border border-line bg-panel px-2 py-0.5 text-[12px]"
          />
          <datalist id={PICKER_ID}>
            {pickable.map((node) => (
              <option key={node.id} value={node.id}>
                {node.title}
              </option>
            ))}
          </datalist>
          <button type="button" className={BUTTON} disabled={busy || text.trim().length === 0 || hasBlocking(allProblems)} title={hasBlocking(allProblems) ? 'Fix the problems marked as blocking first' : 'Create and update these tickets in the tracker'} onClick={publish}>
            {busy ? 'Working…' : 'Publish'}
          </button>
        </div>
        <ProjectChips graph={base} onChoose={setChosen} />
        {baseError && <div className="text-[12px] text-bad">{baseError}</div>}
        {report.map((line) => (
          <div key={line} className="text-[12px]">
            {line}
          </div>
        ))}
      </div>
      <div className="flex items-stretch overflow-x-auto border-b border-line bg-raised text-[12px]" role="tablist" aria-label="Stories">
        {sections.map((item, index) => (
          <div key={index} className={`flex max-w-64 items-center gap-2 border-r border-line px-3 py-1 ${index === current ? 'bg-bg' : 'hover:bg-panel'}`}>
            <span className={`h-1.5 w-1.5 shrink-0 rounded-full ${blockedTabs.has(index) ? 'bg-bad' : ''}`} />
            <button type="button" role="tab" aria-selected={index === current} className="min-w-0 truncate text-left" onClick={() => openTab(index)}>
              {sectionTitle(item)}
            </button>
            <button type="button" aria-label={`Close ${sectionTitle(item)}`} className="text-muted hover:text-fg" onClick={() => closeStory(index)}>
              ×
            </button>
          </div>
        ))}
        <button type="button" aria-label="New story" title="New story" className="px-3 text-muted hover:text-fg" onClick={newStory}>
          +
        </button>
      </div>
      <div ref={rows} className="flex min-h-0 flex-1 flex-col">
      <div ref={columns} className="flex min-h-0" style={{ flex: `${workShare} 1 0` }}>
        <div className="flex min-w-0 flex-col" style={{ flex: `${split} 1 0` }}>
          <textarea
            ref={editor}
            value={section}
            onChange={(event) => {
              setSection(event.target.value);
              setCaret(event.target.selectionStart);
            }}
            onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
            placeholder={PLACEHOLDER}
            spellCheck={false}
            aria-label="Story document"
            className="min-h-0 flex-1 resize-none bg-bg p-3 font-mono text-[12px] outline-none"
          />
          {offered.length > 0 && (
            <div className="flex flex-wrap gap-1 border-t border-line px-3 py-1 text-[11px]" aria-label="Id suggestions">
              {offered.map((suggestion) => (
                <button key={suggestion.id} type="button" className={BUTTON} onMouseDown={(event) => event.preventDefault()} onClick={() => accept(suggestion.id)}>
                  {suggestion.id} — {suggestion.label}
                </button>
              ))}
            </div>
          )}
          {problems.length > 0 && (
            <ul className="max-h-32 overflow-y-auto border-t border-line px-3 py-2 text-[12px]">
              {problems.map((problem) => (
                <li key={`${problem.line}-${problem.message}`}>
                  <button type="button" className={`text-left hover:underline ${problem.blocking ? 'text-bad' : 'text-warn'}`} onClick={() => goToLine(problem.line)}>
                    Line {problem.line}: {problem.message}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
        <Divider
          axis="x"
          label="Resize the editor and the preview"
          onDrag={(event) => {
            const box = columns.current?.getBoundingClientRect();
            if (box) {
              setSplit(paneShare(event.clientX - box.left, box.width));
            }
          }}
        />
        <div className="flex min-w-0 flex-col" style={{ flex: `${1 - split} 1 0` }}>
          <div className="flex gap-1 border-b border-line px-3 py-1">
            {(['preview', 'graph'] as Tab[]).map((item) => (
              <button key={item} type="button" aria-current={tab === item} className={`rounded px-2 py-0.5 text-[12px] ${tab === item ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`} onClick={() => setTab(item)}>
                {item === 'preview' ? 'Preview' : 'Graph'}
              </button>
            ))}
          </div>
          {tab === 'preview' && <StoryPreview stories={tabStories} />}
          {tab === 'graph' && preview && (
            <div className="flex min-h-0 flex-1 flex-col">
              {preview.graph.nodes.length > 0 ? <GraphCanvas graph={preview.graph} fitKey={`${projectId}:${base.project?.id ?? ''}`} /> : <div className="p-4 text-muted">No tickets yet.</div>}
            </div>
          )}
        </div>
      </div>
      <Divider
        axis="y"
        label="Resize the stories and the chat"
        onDrag={(event) => {
          const box = rows.current?.getBoundingClientRect();
          if (box) {
            setWorkShare(paneShare(event.clientY - box.top, box.height));
          }
        }}
      />
      <div className="flex min-h-0 flex-col" style={{ flex: `${1 - workShare} 1 0` }}>
        <Conversation projectId={projectId} chatId={chatId} />
      </div>
      </div>
    </div>
  );
}
