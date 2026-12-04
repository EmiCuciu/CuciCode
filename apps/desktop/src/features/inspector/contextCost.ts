import type { ContextCategory, ContextUsage } from '@cucicode/protocol';

const MESSAGES = 'messages';

function isMessages(category: ContextCategory): boolean {
  return category.id === MESSAGES || (category.id === null && category.name.toLowerCase().startsWith(MESSAGES));
}

/** What every request re-sends before the conversation itself: system prompt, tools, MCP, agents, memory and skills. */
export function fixedTokens(context: ContextUsage): number {
  return context.categories.filter((category) => category.kind === 'used' && !isMessages(category)).reduce((total, category) => total + category.tokens, 0);
}

/** The categories that take room in the window, biggest first, without empty rows. */
export function usedCategories(context: ContextUsage): ContextCategory[] {
  return context.categories.filter((category) => category.kind === 'used' && category.tokens > 0).sort((left, right) => right.tokens - left.tokens);
}
