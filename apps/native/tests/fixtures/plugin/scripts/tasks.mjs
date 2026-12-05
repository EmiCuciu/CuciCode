const tasks = [
  { id: 'NEX-1', title: 'Fix the login', kind: 'bug', state: 'Todo', assignee: 'me', mine: true, priority: 1, url: '', fill: { requirement: 'Fix the login for good' } },
  { id: 'NEX-2', title: 'Add an export', kind: 'feature', state: 'Todo', assignee: 'you', mine: false, priority: 2, url: '', fill: {} },
];

process.stdout.write(JSON.stringify({ tasks }));
