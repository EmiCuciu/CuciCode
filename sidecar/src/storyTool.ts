import { createSdkMcpServer, tool, type McpSdkServerConfigWithInstance } from '@anthropic-ai/claude-agent-sdk';
import { z } from 'zod';

export const STORY_SERVER = 'cucicode_stories';
export const STORY_TOOLS = [`mcp__${STORY_SERVER}__read_draft`, `mcp__${STORY_SERVER}__write_draft`];
export const EMPTY_DOCUMENT = '(The document is empty.)';
export const SAVED = 'Saved to the screen. The screen lists any problems left; read the document again with read_draft when you need to.';

/** What the agent of a Write Stories chat is told once, with the user's first message; the same text as the Rust engine's. */
export const STORY_BRIEF = "(You are helping the user write tickets on CuciCode's Write Stories screen. The stories live in one Markdown document that the screen holds; read it with read_draft and change it only with write_draft, which replaces the whole document. Do not write story files to disk and do not create tickets yourself: the user publishes from the screen.\n\nDocument format: every story is a section starting with `## <id> <title>`. A new story's id is S1, S2 and so on, unique in the document; an existing ticket keeps its tracker id (NEX-12, #12) and must not be renamed. Directly under the heading, optional header lines, one per key: `labels: A, B`, `blocks: S2, NEX-12`, `blocked by: S1`, `parent: NEX-5`, `related: S3`. A blank line ends the header; the rest of the section is the description in Markdown.\n\nWrite each story like the team's tickets: a title prefixed with the side it touches, such as [FE], [BE] or [FE + BE], then a short plain description; labels for the area and the release when known; then the sections ### Why (the concrete problem and the places it affects), ### Scope (a concrete list of what to do), ### Notes (order, such as Start after NEX-671, and anything to watch), and ### Acceptance criteria (verifiable points, including that lint, tests and the build pass). Write plain, complete sentences in a neutral tone; never use a terse or abbreviated style. When splitting work, link the stories with blocks, parent and related so the order is clear.)";

/** Where a Write Stories chat's document lives: the host keeps it, the agent reads and replaces it. */
export interface StoryToolHandlers {
  read: () => string;
  write: (text: string) => Promise<string>;
}

const text = (value: string, isError = false) => ({ content: [{ type: 'text' as const, text: value }], ...(isError ? { isError: true } : {}) });

/** The answer to read_draft for a document. */
export function readAnswer(document: string): string {
  return document.trim().length > 0 ? document : EMPTY_DOCUMENT;
}

/** The story tools of a Write Stories chat, answered inside the current turn. */
export function storyServer(handlers: StoryToolHandlers): McpSdkServerConfigWithInstance {
  return createSdkMcpServer({
    name: STORY_SERVER,
    version: '1.0.0',
    tools: [
      tool('read_draft', 'Read the story document the user is editing on the Write Stories screen, exactly as it is now.', {}, async () => text(readAnswer(handlers.read()))),
      tool(
        'write_draft',
        'Replace the whole story document on the Write Stories screen with `text`. The user sees it at once and can keep editing it; nothing is published until the user presses Publish.',
        { text: z.string().describe('The whole new document') },
        async ({ text: document }) => {
          return text(await handlers.write(document));
        },
      ),
    ],
  });
}
