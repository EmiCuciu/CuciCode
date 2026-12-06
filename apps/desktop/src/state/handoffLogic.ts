import type { NoticeEvent } from '@cucicode/protocol';
import type { TimelineState } from './timeline.ts';

export const HANDOFF_LIMIT = 24_000;
export const TOOL_RESULT_LIMIT = 400;
export const TOOL_INPUT_LIMIT = 200;

function shortened(text: string, limit: number): string {
  return text.length <= limit ? text : `${text.slice(0, limit)}…`;
}

function entries(timeline: TimelineState): string[] {
  return timeline.events.flatMap((event) => {
    switch (event.kind) {
      case 'user_message':
        return [`User: ${event.text.trim()}`];
      case 'assistant_text':
        return [`Assistant: ${event.text.trim()}`];
      case 'tool_call': {
        const result = timeline.results[event.toolUseId];
        const outcome = result ? ` → ${result.isError ? 'failed: ' : ''}${shortened(result.content.trim(), TOOL_RESULT_LIMIT)}` : '';
        return [`Tool ${event.toolName}(${shortened(JSON.stringify(event.input ?? {}), TOOL_INPUT_LIMIT)})${outcome}`];
      }
      default:
        return [];
    }
  });
}

export function handoffText(timeline: TimelineState, from: string): string | null {
  const kept: string[] = [];
  let size = 0;
  for (const entry of entries(timeline).reverse()) {
    if (size + entry.length > HANDOFF_LIMIT && kept.length > 0) {
      break;
    }
    size += entry.length;
    kept.push(shortened(entry, HANDOFF_LIMIT));
  }
  if (kept.length === 0) {
    return null;
  }
  return `This conversation started with ${from} in CuciCode and now continues with you. Here is what was said and done so far, oldest first; continue from it and do not repeat finished work.\n\n<previous-conversation>\n${kept.reverse().join('\n\n')}\n</previous-conversation>`;
}

export function switchNotice(to: string, id: string, ts: number): NoticeEvent {
  return { kind: 'notice', id, ts, category: 'system', parentToolUseId: null, level: 'info', text: `Switched to ${to}. The conversation so far goes along with your next message.` };
}
