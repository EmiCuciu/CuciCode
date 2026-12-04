import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join } from 'node:path';
import { query, type CanUseTool, type Options, type PermissionMode } from '@anthropic-ai/claude-agent-sdk';
import type { OrchestrationContext } from '@cucicode/protocol';
import { buildAgentEnv, STAGE_STYLE_DEFAULTS } from '../env.ts';
import type { AgentOutcome, AgentRequest, Executors } from './engine.ts';
import { changedFiles, ensureBranch, fileDiff, readRepo } from './repos.ts';
import { allowedPluginEnv } from './reservedEnv.ts';
import { argEnv, runScript, SCRIPT_TIMEOUT_MS } from './scripts.ts';
import { stepLine } from './stepLine.ts';

const EDIT_TOOLS = ['Edit', 'MultiEdit', 'Write', 'NotebookEdit'];
export const STAGE_PERMISSION_MODE = 'auto' satisfies PermissionMode;

/** Who owns a pipeline stage's permission requests: the run, not the chat that shows them. */
export const runOwner = (runId: string): string => `pipeline:${runId}`;

export interface ExecutorDeps {
  context: () => OrchestrationContext;
  runsDir: string;
  canUseTool: (chatId: string, label: string, owner: string) => CanUseTool;
  log: (message: string) => void;
  onSession?: (sessionId: string) => void;
}

/** The environment of every process and session a pipeline starts: the plugin's settings and keys, without credential overrides. */
export function pluginEnvironment(context: OrchestrationContext, extra: Record<string, string> = {}): Record<string, string | undefined> {
  return buildAgentEnv(process.env, { ...allowedPluginEnv(context.env), ...extra }, STAGE_STYLE_DEFAULTS);
}

function linkedController(signal: AbortSignal): AbortController {
  const controller = new AbortController();
  if (signal.aborted) {
    controller.abort();
  } else {
    signal.addEventListener('abort', () => controller.abort(), { once: true });
  }
  return controller;
}

/**
 * Options for a stage's short SDK session, run as the stage's plugin agent, without the user's own MCP servers and plugins.
 * Stages run in Claude Code's `auto` mode, as in a terminal: its classifier approves routine calls and asks through
 * `canUseTool` when it can't decide. A read-only stage has no edit tools at all.
 */
export function stageOptions(context: OrchestrationContext, request: AgentRequest, canUseTool: CanUseTool, log: (message: string) => void): Options {
  return {
    cwd: request.cwd,
    additionalDirectories: request.additional,
    env: pluginEnvironment(context, { ORCH_REPOS: JSON.stringify([request.cwd, ...request.additional]) }),
    settingSources: ['project', 'local'],
    plugins: [{ type: 'local', path: context.pluginPath }],
    ...(request.agent ? { agent: request.agent } : {}),
    ...(request.schema ? { outputFormat: { type: 'json_schema' as const, schema: request.schema } } : {}),
    ...(request.model ? { model: request.model } : {}),
    ...(request.resume ? { resume: request.resume } : {}),
    permissionMode: STAGE_PERMISSION_MODE,
    disallowedTools: ['AskUserQuestion', ...(request.readOnly ? EDIT_TOOLS : [])],
    persistSession: true,
    abortController: linkedController(request.signal),
    canUseTool,
    stderr: (data: string) => log(`[stage ${request.stageId}] ${data.trimEnd()}`),
  };
}

/** The engine's real hands: plugin scripts as processes, agent stages as SDK sessions, git for branches. */
export function realExecutors(deps: ExecutorDeps): Executors {
  const runFile = (runId: string, name: string, text: string): string => {
    mkdirSync(deps.runsDir, { recursive: true });
    const file = join(deps.runsDir, `${runId}-${name.replace(/[^\w.-]/g, '_')}`);
    writeFileSync(file, text);
    return file;
  };
  return {
    get pluginName() {
      return deps.context().pluginName;
    },

    tempDir: tmpdir(),

    async repos(scope) {
      return scope.map(readRepo);
    },

    async script({ repo, script, args, env, signal }) {
      const context = deps.context();
      return runScript(context.pluginPath, script, repo, pluginEnvironment(context, { ...argEnv(args), ...(env ?? {}) }), SCRIPT_TIMEOUT_MS, signal);
    },

    async agent(request): Promise<AgentOutcome> {
      const context = deps.context();
      const label = `${request.agent ?? 'skill'} (pipeline stage ${request.stageId})`;
      const options = stageOptions(context, request, deps.canUseTool(request.chatId, label, runOwner(request.runId)), deps.log);
      const prompt = context.context ? `${context.context}\n\n${request.prompt}` : request.prompt;
      let report = '';
      let result: Record<string, unknown> | null = null;
      let ok = false;
      let sessionId: string | null = null;
      let turns = 0;
      let cost = 0;
      try {
        for await (const message of query({ prompt, options })) {
          if ('session_id' in message && typeof message.session_id === 'string' && message.session_id !== sessionId) {
            sessionId = message.session_id;
            deps.onSession?.(sessionId);
          }
          if (message.type === 'assistant') {
            for (const block of message.message.content) {
              if (block.type === 'tool_use') {
                request.activity?.(stepLine(block.name, (block.input ?? {}) as Record<string, unknown>, request.cwd));
              }
            }
          }
          if (message.type !== 'result') {
            continue;
          }
          ok = !message.is_error;
          turns += message.num_turns ?? 0;
          cost += message.total_cost_usd ?? 0;
          report = message.subtype === 'success' ? String(message.result ?? '') : `Stopped: ${message.subtype.replace(/_/g, ' ')}`;
          const structured = (message as { structured_output?: unknown }).structured_output;
          if (structured && typeof structured === 'object') {
            result = structured as Record<string, unknown>;
          }
        }
      } catch (error) {
        return { ok: false, report: request.signal.aborted ? 'Stopped.' : (error as Error).message, result: null, sessionId, turns, cost };
      }
      return { ok, report: report.trim(), result, sessionId, turns, cost };
    },

    ensureBranch,
    changedFiles,
    fileDiff,

    exists(path) {
      return existsSync(path);
    },

    writeFile: runFile,

    writeSummary(runId, repo, text) {
      return runFile(runId, `${basename(repo)}.md`, text);
    },
  };
}
