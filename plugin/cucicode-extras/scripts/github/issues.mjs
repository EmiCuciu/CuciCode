/**
 * Lists the repo's open GitHub issues, either for a pipeline's issue picker (ARG_AS=pick, filling the input named by
 * ARG_FILL) or for the Tasks panel (ARG_AS=tasks). GH_ISSUES_SCOPE=mine lists only the issues assigned to you.
 */
import { answer, arg, ghJson, gh, reason, setting } from './lib.mjs';

const LIMIT = '100';
const FIELDS = 'number,title,body,url,labels,assignees';
const BUG_LABEL = /bug|defect|regression/i;
const BODY_MAX = 4000;

const as = arg('as', 'pick');
const fill = arg('fill', 'requirement');
const mineOnly = setting('GH_ISSUES_SCOPE', 'all') === 'mine';

let issues;
let login = '';
try {
  issues = ghJson(['issue', 'list', '--state', 'open', '--limit', LIMIT, '--json', FIELDS, ...(mineOnly ? ['--assignee', '@me'] : [])]) ?? [];
  login = gh(['api', 'user', '--jq', '.login']);
} catch (error) {
  answer({ error: `gh could not list the issues: ${reason(error)}. Run gh auth login in a terminal.` });
}

const requirement = (issue) => [`#${issue.number}: ${issue.title}`, issue.url, (issue.body ?? '').slice(0, BODY_MAX)].filter(Boolean).join('\n\n');
const labels = (issue) => issue.labels.map((label) => label.name);
const isBug = (issue) => labels(issue).some((name) => BUG_LABEL.test(name));

if (as === 'tasks') {
  answer({
    tasks: issues.map((issue) => ({
      id: String(issue.number),
      title: issue.title,
      kind: isBug(issue) ? 'bug' : 'feature',
      state: 'open',
      assignee: issue.assignees.map((person) => person.login).join(', '),
      mine: issue.assignees.some((person) => person.login === login),
      labels: labels(issue),
      url: issue.url,
      fill: { requirement: requirement(issue), bug: requirement(issue) },
    })),
  });
}

const item = (issue) => ({ value: String(issue.number), label: `#${issue.number} ${issue.title}`, detail: labels(issue).join(', '), fill: { [fill]: requirement(issue) } });
answer({
  groups: [
    { id: 'mine', label: 'Assigned to you', items: issues.filter((issue) => issue.assignees.some((person) => person.login === login)).map(item) },
    { id: 'open', label: 'Open issues', items: issues.filter((issue) => !issue.assignees.some((person) => person.login === login)).map(item) },
  ].filter((group) => group.items.length > 0),
});
