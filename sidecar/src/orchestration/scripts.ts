import { type ChildProcess, execFile, execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { basename, extname, join } from 'node:path';
import type { JsonScriptResult, ScriptResult } from '@cucicode/protocol';

const OUTPUT_LIMIT = 60_000;
export const SCRIPT_TIMEOUT_MS = 15 * 60_000;
export const JSON_SCRIPT_TIMEOUT_MS = 60_000;
const WINDOWS_COMMAND_NOT_FOUND = 9009;

export interface Launch {
  file: string;
  args: string[];
}

/** Git Bash on Windows, for plugin `.sh` scripts. */
export function findGitBash(env: NodeJS.ProcessEnv): string | null {
  const roots = [env.ProgramFiles, env['ProgramFiles(x86)'], env.LOCALAPPDATA ? join(env.LOCALAPPDATA, 'Programs') : undefined].filter((root): root is string => !!root);
  for (const root of roots) {
    const candidate = join(root, 'Git', 'bin', 'bash.exe');
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  return null;
}

/**
 * How a plugin script can be started, in order of preference: Python through the `py` launcher on Windows, then
 * python3 and python; JavaScript through the Node that runs CuciCode's sidecar; shell scripts through Git Bash.
 */
export function scriptLaunches(script: string, platform: NodeJS.Platform, bash: () => string | null, node: string = process.execPath): Launch[] {
  const extension = extname(script).toLowerCase();
  if (extension === '.py') {
    const unix = [{ file: 'python3', args: [script] }, { file: 'python', args: [script] }];
    return platform === 'win32' ? [{ file: 'py', args: ['-3', script] }, ...unix] : unix;
  }
  if (extension === '.js' || extension === '.mjs' || extension === '.cjs') {
    return [{ file: node, args: [script] }];
  }
  if (extension === '.sh') {
    const shell = platform === 'win32' ? bash() : '/bin/bash';
    if (!shell) {
      throw new Error('This script needs Git Bash on Windows.');
    }
    return [{ file: shell, args: [script] }];
  }
  throw new Error(`${basename(script)}: CuciCode runs only .py, .js, .mjs, .cjs and .sh plugin scripts.`);
}

/** ARG_<NAME> variables for a script; toggles become "true" or "false". */
export function argEnv(args: Record<string, string | boolean>): Record<string, string> {
  return Object.fromEntries(Object.entries(args).map(([key, value]) => [`ARG_${key.toUpperCase()}`, String(value)]));
}

function clipOutput(text: string): string {
  return text.length > OUTPUT_LIMIT ? `…\n${text.slice(-OUTPUT_LIMIT)}` : text;
}

type Attempt = ScriptResult & { missing: boolean };

/**
 * Whether a launch failed because its interpreter isn't there: not on the PATH, or on Windows the Microsoft Store's
 * python stub, which exits 9009 instead of running the script.
 */
export function launcherMissing(code: number | string | undefined, platform: NodeJS.Platform): boolean {
  return code === 'ENOENT' || (platform === 'win32' && code === WINDOWS_COMMAND_NOT_FOUND);
}

function stopTree(child: ChildProcess): void {
  if (process.platform !== 'win32' || child.pid === undefined) {
    child.kill();
    return;
  }
  try {
    execFileSync('taskkill', ['/pid', String(child.pid), '/T', '/F'], { windowsHide: true, stdio: 'ignore' });
  } catch {
    child.kill();
  }
}

function attempt(launch: Launch, cwd: string, env: Record<string, string | undefined>, timeoutMs: number, signal: AbortSignal | undefined): Promise<Attempt> {
  return new Promise((resolve) => {
    let stopped: 'run' | 'timeout' | null = null;
    let child: ChildProcess | null = null;
    const stop = (reason: 'run' | 'timeout') => {
      if (!stopped && child) {
        stopped = reason;
        stopTree(child);
      }
    };
    const onAbort = () => stop('run');
    const timer = setTimeout(() => stop('timeout'), timeoutMs);
    signal?.addEventListener('abort', onAbort, { once: true });
    child = execFile(launch.file, launch.args, { cwd, env, maxBuffer: 16 * 1024 * 1024, windowsHide: true }, (error, stdout, stderr) => {
      clearTimeout(timer);
      signal?.removeEventListener('abort', onAbort);
      const output = clipOutput(`${stdout}${stderr ? (stdout ? '\n' : '') + stderr : ''}`.trimEnd());
      const failure = error as (NodeJS.ErrnoException & { code?: number | string }) | null;
      if (stopped === 'run') {
        resolve({ output: `${output}\n(stopped with the run)`.trim(), exitCode: null, stdout, missing: false });
      } else if (stopped === 'timeout') {
        resolve({ output: `${output}\n(stopped after ${Math.round(timeoutMs / 60_000)} min)`.trim(), exitCode: null, stdout, missing: false });
      } else if (launcherMissing(failure?.code, process.platform)) {
        resolve({ output: '', exitCode: null, stdout: '', missing: true });
      } else {
        resolve({ output, exitCode: failure ? (typeof failure.code === 'number' ? failure.code : 1) : 0, stdout, missing: false });
      }
    });
    if (signal?.aborted) {
      stop('run');
    }
  });
}

/** Runs a plugin script as a plain process in `cwd`: no model, arguments as ARG_* variables. */
export async function runScript(
  pluginPath: string,
  script: string,
  cwd: string,
  env: Record<string, string | undefined>,
  timeoutMs = SCRIPT_TIMEOUT_MS,
  signal?: AbortSignal,
): Promise<ScriptResult> {
  const path = join(pluginPath, script);
  let launches: Launch[];
  try {
    launches = scriptLaunches(path, process.platform, () => findGitBash(process.env));
  } catch (error) {
    return { output: (error as Error).message, exitCode: null, stdout: '' };
  }
  for (const launch of launches) {
    const result = await attempt(launch, cwd, { ...env, CLAUDE_PLUGIN_ROOT: pluginPath }, timeoutMs, signal);
    if (!result.missing) {
      return { output: result.output, exitCode: result.exitCode, stdout: result.stdout };
    }
  }
  return { output: `${basename(path)} needs ${launches.map((launch) => basename(launch.file)).join(' or ')} on the PATH; none was found.`, exitCode: null, stdout: '' };
}

/** Runs a script that answers with one JSON object (pickers, setting options); its own `error` field wins. */
export async function runJsonScript(pluginPath: string, script: string, cwd: string, env: Record<string, string | undefined>): Promise<JsonScriptResult> {
  const result = await runScript(pluginPath, script, cwd, env, JSON_SCRIPT_TIMEOUT_MS);
  let data: Record<string, unknown> | null = null;
  try {
    const value: unknown = JSON.parse(result.stdout.trim() || 'null');
    data = value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
  } catch {
    data = null;
  }
  const own = data && typeof data.error === 'string' && data.error ? data.error : null;
  if (result.exitCode !== 0) {
    return { data, error: own ?? (result.output.trim().split('\n').slice(-3).join(' ') || `${script} failed`) };
  }
  if (!data) {
    return { data: null, error: `${script} didn't answer with JSON.` };
  }
  return { data, error: own };
}
