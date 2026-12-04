import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import type { RunState } from './engine.ts';

export const KEPT_RUNS = 300;
export const KEPT_STAGE_SESSIONS = 5000;

/** Where CuciCode keeps pipeline runs and their files: outside every repo, next to Claude Code's own data. */
export function runsRoot(env: NodeJS.ProcessEnv = process.env): string {
  return join(env.CLAUDE_CONFIG_DIR ?? join(homedir(), '.claude'), 'cucicode', 'runs');
}

/** The SDK sessions pipeline stages ran in, kept so the project's session list can leave them out. */
export class StageSessions {
  private readonly file: string;
  private ids: string[] | null = null;

  constructor(
    private readonly root: string,
    private readonly kept: number = KEPT_STAGE_SESSIONS,
  ) {
    this.file = join(root, 'stage-sessions.json');
  }

  has(sessionId: string): boolean {
    return this.loaded().includes(sessionId);
  }

  add(sessionId: string): void {
    const ids = this.loaded();
    if (ids.includes(sessionId)) {
      return;
    }
    this.ids = [...ids, sessionId].slice(-this.kept);
    mkdirSync(this.root, { recursive: true });
    const temporary = `${this.file}.tmp`;
    writeFileSync(temporary, JSON.stringify({ sessions: this.ids }));
    renameSync(temporary, this.file);
  }

  private loaded(): string[] {
    if (this.ids === null) {
      try {
        const value = JSON.parse(readFileSync(this.file, 'utf8')) as { sessions?: unknown };
        this.ids = Array.isArray(value.sessions) ? value.sessions.filter((id): id is string => typeof id === 'string') : [];
      } catch {
        this.ids = [];
      }
    }
    return this.ids;
  }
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
