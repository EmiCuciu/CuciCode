import { isAbsolute, relative } from 'node:path';

export const STEP_TEXT_MAX = 100;

const FILE_TOOLS = new Set(['Read', 'Write', 'Edit', 'MultiEdit', 'NotebookEdit']);
const PREFERRED_FIELDS = ['command', 'description', 'pattern', 'skill', 'url', 'query', 'prompt'];
const MCP_PREFIX = /^mcp__.+?__/;

const flat = (text: string): string => {
  const line = text.replace(/\s+/g, ' ').trim();
  return line.length > STEP_TEXT_MAX ? `${line.slice(0, STEP_TEXT_MAX - 1)}…` : line;
};

/** A path as short as it reads well: relative to the agent's folder when inside it, with forward slashes. */
function shortPath(path: string, cwd: string): string {
  const inside = isAbsolute(path) ? relative(cwd, path) : path;
  const shown = inside && !inside.startsWith('..') && !isAbsolute(inside) ? inside : path;
  return shown.replace(/\\/g, '/');
}

/** One tool call of a stage's agent as a short line for its live activity: "Read src/a.ts", "Bash: mvn test". */
export function stepLine(toolName: string, input: Record<string, unknown>, cwd: string): string {
  const name = toolName.replace(MCP_PREFIX, '');
  const path = input.file_path ?? input.notebook_path;
  if (FILE_TOOLS.has(name) && typeof path === 'string' && path.trim()) {
    return flat(`${name} ${shortPath(path, cwd)}`);
  }
  const field = PREFERRED_FIELDS.map((key) => input[key]).find((value): value is string => typeof value === 'string' && value.trim() !== '');
  return field ? flat(`${name}: ${field}`) : name;
}
