/**
 * Shared helpers for the personal GitHub workflow's scripts: arguments, the repos of the run, git and the gh CLI.
 * Every script prints its report on stdout; a JSON object on the last line is its result for the pipeline engine.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

export const UNAVAILABLE_EXIT = 3;
export const REPO_FILE = join('.claude', 'repo.json');
const GH_MISSING = 'The GitHub CLI (gh) is not installed or not on PATH. Install it from https://cli.github.com and run gh auth login.';

/** The value of a script argument, passed by the engine as ARG_<NAME>. */
export function arg(name, fallback = '') {
  const value = process.env[`ARG_${name.toUpperCase()}`];
  return value === undefined || value === '' ? fallback : value;
}

/** A setting of the project, passed as its environment variable. */
export function setting(name, fallback = '') {
  const value = process.env[name];
  return value === undefined || value === '' ? fallback : value;
}

/** The repos the run or the project works in, the current folder when the engine passed none. */
export function repos() {
  try {
    const list = JSON.parse(process.env.ORCH_REPOS ?? '[]');
    return Array.isArray(list) && list.length > 0 ? list : [process.cwd()];
  } catch {
    return [process.cwd()];
  }
}

/** Runs a command and returns its trimmed stdout; throws with stderr when it fails. */
export function run(command, args, cwd = process.cwd(), input) {
  return execFileSync(command, args, { cwd, input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true }).trim();
}

/** Runs git in a repo. */
export function git(args, cwd = process.cwd()) {
  return run('git', args, cwd);
}

/** Runs gh in a repo; a missing gh ends the script with the "not this machine" exit code. */
export function gh(args, cwd = process.cwd(), input) {
  try {
    return run('gh', args, cwd, input);
  } catch (error) {
    if (error.code === 'ENOENT') {
      unavailable(GH_MISSING);
    }
    throw error;
  }
}

/** Runs gh and parses its JSON output. */
export function ghJson(args, cwd = process.cwd()) {
  const text = gh(args, cwd);
  return text ? JSON.parse(text) : null;
}

/** Ends the script because this machine cannot run it (no gh, not signed in); the engine starts no fix round. */
export function unavailable(message) {
  console.log(message);
  process.exit(UNAVAILABLE_EXIT);
}

/** Ends the script with a failure the person has to look at. */
export function fail(message) {
  console.log(message);
  process.exit(1);
}

/** The text of a failed command: its stderr, else its message. */
export function reason(error) {
  return String(error.stderr || error.stdout || error.message || error).trim();
}

/** Prints a JSON answer for a picker, a select or a panel and ends the script. */
export function answer(value) {
  console.log(JSON.stringify(value));
  process.exit(0);
}

/** The repo's `.claude/repo.json`, or null when the repo was not onboarded. */
export function repoFile(repo) {
  const path = join(repo, REPO_FILE);
  if (!existsSync(path)) {
    return null;
  }
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch {
    return null;
  }
}

/** The repo's default branch on GitHub, else the base branch from repo.json, else main. */
export function defaultBranch(repo) {
  const base = repoFile(repo)?.branches?.base;
  if (base) {
    return base;
  }
  try {
    return gh(['repo', 'view', '--json', 'defaultBranchRef', '--jq', '.defaultBranchRef.name'], repo) || 'main';
  } catch {
    return 'main';
  }
}

/** The branch checked out in the repo. */
export function currentBranch(repo) {
  return git(['rev-parse', '--abbrev-ref', 'HEAD'], repo);
}

/** The issue number in a ticket value such as 42, #42 or a GitHub issue URL; empty when there is none. */
export function issueNumber(ticket) {
  const match = String(ticket ?? '').trim().match(/(\d+)\s*$/);
  return match ? match[1] : '';
}
