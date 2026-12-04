export interface MentionQuery {
  start: number;
  query: string;
}

const MENTION = /(^|\s)@("[^"]*|[^\s"]*)$/;
const NEEDS_QUOTES = /\s/;

/** The `@` reference being typed just before the caret, if any: where its `@` is and what follows it. */
export function mentionQuery(text: string, caret: number): MentionQuery | null {
  const match = MENTION.exec(text.slice(0, caret));
  if (!match) {
    return null;
  }
  const typed = match[2] ?? '';
  return { start: caret - typed.length - 1, query: typed.replace(/^"/, '') };
}

function baseName(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1);
}

function inOrder(haystack: string, needle: string): boolean {
  let position = 0;
  for (const character of needle) {
    position = haystack.indexOf(character, position);
    if (position === -1) {
      return false;
    }
    position += 1;
  }
  return true;
}

function score(path: string, needle: string): number | null {
  const lower = path.toLowerCase();
  const name = baseName(lower);
  if (needle === '') {
    return 4;
  }
  if (name.startsWith(needle)) {
    return 0;
  }
  if (name.includes(needle)) {
    return 1;
  }
  if (lower.includes(needle)) {
    return 2;
  }
  return inOrder(lower, needle) ? 3 : null;
}

/** The files that match what was typed, best first: file name prefix, then name, then path, then letters in order; shorter paths win ties. */
export function rankFiles(files: string[], query: string, limit: number): string[] {
  const needle = query.toLowerCase();
  return files
    .map((path) => ({ path, rank: score(path, needle) }))
    .filter((entry): entry is { path: string; rank: number } => entry.rank !== null)
    .sort((left, right) => left.rank - right.rank || left.path.length - right.path.length || left.path.localeCompare(right.path))
    .slice(0, limit)
    .map((entry) => entry.path);
}

/** The text with the reference being typed replaced by the chosen file, and where the caret goes after it. */
export function insertMention(text: string, mention: MentionQuery, caret: number, path: string): { text: string; caret: number } {
  const reference = NEEDS_QUOTES.test(path) ? `@"${path}" ` : `@${path} `;
  const after = text.slice(caret).replace(/^"/, '');
  return { text: `${text.slice(0, mention.start)}${reference}${after}`, caret: mention.start + reference.length };
}

/** The files a message references with `@`, in the order they appear, each once; only paths in `known` count. */
export function mentionedFiles(text: string, known: ReadonlySet<string>): string[] {
  const found = new Set<string>();
  for (const match of text.matchAll(/(?:^|\s)@(?:"([^"]+)"|([^\s"]+))/g)) {
    const path = match[1] ?? match[2] ?? '';
    if (known.has(path)) {
      found.add(path);
    }
  }
  return [...found];
}
