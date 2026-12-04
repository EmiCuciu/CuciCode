import type { SDKControlGetContextUsageResponse } from '@anthropic-ai/claude-agent-sdk';
import type { ContextSource, ContextUsage } from '@cucicode/protocol';

function byTokens(sources: ContextSource[]): ContextSource[] {
  return sources.filter((source) => source.tokens > 0).sort((left, right) => right.tokens - left.tokens || left.name.localeCompare(right.name));
}

function sumBy<T>(items: T[], key: (item: T) => string, tokens: (item: T) => number): ContextSource[] {
  const totals = new Map<string, number>();
  for (const item of items) {
    totals.set(key(item), (totals.get(key(item)) ?? 0) + tokens(item));
  }
  return [...totals].map(([name, value]) => ({ name, tokens: value }));
}

/** The /context breakdown the SDK reports, reduced to what the app shows: categories and the sources behind the fixed part. */
export function contextUsage(usage: SDKControlGetContextUsageResponse): ContextUsage {
  const loadedTools = usage.mcpTools.filter((tool) => tool.isLoaded !== false);
  return {
    usedTokens: usage.totalTokens,
    maxTokens: usage.rawMaxTokens,
    percentage: usage.percentage,
    categories: usage.categories.map((category) => ({ id: category.id ?? null, name: category.name, tokens: category.tokens, kind: category.kind })),
    mcpServers: byTokens(
      sumBy(
        [...loadedTools.map((tool) => ({ server: tool.serverName, tokens: tool.tokens })), ...(usage.mcpInstructions ?? []).map((entry) => ({ server: entry.serverName, tokens: entry.tokens }))],
        (entry) => entry.server,
        (entry) => entry.tokens,
      ),
    ),
    memoryFiles: byTokens(usage.memoryFiles.map((file) => ({ name: file.path, tokens: file.tokens }))),
    skills: byTokens((usage.skills?.skillFrontmatter ?? []).map((skill) => ({ name: skill.pluginName ? `${skill.pluginName}:${skill.name}` : skill.name, tokens: skill.tokens }))),
    agents: byTokens(usage.agents.map((agent) => ({ name: agent.agentType, tokens: agent.tokens }))),
  };
}
