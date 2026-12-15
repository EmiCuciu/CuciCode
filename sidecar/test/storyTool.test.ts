import { describe, expect, it } from 'vitest';
import { toolOptions } from '../src/chat.ts';
import { EMPTY_DOCUMENT, readAnswer, SAVED, STORY_SERVER, STORY_TOOLS } from '../src/storyTool.ts';

const handlers = { read: () => '', write: async () => SAVED };

describe('story tools', () => {
  it('gives the story server and its tools only to a Write Stories chat', () => {
    const plain = { chatId: 'p', cwd: 'C:/p', allowedTools: ['Read'] };
    expect(toolOptions(plain, {}, handlers)).toEqual({});
    const options = toolOptions({ ...plain, storyWriter: true }, { mcpServers: { other: {} }, allowedTools: ['Read', 'x'] }, handlers);
    expect(Object.keys(options.mcpServers as object)).toEqual(['other', STORY_SERVER]);
    expect(options.allowedTools).toEqual(['Read', 'x', ...STORY_TOOLS]);
    expect(toolOptions({ ...plain, storyWriter: true }, {}, handlers).allowedTools).toEqual(['Read', ...STORY_TOOLS]);
  });

  it('says when the document is empty', () => {
    expect(readAnswer('  \n')).toBe(EMPTY_DOCUMENT);
    expect(readAnswer('## S1 A')).toBe('## S1 A');
  });
});
