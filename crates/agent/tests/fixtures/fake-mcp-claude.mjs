import { createInterface } from 'node:readline';

const write = (value) => process.stdout.write(`${JSON.stringify(value)}\n`);
const args = process.argv.slice(2);
const lines = createInterface({ input: process.stdin });
const waiting = new Map();
let initialize = null;
let counter = 0;

const mcp = (serverName, message) =>
  new Promise((resolve) => {
    counter += 1;
    const requestId = `mcp-${counter}`;
    waiting.set(requestId, resolve);
    write({ type: 'control_request', request_id: requestId, request: { subtype: 'mcp_message', server_name: serverName, message } });
  });

const converse = async (text) => {
  const server = initialize?.sdkMcpServers?.[0] ?? 'missing';
  const started = await mcp(server, { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'claude-code', version: '0' } } });
  const acknowledged = await mcp(server, { jsonrpc: '2.0', method: 'notifications/initialized' });
  const listed = await mcp(server, { jsonrpc: '2.0', id: 2, method: 'tools/list' });
  const calls = [];
  for (const [index, call] of (JSON.parse(text.includes('CALLS=') ? text.slice(text.indexOf('CALLS=') + 6) : '[]')).entries()) {
    calls.push(await mcp(server, { jsonrpc: '2.0', id: 3 + index, method: 'tools/call', params: { name: call.name, arguments: call.arguments } }));
  }
  const unknown = await mcp(server, { jsonrpc: '2.0', id: 99, method: 'resources/list' });
  const summary = { args, initialize, text, started, acknowledged, listed, calls, unknown };
  write({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: JSON.stringify(summary) }] } });
  write({ type: 'result', subtype: 'success', is_error: false, result: 'done' });
};

for await (const line of lines) {
  const message = JSON.parse(line);
  if (message.type === 'control_request' && message.request.subtype === 'initialize') {
    initialize = message.request;
    write({ type: 'control_response', response: { subtype: 'success', request_id: message.request_id, response: {} } });
  } else if (message.type === 'control_request') {
    write({ type: 'control_response', response: { subtype: 'success', request_id: message.request_id, response: {} } });
  } else if (message.type === 'control_response') {
    const resolve = waiting.get(message.response.request_id);
    waiting.delete(message.response.request_id);
    resolve?.(message.response.response?.mcp_response ?? { error: message.response.error });
  } else if (message.type === 'user') {
    const content = message.message.content;
    void converse(typeof content === 'string' ? content : content.map((block) => block.text ?? '').join(''));
  }
}
