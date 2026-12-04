import { describe, expect, it } from 'vitest';
import type { ContextUsage } from '@cucicode/protocol';
import { fixedTokens, usedCategories } from './contextCost.ts';

const context: ContextUsage = {
  usedTokens: 9300,
  maxTokens: 200000,
  percentage: 5,
  categories: [
    { id: 'system_prompt', name: 'System prompt', tokens: 3000, kind: 'used' },
    { id: 'mcp_tools', name: 'MCP tools', tokens: 5000, kind: 'used' },
    { id: null, name: 'Memory files', tokens: 100, kind: 'used' },
    { id: 'messages', name: 'Messages', tokens: 1200, kind: 'used' },
    { id: 'mcp_tools_deferred', name: 'MCP tools (deferred)', tokens: 800, kind: 'deferred' },
    { id: 'skills', name: 'Skills', tokens: 0, kind: 'used' },
    { id: 'free_space', name: 'Free space', tokens: 150000, kind: 'free' },
  ],
  mcpServers: [],
  memoryFiles: [],
  skills: [],
  agents: [],
};

describe('context cost', () => {
  it('counts what every request re-sends, without the conversation or deferred tools', () => {
    expect(fixedTokens(context)).toBe(8100);
    expect(fixedTokens({ ...context, categories: [{ id: null, name: 'Messages', tokens: 50, kind: 'used' }] })).toBe(0);
  });

  it('lists the used categories biggest first', () => {
    expect(usedCategories(context).map((category) => category.name)).toEqual(['MCP tools', 'System prompt', 'Messages', 'Memory files']);
  });
});
