import type { PipelineInput, PipelineSummary, PostedComment, ReviewDraft, RunView, StageView } from '@cucicode/protocol';
import type { ArgValues, BranchPr, CommandArg, OrchestrationOverview, PickGroup, PluginCommand, PluginSetting, RepoState, SettingOption, TasksSource, TrackerTask } from './types.ts';

/** A field of a command or pipeline form, whichever declared it. */
export interface FormField {
  name: string;
  label: string;
  type: CommandArg['type'] | PipelineInput['type'];
  placeholder: string;
  required: boolean;
  default: string | boolean;
}

const str = (value: unknown): string => (typeof value === 'string' ? value : '');

export function commandFields(command: PluginCommand): FormField[] {
  return command.args.map((arg) => ({ ...arg, default: arg.type === 'toggle' ? false : '' }));
}

export function pipelineFields(pipeline: PipelineSummary): FormField[] {
  return pipeline.inputs.map((input) => ({ name: input.name, label: input.label, type: input.type, placeholder: input.placeholder, required: input.required, default: input.default }));
}

export function initialValues(fields: FormField[], given: ArgValues = {}): ArgValues {
  return Object.fromEntries(fields.map((field) => [field.name, given[field.name] ?? field.default]));
}

/** The label of the first required field left empty, or null when the form can be sent. */
export function missingRequired(fields: FormField[], values: ArgValues): string | null {
  const missing = fields.find((field) => field.required && field.type !== 'toggle' && String(values[field.name] ?? '').trim() === '');
  return missing ? missing.label : null;
}

/** Fills `{{args.x}}` in an agent command's prompt. */
export function fillPrompt(prompt: string, args: ArgValues): string {
  return prompt.replace(/\{\{\s*args\.([a-z0-9_]+)\s*\}\}/gi, (_match, name: string) => String(args[name] ?? ''));
}

/** What a skill or agent command sends to the chat session. */
export function sessionText(pluginName: string, command: PluginCommand, args: ArgValues): string {
  const values = command.args.map((arg) => args[arg.name]).filter((value) => value !== undefined && value !== false && String(value).trim() !== '');
  if (command.kind === 'skill') {
    return [`/${pluginName}:${command.target}`, ...values.map(String)].join(' ');
  }
  return `Use the ${pluginName}:${command.target} agent for this:\n\n${fillPrompt(command.prompt ?? '', args)}`;
}

export function parseOptions(data: Record<string, unknown> | null): SettingOption[] {
  const raw = Array.isArray(data?.options) ? data.options : [];
  return raw
    .map((option: unknown) => {
      const record = (option ?? {}) as Record<string, unknown>;
      const value = str(record.value);
      return value ? { value, label: str(record.label) || value } : null;
    })
    .filter((option): option is SettingOption => option !== null);
}

export function parsePickGroups(data: Record<string, unknown> | null): PickGroup[] {
  const raw = Array.isArray(data?.groups) ? data.groups : [];
  return raw.map((group: unknown, index) => {
    const record = (group ?? {}) as Record<string, unknown>;
    const items = (Array.isArray(record.items) ? record.items : [])
      .map((item: unknown) => {
        const entry = (item ?? {}) as Record<string, unknown>;
        const value = str(entry.value);
        const fill = entry.fill && typeof entry.fill === 'object' ? (entry.fill as Record<string, unknown>) : {};
        return value ? { value, label: str(entry.label) || value, detail: str(entry.detail), fill: Object.fromEntries(Object.entries(fill).map(([key, text]) => [key, String(text ?? '')])) } : null;
      })
      .filter((item): item is PickGroup['items'][number] => item !== null);
    return { id: str(record.id) || String(index), label: str(record.label) || `Group ${index + 1}`, items };
  });
}

export function filterPick(groups: PickGroup[], search: string): PickGroup[] {
  const needle = search.trim().toLowerCase();
  if (!needle) {
    return groups;
  }
  return groups.map((group) => ({ ...group, items: group.items.filter((item) => `${item.value} ${item.label} ${item.detail}`.toLowerCase().includes(needle)) }));
}

/** The repos pipelines and sessions work in: git repos the user kept in the project. */
export function workRepos(overview: OrchestrationOverview | null): RepoState[] {
  return (overview?.repos ?? []).filter((repo) => repo.git && repo.included);
}

export function notOnboarded(overview: OrchestrationOverview | null): RepoState[] {
  if (!overview?.manifest.onboarding) {
    return [];
  }
  return workRepos(overview).filter((repo) => !repo.onboarded);
}

export function componentIds(overview: OrchestrationOverview | null): string[] {
  return [...new Set(workRepos(overview).flatMap((repo) => repo.components))].sort();
}

/** The plugin settings that apply now: a setting with `when` shows only while those settings have those values. */
export function visibleSettings(overview: OrchestrationOverview | null): PluginSetting[] {
  const settings = overview?.manifest.settings ?? [];
  const valueOf = (id: string): string => {
    const setting = settings.find((item) => item.id === id);
    return String(overview?.values[id] ?? setting?.default ?? '');
  };
  return settings.filter((setting) => Object.entries(setting.when ?? {}).every(([id, expected]) => settings.some((item) => item.id === id) && valueOf(id) === expected));
}

/** One line about a repo's branch flow and components, as Settings shows it. */
export function repoDetails(repo: RepoState): string[] {
  const lines: string[] = [];
  if (repo.base) {
    const flow = [`base ${repo.base}`];
    if (repo.protected.length > 0) {
      flow.push(`protected ${repo.protected.join(', ')}`);
    }
    if (repo.hotfixBase) {
      flow.push(`hotfix from ${repo.hotfixBase}`);
    }
    lines.push(flow.join(' · '));
  }
  if (repo.components.length > 0) {
    lines.push(`components: ${repo.components.map((id, index) => (repo.stacks[index] ? `${id} (${repo.stacks[index]})` : id)).join(', ')}`);
  }
  return lines;
}

export function missingSecrets(overview: OrchestrationOverview | null): string[] {
  return (overview?.manifest.secrets ?? []).filter((secret) => !overview?.secretsSet.includes(secret.env)).map((secret) => secret.label);
}

export function isActive(run: RunView): boolean {
  return run.status === 'running' || run.status === 'waiting';
}

/** Runs of one chat, oldest first, so they read like the conversation. */
/** How tall the pipeline pane above a chat grows before it scrolls, until its edge is dragged. */
export const PANE_DEFAULT_MAX_HEIGHT = 480;

/** What a failed stage's agents are told when the person resumes it: go on in the same session instead of starting over. */
export const CONTINUE_INSTRUCTIONS =
  'Your previous turn stopped before you finished, for example on a usage limit. Continue the task from where you left off: the changes you already made are still in the working tree, so check them and go on instead of starting over.';

const PANE_MIN_HEIGHT = 80;
const CHAT_MIN_HEIGHT = 220;

/** The pipeline pane's height for a drag that wants `wanted` pixels, keeping room for the chat in a `viewport` this tall. */
export function paneHeight(wanted: number, viewport: number): number {
  return Math.min(Math.max(wanted, PANE_MIN_HEIGHT), Math.max(PANE_MIN_HEIGHT, viewport - CHAT_MIN_HEIGHT));
}

export function runsOfChat(runs: Record<string, RunView>, chatId: string): RunView[] {
  return Object.values(runs)
    .filter((run) => run.chatId === chatId)
    .sort((left, right) => left.createdAt - right.createdAt);
}

/** The project a chat belongs to: the main chat has the project's id, a worker chat starts with it. */
export function projectOfChat(projectIds: string[], chatId: string): string | null {
  return projectIds.find((id) => id === chatId) ?? projectIds.find((id) => chatId.startsWith(id)) ?? null;
}

/** Commands grouped the way the bar shows them: pipelines first, then the rest. */
export function orderedCommands(commands: PluginCommand[]): PluginCommand[] {
  const rank: Record<PluginCommand['kind'], number> = { pipeline: 0, agent: 1, skill: 2, script: 3 };
  return [...commands].sort((left, right) => rank[left.kind] - rank[right.kind]);
}

/** A path as a lookup key: the same folder written with either slash or case matches. */
export function pathKey(path: string): string {
  return path.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();
}

const num = (value: unknown): number => (typeof value === 'number' && Number.isFinite(value) ? value : 0);

/** The `prs` script's answer, keyed by repo path. */
export function parseBranchPrs(data: Record<string, unknown> | null): Record<string, BranchPr | null> {
  const repos = Array.isArray(data?.repos) ? data.repos : [];
  const entries = repos.flatMap((raw: unknown) => {
    const record = (raw ?? {}) as Record<string, unknown>;
    const repo = str(record.repo);
    if (!repo) {
      return [];
    }
    const pr = record.pr && typeof record.pr === 'object' ? (record.pr as Record<string, unknown>) : null;
    const id = pr ? String(pr.id ?? '') : '';
    const value: BranchPr | null = pr && id ? { id, title: str(pr.title), url: str(pr.url), destination: str(pr.destination), approvals: num(pr.approvals), others: num(pr.others) } : null;
    return [[pathKey(repo), value] as const];
  });
  return Object.fromEntries(entries);
}

/** The `tasks` script's answer; entries without an id are skipped. */
export function parseTasks(data: Record<string, unknown> | null): TrackerTask[] {
  const raw = Array.isArray(data?.tasks) ? data.tasks : [];
  return raw.flatMap((item: unknown) => {
    const record = (item ?? {}) as Record<string, unknown>;
    const id = str(record.id);
    if (!id) {
      return [];
    }
    const fill = record.fill && typeof record.fill === 'object' ? (record.fill as Record<string, unknown>) : {};
    return [
      {
        id,
        title: str(record.title) || id,
        kind: str(record.kind),
        state: str(record.state),
        stateType: str(record.stateType),
        assignee: str(record.assignee),
        mine: record.mine === true,
        priority: num(record.priority),
        labels: Array.isArray(record.labels) ? record.labels.map(String) : [],
        url: str(record.url),
        fill: Object.fromEntries(Object.entries(fill).map(([key, text]) => [key, String(text ?? '')])),
      },
    ];
  });
}

/** Urgent first (priority 1 is the most urgent, 0 means none), then by id. */
export function sortTasks(tasks: TrackerTask[]): TrackerTask[] {
  const rank = (task: TrackerTask): number => (task.priority > 0 ? task.priority : Number.MAX_SAFE_INTEGER);
  return [...tasks].sort((left, right) => rank(left) - rank(right) || left.id.localeCompare(right.id, undefined, { numeric: true }));
}

export function filterTasks(tasks: TrackerTask[], mineOnly: boolean, search: string): TrackerTask[] {
  const needle = search.trim().toLowerCase();
  return tasks.filter((task) => (!mineOnly || task.mine) && (!needle || `${task.id} ${task.title} ${task.state} ${task.assignee} ${task.labels.join(' ')}`.toLowerCase().includes(needle)));
}

/** The pipeline a task runs by default (first one whose kind matches, else one without a kind) and the others to switch to. */
export function pipelinesForTask(source: TasksSource, task: TrackerTask): { pipeline: string; alternatives: string[] } | null {
  const chosen = source.pipelines.find((entry) => entry.kind !== null && entry.kind === task.kind) ?? source.pipelines.find((entry) => entry.kind === null) ?? source.pipelines[0];
  if (!chosen) {
    return null;
  }
  return { pipeline: chosen.pipeline, alternatives: [...new Set(source.pipelines.map((entry) => entry.pipeline))] };
}

/** The values a task's Run fills into the pipeline's start form. */
export function taskInputs(source: TasksSource, task: TrackerTask): ArgValues {
  return { ...task.fill, [source.input]: task.id };
}

/** The pipeline history order: running and waiting runs first, then the rest, newest first. */
export function historyOrder(runs: RunView[]): RunView[] {
  return [...runs].sort((left, right) => Number(isActive(right)) - Number(isActive(left)) || right.createdAt - left.createdAt);
}

/** A run's name in lists: its chat's title ("NEX-142 · Ship a ticket"), else the pipeline's title. */
export function runLabel(run: Pick<RunView, 'chatTitle' | 'title'>): string {
  return run.chatTitle || run.title;
}

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;

/** How long a run took, or has been going, as "45s", "12m" or "1h 05m". */
export function runDuration(run: RunView, now: number = Date.now()): string {
  const end = run.endedAt ?? (isActive(run) ? now : run.updatedAt);
  const elapsed = Math.max(0, end - run.createdAt);
  if (elapsed < MINUTE_MS) {
    return `${Math.round(elapsed / 1000)}s`;
  }
  if (elapsed < HOUR_MS) {
    return `${Math.round(elapsed / MINUTE_MS)}m`;
  }
  return `${Math.floor(elapsed / HOUR_MS)}h ${String(Math.round((elapsed % HOUR_MS) / MINUTE_MS)).padStart(2, '0')}m`;
}

/** A comment card's state while the user edits it. */
export interface CardDraft {
  ticked: boolean;
  text: string;
  blocking: boolean;
}

/** Where a comment goes: "repo PR #12 · path/File.java:42", or the file alone for a whole-file comment. */
export function commentPlace(comment: ReviewDraft): string {
  const where = comment.line > 0 ? `${comment.file}:${comment.line}` : comment.file;
  return [comment.repoName, comment.pr ? `PR #${comment.pr}` : null].filter(Boolean).join(' ') + ` · ${where}`;
}

/** The ticked cards with text, as the run's answer sends them. */
export function sentComments(comments: ReviewDraft[], drafts: Record<string, CardDraft>): { id: string; text: string; blocking: boolean }[] {
  return comments.flatMap((comment) => {
    const draft = drafts[comment.id];
    return draft?.ticked && draft.text.trim() ? [{ id: comment.id, text: draft.text.trim(), blocking: draft.blocking }] : [];
  });
}

/** A stage's cost line: "2m · 14 turns · $0.42"; empty when it has not run. */
export function stageMeta(stage: Pick<StageView, 'ms' | 'turns' | 'cost'>): string {
  const parts: string[] = [];
  if (stage.ms > 0) {
    parts.push(stage.ms < MINUTE_MS ? `${Math.round(stage.ms / 1000)}s` : `${Math.round(stage.ms / MINUTE_MS)}m`);
  }
  if (stage.turns > 0) {
    parts.push(`${stage.turns} turn${stage.turns === 1 ? '' : 's'}`);
  }
  if (stage.cost > 0) {
    parts.push(`$${stage.cost.toFixed(2)}`);
  }
  return parts.join(' · ');
}

/** The file a stage's exported report is saved as: "NEX-142-plan.md", or the pipeline's name without a ticket. */
export function reportFileName(run: Pick<RunView, 'inputs' | 'pipeline'>, stageId: string): string {
  const ticket = typeof run.inputs.ticket === 'string' ? run.inputs.ticket.trim() : '';
  const name = `${ticket || run.pipeline}-${stageId}`
    .replace(/[^\w.-]+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^[-.]+|[-.]+$/g, '');
  return `${name || 'report'}.md`;
}

/** An exported report: a heading naming the run and the stage, then the report as the agent wrote it. */
export function reportMarkdown(run: Pick<RunView, 'chatTitle' | 'title'>, stageId: string, report: string): string {
  return `# ${runLabel(run)}: ${stageId}\n\n${report.trim()}\n`;
}

/** What a running stage's agents are doing now, one line per agent; empty when it isn't running. */
export function stageActivity(stage: Pick<StageView, 'activity'>): string[] {
  return (stage.activity ?? '').split('\n').filter((line) => line.trim() !== '');
}

/** "1 step", "12 steps"; empty before the first. */
export function stepCount(steps: number): string {
  return steps > 0 ? `${steps} step${steps === 1 ? '' : 's'}` : '';
}

/** A running stage's activity on one line, for lists: "Read src/a.ts · 12 steps". */
export function activitySummary(stage: Pick<StageView, 'activity' | 'steps'>): string {
  return [...stageActivity(stage), stepCount(stage.steps)].filter(Boolean).join(' · ');
}

/** The stages a run card lists: quiet ones only while they run, fail or wait on the user. */
export function shownStages(stages: StageView[]): StageView[] {
  return stages.filter((stage) => !stage.quiet || stage.status === 'running' || stage.status === 'failed' || stage.status === 'waiting');
}

const RUN_CHAT_MARK = '::run:';

/** The id of a run's own chat: it belongs to the project, apart from its main conversation. */
export function runChatId(projectId: string, key: string): string {
  return `${projectId}${RUN_CHAT_MARK}${key}`;
}

export function isRunChat(chatId: string): boolean {
  return chatId.includes(RUN_CHAT_MARK);
}

/** The run chats the tabs show: those of running or waiting runs, and the one open now. */
export function runChatTabs(runs: RunView[], openChatId: string | null): RunView[] {
  return historyOrder(runs.filter((run) => isRunChat(run.chatId) && (isActive(run) || run.chatId === openChatId))).filter(
    (run, index, list) => list.findIndex((other) => other.chatId === run.chatId) === index,
  );
}

/** The plugin whose GitHub workflow a project can use instead of a team plugin (Settings → Personal projects). */
export const PERSONAL_PLUGIN = 'cucicode-extras';

/** What became of a sent comment, as its card says it: posted, already on the PR (and by whom), refused, or no answer. */
export function postedStatus(result: PostedComment | null): { label: string; tone: 'ok' | 'muted' | 'bad' } {
  if (!result) {
    return { label: 'no answer', tone: 'muted' };
  }
  if (result.duplicate) {
    return { label: `already on the PR (${result.duplicate})`, tone: 'muted' };
  }
  return result.ok ? { label: 'posted', tone: 'ok' } : { label: 'refused', tone: 'bad' };
}
