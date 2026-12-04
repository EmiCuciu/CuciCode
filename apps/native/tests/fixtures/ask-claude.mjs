import { createInterface } from 'node:readline';

const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const lines = createInterface({ input: process.stdin });
const questions = [
  { question: 'Which database?', header: 'Storage', multiSelect: false, options: [{ label: 'SQLite', description: 'One file' }, { label: 'Postgres', description: 'A server' }] },
  { question: 'Which extras?', header: 'Extras', multiSelect: true, options: [{ label: 'Tests' }, { label: 'Docs' }, { label: 'CI' }] },
];

write({ type: 'system', subtype: 'init', session_id: 'ask-session' });
for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'user') {
    write({ type: 'control_request', request_id: 'cli-1', request: { subtype: 'can_use_tool', tool_name: 'AskUserQuestion', input: { questions } } });
  } else if (message.type === 'control_response') {
    const answers = message.response.response.updatedInput?.answers ?? null;
    write({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: `answers: ${JSON.stringify(answers)}` }] } });
    write({ type: 'result', subtype: 'success', is_error: false, result: 'done' });
  } else if (message.type === 'control_request') {
    write({ type: 'control_response', response: { subtype: 'success', request_id: message.request_id, response: { subtype: message.request.subtype } } });
  }
}
