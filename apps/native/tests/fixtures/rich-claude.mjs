import { createInterface } from 'node:readline';

const args = process.argv.slice(2);
const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const lines = createInterface({ input: process.stdin });
const state = { style: 'default', servers: { github: 'connected', linear: 'connected' }, rewinds: { dry: 0, wet: 0 } };
const STYLES = ['default', 'Concise', 'ADHD Caveman'];
const MODELS = [
  { value: 'default', displayName: 'Default', description: '', supportedEffortLevels: ['low', 'medium', 'high'] },
  { value: 'haiku', displayName: 'Haiku', description: '', supportedEffortLevels: [] },
];

const answer = (request, response) => write({ type: 'control_response', response: { subtype: 'success', request_id: request.request_id, response } });

write({ type: 'system', subtype: 'init', session_id: 'rich-session', args });
for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'user') {
    const reply = `args=${args.join(' ')} style=${state.style} rewinds=${state.rewinds.dry}/${state.rewinds.wet}`;
    write({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: reply }] } });
    write({ type: 'result', subtype: 'success', is_error: false, result: reply });
  } else if (message.type === 'control_request') {
    const subtype = message.request.subtype;
    if (subtype === 'initialize') {
      answer(message, { models: MODELS, commands: [], available_output_styles: STYLES, output_style: state.style, account: {} });
    } else if (subtype === 'mcp_status') {
      answer(message, { mcpServers: Object.entries(state.servers).map(([name, status]) => ({ name, status })) });
    } else if (subtype === 'mcp_toggle') {
      state.servers[message.request.serverName] = message.request.enabled ? 'connected' : 'disabled';
      answer(message, {});
    } else if (subtype === 'update_settings') {
      state.style = message.request.settings.outputStyle ?? state.style;
      answer(message, {});
    } else if (subtype === 'rewind_files') {
      state.rewinds[message.request.dry_run ? 'dry' : 'wet'] += 1;
      answer(message, { canRewind: true, filesChanged: ['a.txt', 'b.txt'], insertions: 3, deletions: 1 });
    } else {
      answer(message, { subtype });
    }
  }
}
