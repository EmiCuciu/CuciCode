import { createInterface } from 'node:readline';

const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const lines = createInterface({ input: process.stdin });

const describe = (block) => {
  if (block.type === 'image') {
    return `image:${block.source.media_type}:${block.source.data}`;
  }
  if (block.type === 'document') {
    return `document:${block.title}:${block.source.type}:${block.source.data}`;
  }
  return `text:${block.text}`;
};

write({
  type: 'system',
  subtype: 'init',
  session_id: 'echo-session',
  slash_commands: ['compact', 'review', 'cucicode:build'],
  skills: ['cucicode:build'],
  agents: ['Explore', 'reviewer'],
});
for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'user') {
    const content = message.message.content;
    const blocks = Array.isArray(content) ? content : [{ type: 'text', text: content }];
    const received = blocks.map(describe);
    write({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: `received ${JSON.stringify(received)}` }] } });
    write({ type: 'result', subtype: 'success', is_error: false, result: 'done' });
  } else if (message.type === 'control_request') {
    write({ type: 'control_response', response: { subtype: 'success', request_id: message.request_id, response: { subtype: message.request.subtype } } });
  }
}
