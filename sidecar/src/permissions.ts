import { randomUUID } from 'node:crypto';
import type { CanUseTool, PermissionResult, PermissionUpdate } from '@anthropic-ai/claude-agent-sdk';
import type { MethodParams, TimelineEvent } from '@cucicode/protocol';

interface Pending {
  chatId: string;
  owner: string;
  input: Record<string, unknown>;
  suggestions: PermissionUpdate[] | undefined;
  resolve: (result: PermissionResult) => void;
}

export type ChatEmit = (chatId: string, event: TimelineEvent) => void;

export class PermissionBroker {
  private readonly pending = new Map<string, Pending>();

  constructor(private readonly emit: ChatEmit) {}

  /** Asks in `chatId`'s timeline; `owner` is what cancels the request when it ends (the chat, or a pipeline run). */
  canUseToolFor(chatId: string, owner: string = chatId): CanUseTool {
    return (toolName, input, options) =>
      this.request(chatId, owner, {
        toolName,
        input,
        suggestions: options.suggestions,
        title: options.title ?? null,
        description: options.description ?? options.decisionReason ?? null,
        signal: options.signal,
      });
  }

  /** Asks in `chatId`'s timeline whatever the chat's permission mode, with no way to remember the answer. */
  async ask(chatId: string, request: { toolName: string; input: Record<string, unknown>; title: string; description: string | null }, signal: AbortSignal): Promise<boolean> {
    const result = await this.request(chatId, chatId, { ...request, suggestions: undefined, signal });
    return result.behavior === 'allow';
  }

  private request(
    chatId: string,
    owner: string,
    request: { toolName: string; input: Record<string, unknown>; suggestions: PermissionUpdate[] | undefined; title: string | null; description: string | null; signal: AbortSignal },
  ): Promise<PermissionResult> {
    return new Promise<PermissionResult>((resolve) => {
      const requestId = randomUUID();
      const { toolName, input, suggestions } = request;
      this.pending.set(requestId, { chatId, owner, input, suggestions, resolve });
      request.signal.addEventListener(
        'abort',
        () => {
          if (this.pending.delete(requestId)) {
            this.emitResolved(chatId, requestId, 'cancelled');
            resolve({ behavior: 'deny', message: 'Permission request cancelled' });
          }
        },
        { once: true },
      );
      this.emit(chatId, {
        kind: 'permission_request',
        id: requestId,
        ts: Date.now(),
        category: 'permission',
        parentToolUseId: null,
        requestId,
        toolName,
        input,
        title: request.title,
        description: request.description,
        canRemember: (suggestions?.length ?? 0) > 0,
      });
    });
  }

  respond(params: MethodParams<'permission.respond'>): void {
    const entry = this.pending.get(params.requestId);
    if (!entry) {
      throw new Error(`no pending permission request ${params.requestId}`);
    }
    this.pending.delete(params.requestId);
    if (params.behavior === 'allow') {
      entry.resolve({
        behavior: 'allow',
        updatedInput: params.answers ? { ...entry.input, answers: params.answers } : entry.input,
        ...(params.remember && entry.suggestions ? { updatedPermissions: entry.suggestions } : {}),
      });
      this.emitResolved(entry.chatId, params.requestId, 'allowed');
    } else {
      entry.resolve({ behavior: 'deny', message: params.message ?? 'Denied by the user' });
      this.emitResolved(entry.chatId, params.requestId, 'denied');
    }
  }

  cancelChat(chatId: string): void {
    this.cancelOwner(chatId, 'Chat closed');
  }

  /** Denies every open request of an owner and marks its cards as cancelled. */
  cancelOwner(owner: string, message = 'Cancelled'): void {
    for (const [requestId, entry] of this.pending) {
      if (entry.owner === owner) {
        this.pending.delete(requestId);
        entry.resolve({ behavior: 'deny', message });
        this.emitResolved(entry.chatId, requestId, 'cancelled');
      }
    }
  }

  private emitResolved(chatId: string, requestId: string, outcome: 'allowed' | 'denied' | 'cancelled'): void {
    this.emit(chatId, {
      kind: 'permission_resolved',
      id: `${requestId}:resolved`,
      ts: Date.now(),
      category: 'permission',
      parentToolUseId: null,
      requestId,
      outcome,
    });
  }
}
