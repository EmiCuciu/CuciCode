import { describe, expect, it } from 'vitest';
import type { TimelineEvent } from '@cucicode/protocol';
import { PermissionBroker } from '../src/permissions.ts';

type Ask = Parameters<ReturnType<PermissionBroker['canUseToolFor']>>;

function ask(broker: PermissionBroker, toolName: string, input: Record<string, unknown>) {
  const options = { signal: new AbortController().signal, suggestions: undefined, toolUseID: 't1' } as unknown as Ask[2];
  return broker.canUseToolFor('chat')(toolName, input, options);
}

describe('permission answers', () => {
  it("adds the user's answers to an AskUserQuestion request", async () => {
    const events: TimelineEvent[] = [];
    const broker = new PermissionBroker((_chatId, event) => events.push(event));
    const input = { questions: [{ question: 'Which database?', header: 'DB', options: [], multiSelect: false }] };
    const result = ask(broker, 'AskUserQuestion', input);
    const request = events.find((event) => event.kind === 'permission_request');
    if (request?.kind !== 'permission_request') {
      throw new Error('no permission request');
    }
    broker.respond({ requestId: request.requestId, behavior: 'allow', answers: { 'Which database?': 'Postgres' } });
    await expect(result).resolves.toEqual({ behavior: 'allow', updatedInput: { ...input, answers: { 'Which database?': 'Postgres' } } });
  });

  it('passes the input through unchanged without answers', async () => {
    const events: TimelineEvent[] = [];
    const broker = new PermissionBroker((_chatId, event) => events.push(event));
    const result = ask(broker, 'Bash', { command: 'ls' });
    const request = events.find((event) => event.kind === 'permission_request');
    if (request?.kind !== 'permission_request') {
      throw new Error('no permission request');
    }
    broker.respond({ requestId: request.requestId, behavior: 'allow' });
    await expect(result).resolves.toEqual({ behavior: 'allow', updatedInput: { command: 'ls' } });
  });
});
