import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve } from 'node:path';

export const DEFAULT_PROTECTED_BRANCHES = ['main', 'master', 'develop', 'development', 'staging', 'production'];

function readJson(file) {
  try {
    return JSON.parse(readFileSync(file, 'utf8').replace(/^﻿/, ''));
  } catch {
    return null;
  }
}

/** The branch guard settings from the project's shared and personal CuciCode settings; personal wins. */
export function branchSettings(projectDir) {
  let branches = DEFAULT_PROTECTED_BRANCHES;
  let guard = 'block';
  for (const name of ['settings.json', 'settings.local.json']) {
    const git = readJson(join(projectDir, '.claude', 'cucicode', name))?.git;
    if (Array.isArray(git?.protectedBranches)) {
      branches = git.protectedBranches.filter((item) => typeof item === 'string' && item.trim().length > 0).map((item) => item.trim());
    }
    if (git?.branchGuard === 'block' || git?.branchGuard === 'off') {
      guard = git.branchGuard;
    }
  }
  return { branches, guard };
}

export function runGit(dir, args) {
  const result = spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8', windowsHide: true });
  return result.status === 0 ? result.stdout.trim() : null;
}

function existingDir(path) {
  let dir = dirname(path);
  while (!existsSync(dir)) {
    const parent = dirname(dir);
    if (parent === dir) {
      return null;
    }
    dir = parent;
  }
  return dir;
}

function holdsRepos(projectDir) {
  try {
    return readdirSync(projectDir, { withFileTypes: true }).some((entry) => entry.isDirectory() && existsSync(join(projectDir, entry.name, '.git')));
  } catch {
    return false;
  }
}

function insideProject(projectDir, absolute) {
  const fromProject = relative(projectDir, absolute);
  return !(fromProject.startsWith('..') || isAbsolute(fromProject));
}

/** Decides one PreToolUse edit: null to allow, or why editing on this branch is refused. */
export function decideBranch(event, env, git = runGit) {
  const target = event?.tool_input?.file_path ?? event?.tool_input?.notebook_path;
  if (typeof target !== 'string' || target.length === 0) {
    return null;
  }
  const cwd = typeof event.cwd === 'string' ? event.cwd : process.cwd();
  const projectDir = env.CLAUDE_PROJECT_DIR || cwd;
  const absolute = isAbsolute(target) ? target : resolve(cwd, target);
  if (!insideProject(projectDir, absolute)) {
    return null;
  }
  const { branches, guard } = branchSettings(projectDir);
  if (guard === 'off') {
    return null;
  }
  const dir = existingDir(absolute);
  if (dir === null) {
    return null;
  }
  if (git(dir, ['rev-parse', '--show-toplevel']) === null) {
    if (holdsRepos(projectDir)) {
      return null;
    }
    return 'This folder is not a git repository, and changes are never written outside a branch. First run `git init -b main`, commit what is there as the initial commit, and create a working branch (`git switch -c chore/<short-slug>`), then retry the edit.';
  }
  const branch = git(dir, ['symbolic-ref', '--quiet', '--short', 'HEAD']);
  if (branch === null) {
    return null;
  }
  const protectedBranch = branches.find((name) => name.toLowerCase() === branch.toLowerCase());
  return protectedBranch === undefined
    ? null
    : `The current branch is ${branch}, a protected branch: changes are never written on it. Create a branch first (\`git switch -c feature/<short-slug>\`, or \`chore/<short-slug>\` for a small change), then retry the edit. The user merges after review.`;
}

const GIT_WRITE = /\bgit\s+(?:-C\s+("[^"]+"|'[^']+'|\S+)\s+)?(commit|push|merge)\b/g;

/** Decides a shell command: null to allow, or why committing, merging or pushing on a protected branch is refused. */
export function decideGitCommand(command, cwd, projectDir, git = runGit) {
  const { branches, guard } = branchSettings(projectDir);
  if (guard === 'off') {
    return null;
  }
  for (const match of command.matchAll(GIT_WRITE)) {
    const dir = match[1] ? resolve(cwd, match[1].replace(/^["']|["']$/g, '')) : cwd;
    const branch = git(dir, ['symbolic-ref', '--quiet', '--short', 'HEAD']);
    if (branch === null || !branches.some((name) => name.toLowerCase() === branch.toLowerCase())) {
      continue;
    }
    if (match[2] === 'commit' && git(dir, ['rev-parse', '--verify', '--quiet', 'HEAD']) === null) {
      continue;
    }
    return `The current branch is ${branch}, a protected branch: no ${match[2]} on it. Create a branch first (\`git switch -c feature/<short-slug>\`) and ${match[2]} there; the user merges after review.`;
  }
  return null;
}
