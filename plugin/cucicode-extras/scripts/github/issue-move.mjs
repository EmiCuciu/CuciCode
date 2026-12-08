/**
 * Moves a GitHub issue along the workflow with labels: ARG_TO=start assigns it to you and adds the "started" label,
 * ARG_TO=review swaps it for the "in review" label. Without an issue there is nothing to do. A label that does not
 * exist yet is created. Failures are reported but never stop the run: the code matters more than the label.
 */
import { arg, gh, ghJson, issueNumber, reason, setting } from './lib.mjs';

const number = issueNumber(arg('ticket'));
if (!number) {
  console.log('No issue: nothing to move.');
  process.exit(0);
}
const started = setting('GH_LABEL_STARTED', 'in progress');
const review = setting('GH_LABEL_REVIEW', 'in review');

function ensureLabel(name) {
  const known = (ghJson(['label', 'list', '--limit', '200', '--json', 'name']) ?? []).some((label) => label.name.toLowerCase() === name.toLowerCase());
  if (!known) {
    gh(['label', 'create', name]);
  }
}

try {
  if (arg('to') === 'review') {
    ensureLabel(review);
    gh(['issue', 'edit', number, '--add-label', review, '--remove-label', started]);
    console.log(`Issue #${number}: labelled "${review}".`);
  } else {
    ensureLabel(started);
    gh(['issue', 'edit', number, '--add-assignee', '@me', '--add-label', started]);
    console.log(`Issue #${number}: assigned to you and labelled "${started}".`);
  }
} catch (error) {
  console.log(`Issue #${number} was not moved: ${reason(error)}`);
}
