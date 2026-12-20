import { create } from 'zustand';
import type {
  Attachment,
  ChatInfo,
  Effort,
  EventCategory,
  PermissionMode,
  SessionSummary,
  TimelineEvent,
} from '@cucicode/protocol';
import { projectsApi, settingsApi, sidecar, workflowApi } from '../bridge/tauri.ts';
import type { Project } from '../bridge/types.ts';
import { applyEvent, emptyTimeline, fromHistory, type TimelineState } from './timeline.ts';
import { CHAT_PROVIDER_SECTION, assistantName, chatDefaultChoice, hasProviderChoice, providerChoiceValue, readProviderChoice, sessionProvider, swapModels, type ChatProvider } from './providerLogic.ts';
import { handoffText, switchNotice } from './handoffLogic.ts';
import { isStoryChat, isStorySession, STORY_CHAT_SETTINGS } from '../features/stories/storiesLogic.ts';

export type ChatMode = 'chat' | 'brainstorm' | 'plan';

/** Called for every timeline event of every chat, after the store has applied it. */
export const chatListeners = new Set<(chatId: string, event: TimelineEvent) => void>();

export interface ChatState {
  timeline: TimelineState;
  open: boolean;
  /** True while the chat's session is starting. */
  opening: boolean;
  /** Set for chats that do not run in the project folder itself, such as a story's worktree. */
  cwd: string | null;
  /** Permission rules granted to this session only, for example a worker's check commands. */
  allowedTools: string[];
  /** Stops a turn after this many steps; unset means no limit. */
  maxTurns: number | undefined;
  /** Leaves out the user's MCP servers and unrelated skills, for pipeline workers that only need to code. */
  lean: boolean;
  mode: ChatMode;
  resumeSessionId: string | null;
  info: ChatInfo | null;
  model: string | undefined;
  effort: Effort | undefined;
  permissionMode: PermissionMode;
  /** Who runs the chat; a project's main chat starts with the provider the project remembers. */
  provider: ChatProvider;
  /** The model kept for the other provider while this one is in use. */
  asideModel: string | undefined;
  handoff: string | null;
  /** A Write Stories chat: its agent reads and replaces the screen's story document and answers in plain prose. */
  storyWriter: boolean;
}

const newChat = (): ChatState => ({
  timeline: emptyTimeline,
  open: false,
  opening: false,
  cwd: null,
  allowedTools: [],
  maxTurns: undefined,
  lean: false,
  mode: 'chat',
  resumeSessionId: null,
  info: null,
  model: undefined,
  effort: undefined,
  permissionMode: 'default',
  provider: 'claude',
  asideModel: undefined,
  handoff: null,
  storyWriter: false,
});

interface AppState {
  projects: Project[];
  activeProjectId: string | null;
  chats: Record<string, ChatState>;
  sessions: Record<string, SessionSummary[]>;
  /** Each project's Write Stories sessions, newest first, kept out of `sessions`. */
  storySessions: Record<string, SessionSummary[]>;
  hiddenCategories: Record<string, EventCategory[]>;
  error: string | null;

  loadProjects: () => Promise<void>;
  addProject: () => Promise<void>;
  removeProject: (id: string) => Promise<void>;
  selectProject: (id: string) => Promise<void>;
  loadSessions: (projectId: string) => Promise<void>;
  viewSession: (projectId: string, sessionId: string) => Promise<void>;
  /** Shows a stored session in a chat other than the project's main one, which resumes it on the next message. */
  viewChatSession: (chatId: string, cwd: string, sessionId: string) => Promise<void>;
  newSession: (projectId: string) => Promise<void>;
  renameSession: (projectId: string, sessionId: string, title: string) => Promise<void>;
  deleteSession: (projectId: string, sessionId: string) => Promise<void>;
  send: (projectId: string, text: string, attachments: Attachment[], interruptFirst: boolean) => Promise<void>;
  interrupt: (projectId: string) => Promise<void>;
  respondPermission: (requestId: string, behavior: 'allow' | 'deny', remember: boolean, answers?: Record<string, string>) => Promise<void>;
  setModel: (projectId: string, model: string | undefined) => Promise<void>;
  setEffort: (projectId: string, effort: Effort | undefined) => Promise<void>;
  /** Switches a project's chat between Claude and OpenCode; the project remembers it and the chat starts again. */
  setProvider: (projectId: string, provider: ChatProvider) => Promise<void>;
  closeChat: (chatId: string) => Promise<void>;
  configureChat: (chatId: string, patch: Partial<Pick<ChatState, 'cwd' | 'model' | 'effort' | 'permissionMode' | 'allowedTools' | 'maxTurns' | 'lean' | 'storyWriter'>>) => void;
  applyMode: (chatId: string, mode: ChatMode, route: { model: string | undefined; effort: Effort | undefined; permissionMode: PermissionMode }) => Promise<void>;
  setPermissionMode: (projectId: string, mode: PermissionMode) => Promise<void>;
  toggleCategory: (projectId: string, category: EventCategory) => Promise<void>;
  receive: (chatId: string, event: TimelineEvent) => void;
  /** Starts the chat's Claude Code session before the first message, so its start-up time is spent while the user reads or types. */
  prewarm: (chatId: string) => Promise<void>;
  /** Ends a session that `prewarm` started and nobody used, when its project is left. */
  releasePrewarm: (chatId: string) => Promise<void>;
  refreshInfo: (projectId: string) => Promise<void>;
  dismissError: () => void;
}

const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

export const useApp = create<AppState>((set, get) => {
  const project = (id: string): Project => {
    const found = get().projects.find((item) => item.id === id);
    if (!found) {
      throw new Error(`unknown project ${id}`);
    }
    return found;
  };
  const ownerProject = (chatId: string): Project | undefined =>
    get().projects.find((item) => item.id === chatId) ?? get().projects.find((item) => chatId.startsWith(item.id));
  const chat = (id: string): ChatState => get().chats[id] ?? newChat();
  const patchChat = (id: string, patch: Partial<ChatState>): void => {
    set((state) => ({ chats: { ...state.chats, [id]: { ...(state.chats[id] ?? newChat()), ...patch } } }));
  };
  const guard = async (work: () => Promise<void>): Promise<void> => {
    try {
      await work();
    } catch (error) {
      set({ error: message(error) });
    }
  };
  const closeChat = async (id: string): Promise<void> => {
    if (chat(id).open) {
      await sidecar('chat.close', { chatId: id });
    }
  };
  /**
   * Effort can only be set when a session starts. This ends the running process and
   * remembers the session, so the next message resumes it with the new setting.
   */
  const restartLater = async (id: string): Promise<void> => {
    const current = chat(id);
    if (!current.open) {
      return;
    }
    await sidecar('chat.close', { chatId: id });
    patchChat(id, { open: false, info: null, resumeSessionId: current.timeline.init?.sessionId ?? current.resumeSessionId });
  };
  const providerLoads = new Map<string, Promise<void>>();
  const pinnedProviders = new Set<string>();
  const usesProvider = (id: string, provider: ChatProvider): void => {
    const current = chat(id);
    if (current.provider !== provider) {
      patchChat(id, { provider, ...swapModels({ model: current.model, asideModel: current.asideModel }), info: null });
    }
  };
  const loadProvider = (id: string): Promise<void> => {
    const owner = ownerProject(id);
    if (!owner) {
      return Promise.resolve();
    }
    const pending =
      providerLoads.get(id) ??
      workflowApi
        .settings(owner.path)
        .then(async (stored) => {
          const fallback = hasProviderChoice(stored.local) ? null : chatDefaultChoice(await settingsApi.getUser().catch(() => ({})));
          const choice = fallback ?? readProviderChoice(stored.local);
          if (pinnedProviders.has(id)) {
            return;
          }
          if (choice.provider === 'opencode') {
            usesProvider(id, 'opencode');
            if (choice.model !== undefined) {
              patchChat(id, { model: choice.model });
            }
          } else if (choice.model !== undefined) {
            patchChat(id, { asideModel: choice.model });
          }
        })
        .catch(() => undefined);
    providerLoads.set(id, pending);
    return pending;
  };
  const saveProvider = async (id: string): Promise<void> => {
    const current = chat(id);
    const owner = ownerProject(id);
    if (!owner) {
      return;
    }
    const model = current.provider === 'opencode' ? current.model : current.asideModel;
    await workflowApi.setSetting(owner.path, true, CHAT_PROVIDER_SECTION, providerChoiceValue({ provider: current.provider, model }));
  };
  const opening = new Map<string, Promise<void>>();
  const prewarmed = new Set<string>();
  const prewarmFailed = new Set<string>();
  const ensureOpen = (id: string): Promise<void> => {
    if (chat(id).open) {
      return Promise.resolve();
    }
    const pending =
      opening.get(id) ??
      openNow(id).finally(() => {
        opening.delete(id);
        patchChat(id, { opening: false });
      });
    if (!opening.has(id)) {
      patchChat(id, { opening: true });
    }
    opening.set(id, pending);
    return pending;
  };
  const openNow = async (id: string): Promise<void> => {
    await loadProvider(id);
    const current = chat(id);
    await sidecar('chat.open', {
      chatId: id,
      cwd: current.cwd ?? ownerProject(id)?.path ?? project(id).path,
      resume: current.resumeSessionId ?? undefined,
      model: current.model,
      effort: current.effort,
      permissionMode: current.permissionMode,
      allowedTools: current.allowedTools.length > 0 ? current.allowedTools : undefined,
      maxTurns: current.maxTurns,
      lean: current.lean,
      provider: current.provider,
      handoff: current.handoff ?? undefined,
      ...(current.storyWriter || isStoryChat(id) ? { storyWriter: true, settings: STORY_CHAT_SETTINGS } : {}),
    });
    patchChat(id, { open: true, handoff: null });
    void get().refreshInfo(id);
  };

  return {
    projects: [],
    activeProjectId: null,
    chats: {},
    sessions: {},
    storySessions: {},
    hiddenCategories: {},
    error: null,

    loadProjects: () =>
      guard(async () => {
        const projects = await projectsApi.list();
        set({ projects });
        const first = projects[0];
        if (get().activeProjectId === null && first) {
          await get().selectProject(first.id);
        }
      }),

    addProject: () =>
      guard(async () => {
        const path = await projectsApi.pickFolder();
        if (path === null) {
          return;
        }
        const added = await projectsApi.add(path);
        set((state) => ({ projects: [...state.projects.filter((item) => item.id !== added.id), added] }));
        await get().selectProject(added.id);
      }),

    removeProject: (id) =>
      guard(async () => {
        await closeChat(id);
        await projectsApi.remove(id);
        set((state) => ({
          projects: state.projects.filter((item) => item.id !== id),
          activeProjectId: state.activeProjectId === id ? null : state.activeProjectId,
        }));
      }),

    selectProject: (id) =>
      guard(async () => {
        set({ activeProjectId: id });
        if (get().hiddenCategories[id] === undefined) {
          const ui = await settingsApi.getProjectUi(project(id).path);
          set((state) => ({ hiddenCategories: { ...state.hiddenCategories, [id]: ui.hiddenCategories } }));
        }
        await get().loadSessions(id);
      }),

    loadSessions: (projectId) =>
      guard(async () => {
        const sessions = await sidecar('sessions.list', { cwd: project(projectId).path });
        set((state) => ({
          sessions: { ...state.sessions, [projectId]: sessions.filter((session) => !isStorySession(session)) },
          storySessions: { ...state.storySessions, [projectId]: sessions.filter(isStorySession).sort((a, b) => b.lastModified - a.lastModified) },
        }));
      }),

    viewChatSession: (chatId, cwd, sessionId) =>
      guard(async () => {
        await loadProvider(chatId);
        pinnedProviders.add(chatId);
        usesProvider(chatId, sessionProvider(sessionId));
        const events = await sidecar('sessions.messages', { cwd, sessionId });
        patchChat(chatId, { timeline: fromHistory(events), open: false, resumeSessionId: sessionId, info: null });
      }),

    viewSession: (projectId, sessionId) =>
      guard(async () => {
        await closeChat(projectId);
        await loadProvider(projectId);
        pinnedProviders.add(projectId);
        usesProvider(projectId, sessionProvider(sessionId));
        const events = await sidecar('sessions.messages', { cwd: project(projectId).path, sessionId });
        patchChat(projectId, { timeline: fromHistory(events), open: false, resumeSessionId: sessionId, info: null, handoff: null });
      }),

    newSession: (projectId) =>
      guard(async () => {
        await closeChat(projectId);
        patchChat(projectId, { timeline: emptyTimeline, open: false, resumeSessionId: null, info: null, handoff: null });
      }),

    renameSession: (projectId, sessionId, title) =>
      guard(async () => {
        await sidecar('sessions.rename', { cwd: project(projectId).path, sessionId, title });
        await get().loadSessions(projectId);
      }),

    deleteSession: (projectId, sessionId) =>
      guard(async () => {
        const current = chat(projectId);
        const isCurrent = current.resumeSessionId === sessionId || current.timeline.init?.sessionId === sessionId;
        if (isCurrent) {
          await get().newSession(projectId);
        }
        await sidecar('sessions.delete', { cwd: project(projectId).path, sessionId });
        await get().loadSessions(projectId);
      }),

    send: (projectId, text, attachments, interruptFirst) =>
      guard(async () => {
        prewarmed.delete(projectId);
        prewarmFailed.delete(projectId);
        await ensureOpen(projectId);
        if (interruptFirst) {
          await sidecar('chat.interrupt', { chatId: projectId });
        }
        await sidecar('chat.send', { chatId: projectId, text, attachments });
      }),

    interrupt: (projectId) => guard(async () => void (await sidecar('chat.interrupt', { chatId: projectId }))),

    respondPermission: (requestId, behavior, remember, answers) =>
      guard(async () => void (await sidecar('permission.respond', { requestId, behavior, remember, ...(answers ? { answers } : {}) }))),

    setModel: (projectId, model) =>
      guard(async () => {
        patchChat(projectId, { model });
        if (chat(projectId).provider === 'opencode') {
          await saveProvider(projectId);
        }
        if (chat(projectId).open) {
          await sidecar('chat.setModel', { chatId: projectId, model });
        }
      }),

    setProvider: (projectId, provider) =>
      guard(async () => {
        await loadProvider(projectId);
        const current = chat(projectId);
        if (current.provider === provider) {
          return;
        }
        if (current.timeline.runState !== 'idle') {
          throw new Error('Wait for the turn to end before switching between Claude and OpenCode');
        }
        pinnedProviders.add(projectId);
        const handoff = handoffText(current.timeline, assistantName(current.provider));
        await closeChat(projectId);
        usesProvider(projectId, provider);
        const timeline = handoff ? applyEvent(current.timeline, switchNotice(assistantName(provider), crypto.randomUUID(), Date.now())) : emptyTimeline;
        patchChat(projectId, { timeline, open: false, resumeSessionId: null, info: null, mode: 'chat', handoff });
        prewarmed.delete(projectId);
        prewarmFailed.delete(projectId);
        if (get().projects.some((item) => item.id === projectId)) {
          await saveProvider(projectId);
        }
        void get().prewarm(projectId);
      }),

    setEffort: (projectId, effort) =>
      guard(async () => {
        if (chat(projectId).effort !== effort) {
          await restartLater(projectId);
          patchChat(projectId, { effort });
        }
      }),

    closeChat: (chatId) => guard(() => restartLater(chatId)),

    configureChat: (chatId, patch) => patchChat(chatId, patch),

    applyMode: (chatId, mode, route) =>
      guard(async () => {
        const current = chat(chatId);
        if (current.effort !== route.effort) {
          await restartLater(chatId);
        } else if (current.open) {
          if (current.model !== route.model) {
            await sidecar('chat.setModel', { chatId, model: route.model });
          }
          if (current.permissionMode !== route.permissionMode) {
            await sidecar('chat.setPermissionMode', { chatId, mode: route.permissionMode });
          }
        }
        patchChat(chatId, { mode, ...route });
      }),

    setPermissionMode: (projectId, mode) =>
      guard(async () => {
        patchChat(projectId, { permissionMode: mode });
        if (chat(projectId).open) {
          await sidecar('chat.setPermissionMode', { chatId: projectId, mode });
        }
      }),

    toggleCategory: (projectId, category) =>
      guard(async () => {
        const current = get().hiddenCategories[projectId] ?? [];
        const next = current.includes(category) ? current.filter((item) => item !== category) : [...current, category];
        set((state) => ({ hiddenCategories: { ...state.hiddenCategories, [projectId]: next } }));
        await settingsApi.setProjectUi(project(projectId).path, { hiddenCategories: next });
      }),

    prewarm: async (chatId) => {
      if (chat(chatId).open || opening.has(chatId) || prewarmFailed.has(chatId)) {
        return;
      }
      prewarmed.add(chatId);
      try {
        await ensureOpen(chatId);
      } catch {
        prewarmed.delete(chatId);
        prewarmFailed.add(chatId);
      }
    },

    releasePrewarm: (chatId) =>
      guard(async () => {
        if (prewarmed.delete(chatId)) {
          await restartLater(chatId);
        }
      }),

    receive: (chatId, event) => {
      patchChat(chatId, { timeline: applyEvent(chat(chatId).timeline, event) });
      if (event.kind === 'result') {
        void get().refreshInfo(chatId);
        if (get().projects.some((item) => item.id === chatId)) {
          void get().loadSessions(chatId);
        }
      }
      for (const listener of chatListeners) {
        listener(chatId, event);
      }
    },

    refreshInfo: (projectId) =>
      guard(async () => {
        if (chat(projectId).open) {
          patchChat(projectId, { info: await sidecar('chat.info', { chatId: projectId }) });
        }
      }),

    dismissError: () => set({ error: null }),
  };
});

export const selectChat = (projectId: string | null) => (state: AppState): ChatState | null =>
  projectId === null ? null : (state.chats[projectId] ?? null);
