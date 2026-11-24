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

/** What a run is waiting for from the user. */
export type RunWaiting =
  | { kind: 'gate'; stageId: string; report: string }
  | { kind: 'ask'; stageId: string; title: string; fields: { name: string; label: string; required: boolean; value: string }[] }
  | { kind: 'confirm'; stageId: string; text: string; report?: string; skippable?: boolean }
  | { kind: 'failed'; stageId: string; text: string };

export type RunStatus = 'running' | 'waiting' | 'done' | 'failed' | 'stopped';

export interface RunView {
  id: string;
  pipeline: string;
  title: string;
  projectPath: string;
  chatId: string;
  status: RunStatus;
  stages: { id: string; status: StageStatus; note: string | null; report: string; items: { key: string; status: StageStatus }[] }[];
  waiting: RunWaiting | null;
  branch: string | null;
  error: string | null;
  createdAt: number;
  updatedAt: number;
}

export const runAnswerSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('gate'), approve: z.boolean() }),
  z.object({ kind: z.literal('ask'), values: z.record(z.string(), z.string()) }),
  z.object({ kind: z.literal('confirm'), yes: z.boolean() }),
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
