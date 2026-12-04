import { createInterface } from 'node:readline';

const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const args = process.argv.slice(2);
const lines = createInterface({ input: process.stdin });
let pending = null;

write({ type: 'system', subtype: 'init', session_id: 'fake-session', args });
for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'user') {
    pending = message.message.content;
    write({ type: 'control_request', request_id: 'cli-1', request: { subtype: 'can_use_tool', tool_name: 'Bash', input: { command: 'echo hi' } } });
  } else if (message.type === 'control_response') {
    const answer = message.response.response;
    write({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: `${answer.behavior}: ${pending}` }] } });
    write({ type: 'result', subtype: 'success', is_error: false, result: `${answer.behavior}: ${pending}` });
  } else if (message.type === 'control_request') {
    write({ type: 'control_response', response: { subtype: 'success', request_id: message.request_id, response: { subtype: message.request.subtype } } });
  }
}
