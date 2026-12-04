import type { PipelineInput, PipelineSummary, RunView } from '@cucicode/protocol';
import type { ArgValues, CommandArg, OrchestrationOverview, PickGroup, PluginCommand, PluginSetting, RepoState, SettingOption } from './types.ts';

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
