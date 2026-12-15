import type { DraftProblem, PublishOutcome } from '../../bridge/bindings.ts';

const STORY_CHAT_SUFFIX = ':stories';

/** What a Write Stories chat runs with: Claude Code's own output style, whatever style the user picked elsewhere. */
export const STORY_CHAT_SETTINGS: Record<string, unknown> = { outputStyle: 'default' };

/** The id of a project's Write Stories chat; it starts with the project id so the chat belongs to the project. */
export const storyChatId = (projectId: string): string => `${projectId}${STORY_CHAT_SUFFIX}`;

export const isStoryChat = (chatId: string): boolean => chatId.endsWith(STORY_CHAT_SUFFIX);

/** The project a Write Stories chat belongs to, or null for any other chat. */
export const storyChatProject = (chatId: string): string | null => (isStoryChat(chatId) ? chatId.slice(0, -STORY_CHAT_SUFFIX.length) : null);

/** Ticket ids typed in one field, separated by commas or spaces, each once. */
export function parseIds(text: string): string[] {
  return [...new Set(text.split(/[\s,]+/).filter((id) => id.length > 0))];
}

export const hasBlocking = (problems: readonly DraftProblem[]): boolean => problems.some((problem) => problem.blocking);

/** One line saying what a publish did, for the bar above the editor. */
export function outcomeText(outcome: PublishOutcome): string {
  const done = `Created ${outcome.created.length}, updated ${outcome.updated.length}, linked ${outcome.linked}.`;
  return outcome.error ? `${done} Stopped: ${outcome.error}` : done;
}

/** Where a 1-based line starts in the text, for putting the cursor on a problem. */
export function lineOffset(text: string, line: number): number {
  let offset = 0;
  for (let current = 1; current < line; current += 1) {
    const end = text.indexOf('\n', offset);
    if (end < 0) {
      return text.length;
    }
    offset = end + 1;
  }
  return offset;
}

/** The document with loaded tickets added after what is already there. */
export const withLoaded = (text: string, loaded: string): string => (text.trim().length === 0 ? loaded : `${text.trimEnd()}\n\n${loaded}`);

const RELATION_KEYS = ['blocks', 'blocked by', 'parent', 'related'];
const ID_CHAR = /[A-Za-z0-9#-]/;

/** The most ids the suggestion row shows. */
export const SUGGESTION_LIMIT = 8;

/** An id the user can put in a relation line, and what it names. */
export interface Suggestion {
  id: string;
  label: string;
}

/** The line holding `offset`, the column of `offset` in it, and its 0-based number. */
export function caretLine(text: string, offset: number): { line: string; column: number; index: number } {
  const start = text.lastIndexOf('\n', offset - 1) + 1;
  const end = text.indexOf('\n', offset);
  const index = text.slice(0, start).split('\n').length - 1;
  return { line: text.slice(start, end < 0 ? text.length : end), column: offset - start, index };
}

/** The partly typed id before `column`, when the line is a relation header and the caret is in its value. */
export function typedReference(line: string, column: number): string | null {
  const colon = line.indexOf(':');
  if (colon < 0 || column <= colon || !RELATION_KEYS.includes(line.slice(0, colon).trim().toLowerCase())) {
    return null;
  }
  let start = column;
  while (start > 0 && ID_CHAR.test(line.charAt(start - 1))) {
    start -= 1;
  }
  return line.slice(start, column);
}

/** The id of the story whose section holds the 0-based line, if any. */
export function storyAtLine(text: string, index: number): string | null {
  const headings = text.split('\n').slice(0, index + 1).filter((line) => line.startsWith('## '));
  const last = headings.at(-1);
  return last ? (last.slice(3).trim().split(/\s+/)[0] ?? null) : null;
}

/** Story and ticket ids starting with what was typed, stories first, leaving out the story being written. */
export function suggestions(typed: string, ownId: string | null, stories: readonly { id: string; title: string }[], tickets: readonly { id: string; title: string; draft?: boolean }[]): Suggestion[] {
  const wanted = typed.toLowerCase();
  const found: Suggestion[] = [];
  const candidates = [...stories, ...tickets.filter((ticket) => !ticket.draft)];
  for (const { id, title } of candidates) {
    if (id.toLowerCase().startsWith(wanted) && id !== ownId && !found.some((known) => known.id === id)) {
      found.push({ id, label: title });
    }
    if (found.length === SUGGESTION_LIMIT) {
      break;
    }
  }
  return found;
}

/** The text with the partly typed id before `offset` replaced by `id`, and the caret after it. */
export function insertSuggestion(text: string, offset: number, id: string): { text: string; caret: number } {
  let start = offset;
  while (start > 0 && ID_CHAR.test(text.charAt(start - 1))) {
    start -= 1;
  }
  const before = text.slice(0, start);
  const spaced = before.endsWith(':') || before.endsWith(',') ? `${before} ` : before;
  return { text: `${spaced}${id}${text.slice(offset)}`, caret: spaced.length + id.length };
}

const MIN_SHARE = 0.15;
const MAX_SHARE = 0.85;

/** The share of `size` that `offset` marks, kept between the panes' smallest and largest shares. */
export function paneShare(offset: number, size: number): number {
  if (size <= 0) {
    return 0.5;
  }
  return Math.min(MAX_SHARE, Math.max(MIN_SHARE, offset / size));
}

const HEADING = '## ';
const NEW_STORY_TITLE = 'New story';

/** The document cut into one section per story; text before the first heading stays with the first story. */
export function splitSections(document: string): string[] {
  const sections: string[] = [];
  let current: string[] = [];
  for (const line of document.split('\n')) {
    if (line.startsWith(HEADING) && current.some((kept) => kept.startsWith(HEADING)) && current.join('\n').trim().length > 0) {
      sections.push(current.join('\n').trimEnd());
      current = [];
    }
    current.push(line);
  }
  const last = current.join('\n');
  if (last.trim().length > 0) {
    sections.push(last.trimEnd());
  }
  return sections;
}

/** The whole document from its sections, a blank line between them. */
export function joinSections(sections: readonly string[]): string {
  const joined = sections.map((section) => section.trimEnd()).join('\n\n');
  return joined.trim().length === 0 ? '' : `${joined}\n`;
}

/** The 1-based document line on which each section starts, as joinSections lays them out. */
export function sectionStarts(sections: readonly string[]): number[] {
  const starts: number[] = [];
  let line = 1;
  for (const section of sections) {
    starts.push(line);
    line += section.trimEnd().split('\n').length + 1;
  }
  return starts;
}

/** The section holding a 1-based document line, and the line's 1-based number inside it. */
export function sectionOfLine(starts: readonly number[], line: number): { index: number; line: number } {
  let index = 0;
  starts.forEach((start, position) => {
    if (start <= line) {
      index = position;
    }
  });
  return { index, line: line - (starts[index] ?? 1) + 1 };
}

/** The heading of a new story, with the id one past the highest S id in the document. */
export function newSection(document: string): string {
  const numbers = document
    .split('\n')
    .filter((line) => line.startsWith(HEADING))
    .map((line) => /^S(\d+)$/.exec(line.slice(HEADING.length).trim().split(/\s+/)[0] ?? '')?.[1])
    .filter((number): number is string => number !== undefined)
    .map(Number);
  return `${HEADING}S${Math.max(0, ...numbers) + 1} `;
}

/** What a story's tab is called: its heading, or a placeholder while the heading is empty. */
export function sectionTitle(section: string): string {
  const heading = section.split('\n').find((line) => line.startsWith(HEADING));
  const title = heading?.slice(HEADING.length).trim() ?? '';
  return title.length > 0 ? title : NEW_STORY_TITLE;
}

/** How a story chat's first message, and so its default session title, begins. */
export const STORY_SESSION_PREFIX = '(You are helping the user write';

/** True for a session the Write Stories chat started, which the Projects session list leaves out. */
export const isStorySession = (session: { title: string; firstPrompt: string | null }): boolean =>
  (session.firstPrompt ?? '').startsWith(STORY_SESSION_PREFIX) || session.title.startsWith(STORY_SESSION_PREFIX);

/** The tracker's tickets that can still be loaded as a tab: not a draft and not open already. */
export function pickableTickets<T extends { id: string; draft?: boolean }>(nodes: readonly T[], open: readonly string[]): T[] {
  const opened = new Set(open);
  return nodes.filter((node) => !node.draft && !opened.has(node.id));
}

/** What to keep on disk: nothing once the tabs are exactly what was last published, otherwise every tab. */
export const sectionsToSave = (sections: string[], text: string, publishedText: string | null): string[] => (text === publishedText ? [] : sections);
