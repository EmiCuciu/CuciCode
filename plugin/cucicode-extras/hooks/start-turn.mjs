import { fileCounter, startTurn } from './toolBudget.mjs';

let input = '';
process.stdin.setEncoding('utf8');
for await (const chunk of process.stdin) {
  input += chunk;
}

try {
  startTurn(JSON.parse(input), process.env, fileCounter());
} catch {
  process.exit(0);
}
