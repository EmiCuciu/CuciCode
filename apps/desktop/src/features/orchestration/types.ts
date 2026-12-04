import type { PipelineCatalog, ScriptRef } from '@cucicode/protocol';

export interface CommandArg {
  name: string;
  label: string;
  type: 'line' | 'text' | 'component' | 'toggle';
  placeholder: string;
  required: boolean;
}

export type CommandKind = 'pipeline' | 'skill' | 'agent' | 'script';

export interface PluginCommand {
  id: string;
  label: string;
  kind: CommandKind;
  target: string;
  prompt: string | null;
  args: CommandArg[];
  confirm: string | null;
}

export interface PluginSetting {
  id: string;
  label: string;
  type: 'select' | 'toggle' | 'text' | 'number';
  options: string[];
  default: string | number | boolean;
  env: string | null;
  help: string;
  placeholder: string;
  context: boolean;
  optionsScript: ScriptRef | null;
  /** Applies only while each named setting has this value. */
  when: Record<string, string>;
}

export interface PluginSecret {
  env: string;
  label: string;
  help: string;
  url: string | null;
  masked: boolean;
}

export interface Manifest {
  commands: PluginCommand[];
  settings: PluginSetting[];
  secrets: PluginSecret[];
  derived: { env: string; basic: [string, string] }[];
  onboarding: string | null;
  pipelines: string[];
  tasks: TasksSource | null;
  prs: ScriptRef | null;
  mockups: { pull: ScriptRef | null; attach: ScriptRef | null } | null;
  problems: string[];
}

export interface TasksSource {
  list: ScriptRef;
  input: string;
  pipelines: { kind: string | null; pipeline: string }[];
}

export interface RepoState {
  path: string;
  name: string;
  onboarded: boolean;
  components: string[];
  /** False for a folder without git: pipelines can't work in it. */
  git: boolean;
  /** False when the user removed it from the project. */
  included: boolean;
  /** Added from outside the project folder. */
  added: boolean;
  /** Each component's stack, in the order of `components`. */
  stacks: string[];
  base: string | null;
  protected: string[];
  hotfixBase: string | null;
}

export interface LocatedPlugin {
  name: string;
  version: string | null;
  path: string;
  source: 'installed' | 'folder';
  loadExplicitly: boolean;
}

/** The project's orchestration plugin as the core reports it; key values never reach the UI. */
export interface OrchestrationOverview {
  plugin: LocatedPlugin;
  manifest: Manifest;
  repos: RepoState[];
  values: Record<string, string | number | boolean>;
  secretsSet: string[];
  mode: string;
  catalog: PipelineCatalog;
}

export interface SettingOption {
  value: string;
  label: string;
}

export interface PickItem {
  value: string;
  label: string;
  detail: string;
  fill: Record<string, string>;
}

export interface PickGroup {
  id: string;
  label: string;
  items: PickItem[];
}

export type ArgValues = Record<string, string | boolean>;

export interface RepoStatus {
  path: string;
  name: string;
  branch: string | null;
  dirty: boolean;
}

/** The open pull request of a repo's current branch, from the plugin's `prs` script. */
export interface BranchPr {
  id: string;
  title: string;
  url: string;
  destination: string;
  approvals: number;
  others: number;
}

/** A ticket from the project's tracker, from the plugin's `tasks` script. */
export interface TrackerTask {
  id: string;
  title: string;
  kind: string;
  state: string;
  stateType: string;
  assignee: string;
  mine: boolean;
  priority: number;
  labels: string[];
  url: string;
  fill: Record<string, string>;
}
