const repos = [{ repo: process.cwd(), pr: { id: 12, title: 'Fix the login', url: 'http://example.test/pr/12', destination: 'main', approvals: 1, others: 0 } }];

process.stdout.write(JSON.stringify({ repos }));
