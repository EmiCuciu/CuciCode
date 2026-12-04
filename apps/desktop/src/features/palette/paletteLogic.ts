export interface PaletteAction {
  id: string;
  title: string;
  group: string;
  hint?: string;
  run: () => void;
}

const SCATTERED_PENALTY = 1000;

/** How well the query matches the text, lower is better: a word start beats a substring, which beats letters spread through the text; null when it does not match. */
export function matchScore(text: string, query: string): number | null {
  const haystack = text.toLowerCase();
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) {
    return 0;
  }
  const at = haystack.indexOf(needle);
  if (at >= 0) {
    const wordStart = at === 0 || /[\s\-_/:.]/.test(haystack[at - 1] ?? '');
    return wordStart ? at : at + haystack.length;
  }
  let position = 0;
  let gaps = 0;
  for (const letter of needle) {
    if (letter === ' ') {
      continue;
    }
    const found = haystack.indexOf(letter, position);
    if (found < 0) {
      return null;
    }
    gaps += found - position;
    position = found + 1;
  }
  return SCATTERED_PENALTY + gaps;
}

function scoreAction(action: PaletteAction, query: string): number | null {
  const byTitle = matchScore(action.title, query);
  if (byTitle !== null) {
    return byTitle;
  }
  const withGroup = matchScore(`${action.group} ${action.title}`, query);
  return withGroup === null ? null : withGroup + SCATTERED_PENALTY;
}

/** The actions that match the query, best first; ties keep their original order. */
export function rankActions(actions: PaletteAction[], query: string, limit: number): PaletteAction[] {
  return actions
    .map((action, index) => ({ action, index, score: scoreAction(action, query) }))
    .filter((entry): entry is { action: PaletteAction; index: number; score: number } => entry.score !== null)
    .sort((left, right) => left.score - right.score || left.index - right.index)
    .slice(0, limit)
    .map((entry) => entry.action);
}

/** Ctrl+K, or Cmd+K on macOS, opens and closes the palette. */
export function isPaletteShortcut(event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>): boolean {
  return (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === 'k';
}

/** The next highlighted row when moving by `step`, wrapping at both ends. */
export function moveSelection(current: number, step: number, count: number): number {
  if (count === 0) {
    return 0;
  }
  return (((current + step) % count) + count) % count;
}
