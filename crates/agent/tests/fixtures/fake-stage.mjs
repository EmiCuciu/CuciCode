import { createInterface } from 'node:readline';

const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const args = process.argv.slice(2);
const resumed = args.includes('--resume') ? args[args.indexOf('--resume') + 1] : null;
const sessionId = resumed ?? 'stage-session-1';
const lines = createInterface({ input: process.stdin });

const finish = (fields) =>
  write({ type: 'result', subtype: 'success', is_error: false, session_id: sessionId, num_turns: 2, total_cost_usd: 0.25, ...fields });

for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'control_response') {
    const answer = message.response.response;
    finish({ result: `permission ${answer.behavior}` });
    break;
  }
  if (message.type !== 'user') {
    continue;
  }
  const prompt = message.message.content;
  const text = typeof prompt === 'string' ? prompt : prompt.map((block) => block.text ?? '').join('');
  write({ type: 'system', subtype: 'init', session_id: sessionId });
  if (resumed) {
    finish({ result: 'Here it is.', structured_output: { title: 'Resumed', components: ['api'] } });
    break;
  }
  if (text.includes('STRUCTURED')) {
    write({ type: 'assistant', session_id: sessionId, message: { role: 'assistant', content: [{ type: 'tool_use', id: 't1', name: 'Read', input: { file_path: 'src/a.ts' } }] } });
    finish({ result: 'The plan.', structured_output: { title: 'Plan', components: ['api'] } });
  } else if (text.includes('TEXT')) {
    finish({ result: 'The plan.\n```json\n{"title":"Plan","components":["api"]}\n```' });
  } else if (text.includes('PERMISSION')) {
    write({ type: 'control_request', request_id: 'cli-1', request: { subtype: 'can_use_tool', tool_name: 'Bash', input: { command: 'echo hi' } } });
    continue;
  } else if (text.includes('ARGS')) {
    finish({ result: JSON.stringify(args) });
  } else if (text.includes('FAIL')) {
    finish({ subtype: 'error_max_turns', is_error: true });
  } else if (text.includes('CRASH')) {
    process.stderr.write('boom: model unavailable\n');
    process.exit(3);
  } else if (text.includes('HANG')) {
    continue;
  } else {
    finish({ result: 'nothing structured' });
  }
  break;
}
