import { isTauri } from '@tauri-apps/api/core';
import { commands, type AttachOutcome, type Mockup, type MockupSection, type MockupSettings, type PullOutcome, type RemoteStatus, type Value } from './bindings.ts';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import type { OpenCodeUsage, ReportedLimits, UsageRow } from '../features/usage/usageMath.ts';
import type {
  ChatInfo,
  JsonScriptResult,
  RewindResult,
  Method,
  MethodParams,
  PipelineCatalog,
  RunView,
  ScriptResult,
  SessionSummary,
  TimelineEvent,
} from '@cucicode/protocol';
import type { ArgValues, OrchestrationOverview, RepoStatus } from '../features/orchestration/types.ts';
import type { MemoryOverview } from '../features/memory/memoryLogic.ts';
import type { ActivityEntry } from '../features/activity/activityStore.ts';
import type { ItemKind, ItemScope, Project, ProjectUiSettings, ResolvedSetting, ScopeFile, SettingsScope, ToolkitScan, ValidationProblem } from './types.ts';

/** Commands that return nothing resolve to null; callers only wait for them. */
const done = (call: Promise<null>): Promise<void> => call.then(() => undefined);

/** A value the core stores as JSON as it is. */
const json = (value: unknown): Value => value as Value;

/** The core passes these on as free-form JSON: the sidecar's results, and settings and state files stored as they are. */
const narrowed = <T,>(call: Promise<unknown>): Promise<T> => call as Promise<T>;

/** A result the sidecar computed that the core hands on as JSON as it is. */
const fromSidecar = <T,>(value: Value): T => value as unknown as T;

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
  'stories.setDraft': null;
  'stories.problems': null;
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
  return narrowed<SidecarResults[M]>(commands.sidecarRequest(method, json(params)));
}

export function onSidecarEvent(handler: (chatId: string, event: TimelineEvent) => void): Promise<UnlistenFn> {
  return listen<{ chatId: string; event: TimelineEvent }>(SIDECAR_EVENT, ({ payload }) => {
    handler(payload.chatId, payload.event);
  });
}

export const projectsApi = {
  list: (): Promise<Project[]> => commands.projectsList(),
  add: (path: string): Promise<Project> => commands.projectsAdd(path),
  remove: (id: string): Promise<void> => done(commands.projectsRemove(id)),
  files: (projectPath: string): Promise<string[]> => commands.projectFiles(projectPath),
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
  overview: (projectPath: string | null): Promise<MemoryOverview> => commands.memoryOverview(projectPath),
  write: (projectPath: string | null, path: string, text: string): Promise<void> => done(commands.memoryWrite(projectPath, path, text)),
  create: (projectPath: string, name: string, text: string): Promise<string> => commands.memoryCreate(projectPath, name, text),
  remove: (projectPath: string, path: string): Promise<void> => done(commands.memoryDelete(projectPath, path)),
};

export const activityApi = {
  list: (limit: number): Promise<ActivityEntry[]> => commands.activityList(limit),
  append: (entry: ActivityEntry): Promise<void> => done(commands.activityAppend(entry)),
};

export const notifyApi = {
  show: (title: string, body: string): Promise<void> => done(commands.notifyUser(title, body)),
};

export const usageApi = {
  report: (sinceMs: number): Promise<{ limits: ReportedLimits | null; rows: UsageRow[] }> => commands.usageReport(sinceMs),
  limits: (): Promise<ReportedLimits | null> => commands.usageLimits(),
  opencode: (days: number): Promise<OpenCodeUsage | null> => commands.usageOpencode(days),
};

export const workflowApi = {
  settings: (projectPath: string): Promise<{ shared: Record<string, unknown>; local: Record<string, unknown> }> => narrowed<{ shared: Record<string, unknown>; local: Record<string, unknown> }>(commands.cucicodeSettingsGet(projectPath)),
  setSetting: (projectPath: string, local: boolean, key: string, value: unknown): Promise<void> => done(commands.cucicodeSettingsSet(projectPath, local, key, json(value ?? null))),
  state: (projectPath: string): Promise<Record<string, unknown>> => narrowed<Record<string, unknown>>(commands.pipelineStateGet(projectPath)),
  saveState: (projectPath: string, state: Record<string, unknown>): Promise<void> => done(commands.pipelineStateSet(projectPath, json(state))),
  stories: (projectPath: string): Promise<Story[]> => commands.storiesList(projectPath),
  worktrees: (projectPath: string): Promise<Worktree[]> => commands.worktreeList(projectPath),
  addWorktree: (projectPath: string, storyId: string): Promise<Worktree> => commands.worktreeAdd(projectPath, storyId),
  removeWorktree: (projectPath: string, storyId: string, deleteBranch: boolean): Promise<void> => done(commands.worktreeRemove(projectPath, storyId, deleteBranch)),
  commitWorktree: (projectPath: string, storyId: string, message: string): Promise<boolean> => commands.worktreeCommit(projectPath, storyId, message),
  commits: (projectPath: string, storyId: string): Promise<StoryCommit[]> => commands.storyCommits(projectPath, storyId),
  resetStory: (projectPath: string, storyId: string, sha: string): Promise<void> => done(commands.storyReset(projectPath, storyId, sha)),
  diff: (projectPath: string, storyId: string): Promise<StoryDiff> => commands.storyDiff(projectPath, storyId),
  pullRequest: (projectPath: string, storyId: string): Promise<{ url: string; branch: string; base: string }> => commands.storyPullRequest(projectPath, storyId),
  hostInfo: (projectPath: string): Promise<GitHostInfo> => commands.gitHostInfo(projectPath),
  finish: (projectPath: string, storyId: string, push: boolean): Promise<FinishedStory> => commands.storyFinish(projectPath, storyId, push),
  checkCommands: (projectPath: string): Promise<string[]> => commands.checksCommands(projectPath),
  rustMode: (projectPath: string): Promise<RustModeStatus> => commands.rustModeGet(projectPath),
  runChecks: (projectPath: string, storyId: string | null): Promise<CheckRun> => commands.checksRun(projectPath, storyId),
  commitDocs: (projectPath: string, message: string): Promise<boolean> => commands.pipelineCommitDocs(projectPath, message),
  pluginSource: (): Promise<string> => commands.pluginSource(),
};

export const toolkitApi = {
  scan: (projectPath: string | null): Promise<ToolkitScan> => commands.toolkitScan(projectPath),
  watch: (projectPath: string | null): Promise<void> => done(commands.toolkitWatch(projectPath)),
  onChanged: (handler: () => void): Promise<UnlistenFn> => listen('toolkit://changed', handler),
  read: (path: string, projectPath: string | null): Promise<string> => commands.toolkitRead(path, projectPath),
  write: (path: string, content: string, projectPath: string | null): Promise<void> => done(commands.toolkitWrite(path, content, projectPath)),
  create: (kind: ItemKind, scope: ItemScope, name: string, content: string, projectPath: string | null): Promise<string> =>
    commands.toolkitCreate(kind, scope, name, content, projectPath),
  remove: (kind: ItemKind, path: string, projectPath: string | null): Promise<void> => done(commands.toolkitDelete(kind, path, projectPath)),
  copy: (kind: ItemKind, path: string, targetScope: ItemScope, newName: string, removeSource: boolean, projectPath: string | null): Promise<string> =>
    commands.toolkitCopy(kind, path, targetScope, newName, removeSource, projectPath),
  validate: (kind: ItemKind, content: string): Promise<ValidationProblem[]> => commands.toolkitValidate(kind, content),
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
  health: (projectPath: string | null): Promise<McpHealth[]> => commands.mcpHealth(projectPath),
  add: (scope: CliScope, name: string, config: Record<string, unknown>, projectPath: string | null): Promise<void> => done(commands.mcpAdd(scope, name, json(config), projectPath)),
  remove: (scope: CliScope, name: string, projectPath: string | null): Promise<void> => done(commands.mcpRemove(scope, name, projectPath)),
};

export const pluginApi = {
  act: (action: PluginAction, plugin: string, scope: CliScope, projectPath: string | null): Promise<string> => commands.pluginAction(action, plugin, scope, projectPath),
  addMarketplace: (source: string, scope: CliScope, projectPath: string | null): Promise<string> => commands.marketplaceAdd(source, scope, projectPath),
  updateMarketplace: (name: string): Promise<string> => commands.marketplaceUpdate(name),
  removeMarketplace: (name: string): Promise<string> => commands.marketplaceRemove(name),
  refreshMarketplace: (name: string, source: string, scope: CliScope, projectPath: string | null): Promise<string> =>
    commands.marketplaceAdd(source, scope, projectPath).catch((reason: unknown) => {
      if (!String(reason).toLowerCase().includes('already')) {
        throw reason;
      }
      return commands.marketplaceUpdate(name);
    }),
};

export const orchestrationApi = {
  view: async (projectPath: string | null): Promise<OrchestrationOverview | null> => {
    const overview = await commands.orchestrationView(projectPath);
    return overview && { ...overview, catalog: fromSidecar<PipelineCatalog>(overview.catalog) };
  },
  setValue: (projectPath: string, id: string, value: unknown): Promise<void> => done(commands.orchestrationSetValue(projectPath, id, json(value ?? null))),
  personal: (projectPath: string): Promise<boolean> => commands.orchestrationPersonal(projectPath),
  setPersonal: (projectPath: string, on: boolean): Promise<void> => done(commands.orchestrationSetPersonal(projectPath, on)),
  chooseFolder: (): Promise<boolean> => commands.orchestrationChooseFolder(),
  clearFolder: (): Promise<void> => done(commands.orchestrationClearFolder()),
  setRepo: (projectPath: string, repo: string, included: boolean): Promise<void> => done(commands.orchestrationSetRepo(projectPath, repo, included)),
  addRepo: (projectPath: string): Promise<boolean> => commands.orchestrationAddRepo(projectPath),
  exportReport: (fileName: string, text: string): Promise<boolean> => commands.orchestrationExportReport(fileName, text),
  repoStatus: (projectPath: string): Promise<RepoStatus[]> => commands.orchestrationRepoStatus(projectPath),
  jsonScript: (projectPath: string, script: string, args: Record<string, string>): Promise<JsonScriptResult> =>
    narrowed<JsonScriptResult>(commands.orchestrationJsonScript(projectPath, script, args)),
  runCommand: (projectPath: string, commandId: string, args: ArgValues, repo: string | null): Promise<ScriptResult> =>
    narrowed<ScriptResult>(commands.orchestrationRunCommand(projectPath, commandId, args, repo)),
};

export const mockupsApi = {
  settings: (projectPath: string): Promise<MockupSettings> => commands.mockupsSettings(projectPath),
  saveSettings: (projectPath: string, settings: MockupSettings): Promise<void> => done(commands.mockupsSaveSettings(projectPath, settings)),
  list: (projectPath: string): Promise<MockupSection[]> => commands.mockupsList(projectPath),
  undo: (projectPath: string, file: string): Promise<number> => commands.mockupsUndo(projectPath, file),
  importFrom: (projectPath: string, folder: boolean): Promise<Mockup | null> => commands.mockupsImport(projectPath, folder),
  saveCopy: (projectPath: string, file: string): Promise<boolean> => commands.mockupsSaveCopy(projectPath, file),
  open: (projectPath: string, file: string): Promise<void> => done(commands.mockupsOpen(projectPath, file)),
  update: (projectPath: string): Promise<RemoteStatus[]> => commands.mockupsUpdate(projectPath),
  publish: (projectPath: string, message: string): Promise<RemoteStatus> => commands.mockupsPublish(projectPath, message),
  pull: (projectPath: string, ticket: string): Promise<PullOutcome> => commands.mockupsPull(projectPath, ticket),
  attach: (projectPath: string, file: string, ticket: string): Promise<AttachOutcome> => commands.mockupsAttach(projectPath, file, ticket),
};

export const secretsApi = {
  names: (): Promise<string[]> => commands.secretsNames(),
  set: (name: string, value: string): Promise<void> => done(commands.secretsSet(name, value)),
  remove: (name: string): Promise<void> => done(commands.secretsDelete(name)),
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
  status: (): Promise<VoiceStatus> => commands.voiceStatus(),
  downloadModel: (): Promise<void> => done(commands.voiceDownloadModel()),
  start: (): Promise<void> => done(commands.voiceStart()),
  stop: (): Promise<string> => commands.voiceStop(),
  onDownloadProgress: (handler: (progress: VoiceDownloadProgress) => void): Promise<UnlistenFn> =>
    listen<VoiceDownloadProgress>('voice://download', ({ payload }) => handler(payload)),
};

export const settingsApi = {
  resolveClaude: (projectPath: string | null): Promise<ResolvedSetting[]> => commands.claudeSettingsResolve(projectPath),
  files: (projectPath: string | null): Promise<ScopeFile[]> => commands.claudeSettingsFiles(projectPath),
  setValue: (scope: SettingsScope, projectPath: string | null, key: string, value: unknown): Promise<void> =>
    done(commands.claudeSettingsSet(scope, projectPath, key, json(value ?? null))),
  getProjectUi: (projectPath: string): Promise<ProjectUiSettings> => commands.cucicodeProjectUiGet(projectPath),
  setProjectUi: (projectPath: string, settings: ProjectUiSettings): Promise<void> =>
    done(commands.cucicodeProjectUiSet(projectPath, settings)),
  getUser: (): Promise<Record<string, unknown>> => narrowed<Record<string, unknown>>(commands.cucicodeUserSettingsGet()),
  setUser: (key: string, value: unknown): Promise<void> =>
    done(commands.cucicodeUserSettingsSet(key, json(value ?? null))),
};
