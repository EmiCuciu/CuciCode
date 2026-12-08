/**
 * Commits every change in the repo with ARG_MESSAGE. Refuses on the base or a protected branch; with nothing to
 * commit it says so and succeeds.
 */
import { arg, currentBranch, defaultBranch, fail, git, reason, repoFile } from './lib.mjs';

const repo = process.cwd();
const message = arg('message').trim();
if (!message) {
  fail('No commit message was given.');
}
const branch = currentBranch(repo);
const protectedBranches = repoFile(repo)?.branches?.protected ?? [defaultBranch(repo)];
if (protectedBranches.includes(branch)) {
  fail(`${branch} is protected: commit on a feature branch instead.`);
}
try {
  git(['add', '-A'], repo);
  if (!git(['status', '--porcelain'], repo)) {
    console.log(`Nothing to commit on ${branch}.`);
    process.exit(0);
  }
  git(['commit', '-m', message], repo);
  console.log(`Committed on ${branch}: ${git(['log', '-1', '--format=%h %s'], repo)}`);
} catch (error) {
  fail(`The commit failed: ${reason(error)}`);
}
