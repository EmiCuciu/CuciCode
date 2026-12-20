import {
  isMethod,
  methodSchemas,
  requestEnvelopeSchema,
  type Method,
  type MethodParams,
  type TimelineEvent,
} from '@cucicode/protocol';
import { ChatSession } from './chat.ts';
import { Orchestrator } from './orchestration/orchestrator.ts';
import type { PipelineToolHandlers } from './orchestration/pipelineTool.ts';
import { PermissionBroker } from './permissions.ts';
import { SAVED, STORY_BRIEF, type StoryToolHandlers } from './storyTool.ts';
import {
  deleteProjectSession,
  forkProjectSession,
  listProjectSessions,
  loadSessionEvents,
  renameProjectSession,
} from './sessions.ts';
import type { Emit } from './transport.ts';

const PROBLEMS_WAIT_MS = 5000;
const RUN_BRIEF_INTRO = "(This chat belongs to a pipeline run. Its current state and the reports of its finished stages follow; use them to answer about the run. When an answer depends on what the ticket asks for, read the ticket named in the run's inputs from the project's tracker first, with the tools you have for it, instead of relying on the reports alone.)";

type Handlers ={ [M in Method]: (params: MethodParams<M>) => unknown | Promise<unknown> };

export class Dispatcher {
  private readonly chats = new Map<string, ChatSession>();
  private readonly broker: PermissionBroker;
  private readonly orchestrator: Orchestrator;
  private readonly pendingContext = new Map<string, string[]>();
  private readonly drafts = new Map<string, string>();
  private readonly problemWaiters = new Map<string, (answer: string) => void>();
  private readonly runBriefs = new Map<string, { brief: () => string | null; last: string | null }>();
  private readonly handlers: Handlers;

  constructor(private readonly emit: Emit) {
    const chatEmit = (chatId: string, event: TimelineEvent): void => emit({ type: 'event', chatId, event });
    const log = (message: string): void => emit({ type: 'log', level: 'debug', message });
    this.broker = new PermissionBroker(chatEmit);
    this.orchestrator = new Orchestrator({
      emit: chatEmit,
      log,
      cancelApprovals: (owner) => this.broker.cancelOwner(owner, 'The pipeline run ended'),
      canUseTool: (chatId, label, owner) => {
        const ask = this.broker.canUseToolFor(chatId, owner);
        return (toolName, input, options) => ask(toolName, input, { ...options, title: `${label}: ${options.title ?? toolName}` });
      },
      addChatContext: (chatId, text) => this.pendingContext.set(chatId, [...(this.pendingContext.get(chatId) ?? []), text]),
      askUser: (chatId, request, signal) => this.broker.ask(chatId, request, signal),
    });
    this.handlers = {
      ping: () => 'pong',
      'chat.open': (params) => {
        this.chats.get(params.chatId)?.close();
        const orchestration = params.lean || params.pipelineToolsUrl !== undefined ? undefined : params.orchestration;
        const tools: PipelineToolHandlers | null = orchestration
          ? {
              propose: (name, inputs, repo) => this.orchestrator.propose(params.chatId, params.cwd, orchestration, name, inputs, repo),
              status: async (runId) => this.orchestrator.chatStatus(params.chatId, params.cwd, orchestration, runId),
              resume: (instructions, runId, signal) => this.orchestrator.chatResume(params.chatId, params.cwd, orchestration, instructions, runId, signal),
            }
          : null;
        if (orchestration) {
          this.runBriefs.set(params.chatId, { brief: () => this.orchestrator.chatBrief(params.chatId, params.cwd, orchestration), last: null });
        } else {
          this.runBriefs.delete(params.chatId);
        }
        const stories: StoryToolHandlers | null = params.storyWriter
          ? {
              read: () => this.drafts.get(params.chatId) ?? '',
              write: (text) => {
                this.drafts.set(params.chatId, text);
                const answer = new Promise<string>((resolve) => {
                  this.problemWaiters.get(params.chatId)?.(SAVED);
                  this.problemWaiters.set(params.chatId, resolve);
                  setTimeout(() => {
                    if (this.problemWaiters.get(params.chatId) === resolve) {
                      this.problemWaiters.delete(params.chatId);
                      resolve(SAVED);
                    }
                  }, PROBLEMS_WAIT_MS);
                });
                chatEmit(params.chatId, { kind: 'story_draft', id: `story:${Date.now()}`, ts: Date.now(), category: 'system', parentToolUseId: null, text });
                return answer;
              },
            }
          : null;
        if (params.storyWriter) {
          this.pendingContext.set(params.chatId, [STORY_BRIEF, ...(this.pendingContext.get(params.chatId) ?? [])]);
        }
        const session = new ChatSession(params, chatEmit, this.broker, log, tools, stories);
        this.chats.set(params.chatId, session);
        if (params.handoff) {
          this.pendingContext.set(params.chatId, [params.handoff, ...(this.pendingContext.get(params.chatId) ?? [])]);
        }
      },
      'chat.send': (params) => {
        if (params.text.trimStart().startsWith('/')) {
          this.chat(params.chatId).send(params, null);
          return;
        }
        const context = [
          ...(this.pendingContext.get(params.chatId) ?? []),
          ...[this.freshBrief(params.chatId), params.pipelineContext ?? null].filter((part): part is string => part !== null && part.length > 0),
        ];
        this.pendingContext.delete(params.chatId);
        this.chat(params.chatId).send(params, context.length > 0 ? context.join('\n\n') : null);
      },
      'chat.interrupt': (params) => this.chat(params.chatId).interrupt(),
      'chat.setModel': (params) => this.chat(params.chatId).setModel(params.model),
      'chat.setPermissionMode': (params) => this.chat(params.chatId).setPermissionMode(params.mode),
      'chat.info': (params) => this.chat(params.chatId).info(),
      'chat.setOutputStyle': (params) => this.chat(params.chatId).setOutputStyle(params.style),
      'chat.toggleMcpServer': (params) => this.chat(params.chatId).toggleMcpServer(params.server, params.enabled),
      'chat.rewind': (params) => this.chat(params.chatId).rewind(params.messageId, params.dryRun),
      'chat.close': (params) => {
        this.chats.get(params.chatId)?.close();
        this.chats.delete(params.chatId);
        this.runBriefs.delete(params.chatId);
        this.orchestrator.cancelChat(params.chatId);
      },
      'stories.setDraft': (params) => {
        this.drafts.set(params.chatId, params.text);
      },
      'stories.problems': (params) => {
        const waiter = this.problemWaiters.get(params.chatId);
        if (waiter && this.drafts.get(params.chatId) === params.text) {
          this.problemWaiters.delete(params.chatId);
          waiter(params.answer);
        }
      },
      'permission.respond': (params) => this.broker.respond(params),
      'sessions.list': async (params) => (await listProjectSessions(params)).filter((session) => !this.orchestrator.isStageSession(session.sessionId)),
      'sessions.messages': loadSessionEvents,
      'sessions.rename': renameProjectSession,
      'sessions.delete': deleteProjectSession,
      'sessions.fork': forkProjectSession,
      'orchestration.catalog': (params) => this.orchestrator.catalog(params.orchestration),
      'orchestration.script': (params) => this.orchestrator.script(params),
      'pipeline.list': (params) => this.orchestrator.list(params.projectPath, params.orchestration),
      'pipeline.start': (params) => this.orchestrator.start(params),
      'pipeline.answer': (params) => this.orchestrator.answer(params),
      'pipeline.stop': (params) => this.orchestrator.stop(params),
      'pipeline.dismiss': (params) => this.orchestrator.dismiss(params),
      'pipeline.resume': (params) => this.orchestrator.resume(params),
      'pipeline.proposalRespond': (params) => this.orchestrator.respondProposal(params),
    };
  }

  async handleLine(line: string): Promise<void> {
    let id = 'unknown';
    try {
      const envelope = requestEnvelopeSchema.parse(JSON.parse(line));
      id = envelope.id;
      if (!isMethod(envelope.method)) {
        throw new Error(`unknown method ${envelope.method}`);
      }
      const result = await this.invoke(envelope.method, envelope.params ?? {});
      this.emit({ type: 'response', id, ok: true, result: result ?? null });
    } catch (error) {
      this.emit({ type: 'response', id, ok: false, error: error instanceof Error ? error.message : String(error) });
    }
  }

  closeAll(): void {
    for (const chat of this.chats.values()) {
      chat.close();
    }
    this.chats.clear();
  }

  private invoke<M extends Method>(method: M, rawParams: unknown): unknown {
    const params = methodSchemas[method].parse(rawParams) as MethodParams<M>;
    return this.handlers[method](params);
  }

  private chat(chatId: string): ChatSession {
    const chat = this.chats.get(chatId);
    if (!chat) {
      throw new Error(`chat ${chatId} is not open`);
    }
    return chat;
  }

  private freshBrief(chatId: string): string | null {
    const source = this.runBriefs.get(chatId);
    const brief = source?.brief() ?? null;
    if (!source || brief === null || brief === source.last) {
      return null;
    }
    source.last = brief;
    return `${RUN_BRIEF_INTRO}\n${brief}`;
  }
}
