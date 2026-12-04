import { decideBranch } from './branches.mjs';

let input = '';
process.stdin.setEncoding('utf8');
for await (const chunk of process.stdin) {
  input += chunk;
}

let reason = null;
try {
  reason = decideBranch(JSON.parse(input), process.env);
} catch {
  reason = null;
}

if (reason !== null) {
  process.stderr.write(`${reason}\n`);
  process.exit(2);
}
