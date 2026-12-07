import { randomUUID } from 'node:crypto';
import type { CanUseTool } from '@anthropic-ai/claude-agent-sdk';
import type {
  JsonScriptResult,
  MethodParams,
  OrchestrationContext,
  PipelineCatalog,
  PipelineProposal,
  RunView,
  ScriptResult,
  TimelineEvent,
} from '@cucicode/protocol';
import { PipelineEngine, type Executors, type RunState } from './engine.ts';
import { pluginEnvironment, realExecutors, runOwner } from './executors.ts';
import { catalog, insidePlugin, loadPipelines } from './pipelineDef.ts';
import { RESUME_PIPELINE_TOOL } from './pipelineTool.ts';
import { RunStore, runsRoot, StageSessions } from './runStore.ts';
import { argEnv, runJsonScript, runScript } from './scripts.ts';

export interface OrchestratorDeps {
  emit: (chatId: string, event: TimelineEvent) => void;
  canUseTool: (chatId: string, label: string, owner: string) => CanUseTool;
  /** Denies the open permission requests of an owner. */
  cancelApprovals: (owner: string) => void;
  /** Tells a chat's session what a pipeline did, with its next message, so no extra model turn is spent. */
  addChatContext: (chatId: string, text: string) => void;
  /** Asks the user in a chat, whatever its permission mode, with no way to remember the answer. */
  askUser: (chatId: string, request: { toolName: string; input: Record<string, unknown>; title: string; description: string | null }, signal: AbortSignal) => Promise<boolean>;
  log: (message: string) => void;
  root?: string;
  executors?: (context: () => OrchestrationContext) => Executors;
}

const STATUS_EARLIER_RUNS = 5;

const isPausedOnFailure = (run: RunView): boolean => run.status === 'waiting' && run.waiting?.kind === 'failed';

interface ProjectEngine {
  engine: PipelineEngine;
  context: OrchestrationContext;
}

interface Proposal {
  chatId: string;
  projectPath: string;
  proposal: PipelineProposal;
  context: OrchestrationContext;
  resolve: (text: string) => void;
}

/** Hosts one pipeline engine per project and the proposals chats make through run_pipeline. */
export class Orchestrator {
  private readonly projects = new Map<string, ProjectEngine>();
  private readonly proposals = new Map<string, Proposal>();
  private readonly root: string;
  private readonly stageSessions: StageSessions;

  constructor(private readonly deps: OrchestratorDeps) {
    this.root = deps.root ?? runsRoot();
    this.stageSessions = new StageSessions(this.root);
  }

  /** Whether a saved session is one a pipeline stage ran in, which the project's session list leaves out. */
  isStageSession(sessionId: string): boolean {
    return this.stageSessions.has(sessionId);
  }

  catalog(context: OrchestrationContext): PipelineCatalog {
    return catalog(context.pipelines);
  }

  async script(params: MethodParams<'orchestration.script'>): Promise<ScriptResult | JsonScriptResult> {
    if (!insidePlugin(params.script)) {
      throw new Error('The script must be inside the plugin.');
    }
    const env = pluginEnvironment(params.orchestration, { ...argEnv(params.args), ORCH_REPOS: JSON.stringify(params.orchestration.repos) });
    return params.json
      ? runJsonScript(params.orchestration.pluginPath, params.script, params.cwd, env)
      : runScript(params.orchestration.pluginPath, params.script, params.cwd, env);
  }

  list(projectPath: string, context: OrchestrationContext): RunView[] {
    return this.engineFor(projectPath, context).list();
  }

  start(params: MethodParams<'pipeline.start'>): RunView {
    const { engine, context } = this.withContext(params.projectPath, params.orchestration);
    const scope = params.repo ? context.repos.filter((repo) => repo === params.repo) : context.repos;
    if (scope.length === 0) {
      throw new Error('The project has no git repo to run in.');
    }
    const run = engine.start({ pipeline: params.pipeline, projectPath: params.projectPath, chatId: params.chatId, inputs: params.inputs, scope, mode: context.mode });
    return engine.view(run);
  }

  answer(params: MethodParams<'pipeline.answer'>): void {
    this.withContext(params.projectPath, params.orchestration).engine.answer(params.runId, params.answer);
  }

  stop(params: MethodParams<'pipeline.stop'>): void {
    this.withContext(params.projectPath, params.orchestration).engine.stop(params.runId);
  }

  dismiss(params: MethodParams<'pipeline.dismiss'>): void {
    this.withContext(params.projectPath, params.orchestration).engine.dismiss(params.runId);
  }

  /** Goes on with a failed or stopped run, or retries the failed stage a run is paused on; instructions go once to the next agent. */
  resume(params: MethodParams<'pipeline.resume'>): RunView {
    const { engine } = this.withContext(params.projectPath, params.orchestration);
    return this.goOn(engine, params.runId, params.instructions ?? '');
  }

  private goOn(engine: PipelineEngine, runId: string, instructions: string): RunView {
    const run = engine.find(runId);
    if (isPausedOnFailure(run)) {
      engine.retry(runId, instructions);
      return engine.find(runId);
    }
    return engine.view(engine.resume(runId, instructions));
  }

  /** The pipeline_status tool: a chat's latest run (or the one named) as text, with its earlier runs listed. */
  chatStatus(chatId: string, projectPath: string, context: OrchestrationContext, runId: string | null): string {
    const [latest, ...older] = this.chatRuns(chatId, projectPath, context, runId);
    if (!latest) {
      throw new Error(runId ? 'This chat has no such run.' : 'No pipeline has run in this chat.');
    }
    const earlier = older.slice(0, STATUS_EARLIER_RUNS).map(({ view }) => `${view.title} (run ${view.id}) ${view.status}`);
    return latest.engine.describe(latest.view.id) + (earlier.length > 0 ? `\n\nEarlier runs in this chat: ${earlier.join('; ')}` : '');
  }

  /** A chat's latest run as its model reads it, with the reports its finished stages wrote; null when no run belongs to the chat. */
  chatBrief(chatId: string, projectPath: string, context: OrchestrationContext): string | null {
    const [latest] = this.chatRuns(chatId, projectPath, context, null);
    return latest ? latest.engine.brief(latest.view.id) : null;
  }

  /** The resume_pipeline tool: asks the user first, every time, then goes on with the chat's latest run that can. */
  async chatResume(chatId: string, projectPath: string, context: OrchestrationContext, instructions: string, runId: string | null, signal: AbortSignal): Promise<string> {
    const found = this.chatRuns(chatId, projectPath, context, runId).find(({ view }) => view.status === 'failed' || view.status === 'stopped' || isPausedOnFailure(view));
    if (!found) {
      throw new Error(runId ? 'That run has neither ended nor paused on a failed stage.' : 'This chat has no failed, stopped or paused pipeline to go on with.');
    }
    const { engine, view } = found;
    const at = isPausedOnFailure(view) && view.waiting ? view.waiting.stageId : null;
    const allowed = await this.deps.askUser(
      chatId,
      {
        toolName: RESUME_PIPELINE_TOOL,
        input: { run: view.id, instructions },
        title: `${at ? `Retry ${view.title} at ${at}` : `Resume ${view.title}`}?`,
        description: instructions.trim() ? `With these instructions for the next agent: ${instructions.trim()}` : null,
      },
      signal,
    );
    if (!allowed) {
      return `The user did not resume ${view.title}. Ask what they want instead.`;
    }
    const withInstructions = instructions.trim() ? ', with your instructions' : '';
    const resumed = this.goOn(engine, view.id, instructions);
    const stage = resumed.waiting?.stageId ?? resumed.stages.find((item) => item.status === 'running' || item.status === 'pending')?.id;
    return `${at ? `Retrying ${view.title}'s ${at}` : `Resumed ${view.title}${stage ? ` at ${stage}` : ''}`}${withInstructions}. It shows in this chat; you'll hear how it ends.`;
  }

  private chatRuns(chatId: string, projectPath: string, context: OrchestrationContext, runId: string | null): { engine: PipelineEngine; view: RunView }[] {
    this.engineFor(projectPath, context);
    return [...this.projects.values()]
      .flatMap(({ engine }) => engine.chatRuns(chatId, runId).map((view) => ({ engine, view })))
      .sort((left, right) => right.view.updatedAt - left.view.updatedAt);
  }

  /** Called by a chat's run_pipeline tool; resolves once the user starts or declines the pipeline. */
  propose(chatId: string, projectPath: string, context: OrchestrationContext, pipeline: string, inputs: Record<string, string | boolean>, repo: string | null): Promise<string> {
    const known = catalog(context.pipelines).pipelines.find((item) => item.name === pipeline);
    if (!known) {
      return Promise.reject(new Error(`there is no pipeline "${pipeline}"`));
    }
    const proposal: PipelineProposal = { proposalId: randomUUID(), pipeline, inputs, repo };
    return new Promise((resolve) => {
      this.proposals.set(proposal.proposalId, { chatId, projectPath, proposal, context, resolve });
      this.emitProposal(chatId, proposal, 'pending');
    });
  }

  respondProposal(params: MethodParams<'pipeline.proposalRespond'>): RunView | null {
    const entry = this.proposals.get(params.proposalId);
    if (!entry) {
      throw new Error('That proposal is no longer open.');
    }
    this.proposals.delete(params.proposalId);
    entry.context = params.orchestration;
    entry.projectPath = params.projectPath;
    if (!params.accept) {
      this.emitProposal(entry.chatId, entry.proposal, 'declined');
      entry.resolve('The user declined the pipeline. Ask what they want instead, or make the change directly if it is small.');
      return null;
    }
    try {
      const view = this.start({
        projectPath: entry.projectPath,
        chatId: entry.chatId,
        pipeline: entry.proposal.pipeline,
        inputs: params.inputs ?? entry.proposal.inputs,
        ...(entry.proposal.repo ? { repo: entry.proposal.repo } : {}),
        orchestration: entry.context,
      });
      this.emitProposal(entry.chatId, entry.proposal, 'started');
      entry.resolve(`The user started "${view.title}". It runs beside this chat; its outcome will be added to the conversation. Do not do the same work yourself.`);
      return view;
    } catch (error) {
      this.emitProposal(entry.chatId, entry.proposal, 'declined');
      entry.resolve(`Not started: ${(error as Error).message}`);
      throw error;
    }
  }

  /** Declines every open proposal of a chat that closes. */
  cancelChat(chatId: string): void {
    for (const [id, entry] of this.proposals) {
      if (entry.chatId === chatId) {
        this.proposals.delete(id);
        this.emitProposal(entry.chatId, entry.proposal, 'declined');
        entry.resolve('The chat closed before the user decided.');
      }
    }
  }

  private emitProposal(chatId: string, proposal: PipelineProposal, outcome: 'pending' | 'started' | 'declined'): void {
    this.deps.emit(chatId, { kind: 'pipeline_proposal', id: `proposal:${proposal.proposalId}`, ts: Date.now(), category: 'system', parentToolUseId: null, proposal, outcome });
  }

  private withContext(projectPath: string, context: OrchestrationContext): ProjectEngine {
    this.engineFor(projectPath, context);
    const entry = this.projects.get(projectPath);
    if (!entry) {
      throw new Error('The project engine could not start.');
    }
    return entry;
  }

  private engineFor(projectPath: string, context: OrchestrationContext): PipelineEngine {
    let entry = this.projects.get(projectPath);
    if (!entry) {
      const store = new RunStore(this.root, projectPath);
      const current = (): OrchestrationContext => this.projects.get(projectPath)?.context ?? context;
      const executors = this.deps.executors?.(current) ?? realExecutors({ context: current, runsDir: this.root, canUseTool: this.deps.canUseTool, log: this.deps.log, onSession: (id) => this.stageSessions.add(id) });
      const engine = new PipelineEngine(
        () => executors,
        (runs) => {
          try {
            store.save(runs);
          } catch (error) {
            this.deps.log(`pipeline runs not saved: ${(error as Error).message}`);
          }
        },
        (view) => this.emitRun(view),
        (run, text) => this.ended(run, text),
        store.load(),
      );
      entry = { engine, context };
      this.projects.set(projectPath, entry);
    }
    entry.context = context;
    const { defs, problems } = loadPipelines(context.pipelines);
    for (const problem of problems) {
      this.deps.log(`pipeline problem: ${problem}`);
    }
    entry.engine.setDefs(defs);
    return entry.engine;
  }

  private emitRun(view: RunView): void {
    this.deps.emit(view.chatId, { kind: 'pipeline_run', id: `run:${view.id}`, ts: view.updatedAt, category: 'system', parentToolUseId: null, run: view });
  }

  private ended(run: RunState, text: string): void {
    this.deps.cancelApprovals(runOwner(run.id));
    this.deps.emit(run.chatId, {
      kind: 'notice',
      id: `run-ended:${run.id}:${run.updatedAt}`,
      ts: Date.now(),
      category: 'system',
      parentToolUseId: null,
      level: run.status === 'done' ? 'info' : run.status === 'stopped' ? 'warning' : 'error',
      text: text.split('\n')[0] ?? text,
    });
    this.deps.addChatContext(run.chatId, `(A pipeline ran beside this chat.) ${text}`);
  }
}
