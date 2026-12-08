/**
 * Lists the repo's branches for a pipeline's target-branch picker: the default branch first, then the other remote
 * branches. An empty choice means each repo's base branch.
 */
import { answer, defaultBranch, git, reason } from './lib.mjs';

const REMOTE_PREFIX = 'origin/';

try {
  git(['fetch', '--prune', '--quiet']);
} catch {
  console.error('git fetch failed; listing the branches known locally.');
}
let names;
try {
  names = git(['branch', '-r', '--format=%(refname:short)'])
    .split('\n')
    .map((name) => name.trim())
    .filter((name) => name.startsWith(REMOTE_PREFIX) && name !== `${REMOTE_PREFIX}HEAD`)
    .map((name) => name.slice(REMOTE_PREFIX.length));
} catch (error) {
  answer({ error: `git could not list the branches: ${reason(error)}` });
}
const base = defaultBranch(process.cwd());
const item = (name) => ({ value: name, label: name, detail: name === base ? 'default branch' : '' });
answer({ groups: [{ id: 'branches', label: 'Branches', items: [base, ...names.filter((name) => name !== base)].map(item) }] });
