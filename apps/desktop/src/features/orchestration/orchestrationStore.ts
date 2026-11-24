import { create } from 'zustand';
import type { PipelineProposal, RunAnswer, RunView, ScriptResult, TimelineEvent } from '@cucicode/protocol';
import { orchestrationApi, sidecar } from '../../bridge/tauri.ts';
import { chatListeners, useApp } from '../../state/store.ts';
import { projectOfChat as findProject, sessionText } from './orchestrationLogic.ts';
import type { ArgValues, OrchestrationOverview, PluginCommand } from './types.ts';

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
  | { kind: 'pipeline'; pipeline: string; repo: string | null; proposalId: string | null; given: ArgValues };

interface ProjectOrchestration {
  overview: OrchestrationOverview | null;
  loaded: boolean;
  runs: Record<string, RunView>;
  output: ScriptOutput | null;
  busy: string | null;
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
  startPipeline: (projectId: string, pipeline: string, inputs: ArgValues, repo: string | null) => Promise<void>;
  respondProposal: (proposalId: string, accept: boolean, inputs?: ArgValues) => Promise<void>;
  answer: (projectId: string, runId: string, answer: RunAnswer) => Promise<void>;
  stop: (projectId: string, runId: string) => Promise<void>;
  dismiss: (projectId: string, runId: string) => Promise<void>;
  clearOutput: (projectId: string) => void;
  dismissError: () => void;
}

const empty = (): ProjectOrchestration => ({ overview: null, loaded: false, runs: {}, output: null, busy: null });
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
        putRun(projectId, event.run);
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

    startPipeline: (projectId, pipeline, inputs, repo) =>
      guard(async () => {
        const run = await sidecar('pipeline.start', { projectPath: projectPath(projectId), chatId: projectId, pipeline, inputs, ...(repo ? { repo } : {}) });
        putRun(projectId, run);
      }),

    respondProposal: (proposalId, accept, inputs) =>
      guard(async () => {
        const chatId = get().proposals[proposalId]?.chatId;
        const projectId = chatId ? projectOfChat(chatId) : null;
        if (!projectId) {
          throw new Error('That proposal belongs to a project that is no longer open.');
        }
        const run = await sidecar('pipeline.proposalRespond', { projectPath: projectPath(projectId), proposalId, accept, ...(inputs ? { inputs } : {}) });
        if (run) {
          putRun(projectId, run);
        }
      }),

    answer: (projectId, runId, answer) => guard(async () => void (await sidecar('pipeline.answer', { projectPath: projectPath(projectId), runId, answer }))),

    stop: (projectId, runId) => guard(async () => void (await sidecar('pipeline.stop', { projectPath: projectPath(projectId), runId }))),

    dismiss: (projectId, runId) =>
      guard(async () => {
        await sidecar('pipeline.dismiss', { projectPath: projectPath(projectId), runId });
        const runs = { ...(get().projects[projectId]?.runs ?? {}) };
        delete runs[runId];
        patch(projectId, { runs });
      }),

    clearOutput: (projectId) => patch(projectId, { output: null }),
    dismissError: () => set({ error: null }),
  };
});
