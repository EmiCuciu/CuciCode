import { z } from 'zod';
import { orchestrationContextSchema, runAnswerSchema } from './orchestration.ts';

export const PROTOCOL_VERSION = 1;

export const permissionModeSchema = z.enum([
  'default',
  'acceptEdits',
  'bypassPermissions',
  'plan',
  'dontAsk',
  'auto',
]);
export type PermissionMode = z.infer<typeof permissionModeSchema>;

export const effortSchema = z.enum(['low', 'medium', 'high', 'xhigh', 'max']);

/** Who runs a chat: Claude Code, or OpenCode with its free models (always in the Rust engine). */
export const providerSchema = z.enum(['claude', 'opencode']);
export type Effort = z.infer<typeof effortSchema>;

export const attachmentSchema = z.object({
  name: z.string(),
  mediaType: z.string(),
  dataBase64: z.string(),
});
export type Attachment = z.infer<typeof attachmentSchema>;

const chatRef = z.object({ chatId: z.string().min(1) });

/** A provider (`claude` or `opencode`) and one of its models; no model leaves the choice to the provider or the plugin. */
export const modelPickSchema = z.object({ provider: z.string().min(1), model: z.string().optional() });

export const methodSchemas = {
  ping: z.object({}),
  'chat.open': chatRef.extend({
    cwd: z.string().min(1),
    resume: z.string().optional(),
    forkSession: z.boolean().optional(),
    model: z.string().optional(),
    effort: effortSchema.optional(),
    permissionMode: permissionModeSchema.optional(),
    env: z.record(z.string(), z.string()).optional(),
    allowedTools: z.array(z.string()).optional(),
    maxTurns: z.number().int().positive().optional(),
    lean: z.boolean().optional(),
    orchestration: orchestrationContextSchema.optional(),
    provider: providerSchema.optional(),
    handoff: z.string().optional(),
    storyWriter: z.boolean().optional(),
    settings: z.record(z.string(), z.unknown()).optional(),
    /** The shell's HTTP MCP endpoint for the chat's pipeline tools, served by the Rust pipeline engine. */
    pipelineToolsUrl: z.string().optional(),
  }),
  'chat.send': chatRef.extend({
    text: z.string(),
    attachments: z.array(attachmentSchema).optional(),
    priority: z.enum(['now', 'next', 'later']).optional(),
    /** What the Rust pipeline engine has for the chat's model with this message: run outcomes and the run's brief. */
    pipelineContext: z.string().optional(),
  }),
  'chat.interrupt': chatRef,
  'chat.setModel': chatRef.extend({ model: z.string().optional() }),
  'chat.setPermissionMode': chatRef.extend({ mode: permissionModeSchema }),
  'chat.info': chatRef,
  'chat.setOutputStyle': chatRef.extend({ style: z.string().min(1) }),
  'chat.toggleMcpServer': chatRef.extend({ server: z.string().min(1), enabled: z.boolean() }),
  'chat.rewind': chatRef.extend({ messageId: z.string().min(1), dryRun: z.boolean() }),
  'chat.close': chatRef,
  'stories.setDraft': chatRef.extend({ text: z.string() }),
  'stories.problems': chatRef.extend({ text: z.string(), answer: z.string() }),
  'permission.respond': z.object({
    requestId: z.string().min(1),
    behavior: z.enum(['allow', 'deny']),
    remember: z.boolean().optional(),
    message: z.string().optional(),
    /** The user's answers to an AskUserQuestion request, keyed by question text. */
    answers: z.record(z.string(), z.string()).optional(),
  }),
  'sessions.list': z.object({ cwd: z.string().min(1), limit: z.number().int().positive().optional() }),
  'sessions.messages': z.object({ cwd: z.string().min(1), sessionId: z.string().min(1) }),
  'sessions.rename': z.object({ cwd: z.string().min(1), sessionId: z.string().min(1), title: z.string().min(1) }),
  'sessions.delete': z.object({ cwd: z.string().min(1), sessionId: z.string().min(1) }),
  'sessions.fork': z.object({ cwd: z.string().min(1), sessionId: z.string().min(1), upToMessageId: z.string().min(1).optional() }),
  'orchestration.catalog': z.object({ orchestration: orchestrationContextSchema }),
  'orchestration.script': z.object({
    orchestration: orchestrationContextSchema,
    script: z.string().min(1),
    cwd: z.string().min(1),
    args: z.record(z.string(), z.union([z.string(), z.boolean()])),
    json: z.boolean().optional(),
  }),
  'pipeline.list': z.object({ projectPath: z.string().min(1), orchestration: orchestrationContextSchema }),
  'pipeline.start': z.object({
    projectPath: z.string().min(1),
    chatId: z.string().min(1),
    pipeline: z.string().min(1),
    inputs: z.record(z.string(), z.union([z.string(), z.boolean()])),
    repo: z.string().optional(),
    orchestration: orchestrationContextSchema,
    model: modelPickSchema.optional(),
  }),
  'pipeline.answer': z.object({ projectPath: z.string().min(1), runId: z.string().min(1), answer: runAnswerSchema, orchestration: orchestrationContextSchema }),
  'pipeline.stop': z.object({ projectPath: z.string().min(1), runId: z.string().min(1), orchestration: orchestrationContextSchema }),
  'pipeline.dismiss': z.object({ projectPath: z.string().min(1), runId: z.string().min(1), orchestration: orchestrationContextSchema }),
  'pipeline.resume': z.object({
    projectPath: z.string().min(1),
    runId: z.string().min(1),
    instructions: z.string().optional(),
    orchestration: orchestrationContextSchema,
  }),
  'pipeline.proposalRespond': z.object({
    projectPath: z.string().min(1),
    orchestration: orchestrationContextSchema,
    proposalId: z.string().min(1),
    accept: z.boolean(),
    inputs: z.record(z.string(), z.union([z.string(), z.boolean()])).optional(),
    model: modelPickSchema.optional(),
  }),
} as const;

export type Method = keyof typeof methodSchemas;
export type MethodParams<M extends Method> = z.infer<(typeof methodSchemas)[M]>;

export const requestEnvelopeSchema = z.object({
  id: z.string().min(1),
  method: z.string().min(1),
  params: z.unknown().optional(),
});
export type RequestEnvelope = z.infer<typeof requestEnvelopeSchema>;

export function isMethod(name: string): name is Method {
  return Object.prototype.hasOwnProperty.call(methodSchemas, name);
}
