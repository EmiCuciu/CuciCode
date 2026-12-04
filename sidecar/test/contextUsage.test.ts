import type { SDKControlGetContextUsageResponse } from '@anthropic-ai/claude-agent-sdk';
import { describe, expect, it } from 'vitest';
import { contextUsage } from '../src/contextUsage.ts';

const response = {
  categories: [
    { id: 'system_prompt', name: 'System prompt', tokens: 3000, color: 'x', kind: 'used' },
    { id: 'mcp_tools', name: 'MCP tools', tokens: 5000, color: 'x', kind: 'used' },
    { id: 'messages', name: 'Messages', tokens: 1200, color: 'x', kind: 'used' },
    { id: 'free_space', name: 'Free space', tokens: 150000, color: 'x', kind: 'free' },
  ],
  totalTokens: 9200,
  maxTokens: 200000,
  rawMaxTokens: 200000,
  percentage: 5,
  gridRows: [],
  model: 'claude-sonnet-5-5',
  memoryFiles: [{ path: 'CLAUDE.md', type: 'Project', tokens: 400 }],
  mcpTools: [
    { name: 'mcp__linear__a', serverName: 'linear', tokens: 3000 },
    { name: 'mcp__linear__b', serverName: 'linear', tokens: 1000 },
    { name: 'mcp__kaneo__a', serverName: 'kaneo', tokens: 900 },
    { name: 'mcp__kaneo__b', serverName: 'kaneo', tokens: 700, isLoaded: false },
  ],
  mcpInstructions: [{ serverName: 'kaneo', tokens: 100 }],
  agents: [{ agentType: 'explorer', source: 'plugin', tokens: 0 }],
  skills: { totalSkills: 1, includedSkills: 1, tokens: 50, skillFrontmatter: [{ name: 'ship', source: 'plugin', pluginName: 'nexttech', tokens: 50 }] },
  isAutoCompactEnabled: true,
} as unknown as SDKControlGetContextUsageResponse;

describe('contextUsage', () => {
  it('keeps the totals and the categories with their ids', () => {
    const usage = contextUsage(response);
    expect([usage.usedTokens, usage.maxTokens, usage.percentage]).toEqual([9200, 200000, 5]);
    expect(usage.categories.map((category) => category.id)).toEqual(['system_prompt', 'mcp_tools', 'messages', 'free_space']);
  });

  it('adds up loaded MCP tools and instructions per server, biggest first, and drops empty sources', () => {
    const usage = contextUsage(response);
    expect(usage.mcpServers).toEqual([
      { name: 'linear', tokens: 4000 },
      { name: 'kaneo', tokens: 1000 },
    ]);
    expect(usage.skills).toEqual([{ name: 'nexttech:ship', tokens: 50 }]);
    expect(usage.agents).toEqual([]);
    expect(usage.memoryFiles).toEqual([{ name: 'CLAUDE.md', tokens: 400 }]);
  });
});
