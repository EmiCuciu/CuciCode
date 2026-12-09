/**
 * The open GitHub pull request of each repo's current branch, for the chips under the plugin bar.
 */
import { answer, currentBranch, ghJson, repos } from './lib.mjs';

const FIELDS = 'number,title,url,baseRefName,latestReviews';

function pullRequest(repo) {
  try {
    const branch = currentBranch(repo);
    const found = (ghJson(['pr', 'list', '--head', branch, '--state', 'open', '--json', FIELDS], repo) ?? [])[0];
    if (!found) {
      return null;
    }
    const approvals = found.latestReviews.filter((review) => review.state === 'APPROVED').length;
    return { id: String(found.number), title: found.title, url: found.url, destination: found.baseRefName, approvals, others: found.latestReviews.length - approvals };
  } catch {
    return null;
  }
}

answer({ repos: repos().map((repo) => ({ repo, pr: pullRequest(repo) })) });
