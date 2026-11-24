export interface TemplateComponent {
  id: string;
  kind: string;
  stack: string;
  path: string;
}

export interface TemplateScope {
  inputs: Record<string, unknown>;
  stages: Record<string, { report?: string; result?: Record<string, unknown> }>;
  component?: TemplateComponent | null;
  summary?: string;
}

/** The value at a dotted path: inputs.x, component.id, summary, <stage>.report or <stage>.<field>. */
export function lookup(scope: TemplateScope, path: string): unknown {
  const [head, ...rest] = path.trim().split('.');
  if (head === 'inputs') {
    return rest.length > 0 ? scope.inputs[rest.join('.')] : scope.inputs;
  }
  if (head === 'component') {
    const component = scope.component as Record<string, unknown> | null | undefined;
    return rest.length > 0 && rest[0] !== undefined ? component?.[rest[0]] : component;
  }
  if (head === 'summary') {
    return scope.summary;
  }
  const stage = head === undefined ? undefined : scope.stages[head];
  if (!stage) {
    return undefined;
  }
  if (rest.length === 0) {
    return stage.result ?? {};
  }
  if (rest[0] === 'report') {
    return stage.report;
  }
  let value: unknown = stage.result;
  for (const key of rest) {
    value = value && typeof value === 'object' ? (value as Record<string, unknown>)[key] : undefined;
  }
  return value;
}

const isEmpty = (value: unknown): boolean => value === undefined || value === null || value === '' || (Array.isArray(value) && value.length === 0);

function text(value: unknown): string {
  if (isEmpty(value)) {
    return '';
  }
  if (Array.isArray(value)) {
    return value.join(', ');
  }
  if (typeof value === 'object') {
    return JSON.stringify(value);
  }
  return String(value);
}

/** Fills `{{path}}` and `{{path|fallback}}` placeholders. Plain lookups, no expressions. */
export function fill(template: string, scope: TemplateScope): string {
  return template
    .replace(/\{\{\s*([^}|]+?)\s*(?:\|\s*([^}]*?)\s*)?\}\}/g, (_match, path: string, fallback?: string) => {
      const value = lookup(scope, path);
      return isEmpty(value) && fallback !== undefined ? fallback : text(value);
    })
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** Script arguments: a map of templates, or one template naming a whole result, which passes all its fields. */
export function fillArgs(args: Record<string, string> | string, scope: TemplateScope): Record<string, string> {
  if (typeof args === 'string') {
    const whole = /^\{\{\s*([\w-]+)\s*\}\}$/.exec(args);
    const value = whole?.[1] ? lookup(scope, whole[1]) : undefined;
    if (!value || typeof value !== 'object' || Array.isArray(value)) {
      return {};
    }
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, text(item)]));
  }
  return Object.fromEntries(Object.entries(args).map(([key, template]) => [key, fill(template, scope)]));
}

/** Whether a run_if result is true; only `true` or "true" counts. */
export function truthy(scope: TemplateScope, path: string): boolean {
  const value = lookup(scope, path);
  return value === true || value === 'true';
}
