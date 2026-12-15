import { z } from 'zod';

/** A plugin script and the ARG_* values it gets. */
export interface ScriptRef {
  script: string;
  args: Record<string, string>;
}

/** A field a pipeline asks for when it starts. */
export interface PipelineInput {
  name: string;
  label: string;
  type: 'line' | 'text' | 'component' | 'toggle' | 'pick';
  placeholder: string;
  required: boolean;
  default: string | boolean;
  /** For `pick`: the plugin script listing what to choose from. */
  pick: ScriptRef | null;
}

/** A pipeline as the start dialog and the chat's run_pipeline tool see it. */
export interface PipelineSummary {
  name: string;
  title: string;
  description: string;
  inputs: PipelineInput[];
  stages: string[];
}

export type StageStatus = 'pending' | 'running' | 'done' | 'skipped' | 'failed' | 'waiting';

/** One line of a unified diff, with its number in the old and the new file. */
export interface DiffLine {
  kind: '+' | '-' | ' ';
  old: number | null;
  new: number | null;
  text: string;
}

/** The hunk around a comment's line; `inDiff` false: the line is not part of the change, so it goes on the file. */
export interface DiffExcerpt {
  lines: DiffLine[];
  focus: number;
  inDiff: boolean;
}

/** A comment as its card shows it before it is sent: a review finding to post, or a PR's comment to fix. */
export interface ReviewDraft {
  id: string;
  /** The repo's folder name. */
  repoName: string;
  pr: string | null;
  file: string;
  /** 0: about the file as a whole. */
  line: number;
  text: string;
  blocking: boolean;
  reviewer: string;
  excerpt: DiffExcerpt | null;
}

/** What the posting script reported for one comment. */
export interface PostedComment {
  ok: boolean;
  url?: string;
  error?: string;
  /** Not posted, as the PR already says it: who said it first; `url` is their comment. */
  duplicate?: string;
}

/** What a run is waiting for from the user. */
export type RunWaiting =
  | { kind: 'gate'; stageId: string; report: string }
  | { kind: 'ask'; stageId: string; title: string; fields: { name: string; label: string; required: boolean; value: string }[] }
  | { kind: 'confirm'; stageId: string; text: string; report?: string; skippable?: boolean; again?: string }
  /**
   * Comment cards (a stage's `confirm.edit`): review findings to tick, edit and post, or with `purpose` fix, a PR's
   * comments to pick and edit for an agent to fix (nothing is posted).
   */
  | { kind: 'edit'; stageId: string; text: string; comments: ReviewDraft[]; report?: string; skippable?: boolean; purpose?: 'fix' }
  | { kind: 'failed'; stageId: string; text: string };

export type RunStatus = 'running' | 'waiting' | 'done' | 'failed' | 'stopped';

/** One stage of a run as the run card shows it. */
export interface StageView {
  id: string;
  status: StageStatus;
  note: string | null;
  report: string;
  items: { key: string; status: StageStatus }[];
  /** Housekeeping or a silent plan: shown only while it runs, fails or waits on the user. */
  quiet: boolean;
  /** Time it ran (not waiting on the user), summed over rounds, in milliseconds. */
  ms: number;
  /** Its agents' turns, fix rounds included. */
  turns: number;
  /** Its agents' cost at API prices in USD: a measure of how heavy it was. */
  cost: number;
  /** While it runs: what its agents are doing now ("Read src/a.ts"), one line per agent; null otherwise. Never saved. */
  activity: string | null;
  /** While it runs: the tool calls its agents have made so far; 0 otherwise. */
  steps: number;
}

export interface RunView {
  id: string;
  pipeline: string;
  title: string;
  projectPath: string;
  chatId: string;
  /** The repos the run works in. */
  scope: string[];
  /** The same repo paths as `scope`, for the busy mark on repo chips. */
  repos: string[];
  /** The name the run's own chat gets: "NEX-142 · Ship a ticket", or the pipeline title without a ticket. */
  chatTitle: string;
  /** When it finished, failed or was stopped; null while it runs or waits. */
  endedAt: number | null;
  /** What it was started with. */
  inputs: Record<string, string | boolean>;
  status: RunStatus;
  stages: StageView[];
  waiting: RunWaiting | null;
  /** Comments sent for posting and what became of each; a null result: the script reported nothing for it. */
  posted?: { draft: ReviewDraft; result: PostedComment | null }[];
  branch: string | null;
  /** The branch the run started from and its PRs go into, when it chose one (else each repo's base). */
  target: string | null;
  error: string | null;
  /** Instructions from the chat waiting for the next agent stage or fix round. */
  steer: string | null;
  createdAt: number;
  updatedAt: number;
}

export const runAnswerSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('gate'), approve: z.boolean() }),
  z.object({ kind: z.literal('ask'), values: z.record(z.string(), z.string()) }),
  z.object({ kind: z.literal('confirm'), yes: z.boolean() }),
  z.object({
    kind: z.literal('edit'),
    comments: z.array(z.object({ id: z.string(), text: z.string(), blocking: z.boolean() })).nullable(),
  }),
  z.object({ kind: z.literal('failed'), action: z.enum(['retry', 'skip', 'stop']) }),
]);
export type RunAnswer = z.infer<typeof runAnswerSchema>;

/** A pipeline the chat agent proposed through run_pipeline; starting it always waits for the user. */
export interface PipelineProposal {
  proposalId: string;
  pipeline: string;
  inputs: Record<string, string | boolean>;
  repo: string | null;
}

/**
 * What CuciCode's core adds to a sidecar request for a project that uses an orchestration plugin.
 * Built in Rust, never by the UI, because `env` carries the plugin's keys.
 */
export const orchestrationContextSchema = z.object({
  pluginName: z.string().min(1),
  pluginPath: z.string().min(1),
  /** True when the plugin is a local folder that Claude Code has not installed, so sessions load it explicitly. */
  loadExplicitly: z.boolean(),
  /** The plugin's settings and keys as environment variables, plus ORCH_REPOS. */
  env: z.record(z.string(), z.string()),
  /** Settings marked `context`, told to agents. */
  context: z.string(),
  /** The project's git repos. */
  repos: z.array(z.string()),
  /** The plugin's mode setting (for `unless_mode`). */
  mode: z.string(),
  /** Each pipeline file named in orchestration.json, as parsed YAML, or the reason it could not be read. */
  pipelines: z.array(z.object({ file: z.string(), definition: z.unknown().optional(), error: z.string().optional() })),
});
export type OrchestrationContext = z.infer<typeof orchestrationContextSchema>;

export interface ScriptResult {
  output: string;
  exitCode: number | null;
  stdout: string;
}

export interface JsonScriptResult {
  data: Record<string, unknown> | null;
  error: string | null;
}

export interface PipelineCatalog {
  pipelines: PipelineSummary[];
  problems: string[];
}
