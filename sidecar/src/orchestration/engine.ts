import { randomUUID } from 'node:crypto';
import { isAbsolute, join, relative, resolve } from 'node:path';
import type { RunAnswer, RunStatus, RunView, RunWaiting, StageStatus } from '@cucicode/protocol';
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
  signal: AbortSignal;
}

export interface AgentOutcome {
  ok: boolean;
  report: string;
  result: Record<string, unknown> | null;
}

/** Everything the engine does outside itself, so tests need no git, processes or sessions. */
export interface Executors {
  readonly pluginName: string;
  /** Where review worktrees for pull requests may live, besides the project's repos. */
  readonly tempDir: string;
  repos(scope: string[]): Promise<RepoInfo[]>;
  script(request: { repo: string; script: string; args: Record<string, string>; env?: Record<string, string>; signal?: AbortSignal }): Promise<{ output: string; exitCode: number | null }>;
  agent(request: AgentRequest): Promise<AgentOutcome>;
  ensureBranch(repo: string, name: string, from: string | null): Promise<void>;
  changedFiles(repo: string, base: string | null): Promise<string[]>;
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
  branch: { name: string; hotfix: boolean } | null;
  branched: string[];
  waiting: RunWaiting | null;
  error: string | null;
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
const clip = (text: string, max = REPORT_MAX): string => (text.length > max ? `${text.slice(0, max)}\n…` : text);
const tail = (text: string, max = 3000): string => (text.length > max ? `…\n${text.slice(-max)}` : text);
const folderPrefix = (path: string): string => (path === '.' || !path ? '' : `${path.replace(/\/+$/, '')}/`);
const inFolder = (cwd: string, path: string): string => join(cwd, path === '.' ? '' : path);

/** The JSON schema a stage's `result` asks the agent to return. */
export function resultSchema(spec: Record<string, FieldType>): Record<string, unknown> {
  const properties: Record<string, unknown> = {};
  for (const [key, type] of Object.entries(spec)) {
    if (type === 'string') {
      properties[key] = { type: 'string' };
    } else if (type === 'boolean') {
      properties[key] = { type: 'boolean' };
    } else if ('array' in type) {
      properties[key] = { type: 'array', items: { type: 'string', description: 'a component id from .claude/repo.json' } };
    } else {
      properties[key] = { type: 'string', enum: type.enum };
    }
  }
  return { type: 'object', properties, required: Object.keys(spec), additionalProperties: false };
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
  repo: string;
  pr: string | null;
  file: string;
  line: number;
  text: string;
  blocking: boolean;
  reviewer: string;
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

const within = (folder: string, root: string): boolean => {
  const path = relative(resolve(root), resolve(folder));
  return path === '' || (!path.startsWith('..') && !isAbsolute(path));
};

/** A review target must belong to one of the run's repos and live in that repo or the temporary folder. */
export function allowedTarget(target: { repo: string; dir: string }, scope: string[], tempDir: string): boolean {
  const repo = scope.find((item) => resolve(item) === resolve(target.repo));
  return repo !== undefined && (within(target.dir, repo) || within(target.dir, tempDir));
}

/** `feature/NEX-{ticket}-{slug}` with NEX-142 giving 142; `chore/{slug}` without a ticket. */
export function branchName(ticket: string | null, words: string, naming?: { ticket?: string; no_ticket?: string } | null): string {
  const slug =
    words
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .split('-')
      .slice(0, 6)
      .join('-') || 'change';
  const number = ticket?.match(/(\d+)\s*$/)?.[1];
  if (number) {
    return (naming?.ticket ?? 'feature/NEX-{ticket}-{slug}').replace('{ticket}', number).replace('{slug}', slug);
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

/**
 * Runs a plugin pipeline's stages in plain code, with no model between steps: agent stages are short
 * SDK sessions, scripts are processes. State is saved after every change, so a run survives a restart.
 */
export class PipelineEngine {
  private readonly runs = new Map<string, RunState>();
  private defs = new Map<string, PipelineDef>();
  private readonly active = new Set<string>();
  private readonly branching = new Map<string, Promise<void>>();
  private readonly controllers = new Map<string, AbortController>();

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
    const busy = this.busyRepos();
    const clash = request.scope.find((repo) => busy.has(repo));
    if (clash) {
      throw new Error(`"${busy.get(clash)}" is still running in ${clash.split(/[\\/]/).pop()}. Finish or stop it first.`);
    }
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
      stages: Object.fromEntries(def.stages.map((stage) => [stage.id, { status: 'pending' as StageStatus, report: '', result: null, note: null, items: [] }])),
      branch: null,
      branched: [],
      waiting: null,
      error: null,
      createdAt: now,
      updatedAt: now,
    };
    this.runs.set(run.id, run);
    this.changed(run);
    void this.loop(run);
    return run;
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
    if (answer.kind === 'confirm' && !answer.yes) {
      if (waiting.kind === 'confirm' && waiting.skippable && state) {
        state.status = 'skipped';
        state.note = 'skipped: you said no';
      } else {
        this.finish(run, 'stopped', `${run.title} stopped before ${waiting.stageId}.`);
        return;
      }
    }
    if (answer.kind === 'failed' && answer.action === 'stop') {
      this.finish(run, 'stopped', `${run.title} stopped at ${waiting.stageId}.`);
      return;
    }
    if (state) {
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
    if (answer.kind === 'confirm' && answer.yes) {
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

  private async loop(run: RunState): Promise<void> {
    if (this.active.has(run.id)) {
      return;
    }
    this.active.add(run.id);
    try {
      const def = this.defs.get(run.pipeline);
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
        const outcome = await this.runStage(run, def, stage, state);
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

  private async conditionsSkip(run: RunState, stage: Stage, repos: RepoInfo[], scope: TemplateScope): Promise<string | null> {
    if (stage.runIf && !truthy(scope, stage.runIf)) {
      return `skipped: ${stage.runIf} is not true`;
    }
    if (stage.skipIfSet && repos.every((repo) => repo.sections.includes(stage.skipIfSet ?? ''))) {
      return `skipped: ${stage.skipIfSet} is already set`;
    }
    if (stage.runIfScript) {
      for (const repo of repos) {
        const result = await this.x.script({ repo: repo.path, script: stage.runIfScript, args: {}, env: { ORCH_REPOS: JSON.stringify(run.scope) }, signal: this.signal(run) });
        if (result.output.trim() === 'true') {
          return null;
        }
      }
      return 'skipped: not needed';
    }
    return null;
  }

  private async runStage(run: RunState, def: PipelineDef, stage: Stage, state: StageState): Promise<Outcome> {
    const repos = await this.x.repos(run.scope);
    const scope = this.scope(run, def);
    const skipNote = await this.conditionsSkip(run, stage, repos, scope);
    if (skipNote) {
      return this.skip(run, state, skipNote);
    }
    if (stage.confirm && !state.confirmed && stage.confirm.unlessMode !== run.mode) {
      const shown = stage.confirm.show ? run.stages[stage.confirm.show]?.report : '';
      return this.wait(run, state, {
        kind: 'confirm',
        stageId: stage.id,
        text: stage.confirm.text,
        ...(shown ? { report: shown } : {}),
        ...(stage.confirm.skippable ? { skippable: true } : {}),
      });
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
    run.branch = { name, hotfix };
    state.report = `Branch ${name}${hotfix ? ' (hotfix)' : ''}, created in each repo the run works in.`;
    state.note = name;
    return true;
  }

  /** Switches a repo to the run's branch once, even when parallel agents of one stage reach it together. */
  private touch(run: RunState, repo: RepoInfo): Promise<void> {
    const branch = run.branch;
    if (!branch || run.branched.includes(repo.path)) {
      return Promise.resolve();
    }
    const key = `${run.id}\n${repo.path}`;
    let pending = this.branching.get(key);
    if (!pending) {
      const from = branch.hotfix ? (repo.branches?.hotfixBase ?? repo.branches?.base ?? null) : (repo.branches?.base ?? null);
      pending = this.x
        .ensureBranch(repo.path, branch.name, from)
        .then(() => {
          run.branched.push(repo.path);
          this.changed(run);
        })
        .finally(() => this.branching.delete(key));
      this.branching.set(key, pending);
    }
    return pending;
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

  private async changedComponents(repos: RepoInfo[], all: Component[]): Promise<Component[]> {
    const out: Component[] = [];
    for (const repo of repos) {
      const files = await this.x.changedFiles(repo.path, repo.branches?.base ?? null);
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
      return this.changedComponents(repos, all);
    }
    if (stage.forEach) {
      const ids = lookup(scope, stage.forEach);
      const wanted = Array.isArray(ids) ? ids.map(String) : [];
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
      const touched = run.branched.length > 0 ? repos.filter((repo) => run.branched.includes(repo.path)) : await this.changedRepos(repos);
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
        const result = await this.x.script({ repo: target.repo.path, script: stage.script, args: fillArgs(args, scope), env: { ORCH_REPOS: JSON.stringify(run.scope) }, signal: this.signal(run) });
        if (result.exitCode === 0) {
          if (item) {
            item.status = 'done';
          }
          reports.push(targets.length > 1 ? `### ${target.key}\n${tail(result.output, 1500)}` : tail(result.output, 1500));
          if (targets.length === 1) {
            state.result = parseJsonObject(result.output);
          }
          break;
        }
        if (stage.onFail && rounds < stage.onFail.maxRounds && target.component) {
          rounds += 1;
          state.note = `fix round ${rounds} for ${target.key}`;
          this.changed(run);
          await this.fix(run, def, stage.onFail.fixWith, target.component, repos, `This failed (${stage.script}, exit ${result.exitCode}). Fix it:\n\`\`\`\n${tail(result.output)}\n\`\`\``);
          continue;
        }
        if (item) {
          item.status = 'failed';
        }
        state.note = `${target.key}: ${stage.script} failed (exit ${result.exitCode ?? '-'}):\n${tail(result.output, 1500)}`;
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

  private async agentStage(run: RunState, def: PipelineDef, stage: AgentStage, state: StageState, repos: RepoInfo[]): Promise<boolean> {
    const components = stage.scope === 'product' ? null : await this.components(run, def, stage, repos);
    if (components && components.length === 0) {
      state.note = 'nothing to do';
      state.report = '';
      return true;
    }
    const targets: (Component | null)[] = components ?? [null];
    state.items = components ? components.map((component) => ({ key: component.id, status: 'pending' as StageStatus })) : [];
    const results = await Promise.all(
      targets.map(async (component, index) => {
        const item = state.items[index];
        if (item) {
          item.status = 'running';
        }
        this.changed(run);
        const outcome = await this.runAgent(run, def, stage, component, repos, '');
        if (item) {
          item.status = outcome.ok ? 'done' : 'failed';
        }
        this.changed(run);
        return { component, outcome };
      }),
    );
    state.report = clip(results.map(({ component, outcome }) => (component && results.length > 1 ? `### ${component.id}\n${outcome.report}` : outcome.report)).join('\n\n'));
    if (results.length === 1) {
      state.result = results[0]?.outcome.result ?? null;
    }
    const failed = results.filter(({ outcome }) => !outcome.ok);
    if (failed.length > 0) {
      state.note = failed.map(({ component, outcome }) => `${component?.id ?? stage.id}: ${tail(outcome.report, 600)}`).join('\n');
    }
    return failed.length === 0;
  }

  private async runAgent(run: RunState, def: PipelineDef, stage: AgentStage, component: Component | null, repos: RepoInfo[], extra: string): Promise<AgentOutcome> {
    const scope = this.scope(run, def, component);
    let agent: string | null = null;
    let prompt = fill(stage.prompt, scope);
    if (stage.kind === 'agent') {
      agent = stage.agent;
    } else if (stage.kind === 'agentByKind') {
      agent = component ? (stage.byKind[component.kind] ?? null) : null;
      if (!agent) {
        return { ok: false, report: `No agent for components of kind "${component?.kind ?? '?'}" in stage ${stage.id}.`, result: null };
      }
    } else {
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
    return this.x.agent({
      runId: run.id,
      chatId: run.chatId,
      stageId: stage.id,
      agent: agent ? `${this.x.pluginName}:${agent}` : null,
      prompt,
      cwd: component ? inFolder(component.repo, component.path) : repo.path,
      additional: product ? repos.slice(1).map((item) => item.path) : [],
      readOnly: stage.scope === 'product',
      schema: stage.result ? resultSchema(stage.result) : null,
      signal: this.signal(run),
    });
  }

  private async fix(run: RunState, def: PipelineDef, fixWith: string, component: Component, repos: RepoInfo[], what: string): Promise<void> {
    const fixStage = def.stages.find((stage) => stage.id === fixWith);
    if (!fixStage || (fixStage.kind !== 'agent' && fixStage.kind !== 'agentByKind' && fixStage.kind !== 'skill')) {
      throw new Error(`stage "${fixWith}" can't fix: it isn't an agent stage`);
    }
    await this.runAgent(run, def, fixStage, component, repos, what);
  }

  private async reviewUnits(run: RunState, def: PipelineDef, stage: Extract<Stage, { kind: 'review' }>, repos: RepoInfo[]) {
    type Unit = { key: string; component: Component; dir: string; base: string; baseEnv: string | null; target: ReviewTarget | null };
    if (!stage.targets) {
      const components = (await this.components(run, def, stage, repos)) ?? (await this.components(run, def, { ...stage, forEach: 'changed_components' }, repos)) ?? [];
      return components.map<Unit>((component) => ({
        key: component.id,
        component,
        dir: component.repo,
        base: repos.find((repo) => repo.path === component.repo)?.branches?.base ?? 'the base branch',
        baseEnv: null,
        target: null,
      }));
    }
    const units: Unit[] = [];
    for (const target of reviewTargets(lookup(this.scope(run, def), stage.targets)).filter((item) => allowedTarget(item, run.scope, this.x.tempDir))) {
      const repo = repos.find((item) => item.path === target.repo);
      const name = repo?.name ?? target.repo.split(/[\\/]/).pop() ?? target.repo;
      const components: Component[] = repo?.components.length
        ? repo.components.map((component) => ({ ...component, repo: target.repo }))
        : [{ id: name, kind: 'other', stack: '', path: '.', repo: target.repo }];
      const files = await this.x.changedFiles(target.dir, target.base);
      for (const component of components) {
        if (files.some((file) => file.startsWith(folderPrefix(component.path)))) {
          units.push({ key: `${target.label} · ${component.id}`, component, dir: target.dir, base: target.base, baseEnv: target.base, target });
        }
      }
    }
    return units;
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
      const env = { ORCH_REPOS: JSON.stringify(run.scope), ...(unit.baseEnv ? { BASE_REF: unit.baseEnv } : {}) };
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
            signal: this.signal(run),
          });
          const blocking = outcome.result?.blocking === true;
          const text = String(outcome.result?.findings ?? outcome.report);
          reports.push(`### ${unit.key} · ${reviewer}${blocking ? ' · blocking' : ''}\n${tail(text, 1500)}`);
          if (blocking) {
            findings.push(`${reviewer}: ${text}`);
          }
          const raw = outcome.result?.comments;
          for (const entry of Array.isArray(raw) ? raw : []) {
            const comment = (entry ?? {}) as Record<string, unknown>;
            if (typeof comment.text !== 'string' || !comment.text.trim()) {
              continue;
            }
            comments.push({
              repo: component.repo,
              pr: unit.target?.pr ?? null,
              file: String(comment.file ?? ''),
              line: Number.isInteger(comment.line) ? (comment.line as number) : 0,
              text: comment.text,
              blocking: comment.blocking === true,
              reviewer,
            });
          }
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

  private async changedRepos(repos: RepoInfo[]): Promise<RepoInfo[]> {
    const out: RepoInfo[] = [];
    for (const repo of repos) {
      if ((await this.x.changedFiles(repo.path, repo.branches?.base ?? null)).length > 0) {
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

  /** The PR description, built from the stage reports in plain code. */
  summary(run: RunState, def: PipelineDef): string {
    const lines = [`## ${run.title}${run.inputs.ticket ? ` · ${String(run.inputs.ticket)}` : ''}`, ''];
    const planTitle = run.stages.plan?.result?.title;
    if (planTitle) {
      lines.push(`**${String(planTitle)}**`, '');
    }
    for (const stage of def.stages) {
      const state = run.stages[stage.id];
      if (!state || state.status !== 'done' || !state.report.trim() || stage.kind === 'branch' || stage.kind === 'ask' || stage.quiet) {
        continue;
      }
      if (['commit', 'pr', 'merge', 'refresh'].includes(stage.id)) {
        continue;
      }
      lines.push(`### ${stage.id}`, '', tail(state.report, 2500), '');
    }
    lines.push('_Opened by the CuciCode pipeline engine._');
    return lines.join('\n');
  }

  private doneText(run: RunState, def: PipelineDef): string {
    const chosen = def.report ? run.stages[def.report] : undefined;
    if (chosen?.report.trim()) {
      return `${run.title} finished.\n\n${tail(chosen.report, REPORT_MAX)}`;
    }
    const last = [...def.stages].reverse().find((stage) => run.stages[stage.id]?.status === 'done' && run.stages[stage.id]?.report.trim());
    const lastReport = last ? run.stages[last.id]?.report ?? '' : '';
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
    run.status = status;
    run.waiting = null;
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

  view(run: RunState): RunView {
    const def = this.defs.get(run.pipeline);
    const ids = def ? def.stages.map((stage) => stage.id) : Object.keys(run.stages);
    return {
      id: run.id,
      pipeline: run.pipeline,
      title: run.title,
      projectPath: run.projectPath,
      chatId: run.chatId,
      status: run.status,
      stages: ids.map((id) => {
        const state = run.stages[id];
        return { id, status: state?.status ?? 'pending', note: state?.note ?? null, report: clip(state?.report ?? '', 3000), items: state?.items ?? [] };
      }),
      waiting: run.waiting,
      branch: run.branch?.name ?? null,
      error: run.error,
      createdAt: run.createdAt,
      updatedAt: run.updatedAt,
    };
  }
}
