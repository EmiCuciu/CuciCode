import { randomUUID } from 'node:crypto';
import { isAbsolute, join, relative, resolve } from 'node:path';
import type { DiffExcerpt, ReviewDraft, RunAnswer, RunStatus, RunView, RunWaiting, StageStatus } from '@cucicode/protocol';
import { diffExcerpt } from './diffExcerpt.ts';
import type { AgentStage, FieldType, PipelineDef, Stage } from './pipelineDef.ts';
import { fill, fillArgs, lookup, truthy, type TemplateComponent, type TemplateScope } from './template.ts';

export interface BranchFlow {
  base: string;
  protected: string[];
  hotfixBase: string | null;
  naming: { ticket?: string; no_ticket?: string } | null;
}

export interface RepoInfo {
  path: string;
  name: string;
  components: TemplateComponent[];
  branches: BranchFlow | null;
  sections: string[];
}

export interface Component extends TemplateComponent {
  repo: string;
}

export interface AgentRequest {
  runId: string;
  chatId: string;
  stageId: string;
  agent: string | null;
  prompt: string;
  cwd: string;
  additional: string[];
  readOnly: boolean;
  schema: Record<string, unknown> | null;
  /** The model for an agent that inherits the session's; null: the agent's or the account's default. */
  model: string | null;
  /** An earlier session of this stage's agent to continue instead of starting cold. */
  resume: string | null;
  signal: AbortSignal;
  /** Told each tool call the agent makes, as a short line ("Read src/a.ts"), for the stage's live activity. */
  activity?: (line: string) => void;
}

export interface AgentOutcome {
  ok: boolean;
  report: string;
  result: Record<string, unknown> | null;
  sessionId?: string | null;
  turns?: number;
  cost?: number;
}

export interface ScriptOutcome {
  output: string;
  exitCode: number | null;
  /** The whole standard output when `output` was clipped for showing. */
  stdout?: string;
}

/** Everything the engine does outside itself, so tests need no git, processes or sessions. */
export interface Executors {
  readonly pluginName: string;
  /** Where review worktrees for pull requests may live, besides the project's repos. */
  readonly tempDir: string;
  repos(scope: string[]): Promise<RepoInfo[]>;
  script(request: { repo: string; script: string; args: Record<string, string>; env?: Record<string, string>; signal?: AbortSignal }): Promise<ScriptOutcome>;
  agent(request: AgentRequest): Promise<AgentOutcome>;
  /** `strict`: fail when `from` exists neither on origin nor locally. */
  ensureBranch(repo: string, name: string, from: string | null, strict: boolean): Promise<void>;
  changedFiles(repo: string, base: string | null): Promise<string[]>;
  /** One file's change against the base; empty when it can't say. */
  fileDiff(repo: string, base: string, file: string): Promise<string>;
  exists(path: string): boolean;
  writeSummary(runId: string, repo: string, text: string): string;
  writeFile(runId: string, name: string, text: string): string;
}

interface StageState {
  status: StageStatus;
  report: string;
  result: Record<string, unknown> | null;
  note: string | null;
  items: { key: string; status: StageStatus }[];
  approved?: boolean;
  confirmed?: boolean;
  answers?: Record<string, string>;
  ms?: number;
  turns?: number;
  cost?: number;
  /** Each component's agent session in this stage, so a fix round or a retry can continue it. */
  sessions?: Record<string, string>;
}

export interface RunState {
  id: string;
  pipeline: string;
  title: string;
  projectPath: string;
  chatId: string;
  inputs: Record<string, string | boolean>;
  scope: string[];
  mode: string;
  status: RunStatus;
  index: number;
  stages: Record<string, StageState>;
  branch: { name: string; hotfix: boolean; from?: string | null } | null;
  branched: string[];
  /** The pipeline as it was when the run started or resumed; missing on runs saved before it was kept. */
  def?: PipelineDef;
  waiting: RunWaiting | null;
  error: string | null;
  /** Instructions from the chat for the next agent stage or fix round; cleared once used. */
  steer?: string | null;
  /** Missing on runs saved before it was kept. */
  endedAt?: number | null;
  createdAt: number;
  updatedAt: number;
}

export interface StartRequest {
  pipeline: string;
  projectPath: string;
  chatId: string;
  inputs: Record<string, string | boolean>;
  scope: string[];
  mode: string;
}

type Outcome = 'next' | 'wait';

const REPORT_MAX = 6000;
export const AGENT_REPORT_MAX = 200_000;
const VIEW_REPORT_MAX = 3000;
const STATUS_REPORT_MAX = 4000;
const STATUS_INPUT_MAX = 200;
export const MAX_EXCERPTS = 80;
const SCRIPT_UNAVAILABLE_EXIT = 3;
const MINUTE_MS = 60_000;
const SUMMARY_POINTS_MAX = 5;
const SUMMARY_POINT_MAX = 180;
const SUMMARY_SKIPPED_STAGES = ['commit', 'pr', 'merge', 'refresh'];
const LINK = /^https?:\/\//;
const LINK_TRAILING = /[)>\].,;]+$/;

/** The last link in the run's inputs that names `ticket`, such as the tracker URL a picked ticket fills in. */
function ticketLink(run: RunState, ticket: string): string | null {
  const wanted = ticket.toLowerCase();
  const links = Object.values(run.inputs)
    .flatMap((value) => String(value ?? '').split(/\s+/))
    .filter((word) => LINK.test(word))
    .map((word) => word.replace(LINK_TRAILING, ''))
    .filter((link) => link.toLowerCase().includes(wanted));
  return links.at(-1) ?? null;
}

/** The first sentence of a report's first line of text, on one line and clipped. */
function firstSentence(report: string): string {
  const line =
    report
      .split('\n')
      .map((text) => text.trim().replace(/^[#\-*> ]+/, '').trim())
      .find((text) => text !== '') ?? '';
  const end = line.indexOf('. ');
  const sentence = end >= 0 ? line.slice(0, end + 1) : line;
  return sentence.length > SUMMARY_POINT_MAX ? `${sentence.slice(0, SUMMARY_POINT_MAX).trimEnd()}…` : sentence;
}
export const ACTIVITY_EMIT_MS = 1000;
const clip = (text: string, max = REPORT_MAX): string => (text.length > max ? `${text.slice(0, max)}\n…` : text);
const tail = (text: string, max = 3000): string => (text.length > max ? `…\n${text.slice(-max)}` : text);
const folderPrefix = (path: string): string => (path === '.' || !path ? '' : `${path.replace(/\/+$/, '')}/`);
const inFolder = (cwd: string, path: string): string => join(cwd, path === '.' ? '' : path);
const blankStage = (): StageState => ({ status: 'pending', report: '', result: null, note: null, items: [] });
const duration = (ms: number): string => (ms >= MINUTE_MS ? `${Math.round(ms / MINUTE_MS)} min` : `${Math.round(ms / 1000)} s`);

/** The JSON schema a stage's `result` asks the agent to return; a component list may hold only the run's component ids. */
export function resultSchema(spec: Record<string, FieldType>, componentIds: string[] = []): Record<string, unknown> {
  const component = { type: 'string', description: 'a component id from .claude/repo.json', ...(componentIds.length > 0 ? { enum: componentIds } : {}) };
  const properties: Record<string, unknown> = {};
  for (const [key, type] of Object.entries(spec)) {
    if (type === 'string') {
      properties[key] = { type: 'string' };
    } else if (type === 'boolean') {
      properties[key] = { type: 'boolean' };
    } else if ('array' in type) {
      properties[key] = { type: 'array', items: component };
    } else {
      properties[key] = { type: 'string', enum: type.enum };
    }
  }
  return { type: 'object', properties, required: Object.keys(spec), additionalProperties: false };
}

/** Component ids a result names that the run's repo.json files don't list. */
export function unknownComponents(result: Record<string, unknown>, spec: Record<string, FieldType>, componentIds: string[]): string[] {
  const out: string[] = [];
  for (const [key, type] of Object.entries(spec)) {
    if (typeof type === 'object' && 'array' in type) {
      const value = result[key];
      for (const id of Array.isArray(value) ? value.map(String) : []) {
        if (!componentIds.includes(id)) {
          out.push(id);
        }
      }
    }
  }
  return out;
}

export const REVIEW_SCHEMA: Record<string, unknown> = {
  type: 'object',
  properties: {
    blocking: { type: 'boolean' },
    findings: { type: 'string', description: 'Your findings, briefly, as markdown.' },
    comments: {
      type: 'array',
      description: 'Each finding tied to a place in the code, as a reviewer would leave it on the PR.',
      items: {
        type: 'object',
        properties: {
          file: { type: 'string', description: 'Path from the repository root.' },
          line: { type: 'integer', description: 'Line in the changed version of the file; 0 for the file as a whole.' },
          text: { type: 'string' },
          blocking: { type: 'boolean' },
        },
        required: ['file', 'line', 'text', 'blocking'],
        additionalProperties: false,
      },
    },
  },
  required: ['blocking', 'findings', 'comments'],
  additionalProperties: false,
};

export interface ReviewComment {
  id: string;
  repo: string;
  pr: string | null;
  file: string;
  line: number;
  text: string;
  blocking: boolean;
  reviewer: string;
  excerpt?: DiffExcerpt | null;
  /** The file's diff, when a script gives it instead of an excerpt. */
  diff?: string;
  /** false: the line is not in the diff, so it goes on the file. */
  inline?: boolean;
}

interface ReviewTarget {
  repo: string;
  dir: string;
  base: string;
  label: string;
  context: string;
  pr: string | null;
}

function reviewTargets(value: unknown): ReviewTarget[] {
  if (!Array.isArray(value)) {
    return [];
  }
  return value
    .filter((target): target is Record<string, unknown> => target !== null && typeof target === 'object')
    .map((target) => ({
      repo: String(target.repo ?? ''),
      dir: String(target.dir ?? ''),
      base: String(target.base ?? ''),
      label: String(target.label ?? target.pr ?? ''),
      context: String(target.context ?? ''),
      pr: target.pr === undefined || target.pr === null ? null : String(target.pr),
    }))
    .filter((target) => target.repo && target.dir && target.base);
}

/** A reviewer's path from the repo root: reviewers run in the component's folder, so `src/a.ts` may be `web/src/a.ts`. */
function repoPath(file: string, componentPath: string, changed: string[] | undefined): string {
  const path = file.replace(/\\/g, '/').replace(/^\.\//, '');
  const prefix = folderPrefix(componentPath);
  if (!path || !prefix || path.startsWith(prefix) || !changed) {
    return path;
  }
  return changed.includes(prefix + path) ? prefix + path : path;
}

/** A comment as its card shows it. */
export function draft(comment: ReviewComment): ReviewDraft {
  const line = Number(comment.line) || 0;
  return {
    id: String(comment.id ?? ''),
    repoName: String(comment.repo ?? '').split(/[\\/]/).pop() ?? '',
    pr: comment.pr ?? null,
    file: String(comment.file ?? ''),
    line,
    text: String(comment.text ?? ''),
    blocking: comment.blocking === true,
    reviewer: String(comment.reviewer ?? ''),
    excerpt: comment.excerpt ?? (typeof comment.diff === 'string' ? diffExcerpt(comment.diff, line) : null),
  };
}

const within = (folder: string, root: string): boolean => {
  const path = relative(resolve(root), resolve(folder));
  return path === '' || (!path.startsWith('..') && !isAbsolute(path));
};

/** A review target must belong to one of the run's repos and live in that repo or the temporary folder. */
export function allowedTarget(target: { repo: string; dir: string }, scope: string[], tempDir: string): boolean {
  const repo = scope.find((item) => resolve(item) === resolve(target.repo));
  return repo !== undefined && (within(target.dir, repo) || within(target.dir, tempDir));
}

/**
 * `feature/NEX-{ticket}-{slug}` with NEX-142 giving feature/NEX-142-slug; `chore/{slug}` without a ticket. `{ticket}` is
 * the number, so a key written before it is the ticket's own (WEB-12 gives feature/WEB-12-slug); `{key}` is the whole id.
 */
export function branchName(ticket: string | null, words: string, naming?: { ticket?: string; no_ticket?: string } | null): string {
  const slug =
    words
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .split('-')
      .slice(0, 6)
      .join('-') || 'change';
  const match = ticket?.trim().toUpperCase().match(/^(?:([A-Z][A-Z0-9]*)-)?(\d+)$/) ?? ticket?.match(/()(\d+)\s*$/);
  if (match) {
    const key = match[1];
    const number = match[2] ?? '';
    const id = key ? `${key}-${number}` : number;
    return (naming?.ticket ?? 'feature/NEX-{ticket}-{slug}')
      .replace('{key}', id)
      .replace(/[A-Z][A-Z0-9]*-\{ticket\}/, (written) => (key ? id : written))
      .replace('{ticket}', number)
      .replace('{slug}', slug);
  }
  return (naming?.no_ticket ?? 'chore/{slug}').replace('{slug}', slug);
}

function parseJsonObject(output: string): Record<string, unknown> | null {
  const trimmed = output.trim();
  if (!trimmed.startsWith('{')) {
    return null;
  }
  try {
    const value: unknown = JSON.parse(trimmed);
    return value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/** A script's result: its whole output when that is one JSON object, else a JSON object on its last line, which is then not shown. */
export function scriptResult(output: string): { text: string; result: Record<string, unknown> | null } {
  const whole = parseJsonObject(output);
  if (whole) {
    return { text: output, result: whole };
  }
  const lines = output.trimEnd().split('\n');
  const last = lines.length > 1 ? parseJsonObject(lines.at(-1) ?? '') : null;
  return last ? { text: lines.slice(0, -1).join('\n'), result: last } : { text: output, result: null };
}

const TICKET_ID = /^[A-Za-z][A-Za-z0-9]*-\d+$/;

/** The name a run's own chat gets: its ticket and the pipeline title, or just the title. */
export function chatTitle(title: string, inputs: Record<string, string | boolean>): string {
  const named = typeof inputs.ticket === 'string' ? inputs.ticket.trim() : '';
  const values = Object.values(inputs).filter((value): value is string => typeof value === 'string').map((value) => value.trim());
  const ticket = named || values.find((value) => TICKET_ID.test(value));
  return ticket ? `${ticket} · ${title}` : title;
}

/** The structured result an agent wrote into its text instead of returning it: the last JSON object with every field asked for. */
export function resultInText(text: string, keys: string[]): Record<string, unknown> | null {
  const blocks = [...text.matchAll(/```(?:json)?\s*\n([\s\S]*?)\n```/g)].map((match) => match[1] ?? '');
  const last = text.lastIndexOf('\n{');
  if (last >= 0) {
    blocks.push(text.slice(last + 1));
  }
  for (const block of blocks.reverse()) {
    const value = parseJsonObject(block);
    if (value && keys.every((key) => key in value)) {
      return value;
    }
  }
  return null;
}

/**
 * Runs a plugin pipeline's stages in plain code, with no model between steps: agent stages are short
 * SDK sessions, scripts are processes. State is saved after every change, so a run survives a restart.
 */
export class PipelineEngine {
  private readonly runs = new Map<string, RunState>();
  private defs = new Map<string, PipelineDef>();
  private readonly active = new Set<string>();
  private readonly branching = new Map<string, Promise<void>>();
  private readonly onBranch = new Set<string>();
  private readonly controllers = new Map<string, AbortController>();
  /** Per repo, the latest branch switch queued on it: switches go one at a time, whichever run asks. */
  private readonly repoSwitches = new Map<string, Promise<void>>();
  /** Per run and stage, what its agents do now and how many tool calls they made: shown live, never saved. */
  private readonly live = new Map<string, Map<string, { lines: Map<string, string>; steps: number }>>();
  private readonly liveTimers = new Map<string, ReturnType<typeof setTimeout>>();

  constructor(
    private readonly executors: () => Executors,
    private readonly save: (runs: RunState[]) => void,
    private readonly emit: (view: RunView) => void,
    private readonly ended: (run: RunState, text: string) => void,
    saved: RunState[] = [],
  ) {
    for (const run of saved) {
      if (run.status === 'running') {
        const stage = Object.entries(run.stages).find(([, state]) => state.status === 'running')?.[0];
        run.status = 'waiting';
        run.waiting = { kind: 'failed', stageId: stage ?? '', text: 'CuciCode closed while this ran. Run the stage again?' };
        if (stage) {
          const state = run.stages[stage];
          if (state) {
            state.status = 'waiting';
          }
        }
      }
      this.runs.set(run.id, run);
    }
  }

  private get x(): Executors {
    return this.executors();
  }

  setDefs(defs: PipelineDef[]): void {
    this.defs = new Map(defs.map((def) => [def.name, def]));
  }

  list(): RunView[] {
    return [...this.runs.values()].sort((left, right) => right.createdAt - left.createdAt).map((run) => this.view(run));
  }

  find(runId: string): RunView {
    return this.view(this.get(runId));
  }

  /** A chat's runs, latest first; with an id, only that one. */
  chatRuns(chatId: string, runId: string | null = null): RunView[] {
    return this.list()
      .filter((run) => run.chatId === chatId && (!runId || run.id === runId))
      .sort((left, right) => right.updatedAt - left.updatedAt);
  }

  busyRepos(): Map<string, string> {
    const busy = new Map<string, string>();
    for (const run of this.runs.values()) {
      if (run.status === 'running' || run.status === 'waiting') {
        for (const repo of run.scope) {
          busy.set(repo, run.title);
        }
      }
    }
    return busy;
  }

  start(request: StartRequest): RunState {
    const def = this.defs.get(request.pipeline);
    if (!def) {
      throw new Error(`The plugin has no pipeline "${request.pipeline}".`);
    }
    for (const input of def.inputs) {
      if (input.required && String(request.inputs[input.name] ?? '').trim() === '') {
        throw new Error(`${def.title} needs ${input.label}.`);
      }
    }
    this.refuseBusy(request.scope, 'is still running');
    const now = Date.now();
    const run: RunState = {
      id: randomUUID(),
      pipeline: def.name,
      title: def.title,
      projectPath: request.projectPath,
      chatId: request.chatId,
      inputs: Object.fromEntries(def.inputs.map((input) => [input.name, request.inputs[input.name] ?? input.default])),
      scope: request.scope,
      mode: request.mode,
      status: 'running',
      index: 0,
      stages: Object.fromEntries(def.stages.map((stage) => [stage.id, blankStage()])),
      branch: null,
      branched: [],
      def,
      waiting: null,
      error: null,
      endedAt: null,
      createdAt: now,
      updatedAt: now,
    };
    this.runs.set(run.id, run);
    this.changed(run);
    void this.loop(run);
    return run;
  }

  private refuseBusy(scope: string[], verb: string): void {
    const busy = this.busyRepos();
    const clash = scope.find((repo) => busy.has(repo));
    if (clash) {
      throw new Error(`"${busy.get(clash)}" ${verb} in ${clash.split(/[\\/]/).pop()}. Finish or stop it first.`);
    }
  }

  answer(runId: string, answer: RunAnswer): void {
    const run = this.get(runId);
    const waiting = run.waiting;
    if (!waiting || waiting.kind !== answer.kind) {
      throw new Error('The run is not waiting for that.');
    }
    const state = run.stages[waiting.stageId];
    run.waiting = null;
    if (answer.kind === 'gate' && !answer.approve) {
      this.finish(run, 'stopped', `${run.title} stopped: you didn't approve ${waiting.stageId}.`);
      return;
    }
    const declined = (answer.kind === 'confirm' && !answer.yes) || (answer.kind === 'edit' && !answer.comments?.length);
    if (declined) {
      const skippable = (waiting.kind === 'confirm' || waiting.kind === 'edit') && waiting.skippable;
      if (!skippable || !state) {
        this.finish(run, 'stopped', `${run.title} stopped before ${waiting.stageId}.`);
        return;
      }
      state.status = 'skipped';
      state.note = answer.kind === 'edit' ? 'skipped: nothing sent' : 'skipped: you said no';
    } else if (answer.kind === 'edit' && answer.comments) {
      this.keepEdits(run, waiting.stageId, answer.comments);
    }
    if (answer.kind === 'failed' && answer.action === 'stop') {
      this.finish(run, 'stopped', `${run.title} stopped at ${waiting.stageId}.`);
      return;
    }
    if (state && !declined) {
      this.applyAnswer(state, answer);
    }
    run.status = 'running';
    this.changed(run);
    void this.loop(run);
  }

  private applyAnswer(state: StageState, answer: RunAnswer): void {
    if (answer.kind === 'gate') {
      state.approved = true;
    }
    if (answer.kind === 'confirm' || answer.kind === 'edit') {
      state.confirmed = true;
    }
    if (answer.kind === 'ask') {
      state.answers = answer.values;
    }
    if (answer.kind === 'failed') {
      state.status = answer.action === 'skip' ? 'skipped' : 'pending';
    }
    if (state.status === 'waiting') {
      state.status = answer.kind === 'gate' ? 'done' : 'pending';
    }
  }

  /**
   * Picks a failed or stopped run up again at the stage it ended on; finished stages are not repeated, and stages the
   * plugin added since are run when reached. `instructions` go once to the next agent stage or fix round.
   */
  resume(runId: string, instructions = ''): RunState {
    const run = this.get(runId);
    if (run.status !== 'failed' && run.status !== 'stopped') {
      throw new Error(`${run.title} is ${run.status}; only a failed or stopped run can be resumed.`);
    }
    const def = this.defs.get(run.pipeline);
    if (!def) {
      throw new Error(`The plugin no longer has the pipeline "${run.pipeline}".`);
    }
    const ran = run.def ?? def;
    this.refuseBusy(run.scope, 'is running');
    for (const stage of def.stages) {
      run.stages[stage.id] ??= blankStage();
    }
    const endedOn = ran.stages[run.index]?.id;
    const at = def.stages.findIndex((stage) => {
      const status = run.stages[stage.id]?.status;
      return stage.id === endedOn ? status !== 'done' : status !== 'done' && status !== 'skipped';
    });
    run.index = at < 0 ? def.stages.length : at;
    run.def = def;
    const state = at < 0 ? undefined : run.stages[def.stages[at]?.id ?? ''];
    if (state) {
      Object.assign(state, { status: 'pending', note: null, items: [], confirmed: undefined });
    }
    if (instructions.trim()) {
      run.steer = instructions.trim();
    }
    this.forgetBranchChecks(run);
    run.status = 'running';
    run.waiting = null;
    run.error = null;
    run.endedAt = null;
    this.changed(run);
    void this.loop(run);
    return run;
  }

  /** Runs the stage a run is paused on (it failed) again, with instructions for its agents. */
  retry(runId: string, instructions = ''): void {
    const run = this.get(runId);
    if (run.waiting?.kind !== 'failed') {
      throw new Error(`${run.title} isn't paused on a failed stage.`);
    }
    if (instructions.trim()) {
      run.steer = instructions.trim();
    }
    this.forgetBranchChecks(run);
    this.answer(runId, { kind: 'failed', action: 'retry' });
  }

  /** The run as text for the chat's agent: each stage, what it waits for, and why a stage failed. */
  describe(runId: string): string {
    const run = this.get(runId);
    const view = this.view(run);
    const out = [`${run.title} (run ${run.id}): ${view.status}${run.branch ? `, on branch ${run.branch.name}` : ''}.`];
    const inputs = Object.entries(run.inputs).filter(([, value]) => value !== '' && value !== undefined);
    if (inputs.length > 0) {
      out.push(`Inputs: ${inputs.map(([key, value]) => `${key}=${clip(String(value), STATUS_INPUT_MAX)}`).join('; ')}`);
    }
    out.push('Stages:');
    for (const stage of view.stages) {
      const items = stage.items.length > 1 ? ` [${stage.items.map((item) => `${item.key} ${item.status}`).join(', ')}]` : '';
      const time = stage.ms ? ` (${duration(stage.ms)}${stage.turns ? `, ${stage.turns} turns` : ''})` : '';
      out.push(`- ${stage.id}: ${stage.status}${time}${items}${stage.note ? `\n  note: ${stage.note.replace(/\n/g, '\n  ')}` : ''}`);
    }
    const waiting = run.waiting;
    if (waiting?.kind === 'failed') {
      out.push(`Paused: ${waiting.text}\nIt waits for Retry, Skip or Stop on its card, or resume_pipeline with instructions.`);
    } else if (waiting?.kind === 'gate') {
      out.push(`Waiting for the user to approve ${waiting.stageId} on its card.`);
    } else if (waiting) {
      out.push(`Waiting for the user's answer on ${waiting.stageId}, on its card.`);
    }
    if (run.error) {
      out.push(`Error: ${run.error}`);
    }
    if (run.steer) {
      out.push(`Instructions waiting for the next agent: ${run.steer}`);
    }
    for (const stage of view.stages) {
      const report = run.stages[stage.id]?.report.trim();
      if (report && (stage.status === 'failed' || (waiting?.kind === 'failed' && waiting.stageId === stage.id))) {
        out.push(`${stage.id}'s report:\n${tail(report, STATUS_REPORT_MAX)}`);
      }
    }
    return out.join('\n');
  }

  /** The run as `describe` gives it, followed by the reports of the stages that finished, so a chat about the run knows what its agents did. */
  brief(runId: string): string {
    const run = this.get(runId);
    const reports = this.view(run)
      .stages.filter((stage) => stage.status === 'done')
      .map((stage) => ({ id: stage.id, report: run.stages[stage.id]?.report.trim() ?? '' }))
      .filter(({ report }) => report !== '')
      .map(({ id, report }) => `${id}'s report:\n${tail(report, STATUS_REPORT_MAX)}`);
    return [this.describe(runId), ...reports].join('\n');
  }

  stop(runId: string): void {
    const run = this.get(runId);
    if (run.status === 'running' || run.status === 'waiting') {
      this.finish(run, 'stopped', `${run.title} stopped.`);
    }
  }

  /** Forgets a run that has ended. */
  dismiss(runId: string): void {
    const run = this.get(runId);
    if (run.status === 'running' || run.status === 'waiting') {
      throw new Error('Stop the run before removing it.');
    }
    this.runs.delete(runId);
    this.save([...this.runs.values()]);
  }

  private get(id: string): RunState {
    const run = this.runs.get(id);
    if (!run) {
      throw new Error('No such run.');
    }
    return run;
  }

  /** The run's own pipeline; a run saved before runs kept theirs takes the current one, at its first unfinished stage. */
  private defOf(run: RunState): PipelineDef | undefined {
    if (run.def) {
      return run.def;
    }
    const def = this.defs.get(run.pipeline);
    if (!def) {
      return undefined;
    }
    for (const stage of def.stages) {
      run.stages[stage.id] ??= blankStage();
    }
    const at = def.stages.findIndex((stage) => run.stages[stage.id]?.status !== 'done' && run.stages[stage.id]?.status !== 'skipped');
    run.index = at < 0 ? def.stages.length : at;
    run.def = def;
    return def;
  }

  private async loop(run: RunState): Promise<void> {
    if (this.active.has(run.id)) {
      return;
    }
    this.active.add(run.id);
    try {
      const def = this.defOf(run);
      if (!def) {
        this.finish(run, 'failed', `The plugin no longer has the pipeline "${run.pipeline}".`);
        return;
      }
      while (run.status === 'running' && run.index < def.stages.length) {
        const stage = def.stages[run.index];
        const state = stage ? run.stages[stage.id] : undefined;
        if (!stage || !state || state.status === 'done' || state.status === 'skipped') {
          run.index += 1;
          continue;
        }
        const outcome = await this.timedStage(run, def, stage, state);
        if (run.status !== 'running' || outcome === 'wait') {
          return;
        }
        run.index += 1;
        this.changed(run);
      }
      if (run.status === 'running') {
        this.finish(run, 'done', this.doneText(run, def));
      }
    } catch (error) {
      this.finish(run, 'failed', `${run.title} failed: ${(error as Error).message}`);
    } finally {
      this.active.delete(run.id);
    }
  }

  /** Runs a stage and adds its running time; an error around it (a git switch, a missing component) pauses it like a failure. */
  private async timedStage(run: RunState, def: PipelineDef, stage: Stage, state: StageState): Promise<Outcome> {
    const started = Date.now();
    try {
      return await this.runStage(run, def, stage, state);
    } catch (error) {
      if (run.status !== 'running') {
        return 'wait';
      }
      for (const item of state.items) {
        if (item.status === 'running') {
          item.status = 'failed';
        }
      }
      state.note = (error as Error).message;
      return this.wait(run, state, { kind: 'failed', stageId: stage.id, text: `${stage.id}: ${(error as Error).message}` });
    } finally {
      state.ms = (state.ms ?? 0) + (Date.now() - started);
      this.live.get(run.id)?.delete(stage.id);
    }
  }

  private async conditionsSkip(run: RunState, stage: Stage, repos: RepoInfo[], scope: TemplateScope): Promise<string | null> {
    if (stage.runIf && !truthy(scope, stage.runIf)) {
      return `skipped: ${stage.runIf} is not true`;
    }
    if (stage.skipIfSet && repos.every((repo) => repo.sections.includes(stage.skipIfSet ?? ''))) {
      return `skipped: ${stage.skipIfSet} is already set`;
    }
    if (stage.runIfScript) {
      for (const repo of repos) {
        const result = await this.x.script({ repo: repo.path, script: stage.runIfScript, args: {}, env: this.env(run), signal: this.signal(run) });
        if (result.output.trim() === 'true') {
          return null;
        }
      }
      return 'skipped: not needed';
    }
    return null;
  }

  private confirmWait(run: RunState, stage: Stage, scope: TemplateScope): RunWaiting | null {
    const confirm = stage.confirm;
    if (!confirm) {
      return null;
    }
    const shown = confirm.show ? run.stages[confirm.show]?.report : '';
    const common = { stageId: stage.id, text: confirm.text, ...(shown ? { report: shown } : {}), ...(confirm.skippable ? { skippable: true } : {}) };
    if (!confirm.edit) {
      return { kind: 'confirm', ...common, ...(confirm.again ? { again: confirm.again } : {}) };
    }
    const list = lookup(scope, confirm.edit);
    if (!Array.isArray(list)) {
      throw new Error(`${confirm.edit} is missing: the stage before didn't return it.`);
    }
    return { kind: 'edit', ...common, comments: list.map((comment) => draft(comment as ReviewComment)), ...(confirm.purpose === 'fix' ? { purpose: 'fix' as const } : {}) };
  }

  private async runStage(run: RunState, def: PipelineDef, stage: Stage, state: StageState): Promise<Outcome> {
    const repos = await this.x.repos(run.scope);
    const scope = this.scope(run, def);
    const skipNote = await this.conditionsSkip(run, stage, repos, scope);
    if (skipNote) {
      return this.skip(run, state, skipNote);
    }
    if (stage.confirm && !state.confirmed && stage.confirm.unlessMode !== run.mode) {
      const waiting = this.confirmWait(run, stage, scope);
      if (waiting) {
        return this.wait(run, state, waiting);
      }
    }
    state.status = 'running';
    state.note = null;
    this.changed(run);

    let ok: boolean;
    switch (stage.kind) {
      case 'branch':
        ok = this.branchStage(run, stage, state, repos, scope);
        break;
      case 'ask':
        if (!state.answers) {
          return this.wait(run, state, { kind: 'ask', stageId: stage.id, title: stage.title, fields: this.prefilledFields(stage, scope) });
        }
        state.result = state.answers;
        state.report = Object.entries(state.answers).map(([key, value]) => `${key}: ${value}`).join('\n');
        ok = true;
        break;
      case 'script':
        ok = await this.scriptStage(run, def, stage, state, repos);
        break;
      case 'review':
        ok = await this.reviewStage(run, def, stage, state, repos);
        break;
      default:
        ok = await this.agentStage(run, def, stage, state, repos);
        break;
    }
    if (run.status !== 'running') {
      return 'wait';
    }
    if (!ok) {
      return this.wait(run, state, { kind: 'failed', stageId: stage.id, text: state.note ?? `${stage.id} failed.` });
    }
    if (stage.gate && !state.approved) {
      return this.wait(run, state, { kind: 'gate', stageId: stage.id, report: state.report });
    }
    state.status = 'done';
    return 'next';
  }

  private prefilledFields(stage: Extract<Stage, { kind: 'ask' }>, scope: TemplateScope): Extract<RunWaiting, { kind: 'ask' }>['fields'] {
    const prefill = stage.prefill ? lookup(scope, stage.prefill) : null;
    const values = (prefill && typeof prefill === 'object' ? prefill : {}) as Record<string, unknown>;
    const asText = (value: unknown): string => {
      if (Array.isArray(value)) {
        return value.join(',');
      }
      if (value && typeof value === 'object') {
        return Object.entries(value).map(([key, item]) => `${key}=${String(item)}`).join(',');
      }
      return value === undefined || value === null ? '' : String(value);
    };
    return stage.fields.map((field) => ({ ...field, value: asText(values[field.name]) }));
  }

  private branchStage(run: RunState, stage: Extract<Stage, { kind: 'branch' }>, state: StageState, repos: RepoInfo[], scope: TemplateScope): boolean {
    const hotfix = stage.hotfix ? ['true', 'yes'].includes(fill(stage.hotfix, scope).toLowerCase()) : false;
    let name: string;
    if (stage.name) {
      name = fill(stage.name, scope);
    } else {
      const ticket = stage.ticket ? fill(stage.ticket, scope) : '';
      const words = String(run.inputs.requirement ?? run.inputs.bug ?? run.inputs.title ?? (ticket || run.title));
      name = branchName(ticket || null, words, repos[0]?.branches?.naming);
    }
    if (!name.trim()) {
      throw new Error(`no branch name: ${stage.name ?? 'the ticket'} is empty.`);
    }
    const from = stage.from ? fill(stage.from, scope).trim() || null : null;
    run.branch = { name, hotfix, from };
    state.report = `Branch ${name}${hotfix ? ' (hotfix)' : ''}, created ${from ? `from ${from} ` : ''}in each repo the run works in.`;
    state.note = name;
    return true;
  }

  private forgetBranchChecks(run: RunState): void {
    for (const repo of run.scope) {
      this.onBranch.delete(`${run.id}\n${repo}`);
    }
  }

  /** Switches a repo to the run's branch once per pickup, even when parallel agents of one stage reach it together. */
  private touch(run: RunState, repo: RepoInfo): Promise<void> {
    const branch = run.branch;
    const key = `${run.id}\n${repo.path}`;
    if (!branch || this.onBranch.has(key)) {
      return Promise.resolve();
    }
    let pending = this.branching.get(key);
    if (!pending) {
      const from = branch.from || (branch.hotfix ? (repo.branches?.hotfixBase ?? repo.branches?.base ?? null) : (repo.branches?.base ?? null));
      pending = this.oneSwitchAtATime(repo.path, () => this.x.ensureBranch(repo.path, branch.name, from, Boolean(branch.from)))
        .then(() => {
          this.onBranch.add(key);
          if (!run.branched.includes(repo.path)) {
            run.branched.push(repo.path);
            this.changed(run);
          }
        })
        .finally(() => this.branching.delete(key));
      this.branching.set(key, pending);
    }
    return pending;
  }

  /** Runs a branch switch after every switch already queued on the repo, by this run or another, has settled. */
  private oneSwitchAtATime(repo: string, work: () => Promise<void>): Promise<void> {
    const mine = (this.repoSwitches.get(repo) ?? Promise.resolve()).catch(() => undefined).then(work);
    this.repoSwitches.set(repo, mine);
    const forget = (): void => {
      if (this.repoSwitches.get(repo) === mine) {
        this.repoSwitches.delete(repo);
      }
    };
    mine.then(forget, forget);
    return mine;
  }

  /** Notes an agent's tool call on the stage running now and shows it, at most once per ACTIVITY_EMIT_MS per run. */
  private activity(run: RunState, def: PipelineDef, fallback: string, who: string, line: string): void {
    if (run.status !== 'running') {
      return;
    }
    const stageId = (run.def ?? def).stages[run.index]?.id ?? fallback;
    const stages = this.live.get(run.id) ?? new Map<string, { lines: Map<string, string>; steps: number }>();
    this.live.set(run.id, stages);
    const entry = stages.get(stageId) ?? { lines: new Map<string, string>(), steps: 0 };
    stages.set(stageId, entry);
    entry.lines.set(who, line);
    entry.steps += 1;
    if (this.liveTimers.has(run.id)) {
      return;
    }
    this.liveTimers.set(
      run.id,
      setTimeout(() => {
        this.liveTimers.delete(run.id);
        if (this.runs.has(run.id)) {
          this.emit(this.view(run));
        }
      }, ACTIVITY_EMIT_MS),
    );
  }

  /** A running stage's live activity: each agent's latest step, named when several work at once. */
  private liveOf(run: RunState, stageId: string): { activity: string | null; steps: number } {
    const entry = this.live.get(run.id)?.get(stageId);
    if (!entry || run.stages[stageId]?.status !== 'running') {
      return { activity: null, steps: 0 };
    }
    const lines = [...entry.lines].map(([who, line]) => (who && entry.lines.size > 1 ? `${who}: ${line}` : line));
    return { activity: lines.join('\n') || null, steps: entry.steps };
  }

  /** The signal that stops the run's running sessions and scripts. */
  private signal(run: RunState): AbortSignal {
    let controller = this.controllers.get(run.id);
    if (!controller || controller.signal.aborted) {
      controller = new AbortController();
      this.controllers.set(run.id, controller);
    }
    return controller.signal;
  }

  /** The branch a repo's changes are measured against and its PR goes into: the run's target, else repo.json's base. */
  private baseOf(run: RunState, repo: RepoInfo | undefined): string | null {
    return run.branch?.from || (repo?.branches?.base ?? null);
  }

  /** What every script of a run gets: the project's repos, and the run's target branch when it chose one. */
  private env(run: RunState): Record<string, string> {
    return { ORCH_REPOS: JSON.stringify(run.scope), ...(run.branch?.from ? { ORCH_BASE: run.branch.from } : {}) };
  }

  private async changedComponents(run: RunState, repos: RepoInfo[], all: Component[]): Promise<Component[]> {
    const out: Component[] = [];
    for (const repo of repos) {
      const files = await this.x.changedFiles(repo.path, this.baseOf(run, repo));
      for (const component of all.filter((item) => item.repo === repo.path)) {
        if (files.some((file) => file.startsWith(folderPrefix(component.path)))) {
          out.push(component);
        }
      }
    }
    return out;
  }

  private async components(run: RunState, def: PipelineDef, stage: Stage, repos: RepoInfo[]): Promise<Component[] | null> {
    const all: Component[] = repos.flatMap((repo) => repo.components.map((component) => ({ ...component, repo: repo.path })));
    const scope = this.scope(run, def);
    if (stage.forEach === 'changed_components') {
      return this.changedComponents(run, repos, all);
    }
    if (stage.forEach) {
      const ids = lookup(scope, stage.forEach);
      const wanted = Array.isArray(ids) ? ids.map(String) : [];
      const missing = wanted.filter((id) => !all.some((component) => component.id === id));
      if (missing.length > 0) {
        const known = all.length > 0 ? `it has ${all.map((component) => component.id).join(', ')}` : 'is the file missing?';
        throw new Error(`stage ${stage.id}: ${stage.forEach} names ${missing.join(', ')}, which no .claude/repo.json in the run lists (${known}).`);
      }
      return wanted.map((id) => all.find((component) => component.id === id)).filter((component): component is Component => component !== undefined);
    }
    if (stage.component) {
      const id = fill(stage.component, scope);
      const found = all.find((component) => component.id === id);
      if (!found) {
        throw new Error(`stage ${stage.id}: no component "${id}" in the project's repo.json files`);
      }
      return [found];
    }
    return null;
  }

  private async scriptTargets(run: RunState, def: PipelineDef, stage: Extract<Stage, { kind: 'script' }>, repos: RepoInfo[]): Promise<{ key: string; repo: RepoInfo; component: Component | null }[]> {
    const components = await this.components(run, def, stage, repos);
    if (components) {
      return components.flatMap((component) => {
        const repo = repos.find((item) => item.path === component.repo);
        return repo ? [{ key: component.id, repo, component }] : [];
      });
    }
    if (stage.perProject) {
      const first = repos[0];
      return first ? [{ key: stage.id, repo: first, component: null }] : [];
    }
    if (stage.perRepo) {
      const touched = run.branched.length > 0 ? repos.filter((repo) => run.branched.includes(repo.path)) : await this.changedRepos(run, repos);
      return touched.map((repo) => ({ key: repo.name, repo, component: null }));
    }
    return repos.map((repo) => ({ key: repo.name, repo, component: null }));
  }

  private async scriptStage(run: RunState, def: PipelineDef, stage: Extract<Stage, { kind: 'script' }>, state: StageState, repos: RepoInfo[]): Promise<boolean> {
    const targets = await this.scriptTargets(run, def, stage, repos);
    if (targets.length === 0) {
      state.note = 'nothing to do';
      state.report = 'Nothing to do.';
      return true;
    }
    state.items = targets.map((target) => ({ key: target.key, status: 'pending' }));
    const reports: string[] = [];
    let allOk = true;
    for (const [index, target] of targets.entries()) {
      const item = state.items[index];
      if (item) {
        item.status = 'running';
      }
      this.changed(run);
      if (!stage.perProject) {
        await this.touch(run, target.repo);
      }
      let rounds = 0;
      for (;;) {
        const scope = this.scope(run, def, target.component);
        if (/\{\{\s*summary\s*\}\}/.test(JSON.stringify(stage.args))) {
          scope.summary = this.x.writeSummary(run.id, target.repo.path, this.summary(run, def));
        }
        const args = typeof stage.args === 'string' ? stage.args : this.jsonFiles(run, stage.id, stage.args, scope);
        const result = await this.x.script({ repo: target.repo.path, script: stage.script, args: fillArgs(args, scope), env: this.env(run), signal: this.signal(run) });
        if (result.exitCode === 0) {
          if (item) {
            item.status = 'done';
          }
          const shown = scriptResult(result.output);
          const whole = shown.result || result.stdout === undefined ? null : scriptResult(result.stdout);
          const { text, result: parsed } = whole?.result ? whole : shown;
          reports.push(targets.length > 1 ? `### ${target.key}\n${tail(text, 1500)}` : tail(text, 1500));
          if (targets.length === 1) {
            state.result = parsed;
          }
          break;
        }
        const fixable = result.exitCode !== SCRIPT_UNAVAILABLE_EXIT;
        if (stage.onFail && fixable && rounds < stage.onFail.maxRounds && target.component) {
          rounds += 1;
          state.note = `fix round ${rounds} for ${target.key}`;
          this.changed(run);
          await this.fix(run, def, stage.onFail.fixWith, target.component, repos, `This failed (${stage.script}, exit ${result.exitCode}). Fix it:\n\`\`\`\n${tail(result.output)}\n\`\`\``);
          continue;
        }
        if (item) {
          item.status = 'failed';
        }
        const why = fixable ? '' : ' It could not run on this machine; fix that, then retry.';
        state.note = `${target.key}: ${stage.script} failed (exit ${result.exitCode ?? '-'}).${why}\n${tail(result.output, 1500)}`;
        allOk = false;
        break;
      }
      this.changed(run);
      if (!allOk) {
        break;
      }
    }
    state.report = clip(reports.join('\n\n'));
    return allOk;
  }

  private jsonFiles(run: RunState, stageId: string, args: Record<string, string>, scope: TemplateScope): Record<string, string> {
    return Object.fromEntries(
      Object.entries(args).map(([key, template]) => {
        const match = /^\{\{\s*json_file:([\w.-]+)\s*\}\}$/.exec(template.trim());
        return [key, match?.[1] ? this.x.writeFile(run.id, `${stageId}-${key}.json`, JSON.stringify(lookup(scope, match[1]) ?? null)) : template];
      }),
    );
  }

  private componentIds(repos: RepoInfo[]): string[] {
    return repos.flatMap((repo) => repo.components.map((component) => component.id));
  }

  private async agentStage(run: RunState, def: PipelineDef, stage: AgentStage, state: StageState, repos: RepoInfo[]): Promise<boolean> {
    const components = stage.scope === 'product' ? null : await this.components(run, def, stage, repos);
    if (components && components.length === 0) {
      state.note = 'nothing to do';
      state.report = '';
      return true;
    }
    const targets: (Component | null)[] = components ?? [null];
    state.items = components ? components.map((component) => ({ key: component.id, status: 'pending' as StageStatus })) : [];
    const steer = this.takeSteer(run);
    const results = await Promise.all(
      targets.map(async (component, index) => {
        const item = state.items[index];
        if (item) {
          item.status = 'running';
        }
        this.changed(run);
        const outcome = await this.runAgent(run, def, stage, component, repos, steer);
        await this.checkResult(run, def, stage, component, repos, outcome);
        await this.checkChanges(run, stage, component, repos, outcome);
        if (item) {
          item.status = outcome.ok ? 'done' : 'failed';
        }
        this.changed(run);
        return { component, outcome };
      }),
    );
    state.report = clip(results.map(({ component, outcome }) => (component && results.length > 1 ? `### ${component.id}\n${outcome.report}` : outcome.report)).join('\n\n'), AGENT_REPORT_MAX);
    if (results.length === 1) {
      state.result = results[0]?.outcome.result ?? null;
    }
    const failed = results.filter(({ outcome }) => !outcome.ok);
    if (failed.length > 0) {
      state.note = failed
        .map(({ component, outcome }) => (outcome.report.startsWith(`${component?.id}: made no changes.`) ? clip(outcome.report, 1500) : `${component?.id ?? stage.id}: ${tail(outcome.report, 600)}`))
        .join('\n');
    }
    return failed.length === 0;
  }

  /** A stage that declares a result must return it, naming only the run's components; asks once more when it forgot. */
  private async checkResult(run: RunState, def: PipelineDef, stage: AgentStage, component: Component | null, repos: RepoInfo[], outcome: AgentOutcome): Promise<void> {
    if (!outcome.ok || !stage.result) {
      return;
    }
    const keys = Object.keys(stage.result);
    if (!outcome.result) {
      outcome.result = resultInText(outcome.report, keys);
      if (!outcome.result && outcome.sessionId) {
        outcome.result = await this.askForResult(run, def, stage, component, repos, outcome.sessionId);
      }
    }
    if (!outcome.result) {
      outcome.ok = false;
      outcome.report = `${outcome.report}\n\n${stage.id} didn't return its structured result (${keys.join(', ')}), which the next stages need. Run it again.`;
      return;
    }
    const unknown = unknownComponents(outcome.result, stage.result, this.componentIds(repos));
    if (unknown.length > 0) {
      outcome.ok = false;
      outcome.report = `${outcome.report}\n\n${stage.id} named ${unknown.join(', ')}, which no .claude/repo.json in the run lists (it has ${this.componentIds(repos).join(', ') || 'none'}).`;
    }
  }

  /** An implementer that changed nothing stopped for a reason; testing nothing helps no one. */
  private async checkChanges(run: RunState, stage: AgentStage, component: Component | null, repos: RepoInfo[], outcome: AgentOutcome): Promise<void> {
    if (!outcome.ok || !stage.requireChanges || !component) {
      return;
    }
    const repo = repos.find((item) => item.path === component.repo);
    const files = (await this.x.changedFiles(component.repo, this.baseOf(run, repo))).filter((file) => file.startsWith(folderPrefix(component.path)));
    if (files.length === 0) {
      outcome.ok = false;
      outcome.report = `${component.id}: made no changes.\n\n${outcome.report}`;
    }
  }

  private agentName(stage: AgentStage, component: Component | null): string | null {
    if (stage.kind === 'agent') {
      return stage.agent;
    }
    if (stage.kind === 'agentByKind') {
      return component ? (stage.byKind[component.kind] ?? null) : null;
    }
    return null;
  }

  private async runAgent(run: RunState, def: PipelineDef, stage: AgentStage, component: Component | null, repos: RepoInfo[], extra: string): Promise<AgentOutcome> {
    const scope = this.scope(run, def, component);
    const agent = this.agentName(stage, component);
    let prompt = fill(stage.prompt, scope);
    if (stage.kind === 'agentByKind' && !agent) {
      return { ok: false, report: `No agent for components of kind "${component?.kind ?? '?'}" in stage ${stage.id}.`, result: null };
    }
    if (stage.kind === 'skill') {
      prompt = `/${this.x.pluginName}:${stage.skill}${prompt ? ` ${prompt}` : ''}`;
    }
    if (extra) {
      prompt = `${prompt}\n\n${extra}`;
    }
    const product = stage.scope === 'product' || !component;
    const repo = component ? repos.find((item) => item.path === component.repo) : repos[0];
    if (!repo) {
      return { ok: false, report: 'The project has no git repo to work in.', result: null };
    }
    if (!product || stage.kind === 'skill') {
      await this.touch(run, repo);
    }
    const own = run.stages[stage.id];
    const key = component?.id ?? stage.id;
    const resume = extra && own?.sessions?.[key] ? own.sessions[key] : null;
    const outcome = await this.x.agent({
      runId: run.id,
      chatId: run.chatId,
      stageId: stage.id,
      agent: agent ? `${this.x.pluginName}:${agent}` : null,
      prompt: resume ? extra : prompt,
      cwd: component ? inFolder(component.repo, component.path) : repo.path,
      additional: product ? repos.slice(1).map((item) => item.path) : [],
      readOnly: stage.scope === 'product',
      schema: stage.result ? resultSchema(stage.result, this.componentIds(repos)) : null,
      model: stage.model,
      resume,
      signal: this.signal(run),
      activity: (line) => this.activity(run, def, stage.id, component?.id ?? '', line),
    });
    if (outcome.sessionId && own) {
      own.sessions = { ...own.sessions, [key]: outcome.sessionId };
    }
    this.count(run, def, stage.id, outcome);
    return outcome;
  }

  /** Turns and cost count where the time goes: on the stage running now (verify, for a fix round). */
  private count(run: RunState, def: PipelineDef, fallback: string, outcome: AgentOutcome): void {
    const owner = run.stages[(run.def ?? def).stages[run.index]?.id ?? fallback];
    if (owner) {
      owner.turns = (owner.turns ?? 0) + (outcome.turns ?? 0);
      owner.cost = (owner.cost ?? 0) + (outcome.cost ?? 0);
    }
  }

  /** Resumes an agent's session for just the structured result it didn't return; null if it still doesn't. */
  private async askForResult(run: RunState, def: PipelineDef, stage: AgentStage, component: Component | null, repos: RepoInfo[], sessionId: string): Promise<Record<string, unknown> | null> {
    const keys = Object.keys(stage.result ?? {});
    const agent = this.agentName(stage, component);
    const product = stage.scope === 'product' || !component;
    const outcome = await this.x.agent({
      runId: run.id,
      chatId: run.chatId,
      stageId: stage.id,
      agent: agent ? `${this.x.pluginName}:${agent}` : null,
      prompt: `You finished without returning the structured result. Return it now (${keys.join(', ')}), from the work above; don't explore again. If you can't call the structured output tool, end your reply with the result as a \`\`\`json block.`,
      cwd: component ? inFolder(component.repo, component.path) : (repos[0]?.path ?? run.projectPath),
      additional: product ? repos.slice(1).map((item) => item.path) : [],
      readOnly: true,
      schema: stage.result ? resultSchema(stage.result, this.componentIds(repos)) : null,
      model: stage.model,
      resume: sessionId,
      signal: this.signal(run),
      activity: (line) => this.activity(run, def, stage.id, component?.id ?? '', line),
    });
    this.count(run, def, stage.id, outcome);
    return outcome.result ?? resultInText(outcome.report, keys);
  }

  private async fix(run: RunState, def: PipelineDef, fixWith: string, component: Component, repos: RepoInfo[], what: string): Promise<void> {
    const fixStage = def.stages.find((stage) => stage.id === fixWith);
    if (!fixStage || (fixStage.kind !== 'agent' && fixStage.kind !== 'agentByKind' && fixStage.kind !== 'skill')) {
      throw new Error(`stage "${fixWith}" can't fix: it isn't an agent stage`);
    }
    const steer = this.takeSteer(run);
    await this.runAgent(run, def, fixStage, component, repos, steer ? `${what}\n\n${steer}` : what);
  }

  /** The chat's instructions, once, for the agents starting now; with them an agent that ran before continues its own session. */
  private takeSteer(run: RunState): string {
    const text = run.steer?.trim();
    if (!text) {
      return '';
    }
    run.steer = null;
    this.changed(run);
    return `The developer's instructions for this:\n${text}`;
  }

  private async reviewUnits(run: RunState, def: PipelineDef, stage: Extract<Stage, { kind: 'review' }>, repos: RepoInfo[]) {
    type Unit = { key: string; component: Component; dir: string; base: string; baseEnv: string | null; target: ReviewTarget | null; files?: string[] };
    if (!stage.targets) {
      const components = (await this.components(run, def, stage, repos)) ?? (await this.components(run, def, { ...stage, forEach: 'changed_components' }, repos)) ?? [];
      return components.map<Unit>((component) => ({
        key: component.id,
        component,
        dir: component.repo,
        base: this.baseOf(run, repos.find((repo) => repo.path === component.repo)) ?? 'the base branch',
        baseEnv: null,
        target: null,
      }));
    }
    const units: Unit[] = [];
    for (const target of reviewTargets(lookup(this.scope(run, def), stage.targets)).filter((item) => allowedTarget(item, run.scope, this.x.tempDir))) {
      if (!this.x.exists(target.dir)) {
        throw new Error(`${target.label}'s checkout (${target.dir}) is gone, removed by a later review. Start the review again.`);
      }
      const repo = repos.find((item) => item.path === target.repo);
      const name = repo?.name ?? target.repo.split(/[\\/]/).pop() ?? target.repo;
      const components: Component[] = repo?.components.length
        ? repo.components.map((component) => ({ ...component, repo: target.repo }))
        : [{ id: name, kind: 'other', stack: '', path: '.', repo: target.repo }];
      const files = await this.x.changedFiles(target.dir, target.base);
      for (const component of components) {
        if (files.some((file) => file.startsWith(folderPrefix(component.path)))) {
          units.push({ key: `${target.label} · ${component.id}`, component, dir: target.dir, base: target.base, baseEnv: target.base, target, files });
        }
      }
    }
    return units;
  }

  private async reviewComments(raw: unknown, unit: { component: Component; dir: string; base: string; target: ReviewTarget | null; files?: string[] }, reviewer: string, comments: ReviewComment[]): Promise<void> {
    for (const entry of Array.isArray(raw) ? raw : []) {
      const record = (entry ?? {}) as Record<string, unknown>;
      if (typeof record.text !== 'string' || !record.text.trim()) {
        continue;
      }
      const file = repoPath(String(record.file ?? ''), unit.component.path, unit.files);
      const line = Number.isInteger(record.line) && (record.line as number) > 0 ? (record.line as number) : 0;
      const comment: ReviewComment = { id: `c${comments.length + 1}`, repo: unit.component.repo, pr: unit.target?.pr ?? null, file, line, text: record.text, blocking: record.blocking === true, reviewer };
      if (unit.target && file && comments.length < MAX_EXCERPTS) {
        comment.excerpt = diffExcerpt(await this.x.fileDiff(unit.dir, unit.base, file), line);
        if (comment.excerpt && !comment.excerpt.inDiff) {
          comment.inline = false;
        }
      }
      comments.push(comment);
    }
  }

  private async reviewStage(run: RunState, def: PipelineDef, stage: Extract<Stage, { kind: 'review' }>, state: StageState, repos: RepoInfo[]): Promise<boolean> {
    const units = await this.reviewUnits(run, def, stage, repos);
    if (units.length === 0) {
      state.note = 'no changes to review';
      state.result = { comments: [], has_comments: false, blocking: false };
      return true;
    }
    state.items = units.map((unit) => ({ key: unit.key, status: 'pending' }));
    const reports: string[] = [];
    const comments: ReviewComment[] = [];
    let anyBlocking = false;
    let ok = true;
    for (const [index, unit] of units.entries()) {
      const item = state.items[index];
      if (item) {
        item.status = 'running';
      }
      this.changed(run);
      const { component } = unit;
      const env = { ...this.env(run), ...(unit.baseEnv ? { BASE_REF: unit.baseEnv } : {}) };
      const reviewers = [...stage.always];
      for (const [reviewer, checks] of Object.entries(stage.when)) {
        for (const check of checks) {
          const result = await this.x.script({ repo: unit.dir, script: check, args: { component: component.id }, env, signal: this.signal(run) });
          if (result.output.trim() === 'true') {
            reviewers.push(reviewer);
            break;
          }
        }
      }
      const instructions = 'Report findings briefly; set blocking to true only for findings that must be fixed before merging. Tie each finding to its file and line in comments.';
      const prompt = unit.target
        ? `Review pull request ${unit.target.label}: the changes in ${component.id} (${component.path}). Its branch is checked out here, read-only; see the change with \`git diff ${unit.base}...HEAD\`.` +
          (unit.target.context ? `\n\n${unit.target.context}\n\nCheck that the change does what the ticket asks, as well as the code itself.` : '') +
          `\n\n${instructions}`
        : `Review the changes in ${component.id} (${component.path}) on this branch against ${unit.base}. ${instructions}`;
      let rounds = 0;
      for (;;) {
        const findings: string[] = [];
        for (const reviewer of reviewers) {
          const outcome = await this.x.agent({
            runId: run.id,
            chatId: run.chatId,
            stageId: stage.id,
            agent: `${this.x.pluginName}:${reviewer}`,
            prompt,
            cwd: inFolder(unit.dir, component.path),
            additional: [],
            readOnly: true,
            schema: REVIEW_SCHEMA,
            model: null,
            resume: null,
            signal: this.signal(run),
            activity: (line) => this.activity(run, def, stage.id, `${unit.key} · ${reviewer}`, line),
          });
          this.count(run, def, stage.id, outcome);
          const blocking = outcome.result?.blocking === true;
          const text = String(outcome.result?.findings ?? outcome.report);
          reports.push(`### ${unit.key} · ${reviewer}${blocking ? ' · blocking' : ''}\n${tail(text, 1500)}`);
          if (blocking) {
            findings.push(`${reviewer}: ${text}`);
          }
          await this.reviewComments(outcome.result?.comments, unit, reviewer, comments);
        }
        if (findings.length > 0) {
          anyBlocking = true;
        }
        if (findings.length === 0 || stage.onBlocking === 'report') {
          if (item) {
            item.status = 'done';
          }
          break;
        }
        const rule = stage.onBlocking;
        if (rule && rule !== 'stop' && !unit.target && rounds < rule.maxRounds) {
          rounds += 1;
          state.note = `fix round ${rounds} for ${component.id}`;
          this.changed(run);
          await this.fix(run, def, rule.fixWith, component, repos, `Reviewers found blocking problems. Fix them:\n${findings.join('\n\n')}`);
          continue;
        }
        if (item) {
          item.status = 'failed';
        }
        state.note = `Blocking review findings in ${component.id}:\n${tail(findings.join('\n\n'), 2000)}`;
        ok = false;
        break;
      }
      this.changed(run);
      if (!ok) {
        break;
      }
    }
    state.report = clip(reports.join('\n\n'));
    state.result = { comments, has_comments: comments.length > 0, blocking: anyBlocking };
    if (ok && stage.onBlocking === 'report') {
      state.note = `${comments.length} finding${comments.length === 1 ? '' : 's'}${anyBlocking ? ', some blocking' : ''}`;
    }
    return ok;
  }

  private async changedRepos(run: RunState, repos: RepoInfo[]): Promise<RepoInfo[]> {
    const out: RepoInfo[] = [];
    for (const repo of repos) {
      if ((await this.x.changedFiles(repo.path, this.baseOf(run, repo))).length > 0) {
        out.push(repo);
      }
    }
    return out;
  }

  private scope(run: RunState, def: PipelineDef, component: Component | null = null): TemplateScope {
    return {
      inputs: run.inputs,
      stages: Object.fromEntries(
        def.stages.map((stage) => [stage.id, { report: run.stages[stage.id]?.report ?? '', result: run.stages[stage.id]?.result ?? undefined }]),
      ),
      component,
    };
  }

  /**
   * The PR description, built from the stage reports in plain code: the ticket and its title, a link to the ticket when
   * an input holds one, and the first sentence of each stage's report, short enough to read at a glance.
   */
  summary(run: RunState, def: PipelineDef): string {
    const ticket = run.inputs.ticket ? String(run.inputs.ticket) : '';
    const planTitle = run.stages.plan?.result?.title ? String(run.stages.plan.result.title) : '';
    const heading = ticket && planTitle ? `${ticket}: ${planTitle}` : planTitle || run.title;
    const link = ticket ? ticketLink(run, ticket) : null;
    const points = def.stages
      .filter((stage) => {
        const state = run.stages[stage.id];
        const shown = state?.status === 'done' && state.report.trim() !== '' && stage.kind !== 'branch' && stage.kind !== 'ask' && !stage.quiet;
        return shown && !SUMMARY_SKIPPED_STAGES.includes(stage.id);
      })
      .slice(0, SUMMARY_POINTS_MAX)
      .map((stage) => `- **${stage.id}**: ${firstSentence(run.stages[stage.id]?.report ?? '')}`);
    return [`**${heading}**`, ...(link ? [`Ticket: ${link}`] : []), '', ...points].join('\n');
  }

  private doneText(run: RunState, def: PipelineDef): string {
    const chosen = def.report ? run.stages[def.report] : undefined;
    if (chosen?.report.trim()) {
      return `${run.title} finished.\n\n${tail(chosen.report, REPORT_MAX)}`;
    }
    const last = [...def.stages].reverse().find((stage) => run.stages[stage.id]?.status === 'done' && run.stages[stage.id]?.report.trim());
    const lastReport = last ? (run.stages[last.id]?.report ?? '') : '';
    return `${run.title} finished${run.branch ? ` on ${run.branch.name}` : ''}.${lastReport ? `\n\n${tail(lastReport, 1500)}` : ''}`;
  }

  private skip(run: RunState, state: StageState, note: string): Outcome {
    state.status = 'skipped';
    state.note = note;
    this.changed(run);
    return 'next';
  }

  private wait(run: RunState, state: StageState, waiting: RunWaiting): Outcome {
    state.status = 'waiting';
    run.status = 'waiting';
    run.waiting = waiting;
    this.changed(run);
    return 'wait';
  }

  private finish(run: RunState, status: RunStatus, text: string): void {
    this.controllers.get(run.id)?.abort();
    this.controllers.delete(run.id);
    this.live.delete(run.id);
    clearTimeout(this.liveTimers.get(run.id));
    this.liveTimers.delete(run.id);
    this.forgetBranchChecks(run);
    run.status = status;
    run.waiting = null;
    run.endedAt = Date.now();
    if (status === 'failed') {
      run.error = text;
    }
    for (const state of Object.values(run.stages)) {
      if (state.status === 'running' || state.status === 'waiting') {
        state.status = status === 'stopped' ? 'skipped' : 'failed';
      }
    }
    this.changed(run);
    this.ended(run, text);
  }

  private changed(run: RunState): void {
    run.updatedAt = Date.now();
    this.save([...this.runs.values()]);
    this.emit(this.view(run));
  }

  /** Where a stage's `confirm.edit` list lives: `<stage>.<key>` in an earlier stage's result. */
  private editedList(run: RunState, stageId: string): { holder: Record<string, unknown>; key: string; list: ReviewComment[] } | null {
    const path = (run.def ?? this.defs.get(run.pipeline))?.stages.find((stage) => stage.id === stageId)?.confirm?.edit;
    const [from, key, ...more] = path?.split('.') ?? [];
    const holder = from && key && more.length === 0 ? run.stages[from]?.result : null;
    const list = key ? holder?.[key] : undefined;
    return holder && key && Array.isArray(list) ? { holder, key, list: list as ReviewComment[] } : null;
  }

  /** Keeps only the comments the user sent, with their edits, for the stage that uses them. */
  private keepEdits(run: RunState, stageId: string, edits: { id: string; text: string; blocking: boolean }[]): void {
    const found = this.editedList(run, stageId);
    if (!found) {
      return;
    }
    const byId = new Map(edits.map((edit) => [edit.id, edit]));
    found.holder[found.key] = found.list.flatMap((comment) => {
      const edit = byId.get(comment.id);
      return edit ? [{ ...comment, text: edit.text.trim(), blocking: edit.blocking === true }] : [];
    });
  }

  /** The comments sent for posting, with what the posting script reported for each (`results`: [{id, ok, url, error}]). */
  private posted(run: RunState, def: PipelineDef | undefined): RunView['posted'] {
    const out: NonNullable<RunView['posted']> = [];
    for (const stage of def?.stages ?? []) {
      const state = run.stages[stage.id];
      if (!stage.confirm?.edit || stage.confirm.purpose === 'fix' || !state?.confirmed || (state.status !== 'done' && state.status !== 'failed')) {
        continue;
      }
      const results = Array.isArray(state.result?.results) ? (state.result.results as Record<string, unknown>[]) : [];
      for (const comment of this.editedList(run, stage.id)?.list ?? []) {
        const result = results.find((entry) => entry && entry.id === comment.id);
        out.push({
          draft: draft(comment),
          result: result
            ? { ok: result.ok === true, ...(typeof result.url === 'string' ? { url: result.url } : {}), ...(typeof result.error === 'string' ? { error: result.error } : {}), ...(typeof result.duplicate === 'string' ? { duplicate: result.duplicate } : {}) }
            : null,
        });
      }
    }
    return out.length > 0 ? out : undefined;
  }

  view(run: RunState): RunView {
    const def = run.def ?? this.defs.get(run.pipeline);
    const ids = def ? def.stages.map((stage) => stage.id) : Object.keys(run.stages);
    const posted = this.posted(run, def);
    return {
      id: run.id,
      pipeline: run.pipeline,
      title: run.title,
      projectPath: run.projectPath,
      chatId: run.chatId,
      scope: run.scope ?? [],
      repos: run.scope ?? [],
      chatTitle: chatTitle(run.title, run.inputs ?? {}),
      endedAt: run.status === 'done' || run.status === 'failed' || run.status === 'stopped' ? (run.endedAt ?? run.updatedAt) : null,
      inputs: run.inputs ?? {},
      status: run.status,
      stages: ids.map((id) => {
        const state = run.stages[id];
        return {
          id,
          status: state?.status ?? 'pending',
          note: state?.note ?? null,
          report: clip(state?.report ?? '', VIEW_REPORT_MAX),
          items: state?.items ?? [],
          quiet: def?.stages.find((stage) => stage.id === id)?.quiet ?? false,
          ms: state?.ms ?? 0,
          turns: state?.turns ?? 0,
          cost: state?.cost ?? 0,
          ...this.liveOf(run, id),
        };
      }),
      waiting: run.waiting,
      ...(posted ? { posted } : {}),
      branch: run.branch?.name ?? null,
      target: run.branch?.from ?? null,
      error: run.error,
      steer: run.steer ?? null,
      createdAt: run.createdAt,
      updatedAt: run.updatedAt,
    };
  }
}
