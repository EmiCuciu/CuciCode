import { decideToolCall, fileCounter } from './toolBudget.mjs';

let input = '';
process.stdin.setEncoding('utf8');
for await (const chunk of process.stdin) {
  input += chunk;
}

let decision = null;
try {
  decision = decideToolCall(JSON.parse(input), process.env, fileCounter());
} catch {
  decision = null;
}

if (decision?.action === 'block') {
  process.stderr.write(`${decision.reason}\n`);
  process.exit(2);
}
if (decision?.action === 'ask') {
  process.stdout.write(JSON.stringify({ hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'ask', permissionDecisionReason: decision.reason } }));
}
