import type { OrchestrationContext, PipelineCatalog, PipelineInput, ScriptRef } from '@cucicode/protocol';

export type FieldType = 'string' | 'boolean' | { array: 'component' } | { enum: string[] };

export interface FixRule {
  fixWith: string;
  maxRounds: number;
}

export interface ConfirmRule {
  text: string;
  unlessMode: string | null;
  show: string | null;
  edit: string | null;
  skippable: boolean;
  purpose: 'post' | 'fix';
  again: string | null;
}

interface StageBase {
  id: string;
  forEach: string | null;
  component: string | null;
  perRepo: boolean;
  perProject: boolean;
  quiet: boolean;
  scope: 'component' | 'product';
  runIf: string | null;
  runIfScript: string | null;
  skipIfSet: string | null;
  gate: boolean;
  confirm: ConfirmRule | null;
  targets: string | null;
  onFail: FixRule | null;
  onBlocking: 'stop' | 'report' | FixRule | null;
  result: Record<string, FieldType> | null;
  requireChanges: boolean;
  model: string | null;
}

export type Stage =
  | (StageBase & { kind: 'agent'; agent: string; prompt: string })
  | (StageBase & { kind: 'agentByKind'; byKind: Record<string, string>; prompt: string })
  | (StageBase & { kind: 'skill'; skill: string; prompt: string })
  | (StageBase & { kind: 'script'; script: string; args: Record<string, string> | string })
  | (StageBase & { kind: 'review'; always: string[]; when: Record<string, string[]> })
  | (StageBase & { kind: 'branch'; ticket: string | null; hotfix: string | null; name: string | null; from: string | null })
  | (StageBase & { kind: 'ask'; title: string; fields: { name: string; label: string; required: boolean }[]; prefill: string | null });

export type AgentStage = Extract<Stage, { kind: 'agent' | 'agentByKind' | 'skill' }>;

export interface PipelineDef {
  name: string;
  title: string;
  description: string;
  inputs: PipelineInput[];
  stages: Stage[];
  report: string | null;
}

const STAGE_KINDS = ['agent', 'agent_by_kind', 'skill', 'script', 'review', 'branch', 'ask'] as const;

const str = (value: unknown): string | null =>
  typeof value === 'string' && value.trim() ? value.trim() : typeof value === 'number' || typeof value === 'boolean' ? String(value) : null;
const obj = (value: unknown): Record<string, unknown> | null =>
  value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
const list = (value: unknown): string[] => (Array.isArray(value) ? value.map(str).filter((item): item is string => item !== null) : []);

/** A path that stays inside the plugin folder. */
export function insidePlugin(path: string): boolean {
  return !path.includes('..') && !path.startsWith('/') && !/^[a-zA-Z]:/.test(path) && !path.startsWith('\\');
}

/** `{ script, args }` naming a script inside the plugin; null when missing or outside it. */
export function scriptRef(raw: unknown): ScriptRef | null {
  const record = obj(raw) ?? {};
  const script = str(record.script);
  if (!script || !insidePlugin(script)) {
    return null;
  }
  const args = obj(record.args) ?? {};
  return {
    script,
    args: Object.fromEntries(
      Object.entries(args)
        .map(([key, value]) => [key, String(value ?? '')] as const)
        .filter(([key]) => /^[a-z][a-z0-9_]*$/i.test(key)),
    ),
  };
}

function fixRule(value: unknown, where: string): FixRule {
  const record = obj(value);
  const fixWith = str(record?.fix_with);
  if (!fixWith) {
    throw new Error(`${where} needs fix_with`);
  }
  const max = Number(record?.max_rounds ?? 1);
  return { fixWith, maxRounds: Number.isInteger(max) && max >= 0 && max <= 5 ? max : 1 };
}

function resultSpec(value: unknown, where: string): Record<string, FieldType> | null {
  const record = obj(value);
  if (!record) {
    return null;
  }
  const out: Record<string, FieldType> = {};
  for (const [key, type] of Object.entries(record)) {
    const typed = obj(type);
    if (type === 'string' || type === 'boolean') {
      out[key] = type;
    } else if (typed?.array === 'component') {
      out[key] = { array: 'component' };
    } else if (Array.isArray(typed?.enum)) {
      out[key] = { enum: list(typed.enum) };
    } else {
      throw new Error(`${where}: result field "${key}" has an unknown type`);
    }
  }
  return out;
}

function parseInput(name: string, value: unknown): PipelineInput {
  const record = obj(value) ?? {};
  const pick = record.type === 'pick' ? scriptRef({ script: record.source, args: record.args }) : null;
  if (record.type === 'pick' && !pick) {
    throw new Error(`input "${name}": a pick needs source, a script inside the plugin`);
  }
  const type = record.type === 'text' || record.type === 'component' || record.type === 'toggle' || record.type === 'pick' ? record.type : 'line';
  const fallback = record.default;
  return {
    name,
    label: str(record.label) ?? name,
    type,
    placeholder: str(record.placeholder) ?? '',
    required: record.required === true,
    default: typeof fallback === 'boolean' || typeof fallback === 'string' ? fallback : type === 'toggle' ? false : '',
    pick,
  };
}

export function parseStage(raw: unknown): Stage {
  const record = obj(raw);
  const id = str(record?.id);
  if (!record || !id) {
    throw new Error('a stage without an id');
  }
  const where = `stage "${id}"`;
  const confirm = obj(record.confirm);
  const base: StageBase = {
    id,
    forEach: str(record.for_each),
    component: str(record.component),
    perRepo: record.per === 'repo',
    perProject: record.per === 'project',
    quiet: record.quiet === true,
    scope: record.scope === 'product' ? 'product' : 'component',
    runIf: str(record.run_if),
    runIfScript: str(record.run_if_script),
    skipIfSet: str(record.skip_if_set),
    gate: record.gate === 'approve',
    confirm: confirm
      ? {
          text: str(confirm.text) ?? 'Continue?',
          unlessMode: str(confirm.unless_mode),
          show: str(confirm.show),
          edit: str(confirm.edit),
          skippable: confirm.skippable === true,
          purpose: confirm.purpose === 'fix' ? 'fix' : 'post',
          again: str(confirm.again),
        }
      : null,
    targets: str(record.targets),
    onFail: record.on_fail ? fixRule(record.on_fail, `${where} on_fail`) : null,
    onBlocking:
      record.on_blocking === 'stop' || record.on_blocking === 'report'
        ? record.on_blocking
        : record.on_blocking
          ? fixRule(record.on_blocking, `${where} on_blocking`)
          : null,
    result: resultSpec(record.result, where),
    requireChanges: record.require_changes === true,
    model: str(record.model),
  };
  const kinds = STAGE_KINDS.filter((kind) => record[kind] !== undefined);
  if (kinds.length !== 1) {
    throw new Error(`${where} needs exactly one of ${STAGE_KINDS.join(', ')}`);
  }
  const prompt = str(record.prompt) ?? '';
  switch (kinds[0]) {
    case 'agent':
      return { ...base, kind: 'agent', agent: str(record.agent) ?? '', prompt };
    case 'agent_by_kind': {
      const map = obj(record.agent_by_kind);
      if (!map) {
        throw new Error(`${where}: agent_by_kind must map component kinds to agents`);
      }
      return { ...base, kind: 'agentByKind', byKind: Object.fromEntries(Object.entries(map).map(([kind, agent]) => [kind, str(agent) ?? ''])), prompt };
    }
    case 'skill':
      return { ...base, kind: 'skill', skill: str(record.skill) ?? '', prompt };
    case 'script': {
      const script = str(record.script) ?? '';
      if (!insidePlugin(script)) {
        throw new Error(`${where}: the script must be inside the plugin`);
      }
      const args =
        typeof record.args === 'string'
          ? record.args
          : Object.fromEntries(Object.entries(obj(record.args) ?? {}).map(([key, value]) => [key, str(value) ?? '']));
      return { ...base, kind: 'script', script, args };
    }
    case 'review': {
      const review = obj(record.review) ?? {};
      const when = Object.fromEntries(Object.entries(obj(review.when) ?? {}).map(([reviewer, checks]) => [reviewer, list(checks)]));
      return { ...base, kind: 'review', always: list(review.always), when };
    }
    case 'branch': {
      const branch = obj(record.branch) ?? {};
      return { ...base, kind: 'branch', ticket: str(branch.ticket), hotfix: str(branch.hotfix), name: str(branch.name), from: str(branch.from) };
    }
    default: {
      const ask = obj(record.ask) ?? {};
      const fields = Object.entries(obj(ask.fields) ?? {}).map(([name, field]) => ({
        name,
        label: str(obj(field)?.label) ?? name,
        required: obj(field)?.required === true,
      }));
      return { ...base, kind: 'ask', title: str(ask.title) ?? id, fields, prefill: str(ask.prefill) };
    }
  }
}

function checkReferences(file: string, stages: Stage[], report: string | null): void {
  const ids = new Set<string>();
  for (const stage of stages) {
    if (ids.has(stage.id)) {
      throw new Error(`${file}: two stages are called "${stage.id}"`);
    }
    ids.add(stage.id);
  }
  for (const stage of stages) {
    for (const rule of [stage.onFail, typeof stage.onBlocking === 'string' ? null : stage.onBlocking]) {
      if (rule && !ids.has(rule.fixWith)) {
        throw new Error(`${file}: stage "${stage.id}" fixes with "${rule.fixWith}", which isn't a stage`);
      }
    }
    if (stage.confirm?.show && !ids.has(stage.confirm.show)) {
      throw new Error(`${file}: stage "${stage.id}" shows "${stage.confirm.show}", which isn't a stage`);
    }
    const [from, key, ...more] = stage.confirm?.edit?.split('.') ?? [];
    if (stage.confirm?.edit && (!from || !ids.has(from) || !key || more.length > 0)) {
      throw new Error(`${file}: stage "${stage.id}" edits "${stage.confirm.edit}"; it must be <stage>.<key> of an earlier stage`);
    }
  }
  if (report && !ids.has(report)) {
    throw new Error(`${file}: report names "${report}", which isn't a stage`);
  }
}

/** A pipeline from its parsed YAML. Refuses a stage the engine cannot run, naming the reason; nothing is guessed. */
export function parsePipeline(raw: unknown, file = 'pipeline'): PipelineDef {
  const record = obj(raw);
  const name = str(record?.name);
  if (!record || !name) {
    throw new Error(`${file}: needs a name`);
  }
  const stages = (Array.isArray(record.stages) ? record.stages : []).map((stage, index) => {
    try {
      return parseStage(stage);
    } catch (error) {
      throw new Error(`${file}: ${(error as Error).message} (stage ${index + 1})`);
    }
  });
  if (stages.length === 0) {
    throw new Error(`${file}: has no stages`);
  }
  const report = str(record.report);
  checkReferences(file, stages, report);
  const inputs = Object.entries(obj(record.inputs) ?? {}).map(([key, value]) => {
    try {
      return parseInput(key, value);
    } catch (error) {
      throw new Error(`${file}: ${(error as Error).message}`);
    }
  });
  return { name, report, title: str(record.title) ?? name, description: str(record.description) ?? '', inputs, stages };
}

/** Every pipeline the plugin lists; broken files are reported, not thrown. */
export function loadPipelines(pipelines: OrchestrationContext['pipelines']): { defs: PipelineDef[]; problems: string[] } {
  const defs: PipelineDef[] = [];
  const problems: string[] = [];
  for (const source of pipelines) {
    if (source.error) {
      problems.push(`${source.file}: ${source.error}`);
      continue;
    }
    try {
      defs.push(parsePipeline(source.definition, source.file));
    } catch (error) {
      problems.push((error as Error).message);
    }
  }
  return { defs, problems };
}

export function catalog(pipelines: OrchestrationContext['pipelines']): PipelineCatalog {
  const { defs, problems } = loadPipelines(pipelines);
  return {
    pipelines: defs.map((def) => ({ name: def.name, title: def.title, description: def.description, inputs: def.inputs, stages: def.stages.map((stage) => stage.id) })),
    problems,
  };
}
