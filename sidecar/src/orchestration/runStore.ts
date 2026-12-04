import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import type { RunState } from './engine.ts';

export const KEPT_RUNS = 300;

/** Where CuciCode keeps pipeline runs and their files: outside every repo, next to Claude Code's own data. */
export function runsRoot(env: NodeJS.ProcessEnv = process.env): string {
  return join(env.CLAUDE_CONFIG_DIR ?? join(homedir(), '.claude'), 'cucicode', 'runs');
}

/** Saves and loads one project's runs, keeping the newest KEPT_RUNS; runs saved by older versions load as they are. */
export class RunStore {
  private readonly file: string;

  constructor(
    private readonly root: string,
    projectPath: string,
  ) {
    const key = createHash('sha256').update(projectPath.replace(/\\/g, '/').toLowerCase()).digest('hex').slice(0, 16);
    this.file = join(root, `project-${key}.json`);
  }

  load(): RunState[] {
    try {
      const value = JSON.parse(readFileSync(this.file, 'utf8')) as { runs?: RunState[] };
      return Array.isArray(value.runs) ? value.runs : [];
    } catch {
      return [];
    }
  }

  save(runs: RunState[]): void {
    const kept = [...runs].sort((left, right) => right.createdAt - left.createdAt).slice(0, KEPT_RUNS);
    mkdirSync(this.root, { recursive: true });
    const temporary = `${this.file}.tmp`;
    writeFileSync(temporary, JSON.stringify({ runs: kept }));
    renameSync(temporary, this.file);
  }
}
