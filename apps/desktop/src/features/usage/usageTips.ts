export interface UsageTip {
  id: string;
  title: string;
  body: string;
  action?: { label: string; target: 'toolkit:mcp' | 'toolkit:plugins' | 'concepts' };
}

/** Plain-language habits that keep token use low, shown on the Usage screen's Tips tab. */
export const USAGE_TIPS: UsageTip[] = [
  {
    id: 'resent',
    title: 'Context is re-sent every turn',
    body: 'Every message you send re-submits the whole conversation so far, including context you do not see in the chat: the system prompt, tool definitions, CLAUDE.md and rules. A short question late in a long conversation can cost more than the same question in a fresh one, and starting a new chat is often the cheapest and fastest way to get an answer.',
  },
  {
    id: 'new-chat',
    title: 'One topic per chat',
    body: 'When you switch to an unrelated task, start a new session (Sessions → New). The old conversation stops being re-sent, and Claude is not distracted by earlier work.',
  },
  {
    id: 'compact',
    title: 'Compact long conversations',
    body: 'When the context meter passes about half, Compact replaces the history with a summary, so the next turns re-send far less. Compact at a natural break, after a step is finished, so the summary keeps what matters.',
  },
  {
    id: 'cache',
    title: 'Keep the cache warm, or start fresh',
    body: 'Repeated context is read from the prompt cache at a fraction of the normal price, but the cache expires after a few minutes without activity. After a long pause the whole conversation is written to the cache again at full price; for a new question after a break, a fresh chat is usually cheaper.',
  },
  {
    id: 'model',
    title: 'Use the smallest model that does the job',
    body: 'Quick questions, renames and small edits rarely need the largest model or a high effort level. Lower the model or effort in the message box for routine work, and raise it for design, hard bugs and reviews.',
  },
  {
    id: 'tools',
    title: 'Every connected tool costs tokens on every turn',
    body: 'Each MCP server adds its tool definitions to every request, used or not. Turn off servers a project does not need, and prefer servers that load tools on demand.',
    action: { label: 'Toolkit → MCP', target: 'toolkit:mcp' },
  },
  {
    id: 'plugins',
    title: 'Fewer plugins and skills, chosen on purpose',
    body: 'Skills cost only their short description until they are used, but dozens of plugins add up, and some add hooks that run on every tool call. Keep the ones you use; disable the rest per project.',
    action: { label: 'Toolkit → Plugins', target: 'toolkit:plugins' },
  },
  {
    id: 'mention',
    title: 'Point at files instead of pasting them',
    body: 'Type @ in the message box to reference a file. Claude reads only what it needs, and the file is not copied into the conversation twice.',
  },
  {
    id: 'subagents',
    title: 'Delegate big searches, not small lookups',
    body: 'A subagent keeps long output (searches, test runs, logs) out of the main conversation, so later turns stay small. But each subagent starts its own context, so a lookup you could do in one step is cheaper done directly.',
  },
  {
    id: 'concise',
    title: 'Ask for short answers',
    body: 'Output tokens are the most expensive kind. The Concise output style keeps answers to the point; ask for detail only when you need it.',
  },
  {
    id: 'pipelines',
    title: 'Let pipelines run big work in short sessions',
    body: 'A pipeline runs each stage in its own short session with only what that stage needs, instead of one conversation that grows with every step. Use it for multi-step tickets; do small changes directly in the chat.',
  },
  {
    id: 'attachments',
    title: 'Images and large files are expensive',
    body: 'Screenshots and long pasted logs stay in the context and are re-sent each turn. Crop images to what matters, and ask a subagent to digest long logs.',
  },
];
