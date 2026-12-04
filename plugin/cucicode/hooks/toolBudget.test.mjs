import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { budgetSettings, decideToolCall, fileCounter, startTurn } from './toolBudget.mjs';

const hook = fileURLToPath(new URL('./count-tools.mjs', import.meta.url));

function project(shared, personal) {
  const dir = mkdtempSync(join(tmpdir(), 'cucicode-budget-'));
  mkdirSync(join(dir, '.claude', 'cucicode'), { recursive: true });
  if (shared) {
    writeFileSync(join(dir, '.claude', 'cucicode', 'settings.json'), JSON.stringify({ budget: shared }));
  }
  if (personal) {
    writeFileSync(join(dir, '.claude', 'cucicode', 'settings.local.json'), JSON.stringify({ budget: personal }));
  }
  return dir;
}

const call = (dir, extra = {}) => ({ session_id: 'session-1', cwd: dir, tool_name: 'Read', ...extra });

test('reads the limit with the personal file winning and ignores bad values', () => {
  const dir = project({ toolCallsPerTurn: 10, overToolLimit: 'block' }, { toolCallsPerTurn: 4 });
  try {
    assert.deepEqual(budgetSettings(dir), { limit: 4, overLimit: 'block' });
    writeFileSync(join(dir, '.claude', 'cucicode', 'settings.local.json'), JSON.stringify({ budget: { toolCallsPerTurn: -1, overToolLimit: 'maybe' } }));
    assert.deepEqual(budgetSettings(dir), { limit: 10, overLimit: 'block' });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('allows calls up to the limit, then answers with the configured action until the next turn', () => {
  const dir = project({ toolCallsPerTurn: 2 });
  const counter = fileCounter(join(dir, 'counts'));
  try {
    startTurn(call(dir), {}, counter);
    assert.equal(decideToolCall(call(dir), {}, counter), null);
    assert.equal(decideToolCall(call(dir), {}, counter), null);
    assert.equal(decideToolCall(call(dir), {}, counter)?.action, 'ask');
    assert.equal(decideToolCall(call(dir, { agent_id: 'sub-1' }), {}, counter), null);
    startTurn(call(dir), {}, counter);
    assert.equal(decideToolCall(call(dir), {}, counter), null);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('does nothing when the limit is off', () => {
  const dir = project(null, null);
  const counter = fileCounter(join(dir, 'counts'));
  try {
    for (let index = 0; index < 5; index += 1) {
      assert.equal(decideToolCall(call(dir), {}, counter), null);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the hook blocks with exit code 2 when the project says block', () => {
  const dir = project({ toolCallsPerTurn: 0 }, { toolCallsPerTurn: 1, overToolLimit: 'block' });
  const session = `budget-${process.pid}-${Date.now()}`;
  try {
    const run = () => spawnSync(process.execPath, [hook], { input: JSON.stringify({ ...call(dir), session_id: session }), encoding: 'utf8', env: { ...process.env, CLAUDE_PROJECT_DIR: dir } });
    assert.equal(run().status, 0);
    const blocked = run();
    assert.equal(blocked.status, 2);
    assert.match(blocked.stderr, /limit set in CuciCode/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(join(tmpdir(), 'cucicode-tool-budget', `${session}.count`), { force: true });
  }
});
