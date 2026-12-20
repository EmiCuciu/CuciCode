import { create } from 'zustand';
import type { PipelineProposal, RunAnswer, RunView, ScriptResult, TimelineEvent } from '@cucicode/protocol';
import { orchestrationApi, sidecar } from '../../bridge/tauri.ts';
import { chatListeners, useApp } from '../../state/store.ts';
import { useWorkflow } from '../workflow/workflowStore.ts';
import { parseBranchPrs, parseTasks, projectOfChat as findProject, reportFileName, reportMarkdown, runChatId, sessionText, workRepos } from './orchestrationLogic.ts';
import type { ModelPick } from '../defaults/modelPickLogic.ts';
import type { ArgValues, BranchPr, OrchestrationOverview, PluginCommand, RepoStatus, TrackerTask } from './types.ts';

export interface ProposalState {
  chatId: string;
  proposal: PipelineProposal;
  outcome: 'pending' | 'started' | 'declined';
}

export interface ScriptOutput {
  commandLabel: string;
  result: ScriptResult;
  at: number;
}

/** The form a command or pipeline asks for before it runs. */
export type PendingForm =
  | { kind: 'command'; command: PluginCommand }
  | { kind: 'pipeline'; pipeline: string; repo: string | null; proposalId: string | null; given: ArgValues; alternatives?: string[] };

/** Data read by plugin scripts and git, never by a model; `error` is the script's own report. */
export interface Loaded<T> {
  items: T;
  error: string | null;
  loading: boolean;
  at: number;
}

interface ProjectOrchestration {
  overview: OrchestrationOverview | null;
  loaded: boolean;
  runs: Record<string, RunView>;
  output: ScriptOutput | null;
  busy: string | null;
  repoStatus: RepoStatus[];
  prs: Loaded<Record<string, BranchPr | null>>;
  tasks: Loaded<TrackerTask[]>;
}

interface OrchestrationState {
  projects: Record<string, ProjectOrchestration>;
  proposals: Record<string, ProposalState>;
  form: { projectId: string; form: PendingForm } | null;
  error: string | null;

  load: (projectId: string) => Promise<void>;
  setValue: (projectId: string, id: string, value: unknown) => Promise<void>;
  openForm: (projectId: string, form: PendingForm) => void;
  closeForm: () => void;
  runCommand: (projectId: string, command: PluginCommand, args: ArgValues, repo: string | null) => Promise<void>;
  chooseCommand: (projectId: string, command: PluginCommand) => void;
  startPipeline: (projectId: string, pipeline: string, inputs: ArgValues, repo: string | null, model?: ModelPick | null) => Promise<void>;
  respondProposal: (proposalId: string, accept: boolean, inputs?: ArgValues, model?: ModelPick | null) => Promise<void>;
  answer: (projectId: string, runId: string, answer: RunAnswer) => Promise<void>;
  stop: (projectId: string, runId: string) => Promise<void>;
  resume: (projectId: string, runId: string, instructions: string) => Promise<void>;
  openRunChat: (projectId: string, run: RunView) => void;
  dismiss: (projectId: string, runId: string) => Promise<void>;
  exportReport: (run: RunView, stageId: string, report: string) => Promise<void>;
  loadHeader: (projectId: string, force?: boolean) => Promise<void>;
  loadTasks: (projectId: string) => Promise<void>;
  clearOutput: (projectId: string) => void;
  dismissError: () => void;
}

/** Repo chips re-read their pull requests at most this often when the window regains focus. */
export const PR_REFRESH_MS = 30_000;
const forcedPrRefresh = new Set<string>();

const idle = <T,>(items: T): Loaded<T> => ({ items, error: null, loading: false, at: 0 });
const empty = (): ProjectOrchestration => ({ overview: null, loaded: false, runs: {}, output: null, busy: null, repoStatus: [], prs: idle({}), tasks: idle([]) });
const message = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** The team plugin's side of a project: its commands, settings, runs and the chat's pipeline proposals. */
export const useOrchestration = create<OrchestrationState>((set, get) => {
  const projectPath = (projectId: string): string => {
    const found = useApp.getState().projects.find((project) => project.id === projectId);
    if (!found) {
      throw new Error(`unknown project ${projectId}`);
    }
    return found.path;
  };
  const patch = (projectId: string, change: Partial<ProjectOrchestration>): void => {
    set((state) => ({ projects: { ...state.projects, [projectId]: { ...(state.projects[projectId] ?? empty()), ...change } } }));
  };
  const putRun = (projectId: string, run: RunView): void => {
    const current = get().projects[projectId] ?? empty();
    patch(projectId, { runs: { ...current.runs, [run.id]: run } });
  };
  const guard = async (work: () => Promise<void>): Promise<void> => {
    try {
      await work();
    } catch (error) {
      set({ error: message(error) });
    }
  };
  const projectOfChat = (chatId: string): string | null => findProject(useApp.getState().projects.map((project) => project.id), chatId);

  chatListeners.add((chatId: string, event: TimelineEvent) => {
    if (event.kind === 'pipeline_run') {
      const projectId = projectOfChat(event.run.chatId) ?? projectOfChat(chatId);
      if (projectId) {
        const before = get().projects[projectId]?.runs[event.run.id];
        putRun(projectId, event.run);
        const ended = before !== undefined && (before.status === 'running' || before.status === 'waiting') && event.run.status !== 'running' && event.run.status !== 'waiting';
        if (ended) {
          void get().load(projectId);
          void get().loadHeader(projectId, true);
          if (get().projects[projectId]?.tasks.at) {
            void get().loadTasks(projectId);
          }
        }
      }
    } else if (event.kind === 'pipeline_proposal') {
      set((state) => ({ proposals: { ...state.proposals, [event.proposal.proposalId]: { chatId, proposal: event.proposal, outcome: event.outcome } } }));
    }
  });

  return {
    projects: {},
    proposals: {},
    form: null,
    error: null,

    load: (projectId) =>
      guard(async () => {
        const path = projectPath(projectId);
        const overview = await orchestrationApi.view(path);
        patch(projectId, { overview, loaded: true });
        if (overview) {
          const runs = await sidecar('pipeline.list', { projectPath: path });
          patch(projectId, { runs: Object.fromEntries(runs.map((run) => [run.id, run])) });
          void get().loadHeader(projectId);
        }
      }),

    loadHeader: (projectId, force = false) =>
      guard(async () => {
        const path = projectPath(projectId);
        patch(projectId, { repoStatus: await orchestrationApi.repoStatus(path) });
        const current = get().projects[projectId];
        const prs = current?.overview?.manifest.prs;
        if (!prs) {
          return;
        }
        if (current.prs.loading) {
          if (force) {
            forcedPrRefresh.add(projectId);
          }
          return;
        }
        if (!force && Date.now() - current.prs.at < PR_REFRESH_MS) {
          return;
        }
        patch(projectId, { prs: { ...current.prs, loading: true } });
        try {
          const result = await orchestrationApi.jsonScript(path, prs.script, prs.args);
          patch(projectId, { prs: { items: parseBranchPrs(result.data), error: result.error, loading: false, at: Date.now() } });
        } catch (error) {
          patch(projectId, { prs: { items: {}, error: message(error), loading: false, at: Date.now() } });
        }
        if (forcedPrRefresh.delete(projectId)) {
          void get().loadHeader(projectId, true);
        }
      }),

    loadTasks: (projectId) =>
      guard(async () => {
        const current = get().projects[projectId];
        const tasks = current?.overview?.manifest.tasks;
        if (!tasks || current.tasks.loading) {
          return;
        }
        patch(projectId, { tasks: { ...current.tasks, loading: true } });
        try {
          const result = await orchestrationApi.jsonScript(projectPath(projectId), tasks.list.script, tasks.list.args);
          patch(projectId, { tasks: { items: parseTasks(result.data), error: result.error, loading: false, at: Date.now() } });
        } catch (error) {
          patch(projectId, { tasks: { items: [], error: message(error), loading: false, at: Date.now() } });
        }
      }),

    setValue: (projectId, id, value) =>
      guard(async () => {
        await orchestrationApi.setValue(projectPath(projectId), id, value);
        const overview = await orchestrationApi.view(projectPath(projectId));
        patch(projectId, { overview });
      }),

    openForm: (projectId, form) => set({ form: { projectId, form } }),
    closeForm: () => set({ form: null }),

    chooseCommand: (projectId, command) => {
      const overview = get().projects[projectId]?.overview ?? null;
      if (command.args.length > 0 || command.confirm || command.kind === 'pipeline' || (command.kind === 'script' && workRepos(overview).length > 1)) {
        get().openForm(projectId, command.kind === 'pipeline' ? { kind: 'pipeline', pipeline: command.target, repo: null, proposalId: null, given: {} } : { kind: 'command', command });
      } else {
        void get().runCommand(projectId, command, {}, null);
      }
    },

    runCommand: (projectId, command, args, repo) =>
      guard(async () => {
        const overview = get().projects[projectId]?.overview;
        if (!overview) {
          throw new Error('This project has no team plugin.');
        }
        if (command.kind === 'pipeline') {
          set({ form: { projectId, form: { kind: 'pipeline', pipeline: command.target, repo, proposalId: null, given: args } } });
          return;
        }
        if (command.kind === 'script') {
          patch(projectId, { busy: command.label });
          try {
            const result = await orchestrationApi.runCommand(projectPath(projectId), command.id, args, repo);
            patch(projectId, { output: { commandLabel: command.label, result, at: Date.now() } });
            await get().load(projectId);
          } finally {
            patch(projectId, { busy: null });
          }
          return;
        }
        await useApp.getState().send(projectId, sessionText(overview.plugin.name, command, args), [], false);
      }),

    startPipeline: (projectId, pipeline, inputs, repo, model) =>
      guard(async () => {
        const chatId = runChatId(projectId, crypto.randomUUID());
        useApp.getState().configureChat(chatId, { cwd: projectPath(projectId) });
        const run = await sidecar('pipeline.start', { projectPath: projectPath(projectId), chatId, pipeline, inputs, ...(repo ? { repo } : {}), ...(model ? { model } : {}) });
        putRun(projectId, run);
        get().openRunChat(projectId, run);
      }),

    respondProposal: (proposalId, accept, inputs, model) =>
      guard(async () => {
        const chatId = get().proposals[proposalId]?.chatId;
        const projectId = chatId ? projectOfChat(chatId) : null;
        if (!projectId) {
          throw new Error('That proposal belongs to a project that is no longer open.');
        }
        const run = await sidecar('pipeline.proposalRespond', { projectPath: projectPath(projectId), proposalId, accept, ...(inputs ? { inputs } : {}), ...(model ? { model } : {}) });
        if (run) {
          putRun(projectId, run);
        }
      }),

    answer: (projectId, runId, answer) => guard(async () => void (await sidecar('pipeline.answer', { projectPath: projectPath(projectId), runId, answer }))),

    stop: (projectId, runId) => guard(async () => void (await sidecar('pipeline.stop', { projectPath: projectPath(projectId), runId }))),

    resume: (projectId, runId, instructions) =>
      guard(async () => {
        const run = await sidecar('pipeline.resume', { projectPath: projectPath(projectId), runId, ...(instructions.trim() ? { instructions: instructions.trim() } : {}) });
        putRun(projectId, run);
      }),

    openRunChat: (projectId, run) => {
      if (run.chatId === projectId) {
        useWorkflow.getState().setView(projectId, { kind: 'main' });
        return;
      }
      if (!useApp.getState().chats[run.chatId]?.cwd) {
        useApp.getState().configureChat(run.chatId, { cwd: projectPath(projectId) });
      }
      useWorkflow.getState().setView(projectId, { kind: 'chat', chatId: run.chatId });
    },

    dismiss: (projectId, runId) =>
      guard(async () => {
        await sidecar('pipeline.dismiss', { projectPath: projectPath(projectId), runId });
        const runs = { ...(get().projects[projectId]?.runs ?? {}) };
        delete runs[runId];
        patch(projectId, { runs });
      }),

    exportReport: (run, stageId, report) => guard(async () => void (await orchestrationApi.exportReport(reportFileName(run, stageId), reportMarkdown(run, stageId, report)))),

    clearOutput: (projectId) => patch(projectId, { output: null }),
    dismissError: () => set({ error: null }),
  };
});
