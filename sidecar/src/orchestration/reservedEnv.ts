const RESERVED_NAMES = new Set(['PATH', 'HOME', 'USERPROFILE', 'APPDATA', 'LOCALAPPDATA', 'SHELL', 'COMSPEC', 'SYSTEMROOT', 'TEMP', 'TMP']);
const RESERVED_PREFIXES = ['ANTHROPIC_', 'CLAUDE_', 'NODE_', 'ELECTRON_', 'CUCICODE_'];
const PATH_ALLOWED = new Set(['PATH']);

/** A variable a plugin context may not set: billing switches, runtime variables and CuciCode's private secrets. */
export function reservedEnv(name: string): boolean {
  const upper = name.toUpperCase();
  return RESERVED_NAMES.has(upper) || RESERVED_PREFIXES.some((prefix) => upper.startsWith(prefix));
}

/** The plugin context's variables without reserved names; PATH stays, because the core puts its python3 shim there. */
export function allowedPluginEnv(env: Record<string, string>): Record<string, string> {
  return Object.fromEntries(Object.entries(env).filter(([name]) => PATH_ALLOWED.has(name.toUpperCase()) || !reservedEnv(name)));
}
