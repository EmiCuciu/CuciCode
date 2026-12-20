/**
 * The models chats and pipelines can start with, in one list for a picker: Claude Code's aliases, the free OpenCode
 * models the last OpenCode chat listed, and the NVIDIA NIM models. Picks are stored in CuciCode's user settings in the
 * shape the Rust core reads (`pipelineModels`, `chatDefault`, `opencodeModels`).
 */
import { MODEL_GROUPS } from '../about/modelsLogic.ts';

export const PIPELINE_MODELS_SECTION = 'pipelineModels';
export const CHAT_DEFAULT_SECTION = 'chatDefault';
export const OPENCODE_MODELS_SECTION = 'opencodeModels';
export const CLAUDE_PROVIDER = 'claude';
export const OPENCODE_PROVIDER = 'opencode';

const KEY_SEPARATOR = '|';
const NIM_PROVIDER_ID = 'nvidia';
const NIM_GROUP_TITLE = 'NVIDIA NIM';
const CLAUDE_GROUP = 'Claude';
const OPENCODE_GROUP = 'OpenCode · free';
const CLAUDE_ALIASES: ReadonlyArray<readonly [string, string]> = [
  ['default', 'Default'],
  ['opus', 'Opus'],
  ['sonnet', 'Sonnet'],
  ['haiku', 'Haiku'],
  ['opusplan', 'Opus in plan mode, Sonnet otherwise'],
];

/** A provider and one of its models; no model leaves the choice to the provider, or to the plugin's stages. */
export interface ModelPick {
  provider: string;
  model?: string;
}

/** One entry of a model picker. */
export interface ModelOption {
  key: string;
  pick: ModelPick;
  name: string;
}

interface OpenCodeModel {
  value: string;
  name: string;
}

const asRecord = (value: unknown): Record<string, unknown> => (typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Record<string, unknown>) : {});

/** The picker value of a pick: provider and model apart by `|`, as the Rust core writes it. */
export function pickKey(pick: ModelPick): string {
  return `${pick.provider}${KEY_SEPARATOR}${pick.model ?? ''}`;
}

/** The pick a picker value stands for; `null` for the empty value or a malformed one. */
export function pickFromKey(key: string): ModelPick | null {
  const at = key.indexOf(KEY_SEPARATOR);
  if (at <= 0) {
    return null;
  }
  const model = key.slice(at + 1);
  return model ? { provider: key.slice(0, at), model } : { provider: key.slice(0, at) };
}

/** A stored pick, or `null` when the value is not one. */
export function readPick(value: unknown): ModelPick | null {
  const record = asRecord(value);
  if (typeof record.provider !== 'string' || record.provider.length === 0) {
    return null;
  }
  return typeof record.model === 'string' && record.model.length > 0 ? { provider: record.provider, model: record.model } : { provider: record.provider };
}

const isNim = (model: string): boolean => model.startsWith(`${NIM_PROVIDER_ID}/`);

function openCodeModels(user: Record<string, unknown>): OpenCodeModel[] {
  const stored = user[OPENCODE_MODELS_SECTION];
  if (!Array.isArray(stored)) {
    return [];
  }
  return stored.map(asRecord).flatMap((entry) => (typeof entry.value === 'string' && typeof entry.name === 'string' ? [{ value: entry.value, name: entry.name }] : []));
}

const option = (group: string, provider: string, model: string, name: string): ModelOption => {
  const pick = { provider, model };
  return { key: pickKey(pick), pick, name: `${group} · ${name}` };
};

/** Every model a picker offers, Claude first; the free OpenCode ones appear once an OpenCode chat has listed them. */
export function modelOptions(user: Record<string, unknown>): ModelOption[] {
  const claude = CLAUDE_ALIASES.map(([alias, name]) => option(CLAUDE_GROUP, CLAUDE_PROVIDER, alias, name));
  const free = openCodeModels(user)
    .filter((model) => !isNim(model.value))
    .map((model) => option(OPENCODE_GROUP, OPENCODE_PROVIDER, model.value, model.name));
  const nim = (MODEL_GROUPS.find((group) => group.title === NIM_GROUP_TITLE)?.models ?? []).flatMap((model) =>
    model.id ? [option(NIM_GROUP_TITLE, OPENCODE_PROVIDER, `${NIM_PROVIDER_ID}/${model.id}`, model.name)] : [],
  );
  return [...claude, ...free, ...nim];
}

/** The options with `current` added at the end when no option stands for it, so a stored pick always shows. */
export function optionsWith(options: readonly ModelOption[], current: ModelPick | null): ModelOption[] {
  if (!current || options.some((entry) => entry.key === pickKey(current))) {
    return [...options];
  }
  return [...options, { key: pickKey(current), pick: current, name: current.model ?? current.provider }];
}

/** The name a picker shows for a pick. */
export function pickName(options: readonly ModelOption[], pick: ModelPick): string {
  return options.find((entry) => entry.key === pickKey(pick))?.name ?? pick.model ?? pick.provider;
}

/** The model each pipeline runs with, by pipeline name. */
export function readPipelineModels(user: Record<string, unknown>): Record<string, ModelPick> {
  return Object.fromEntries(Object.entries(asRecord(user[PIPELINE_MODELS_SECTION])).flatMap(([name, value]) => {
    const pick = readPick(value);
    return pick ? [[name, pick] as const] : [];
  }));
}

/** The pipeline models with one pipeline's pick set, or removed when `pick` is `null`. */
export function withPipelineModel(current: Record<string, ModelPick>, pipeline: string, pick: ModelPick | null): Record<string, ModelPick> {
  const next = { ...current };
  if (pick) {
    next[pipeline] = pick;
  } else {
    delete next[pipeline];
  }
  return next;
}

/** The provider and model new chats start with when their project has not chosen one. */
export function readChatDefault(user: Record<string, unknown>): ModelPick | null {
  return readPick(user[CHAT_DEFAULT_SECTION]);
}

/** What the Defaults model picker shows: the stored OpenCode default, else Claude Code's model setting. */
export function shownDefault(chatDefault: ModelPick | null, claudeModel: string | null): ModelPick | null {
  if (chatDefault) {
    return chatDefault;
  }
  return claudeModel ? { provider: CLAUDE_PROVIDER, model: claudeModel } : null;
}

/** The pipelines a settings list shows: the plugin's, then any other one that already has a model stored. */
export function listedPipelines(plugin: ReadonlyArray<{ name: string; title: string }>, stored: Record<string, ModelPick>): Array<{ name: string; title: string }> {
  const extra = Object.keys(stored)
    .filter((name) => !plugin.some((pipeline) => pipeline.name === name))
    .map((name) => ({ name, title: name }));
  return [...plugin.map(({ name, title }) => ({ name, title })), ...extra];
}
