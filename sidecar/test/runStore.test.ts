import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { StageSessions } from '../src/orchestration/runStore.ts';

describe('StageSessions', () => {
  const roots: string[] = [];
  const root = (): string => {
    const dir = mkdtempSync(join(tmpdir(), 'cucicode-stage-sessions-'));
    roots.push(dir);
    return dir;
  };

  afterEach(() => {
    for (const dir of roots.splice(0)) {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it('remembers stage sessions across instances', () => {
    const dir = root();
    new StageSessions(dir).add('stage-1');
    const reloaded = new StageSessions(dir);
    expect(reloaded.has('stage-1')).toBe(true);
    expect(reloaded.has('chat-1')).toBe(false);
  });

  it('knows nothing before the first stage ran', () => {
    expect(new StageSessions(root()).has('anything')).toBe(false);
  });

  it('keeps only the newest sessions', () => {
    const dir = root();
    const sessions = new StageSessions(dir, 2);
    sessions.add('stage-0');
    sessions.add('stage-1');
    sessions.add('stage-2');
    const reloaded = new StageSessions(dir, 2);
    expect(reloaded.has('stage-0')).toBe(false);
    expect(reloaded.has('stage-2')).toBe(true);
  });
});
