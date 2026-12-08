const CREDENTIAL_OVERRIDES = [
  'ANTHROPIC_API_KEY',
  'ANTHROPIC_AUTH_TOKEN',
  'CLAUDE_CODE_OAUTH_TOKEN',
] as const;

export const CLIENT_APP = 'cucicode/0.1.0';

const TEAM_AGENTS_KEEP_THEIR_VOICE = '^(?!nexttech-toolkit:|cucicode:|cucicode-extras:)';

/** Answer-style add-ons (caveman, ponytail) reach subagents through hooks; team agents write commits, PRs and structured output, so they are left out. */
const STYLE_BOUNDARY = {
  CAVEMAN_SUBAGENT_MATCHER: TEAM_AGENTS_KEEP_THEIR_VOICE,
  PONYTAIL_SUBAGENT_MATCHER: TEAM_AGENTS_KEEP_THEIR_VOICE,
};

/** Chats: caveman turns itself off in SDK sessions unless a default mode is set, so a caveman the user turned on would never apply. */
export const CHAT_STYLE_DEFAULTS: Record<string, string> = { ...STYLE_BOUNDARY, CAVEMAN_DEFAULT_MODE: 'caveman' };

/** Pipeline stages produce commits, PR text and structured results, which stay in plain prose. */
export const STAGE_STYLE_DEFAULTS: Record<string, string> = { ...STYLE_BOUNDARY, CAVEMAN_DEFAULT_MODE: 'off' };

/** The environment of an SDK session: `defaults` apply unless the user's environment sets them, `extra` always applies, credential overrides are removed. */
export function buildAgentEnv(source: NodeJS.ProcessEnv, extra: Record<string, string> = {}, defaults: Record<string, string> = {}): Record<string, string | undefined> {
  const env: Record<string, string | undefined> = { ...defaults, ...source, ...extra };
  for (const name of CREDENTIAL_OVERRIDES) {
    delete env[name];
  }
  env.CLAUDE_AGENT_SDK_CLIENT_APP = CLIENT_APP;
  return env;
}
