import { createInterface } from 'node:readline';

const TURN_MS = 400;
const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const lines = createInterface({ input: process.stdin });

const textOf = (content) => (Array.isArray(content) ? content.map((block) => block.text ?? '').join('') : content);

write({ type: 'system', subtype: 'init', session_id: 'idle-session', slash_commands: [], skills: [], agents: [] });
for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'user') {
    const text = textOf(message.message.content);
    write({ type: 'system', subtype: 'session_state_changed', state: 'running' });
    setTimeout(() => {
      write({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: `answer: ${text}` }] } });
      write({ type: 'system', subtype: 'session_state_changed', state: 'idle' });
    }, TURN_MS);
  } else if (message.type === 'control_request') {
    write({ type: 'control_response', response: { subtype: 'success', request_id: message.request_id, response: { subtype: message.request.subtype } } });
  }
}
