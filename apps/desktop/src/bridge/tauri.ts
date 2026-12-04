import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import type { ReportedLimits, UsageRow } from '../features/usage/usageMath.ts';
import type {
  ChatInfo,
  JsonScriptResult,
  RewindResult,
  Method,
  MethodParams,
  RunView,
  ScriptResult,
  SessionSummary,
  TimelineEvent,
} from '@cucicode/protocol';
import type { ArgValues, OrchestrationOverview, RepoStatus } from '../features/orchestration/types.ts';
import type { MemoryOverview } from '../features/memory/memoryLogic.ts';
import type { ItemKind, ItemScope, Project, ProjectUiSettings, ResolvedSetting, ScopeFile, SettingsScope, ToolkitScan, ValidationProblem } from './types.ts';

export const SIDECAR_EVENT = 'sidecar://event';

interface SidecarResults {
  ping: string;
  'chat.open': null;
  'chat.send': null;
  'chat.interrupt': null;
  'chat.setModel': null;
  'chat.setPermissionMode': null;
  'chat.info': ChatInfo;
  'chat.setOutputStyle': null;
  'chat.toggleMcpServer': null;
  'chat.rewind': RewindResult;
  'chat.close': null;
  'permission.respond': null;
  'sessions.list': SessionSummary[];
  'sessions.messages': TimelineEvent[];
  'sessions.rename': null;
  'sessions.delete': null;
  'sessions.fork': { sessionId: string };
  'orchestration.catalog': never;
  'orchestration.script': never;
  'pipeline.list': RunView[];
  'pipeline.start': RunView;
  'pipeline.resume': RunView;
  'pipeline.answer': null;
  'pipeline.stop': null;
  'pipeline.dismiss': null;
  'pipeline.proposalRespond': RunView | null;
}

type CoreAdded = 'orchestration';
type UiParams<M extends Method> = Omit<MethodParams<M>, CoreAdded>;

export const inDesktopShell = (): boolean => isTauri();

/** Calls the sidecar through the core, which adds the stored keys and the orchestration context itself. */
export function sidecar<M extends Method>(method: M, params: UiParams<M>): Promise<SidecarResults[M]> {
  return invoke<SidecarResults[M]>('sidecar_request', { method, params });
}

export function onSidecarEvent(handler: (chatId: string, event: TimelineEvent) => void): Promise<UnlistenFn> {
  return listen<{ chatId: string; event: TimelineEvent }>(SIDECAR_EVENT, ({ payload }) => {
    handler(payload.chatId, payload.event);
  });
}

export const projectsApi = {
  list: (): Promise<Project[]> => invoke('projects_list'),
  add: (path: string): Promise<Project> => invoke('projects_add', { path }),
  remove: (id: string): Promise<void> => invoke('projects_remove', { id }),
  files: (projectPath: string): Promise<string[]> => invoke('project_files', { projectPath }),
  pickFolder: async (): Promise<string | null> => {
    const selected = await open({ directory: true, multiple: false, title: 'Add project' });
    return typeof selected === 'string' ? selected : null;
  },
};

export interface Story {
  id: string;
  feature: string;
  title: string;
  status: string;
  acceptanceCriteria: string[];
  ownedFiles: string[];
  dependsOn: string[];
  worker: string | null;
  branch: string | null;
  review: string | null;
  path: string;
  archived: boolean;
  body: string;
  worktreeStatus: string | null;
  problem: string | null;
}

/** Whether a project works in Rust Mode and why, as the core resolves it. */
export interface RustModeStatus {
  setting: 'auto' | 'on' | 'off';
  strict: boolean;
  cargo: boolean;
  workspace: boolean;
  active: boolean;
}

export interface Worktree {
  storyId: string;
  path: string;
  branch: string;
  head: string;
  dirty: boolean;
  commitsAhead: number;
  changedFiles: number;
}

export interface FileStat {
  path: string;
  added: number | null;
  removed: number | null;
}

export interface StoryCommit {
  sha: string;
  short: string;
  date: string;
  subject: string;
  isBase: boolean;
}

export interface StoryDiff {
  base: string;
  files: FileStat[];
  patch: string;
  truncated: boolean;
}

export interface CheckResult {
  command: string;
  passed: boolean;
  exitCode: number | null;
  output: string;
  durationMs: number;
}

export interface CheckRun {
  passed: boolean;
  results: CheckResult[];
}

export interface GitHostInfo {
  remote: { kind: 'github' | 'bitbucket' | 'other'; domain: string; owner: string; repo: string } | null;
  tokenName: string | null;
  hasToken: boolean;
}

export interface FinishedStory {
  commit: string;
  archived: boolean;
  pushed: boolean;
  warnings: string[];
}

export const memoryApi = {
  overview: (projectPath: string | null): Promise<MemoryOverview> => invoke('memory_overview', { projectPath }),
  write: (projectPath: string | null, path: string, text: string): Promise<void> => invoke('memory_write', { projectPath, path, text }),
  create: (projectPath: string, name: string, text: string): Promise<string> => invoke('memory_create', { projectPath, name, text }),
  remove: (projectPath: string, path: string): Promise<void> => invoke('memory_delete', { projectPath, path }),
};

export const usageApi = {
  report: (sinceMs: number): Promise<{ limits: ReportedLimits | null; rows: UsageRow[] }> => invoke('usage_report', { sinceMs }),
  limits: (): Promise<ReportedLimits | null> => invoke('usage_limits'),
};

export const workflowApi = {
  settings: (projectPath: string): Promise<{ shared: Record<string, unknown>; local: Record<string, unknown> }> => invoke('cucicode_settings_get', { projectPath }),
  setSetting: (projectPath: string, local: boolean, key: string, value: unknown): Promise<void> => invoke('cucicode_settings_set', { projectPath, local, key, value: value ?? null }),
  state: (projectPath: string): Promise<Record<string, unknown>> => invoke('pipeline_state_get', { projectPath }),
  saveState: (projectPath: string, state: Record<string, unknown>): Promise<void> => invoke('pipeline_state_set', { projectPath, state }),
  stories: (projectPath: string): Promise<Story[]> => invoke('stories_list', { projectPath }),
  worktrees: (projectPath: string): Promise<Worktree[]> => invoke('worktree_list', { projectPath }),
  addWorktree: (projectPath: string, storyId: string): Promise<Worktree> => invoke('worktree_add', { projectPath, storyId }),
  removeWorktree: (projectPath: string, storyId: string, deleteBranch: boolean): Promise<void> => invoke('worktree_remove', { projectPath, storyId, deleteBranch }),
  commitWorktree: (projectPath: string, storyId: string, message: string): Promise<boolean> => invoke('worktree_commit', { projectPath, storyId, message }),
  commits: (projectPath: string, storyId: string): Promise<StoryCommit[]> => invoke('story_commits', { projectPath, storyId }),
  resetStory: (projectPath: string, storyId: string, sha: string): Promise<void> => invoke('story_reset', { projectPath, storyId, sha }),
  diff: (projectPath: string, storyId: string): Promise<StoryDiff> => invoke('story_diff', { projectPath, storyId }),
  pullRequest: (projectPath: string, storyId: string): Promise<{ url: string; branch: string; base: string }> => invoke('story_pull_request', { projectPath, storyId }),
  hostInfo: (projectPath: string): Promise<GitHostInfo> => invoke('git_host_info', { projectPath }),
  finish: (projectPath: string, storyId: string, push: boolean): Promise<FinishedStory> => invoke('story_finish', { projectPath, storyId, push }),
  checkCommands: (projectPath: string): Promise<string[]> => invoke('checks_commands', { projectPath }),
  rustMode: (projectPath: string): Promise<RustModeStatus> => invoke('rust_mode_get', { projectPath }),
  runChecks: (projectPath: string, storyId: string | null): Promise<CheckRun> => invoke('checks_run', { projectPath, storyId }),
  commitDocs: (projectPath: string, message: string): Promise<boolean> => invoke('pipeline_commit_docs', { projectPath, message }),
  pluginSource: (): Promise<string> => invoke('plugin_source'),
};

export const toolkitApi = {
  scan: (projectPath: string | null): Promise<ToolkitScan> => invoke('toolkit_scan', { projectPath }),
  watch: (projectPath: string | null): Promise<void> => invoke('toolkit_watch', { projectPath }),
  onChanged: (handler: () => void): Promise<UnlistenFn> => listen('toolkit://changed', handler),
  read: (path: string, projectPath: string | null): Promise<string> => invoke('toolkit_read', { path, projectPath }),
  write: (path: string, content: string, projectPath: string | null): Promise<void> => invoke('toolkit_write', { path, content, projectPath }),
  create: (kind: ItemKind, scope: ItemScope, name: string, content: string, projectPath: string | null): Promise<string> =>
    invoke('toolkit_create', { kind, scope, name, content, projectPath }),
  remove: (kind: ItemKind, path: string, projectPath: string | null): Promise<void> => invoke('toolkit_delete', { kind, path, projectPath }),
  copy: (kind: ItemKind, path: string, targetScope: ItemScope, newName: string, removeSource: boolean, projectPath: string | null): Promise<string> =>
    invoke('toolkit_copy', { kind, path, targetScope, newName, removeSource, projectPath }),
  validate: (kind: ItemKind, content: string): Promise<ValidationProblem[]> => invoke('toolkit_validate', { kind, content }),
};

export type CliScope = 'user' | 'project' | 'local';
export type PluginAction = 'install' | 'uninstall' | 'enable' | 'disable' | 'update';

export interface McpHealth {
  name: string;
  target: string;
  status: 'connected' | 'needsAuth' | 'failed' | 'unknown';
  detail: string;
}

export const mcpApi = {
  health: (projectPath: string | null): Promise<McpHealth[]> => invoke('mcp_health', { projectPath }),
  add: (scope: CliScope, name: string, config: Record<string, unknown>, projectPath: string | null): Promise<void> => invoke('mcp_add', { scope, name, config, projectPath }),
  remove: (scope: CliScope, name: string, projectPath: string | null): Promise<void> => invoke('mcp_remove', { scope, name, projectPath }),
};

export const pluginApi = {
  act: (action: PluginAction, plugin: string, scope: CliScope, projectPath: string | null): Promise<string> => invoke('plugin_action', { action, plugin, scope, projectPath }),
  addMarketplace: (source: string, scope: CliScope, projectPath: string | null): Promise<string> => invoke('marketplace_add', { source, scope, projectPath }),
  updateMarketplace: (name: string): Promise<string> => invoke('marketplace_update', { name }),
  removeMarketplace: (name: string): Promise<string> => invoke('marketplace_remove', { name }),
};

export const orchestrationApi = {
  view: (projectPath: string | null): Promise<OrchestrationOverview | null> => invoke('orchestration_view', { projectPath }),
  setValue: (projectPath: string, id: string, value: unknown): Promise<void> => invoke('orchestration_set_value', { projectPath, id, value: value ?? null }),
  chooseFolder: (): Promise<boolean> => invoke('orchestration_choose_folder'),
  clearFolder: (): Promise<void> => invoke('orchestration_clear_folder'),
  setRepo: (projectPath: string, repo: string, included: boolean): Promise<void> => invoke('orchestration_set_repo', { projectPath, repo, included }),
  addRepo: (projectPath: string): Promise<boolean> => invoke('orchestration_add_repo', { projectPath }),
  repoStatus: (projectPath: string): Promise<RepoStatus[]> => invoke('orchestration_repo_status', { projectPath }),
  jsonScript: (projectPath: string, script: string, args: Record<string, string>): Promise<JsonScriptResult> =>
    invoke('orchestration_json_script', { projectPath, script, args }),
  runCommand: (projectPath: string, commandId: string, args: ArgValues, repo: string | null): Promise<ScriptResult> =>
    invoke('orchestration_run_command', { projectPath, commandId, args, repo }),
};

export const secretsApi = {
  names: (): Promise<string[]> => invoke('secrets_names'),
  set: (name: string, value: string): Promise<void> => invoke('secrets_set', { name, value }),
  remove: (name: string): Promise<void> => invoke('secrets_delete', { name }),
};

export interface VoiceStatus {
  modelReady: boolean;
  recording: boolean;
  modelPath: string;
}

export interface VoiceDownloadProgress {
  received: number;
  total: number | null;
}

export const voiceApi = {
  status: (): Promise<VoiceStatus> => invoke('voice_status'),
  downloadModel: (): Promise<void> => invoke('voice_download_model'),
  start: (): Promise<void> => invoke('voice_start'),
  stop: (): Promise<string> => invoke('voice_stop'),
  onDownloadProgress: (handler: (progress: VoiceDownloadProgress) => void): Promise<UnlistenFn> =>
    listen<VoiceDownloadProgress>('voice://download', ({ payload }) => handler(payload)),
};

export const settingsApi = {
  resolveClaude: (projectPath: string | null): Promise<ResolvedSetting[]> => invoke('claude_settings_resolve', { projectPath }),
  files: (projectPath: string | null): Promise<ScopeFile[]> => invoke('claude_settings_files', { projectPath }),
  setValue: (scope: SettingsScope, projectPath: string | null, key: string, value: unknown): Promise<void> =>
    invoke('claude_settings_set', { scope, projectPath, key, value: value ?? null }),
  getProjectUi: (projectPath: string): Promise<ProjectUiSettings> => invoke('cucicode_project_ui_get', { projectPath }),
  setProjectUi: (projectPath: string, settings: ProjectUiSettings): Promise<void> =>
    invoke('cucicode_project_ui_set', { projectPath, settings }),
  getUser: (): Promise<Record<string, unknown>> => invoke('cucicode_user_settings_get'),
  setUser: (key: string, value: unknown): Promise<void> =>
    invoke('cucicode_user_settings_set', { key, value: value ?? null }),
};
