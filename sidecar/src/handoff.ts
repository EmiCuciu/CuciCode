export const HANDOFF_END = '</previous-conversation>';

/** A user message without the conversation handed over from the other provider in front of it. */
export function withoutHandoff(text: string): string {
  const end = text.indexOf(HANDOFF_END);
  return end < 0 ? text : text.slice(end + HANDOFF_END.length).trimStart();
}
