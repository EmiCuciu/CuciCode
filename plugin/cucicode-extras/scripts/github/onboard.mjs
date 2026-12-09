/**
 * Writes `.claude/repo.json` for a repo that has none: one component for the whole repo with its stack, the GitHub
 * default branch as base (and protected), and GitHub-style branch names. A repo that already has one is left alone.
 */
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';
import { REPO_FILE, defaultBranch, repoFile } from './lib.mjs';

const STACKS = [
  { file: 'Cargo.toml', stack: 'rust', kind: 'rust' },
  { file: 'package.json', stack: 'node', kind: 'app' },
  { file: 'pyproject.toml', stack: 'python', kind: 'app' },
  { file: 'requirements.txt', stack: 'python', kind: 'app' },
  { file: 'pom.xml', stack: 'java-maven', kind: 'app' },
  { file: 'build.gradle', stack: 'java-gradle', kind: 'app' },
  { file: 'build.gradle.kts', stack: 'java-gradle', kind: 'app' },
  { file: 'go.mod', stack: 'go', kind: 'app' },
  { file: 'pubspec.yaml', stack: 'dart', kind: 'app' },
];
const BRANCH_NAMING = { ticket: 'feature/{ticket}-{slug}', no_ticket: 'chore/{slug}' };

const repo = process.cwd();
if (repoFile(repo)?.branches?.base) {
  console.log(`${REPO_FILE} already describes ${basename(repo)}.`);
  process.exit(0);
}
const found = STACKS.find((entry) => existsSync(join(repo, entry.file))) ?? { stack: 'unknown', kind: 'app' };
const base = defaultBranch(repo);
const document = {
  components: [{ id: basename(repo), kind: found.kind, stack: found.stack, path: '.' }],
  branches: { base, protected: [base], naming: BRANCH_NAMING },
};
const path = join(repo, REPO_FILE);
mkdirSync(dirname(path), { recursive: true });
writeFileSync(path, `${JSON.stringify(document, null, 2)}\n`);
console.log(`Wrote ${REPO_FILE} for ${basename(repo)}: stack ${found.stack}, base branch ${base}.`);
