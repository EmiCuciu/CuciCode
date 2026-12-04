import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { branchSettings, decideBranch, decideGitCommand, DEFAULT_PROTECTED_BRANCHES, runGit } from './branches.mjs';

const script = fileURLToPath(new URL('./guard-branch.mjs', import.meta.url));

function folder() {
  return mkdtempSync(join(tmpdir(), 'cucicode-branch-'));
}

function repo(dir, branch) {
  runGit(dir, ['init', '-q', '-b', branch]);
  return dir;
}

function settings(dir, git) {
  mkdirSync(join(dir, '.claude', 'cucicode'), { recursive: true });
  writeFileSync(join(dir, '.claude', 'cucicode', 'settings.json'), JSON.stringify({ git }));
}

const edit = (dir, file) => ({ cwd: dir, tool_name: 'Edit', tool_input: { file_path: join(dir, file) } });

test('refuses edits on a protected branch and allows them on a working branch', () => {
  const dir = repo(folder(), 'main');
  try {
    assert.match(decideBranch(edit(dir, 'src/a.ts'), { CLAUDE_PROJECT_DIR: dir }), /protected branch/);
    runGit(dir, ['switch', '-q', '-c', 'feature/x']);
    assert.equal(decideBranch(edit(dir, 'src/a.ts'), { CLAUDE_PROJECT_DIR: dir }), null);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('asks for a repository first in a folder without git, but not in a parent of repos', () => {
  const plain = folder();
  const parent = folder();
  try {
    assert.match(decideBranch(edit(plain, 'notes.md'), { CLAUDE_PROJECT_DIR: plain }), /git init/);
    mkdirSync(join(parent, 'service'), { recursive: true });
    repo(join(parent, 'service'), 'feature/y');
    assert.equal(decideBranch(edit(parent, 'README.md'), { CLAUDE_PROJECT_DIR: parent }), null);
  } finally {
    rmSync(plain, { recursive: true, force: true });
    rmSync(parent, { recursive: true, force: true });
  }
});

test('checks the repository the file is in, not the project folder', () => {
  const parent = folder();
  try {
    mkdirSync(join(parent, 'api'));
    mkdirSync(join(parent, 'web'));
    repo(join(parent, 'api'), 'main');
    repo(join(parent, 'web'), 'feature/z');
    assert.match(decideBranch(edit(parent, 'api/src/a.java'), { CLAUDE_PROJECT_DIR: parent }), /main/);
    assert.equal(decideBranch(edit(parent, 'web/src/a.ts'), { CLAUDE_PROJECT_DIR: parent }), null);
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
});

test('follows the project settings and ignores files outside the project', () => {
  const dir = repo(folder(), 'release');
  try {
    assert.deepEqual(branchSettings(dir), { branches: DEFAULT_PROTECTED_BRANCHES, guard: 'block' });
    assert.equal(decideBranch(edit(dir, 'a.ts'), { CLAUDE_PROJECT_DIR: dir }), null);
    settings(dir, { protectedBranches: ['release'] });
    assert.match(decideBranch(edit(dir, 'a.ts'), { CLAUDE_PROJECT_DIR: dir }), /release/);
    settings(dir, { protectedBranches: ['release'], branchGuard: 'off' });
    assert.equal(decideBranch(edit(dir, 'a.ts'), { CLAUDE_PROJECT_DIR: dir }), null);
    assert.equal(decideBranch({ cwd: dir, tool_input: { file_path: join(tmpdir(), 'elsewhere.txt') } }, { CLAUDE_PROJECT_DIR: dir }), null);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('the hook exits 2 with the reason on stderr', () => {
  const dir = repo(folder(), 'master');
  try {
    const result = spawnSync(process.execPath, [script], { input: JSON.stringify(edit(dir, 'x.ts')), env: { ...process.env, CLAUDE_PROJECT_DIR: dir }, encoding: 'utf8' });
    assert.equal(result.status, 2);
    assert.match(result.stderr, /master/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('allows the initial commit on main, then refuses commits, merges and pushes there', () => {
  const dir = repo(folder(), 'main');
  try {
    runGit(dir, ['config', 'user.email', 'test@example.com']);
    runGit(dir, ['config', 'user.name', 'Test']);
    assert.equal(decideGitCommand('git add -A && git commit -m "Initial commit"', dir, dir), null);
    runGit(dir, ['commit', '-q', '--allow-empty', '-m', 'init']);
    assert.match(decideGitCommand('git commit -am fix', dir, dir), /no commit/);
    assert.match(decideGitCommand('git push origin main', dir, dir), /no push/);
    assert.match(decideGitCommand(`git -C "${dir}" merge feature/x`, tmpdir(), dir), /no merge/);
    assert.equal(decideGitCommand('git status && git log', dir, dir), null);
    runGit(dir, ['switch', '-q', '-c', 'feature/x']);
    assert.equal(decideGitCommand('git commit -am fix && git push -u origin feature/x', dir, dir), null);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
