import { appendFileSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const OVER_LIMIT_ACTIONS = ['ask', 'block'];
export const MAX_TOOL_CALLS_PER_TURN = 500;
const COUNTER_FOLDER = 'cucicode-tool-budget';

function readJson(file) {
  try {
    return JSON.parse(readFileSync(file, 'utf8').replace(/^﻿/, ''));
  } catch {
    return null;
  }
}

/** The per-turn tool call limit from the project's shared and personal CuciCode settings; personal wins, 0 means off. */
export function budgetSettings(projectDir) {
  let limit = 0;
  let overLimit = 'ask';
  for (const name of ['settings.json', 'settings.local.json']) {
    const budget = readJson(join(projectDir, '.claude', 'cucicode', name))?.budget;
    const value = budget?.toolCallsPerTurn;
    if (Number.isInteger(value) && value >= 0 && value <= MAX_TOOL_CALLS_PER_TURN) {
      limit = value;
    }
    if (OVER_LIMIT_ACTIONS.includes(budget?.overToolLimit)) {
      overLimit = budget.overToolLimit;
    }
  }
  return { limit, overLimit };
}

/** Counts the main session's tool calls per turn in one file per session; each call appends one byte, so parallel calls are counted without a race. */
export function fileCounter(root = join(tmpdir(), COUNTER_FOLDER)) {
  const file = (sessionId) => join(root, `${sessionId.replace(/[^\w-]/g, '_')}.count`);
  return {
    reset(sessionId) {
      mkdirSync(root, { recursive: true });
      writeFileSync(file(sessionId), '');
    },
    add(sessionId) {
      mkdirSync(root, { recursive: true });
      appendFileSync(file(sessionId), '.');
      return statSync(file(sessionId)).size;
    },
  };
}

function projectDirOf(event, env) {
  return env.CLAUDE_PROJECT_DIR || (typeof event?.cwd === 'string' ? event.cwd : process.cwd());
}

const sessionOf = (event) => (typeof event?.session_id === 'string' && event.session_id.length > 0 ? event.session_id : null);

/** UserPromptSubmit: a new turn starts with no tool calls spent. */
export function startTurn(event, env, counter) {
  const sessionId = sessionOf(event);
  if (sessionId !== null && budgetSettings(projectDirOf(event, env)).limit > 0) {
    counter.reset(sessionId);
  }
}

/** PreToolUse: null to allow, or what to do once the main session spends more tool calls in one turn than the project allows. Subagents are not counted. */
export function decideToolCall(event, env, counter) {
  const sessionId = sessionOf(event);
  if (sessionId === null || (typeof event.agent_id === 'string' && event.agent_id.length > 0)) {
    return null;
  }
  const { limit, overLimit } = budgetSettings(projectDirOf(event, env));
  if (limit === 0) {
    return null;
  }
  const used = counter.add(sessionId);
  if (used <= limit) {
    return null;
  }
  const reason = `This turn has already used ${limit} tool calls, the limit set in CuciCode (Settings → Workflow → Tool calls per turn). Answer with what you have, or say what is still missing and let the user decide whether to continue.`;
  return { action: overLimit, reason };
}
