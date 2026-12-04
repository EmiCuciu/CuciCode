import { useState } from 'react';
import type { ChatInfo, ContextSource } from '@cucicode/protocol';
import { sidecar } from '../../bridge/tauri.ts';
import { useApp } from '../../state/store.ts';
import { fixedTokens, usedCategories } from './contextCost.ts';

const TOP_SOURCES = 5;

function Sources({ title, sources }: { title: string; sources: ContextSource[] }) {
  if (sources.length === 0) {
    return null;
  }
  return (
    <div className="mt-1">
      <div className="text-[11px] text-muted">{title}</div>
      {sources.slice(0, TOP_SOURCES).map((source) => (
        <div key={source.name} className="flex gap-2 font-mono text-[11px]">
          <span className="min-w-0 flex-1 truncate" title={source.name}>
            {source.name}
          </span>
          <span>{source.tokens.toLocaleString()}</span>
        </div>
      ))}
      {sources.length > TOP_SOURCES && <div className="font-mono text-[11px] text-muted">+{sources.length - TOP_SOURCES} more</div>}
    </div>
  );
}

function McpServers({ chatId, info }: { chatId: string; info: ChatInfo }) {
  const refreshInfo = useApp((state) => state.refreshInfo);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  if (info.mcpServers.length === 0) {
    return null;
  }
  const tokensOf = (name: string): number => info.context?.mcpServers.find((server) => server.name === name)?.tokens ?? 0;
  const toggle = async (server: string, enabled: boolean): Promise<void> => {
    setBusy(server);
    try {
      await sidecar('chat.toggleMcpServer', { chatId, server, enabled });
      setError(null);
      await refreshInfo(chatId);
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };
  return (
    <div className="mt-2">
      <div className="text-[11px] text-muted">MCP servers in this chat (each one's tools are re-sent with every message)</div>
      {info.mcpServers.map((server) => (
        <label key={server.name} className="flex items-center gap-2 font-mono text-[11px]" title={server.error ?? server.status}>
          <input type="checkbox" checked={server.status !== 'disabled'} disabled={busy !== null} onChange={(event) => void toggle(server.name, event.target.checked)} />
          <span className={`min-w-0 flex-1 truncate ${server.status === 'failed' ? 'text-bad' : server.status === 'disabled' ? 'text-muted' : ''}`}>{server.name}</span>
          <span>{server.status === 'disabled' ? 'off' : tokensOf(server.name) > 0 ? tokensOf(server.name).toLocaleString() : server.status}</span>
        </label>
      ))}
      {error && <div className="text-[11px] text-bad">{error}</div>}
    </div>
  );
}

/** What each message re-sends before the conversation, where it comes from, and the MCP servers that can be turned off for this chat. */
export function ContextCost({ chatId, info }: { chatId: string; info: ChatInfo | null }) {
  const [open, setOpen] = useState(false);
  const context = info?.context ?? null;
  if (!info || !context) {
    return null;
  }
  return (
    <div className="mt-2">
      <button type="button" aria-expanded={open} className="flex w-full items-baseline gap-2 text-left text-[12px]" title="System prompt, tool definitions, MCP, agents, memory and skills: sent again with every message" onClick={() => setOpen(!open)}>
        <span>{open ? '▾' : '▸'} Fixed cost per message</span>
        <span className="flex-1" />
        <span className="font-mono">~{fixedTokens(context).toLocaleString()} tokens</span>
      </button>
      {open && (
        <div className="mt-1 border-l border-line pl-2">
          {usedCategories(context).map((category) => (
            <div key={category.name} className="flex gap-2 font-mono text-[11px]">
              <span className="min-w-0 flex-1 truncate">{category.name}</span>
              <span>{category.tokens.toLocaleString()}</span>
            </div>
          ))}
          <Sources title="Biggest MCP servers" sources={context.mcpServers} />
          <Sources title="Biggest skills" sources={context.skills} />
          <Sources title="Biggest agents" sources={context.agents} />
          <Sources title="Memory files" sources={context.memoryFiles} />
          <McpServers chatId={chatId} info={info} />
        </div>
      )}
    </div>
  );
}
