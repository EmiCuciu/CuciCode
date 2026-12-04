import type { DiffExcerpt, DiffLine } from '@cucicode/protocol';

export const EXCERPT_CONTEXT_LINES = 30;

const HUNK_HEADER = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/;

function hunks(diff: string): DiffLine[][] {
  const out: DiffLine[][] = [];
  let current: DiffLine[] | null = null;
  let oldLine = 0;
  let newLine = 0;
  for (const raw of diff.split('\n')) {
    const head = HUNK_HEADER.exec(raw);
    if (head) {
      current = [];
      out.push(current);
      oldLine = Number(head[1]);
      newLine = Number(head[2]);
      continue;
    }
    if (!current) {
      continue;
    }
    const kind = raw[0];
    if (kind === '+') {
      current.push({ kind: '+', old: null, new: newLine++, text: raw.slice(1) });
    } else if (kind === '-') {
      current.push({ kind: '-', old: oldLine++, new: null, text: raw.slice(1) });
    } else if (kind === ' ') {
      current.push({ kind: ' ', old: oldLine++, new: newLine++, text: raw.slice(1) });
    } else if (!raw.startsWith('\\')) {
      current = null;
    }
  }
  return out;
}

/**
 * The hunk of a one-file unified diff that holds `line` of the changed file, clipped to a few lines around it.
 * A line outside every hunk is not part of the change: no lines and `inDiff` false. Line 0 (the whole file): null.
 */
export function diffExcerpt(diff: string, line: number, keep: number = EXCERPT_CONTEXT_LINES): DiffExcerpt | null {
  if (line <= 0) {
    return null;
  }
  for (const hunk of hunks(diff)) {
    const focus = hunk.findIndex((entry) => entry.new === line);
    if (focus < 0) {
      continue;
    }
    const from = Math.max(0, focus - keep);
    return { lines: hunk.slice(from, focus + keep + 1), focus: focus - from, inDiff: true };
  }
  return { lines: [], focus: -1, inDiff: false };
}
