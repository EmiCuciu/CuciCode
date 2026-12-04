export type MemoryLoading = 'always' | 'index' | 'onDemand';
export type MemoryGroup = 'memory' | 'instructions' | 'rules';

export interface MemoryFile {
  group: MemoryGroup;
  scope: 'managed' | 'user' | 'project' | 'local';
  label: string;
  path: string;
  text: string;
  tokens: number;
  loading: MemoryLoading;
  editable: boolean;
}

export interface MemoryOverview {
  memoryDir: string | null;
  files: MemoryFile[];
}

export const GROUP_TITLE: Record<MemoryGroup, string> = {
  memory: 'Auto memory',
  instructions: 'Instructions (CLAUDE.md)',
  rules: 'Rules',
};

export const GROUP_NOTE: Record<MemoryGroup, string> = {
  memory: 'What Claude Code wrote down about this project across sessions. The start of MEMORY.md loads in every session; each memory file is read only when Claude needs it.',
  instructions: 'Loaded in full at the start of every session, at every scope.',
  rules: 'Loaded at the start of every session, except rules with a paths: list, which load when Claude works on matching files.',
};

export const LOADING_LABEL: Record<MemoryLoading, string> = {
  always: 'every session',
  index: 'every session (start of the file)',
  onDemand: 'when needed',
};

export const GROUP_ORDER: MemoryGroup[] = ['memory', 'instructions', 'rules'];

/** Tokens the listed files add to every session before the first message. */
export function sessionTokens(files: MemoryFile[]): number {
  return files.reduce((total, file) => total + file.tokens, 0);
}

export function filesOf(files: MemoryFile[], group: MemoryGroup): MemoryFile[] {
  return files.filter((file) => file.group === group);
}

const NAME = /^[A-Za-z0-9][A-Za-z0-9_-]{0,79}$/;

/** A memory name as a file name: lower case, words joined by -, or null when nothing usable is left. */
export function memoryName(title: string): string | null {
  const name = title
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 80)
    .replace(/-+$/, '');
  return NAME.test(name) ? name : null;
}
