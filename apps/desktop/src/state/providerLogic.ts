/** Who runs a chat: Claude Code on the Claude subscription, or OpenCode with its free models. */
export type ChatProvider = 'claude' | 'opencode';

/** The section of the project's personal CuciCode settings that remembers the provider. */
export const CHAT_PROVIDER_SECTION = 'chatProvider';

/** The providers the composer offers, in order. */
export const PROVIDERS: ReadonlyArray<{ id: ChatProvider; label: string; hint: string }> = [
  { id: 'claude', label: 'Claude', hint: 'Claude Code on your Claude subscription' },
  { id: 'opencode', label: 'OpenCode · free', hint: "OpenCode with its free models; your project's rules and Claude skills still apply" },
];

/** What a project remembers: the provider of its new chats and the OpenCode model picked last. */
export interface ProviderChoice {
  provider: ChatProvider;
  model: string | undefined;
}

const isProvider = (value: unknown): value is ChatProvider => value === 'claude' || value === 'opencode';

/** Reads the choice from the personal settings document; anything missing or unknown means Claude. */
export function readProviderChoice(local: Record<string, unknown>): ProviderChoice {
  const section = local[CHAT_PROVIDER_SECTION];
  const fields = typeof section === 'object' && section !== null ? (section as Record<string, unknown>) : {};
  const model = typeof fields.model === 'string' && fields.model.length > 0 ? fields.model : undefined;
  return { provider: isProvider(fields.provider) ? fields.provider : 'claude', model };
}

/** Whether the project has chosen a provider for its chats, rather than leaving it to the app's default. */
export function hasProviderChoice(local: Record<string, unknown>): boolean {
  const section = local[CHAT_PROVIDER_SECTION];
  return typeof section === 'object' && section !== null && isProvider((section as Record<string, unknown>).provider);
}

/** The choice the app's default chat model (`chatDefault` in the user settings) stands for, when it is an OpenCode one. */
export function chatDefaultChoice(user: Record<string, unknown>): ProviderChoice | null {
  const fields = typeof user.chatDefault === 'object' && user.chatDefault !== null ? (user.chatDefault as Record<string, unknown>) : {};
  if (fields.provider !== 'opencode') {
    return null;
  }
  return { provider: 'opencode', model: typeof fields.model === 'string' && fields.model.length > 0 ? fields.model : undefined };
}

/** The value stored under {@link CHAT_PROVIDER_SECTION}. */
export function providerChoiceValue(choice: ProviderChoice): Record<string, string> {
  return choice.model === undefined ? { provider: choice.provider } : { provider: choice.provider, model: choice.model };
}

/** The models a chat keeps while switching provider: the model in use and the one put aside for the other provider. */
export interface ProviderModels {
  model: string | undefined;
  asideModel: string | undefined;
}

/** Swaps the model in use with the one kept for the other provider. */
export function swapModels(current: ProviderModels): ProviderModels {
  return { model: current.asideModel, asideModel: current.model };
}

/** The name the person addresses in a chat of `provider`. */
export function assistantName(provider: ChatProvider): string {
  return provider === 'opencode' ? 'OpenCode' : 'Claude';
}

/** What the chat's status line says: waiting for the person, working, starting the session, or nothing. */
export function runIndicator(runState: 'idle' | 'running' | 'requires_action', status: string | null, opening: boolean, provider: ChatProvider): { label: string; waiting: boolean } | null {
  if (runState === 'requires_action') {
    return { label: 'Waiting for you', waiting: true };
  }
  if (runState === 'running') {
    return { label: `${status ?? 'Working'}…`, waiting: false };
  }
  return opening ? { label: `Starting ${assistantName(provider)}…`, waiting: false } : null;
}

export const OPENCODE_SESSION_PREFIX = 'ses_';

export function sessionProvider(sessionId: string): ChatProvider {
  return sessionId.startsWith(OPENCODE_SESSION_PREFIX) ? 'opencode' : 'claude';
}
