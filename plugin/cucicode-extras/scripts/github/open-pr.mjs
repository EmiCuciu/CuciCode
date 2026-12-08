/**
 * Pushes the current branch and opens its GitHub pull request into the base branch (ORCH_BASE, else the repo's base),
 * or updates the title and description of the one already open. ARG_TITLE is the title; the description comes from
 * ARG_DESCRIPTION_FILE (the pipeline's summary) or ARG_DESCRIPTION, and gets "Closes #N" when ARG_TICKET names an
 * issue. Refuses on the base or a protected branch. Never merges.
 */
import { existsSync, readFileSync } from 'node:fs';
import { arg, currentBranch, defaultBranch, fail, gh, ghJson, git, issueNumber, reason, repoFile, setting } from './lib.mjs';

const repo = process.cwd();
const title = arg('title').trim();
if (!title) {
  fail('No pull request title was given.');
}
const branch = currentBranch(repo);
const base = setting('ORCH_BASE') || defaultBranch(repo);
const protectedBranches = repoFile(repo)?.branches?.protected ?? [base];
if (branch === base || protectedBranches.includes(branch)) {
  fail(`${branch} is the base or a protected branch: open the pull request from a feature branch.`);
}

const file = arg('description_file');
const written = file && existsSync(file) ? readFileSync(file, 'utf8') : arg('description');
const number = issueNumber(arg('ticket'));
const closes = number && !new RegExp(`(close|fix|resolve)[sd]?\\s+#${number}\\b`, 'i').test(written) ? `\n\nCloses #${number}` : '';
const body = `${written.trim()}${closes}`.trim();

try {
  git(['push', '--set-upstream', 'origin', branch], repo);
} catch (error) {
  fail(`git push failed: ${reason(error)}`);
}

try {
  const open = (ghJson(['pr', 'list', '--head', branch, '--state', 'open', '--json', 'number,url'], repo) ?? [])[0];
  if (open) {
    gh(['pr', 'edit', String(open.number), '--title', title, '--body-file', '-'], repo, body);
    console.log(`Updated pull request #${open.number}: ${open.url}`);
    console.log(JSON.stringify({ url: open.url, number: open.number }));
  } else {
    const url = gh(['pr', 'create', '--base', base, '--head', branch, '--title', title, '--body-file', '-'], repo, body).split('\n').pop();
    console.log(`Opened ${url}`);
    console.log(JSON.stringify({ url }));
  }
} catch (error) {
  fail(`gh could not open the pull request: ${reason(error)}`);
}
