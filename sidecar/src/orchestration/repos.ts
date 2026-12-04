import { execFile } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import type { BranchFlow, RepoInfo } from './engine.ts';

const str = (value: unknown): string | null => (typeof value === 'string' && value.trim() ? value.trim() : null);

/** Runs git in a repo; with `allowFail` a failure reads as empty output. */
export function git(cwd: string, args: string[], options: { allowFail?: boolean } = {}): Promise<string> {
  return new Promise((resolve, reject) => {
    execFile('git', args, { cwd, windowsHide: true, maxBuffer: 16 * 1024 * 1024 }, (error, stdout, stderr) => {
      if (error) {
        if (options.allowFail) {
          resolve('');
        } else {
          reject(new Error(`git ${args.join(' ')}: ${(stderr || error.message).trim()}`));
        }
        return;
      }
      resolve(stdout.trimEnd());
    });
  });
}

function readJson(path: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(readFileSync(path, 'utf8').replace(/^﻿/, ''));
    return value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

function branchFlow(raw: unknown): BranchFlow | null {
  const record = (raw ?? {}) as Record<string, unknown>;
  const base = str(record.base);
  if (!base) {
    return null;
  }
  const naming = (record.naming ?? null) as Record<string, unknown> | null;
  return {
    base,
    protected: Array.isArray(record.protected) ? record.protected.map(str).filter((item): item is string => item !== null) : [],
    hotfixBase: str(record.hotfix_base),
    naming: naming ? { ...(str(naming.ticket) ? { ticket: str(naming.ticket) ?? '' } : {}), ...(str(naming.no_ticket) ? { no_ticket: str(naming.no_ticket) ?? '' } : {}) } : null,
  };
}

/** What a repo's `.claude/repo.json` says about it; an unreadable file reads as not onboarded. */
export function readRepo(path: string): RepoInfo {
  const raw = readJson(join(path, '.claude', 'repo.json'));
  const components = (Array.isArray(raw?.components) ? raw.components : [])
    .map((entry: unknown) => {
      const record = (entry ?? {}) as Record<string, unknown>;
      const id = str(record.id);
      return id ? { id, kind: str(record.kind) ?? 'other', stack: str(record.stack) ?? 'unknown', path: str(record.path) ?? '.' } : null;
    })
    .filter((component): component is RepoInfo['components'][number] => component !== null);
  return { path, name: basename(path), components, branches: branchFlow(raw?.branches), sections: raw ? Object.keys(raw) : [] };
}

/** Refuses a ref that git could read as an option or that is not a plain name. */
export function checkRef(ref: string): string {
  if (!ref || ref.startsWith('-') || ref.includes('..') || /[\s~^:?*[\\\x00-\x1f]/.test(ref)) {
    throw new Error(`"${ref}" is not a branch or ref name CuciCode will pass to git`);
  }
  return ref;
}

const STRAY_SHOWN = 8;

function porcelainFiles(porcelain: string): string[] {
  return porcelain
    .split('\n')
    .filter(Boolean)
    .map((line) => line.slice(3).replace(/^.* -> /, '').replace(/^"|"$/g, ''));
}

/**
 * Uncommitted files a run didn't make, from `git status --porcelain --untracked-files=all`: everything except
 * onboarding's `.claude/repo.json` and `.claude/rules/`. A new branch would carry them into the run's commit.
 */
export function strayChanges(porcelain: string): string[] {
  return porcelainFiles(porcelain).filter((file) => file !== '.claude/repo.json' && !file.startsWith('.claude/rules/'));
}

/**
 * Switches a repo to the run's branch, creating it from `from` (preferring the remote) the first time.
 * `strict`: fail when `from` exists neither on origin nor locally, instead of branching from where the repo is.
 */
export async function ensureBranch(repo: string, name: string, from: string | null, strict = false): Promise<void> {
  checkRef(name);
  if (from) {
    checkRef(from);
  }
  if ((await git(repo, ['branch', '--show-current'], { allowFail: true })) === name) {
    return;
  }
  if (await git(repo, ['rev-parse', '--verify', '--quiet', `refs/heads/${name}`], { allowFail: true })) {
    await git(repo, ['switch', name]);
    return;
  }
  let start: string | null = null;
  if (from) {
    await git(repo, ['fetch', '--quiet', 'origin', from], { allowFail: true });
    if (await git(repo, ['rev-parse', '--verify', '--quiet', `refs/remotes/origin/${from}`], { allowFail: true })) {
      start = `origin/${from}`;
    } else if (await git(repo, ['rev-parse', '--verify', '--quiet', `refs/heads/${from}`], { allowFail: true })) {
      start = from;
    }
  }
  if (from && !start && strict) {
    throw new Error(`${basename(repo)} has no branch ${from} (on origin or here) to start from.`);
  }
  const stray = strayChanges(await git(repo, ['status', '--porcelain', '--untracked-files=all'], { allowFail: true }));
  if (stray.length) {
    const more = stray.length > STRAY_SHOWN ? `\n… (${stray.length - STRAY_SHOWN} more)` : '';
    throw new Error(`${basename(repo)} has uncommitted changes this run didn't make. Commit, stash or discard them, then retry:\n${stray.slice(0, STRAY_SHOWN).join('\n')}${more}`);
  }
  await git(repo, start ? ['switch', '--no-track', '-c', name, start] : ['switch', '-c', name]);
}

/** The base as origin has it when there is a remote copy (the local branch may be behind or missing), else as given. */
async function remoteBase(repo: string, base: string): Promise<string> {
  checkRef(base);
  return (await git(repo, ['rev-parse', '--verify', '--quiet', `refs/remotes/origin/${base}`], { allowFail: true })) ? `origin/${base}` : base;
}

/** One file's change against the base, with git's usual context; empty when git can't say. */
export async function fileDiff(repo: string, base: string, file: string): Promise<string> {
  return git(repo, ['diff', '--no-color', '--no-ext-diff', `${checkRef(base)}...HEAD`, '--', file], { allowFail: true });
}

/** Files changed against the base branch, committed or not, relative to the repo. */
export async function changedFiles(repo: string, base: string | null): Promise<string[]> {
  const committed = base ? await git(repo, ['diff', '--name-only', `${await remoteBase(repo, base)}...HEAD`], { allowFail: true }) : '';
  const status = await git(repo, ['status', '--porcelain', '--untracked-files=all'], { allowFail: true });
  return [...new Set([...committed.split('\n').filter(Boolean), ...porcelainFiles(status)])];
}
