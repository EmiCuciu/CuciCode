import { describe, expect, it } from 'vitest';
import type { TimelineEvent } from '@cucicode/protocol';
import { HANDOFF_LIMIT, TOOL_RESULT_LIMIT, handoffText, switchNotice } from './handoffLogic.ts';
import { applyEvent, emptyTimeline, type TimelineState } from './timeline.ts';

const base = { ts: 0, parentToolUseId: null } as const;

function timelineOf(events: TimelineEvent[]): TimelineState {
  return events.reduce(applyEvent, emptyTimeline);
}

function user(id: string, text: string): TimelineEvent {
  return { ...base, kind: 'user_message', id, category: 'message', text, attachmentCount: 0 };
}

describe('handoffText', () => {
  it('hands nothing over before anything was said', () => {
    expect(handoffText(emptyTimeline, 'Claude')).toBeNull();
  });

  it('carries prompts, answers and tools oldest first', () => {
    const text = handoffText(
      timelineOf([
        user('u1', 'list files'),
        { ...base, kind: 'tool_call', id: 't1', category: 'tool', toolUseId: 't1', toolName: 'Bash', input: { command: 'ls' } },
        { ...base, kind: 'tool_result', id: 't1:r', category: 'tool', toolUseId: 't1', content: 'a.txt', isError: false, truncated: false },
        { ...base, kind: 'assistant_text', id: 'a1', category: 'message', messageId: 'a1', text: 'One file.' },
      ]),
      'Claude',
    );
    expect(text).toContain('started with Claude');
    const order = ['User: list files', 'Tool Bash({"command":"ls"}) → a.txt', 'Assistant: One file.'].map((part) => text?.indexOf(part) ?? -1);
    expect(order.every((position) => position >= 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
  });

  it('shortens long tool results', () => {
    const text = handoffText(
      timelineOf([
        { ...base, kind: 'tool_call', id: 't1', category: 'tool', toolUseId: 't1', toolName: 'Read', input: {} },
        { ...base, kind: 'tool_result', id: 't1:r', category: 'tool', toolUseId: 't1', content: 'x'.repeat(TOOL_RESULT_LIMIT * 2), isError: false, truncated: false },
      ]),
      'OpenCode',
    );
    expect(text).toContain('…');
    expect(text).not.toContain('x'.repeat(TOOL_RESULT_LIMIT + 1));
  });

  it('keeps the newest part of a long conversation', () => {
    const text = handoffText(timelineOf(Array.from({ length: 200 }, (_, index) => user(`u${index}`, `message ${index} ${'y'.repeat(500)}`))), 'Claude') ?? '';
    expect(text).toContain('message 199');
    expect(text).not.toContain('message 0 ');
    expect(text.length).toBeLessThan(HANDOFF_LIMIT + 1_000);
  });
});

describe('switchNotice', () => {
  it('names the new provider', () => {
    expect(switchNotice('OpenCode', 'n1', 1).text).toMatch(/^Switched to OpenCode\./);
  });
});
