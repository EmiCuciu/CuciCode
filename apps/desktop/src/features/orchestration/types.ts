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
  problems: string[];
}

export interface RepoState {
  path: string;
  name: string;
  onboarded: boolean;
  components: string[];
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
