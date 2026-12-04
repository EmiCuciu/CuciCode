import { createSdkMcpServer, tool, type McpSdkServerConfigWithInstance } from '@anthropic-ai/claude-agent-sdk';
import type { PipelineSummary } from '@cucicode/protocol';
import { z } from 'zod';

export const PIPELINE_SERVER = 'cucicode_pipelines';
export const RUN_PIPELINE_TOOL = `mcp__${PIPELINE_SERVER}__run_pipeline`;
export const PIPELINE_STATUS_TOOL = `mcp__${PIPELINE_SERVER}__pipeline_status`;
export const RESUME_PIPELINE_TOOL = `mcp__${PIPELINE_SERVER}__resume_pipeline`;
/** Tools the SDK lets through without its own prompt: run_pipeline and resume_pipeline ask the user themselves, pipeline_status never asks. */
export const PIPELINE_TOOLS = [RUN_PIPELINE_TOOL, PIPELINE_STATUS_TOOL, RESUME_PIPELINE_TOOL];

/** What the chat's pipeline tools do; each answers with text for the chat's agent. */
export interface PipelineToolHandlers {
  propose: (name: string, inputs: Record<string, string | boolean>, repo: string | null) => Promise<string>;
  status: (runId: string | null) => Promise<string>;
  resume: (instructions: string, runId: string | null, signal: AbortSignal) => Promise<string>;
}

const inputType = (type: PipelineSummary['inputs'][number]['type']): string => (type === 'component' ? 'a component id' : type === 'toggle' ? 'true/false' : 'text');

export function pipelineToolDescription(pipelines: PipelineSummary[]): string {
  const lines = pipelines.map((pipeline) => {
    const inputs = pipeline.inputs.map((input) => `${input.name}${input.required ? '' : '?'} (${inputType(input.type)}): ${input.label}`).join('; ');
    return `- ${pipeline.name}: ${pipeline.description || pipeline.title}${inputs ? ` Inputs: ${inputs}.` : ''}`;
  });
  return [
    "Propose one of the team plugin's pipelines for work bigger than a small direct change. It runs beside this chat in plain",
    'code, with its own specialist agents, and its outcome comes back to you. The user always decides whether it starts.',
    'Propose it when a request spans several components, needs a migration or design, or is a planned feature; a reported',
    'bug from a ticket; or shipping work done here. Make small changes directly instead.',
    '',
    'Pipelines:',
    ...(lines.length > 0 ? lines : ['- (none: the plugin declares no pipelines)']),
  ].join('\n');
}

export const PIPELINE_STATUS_DESCRIPTION = [
  "How a pipeline in this chat is doing: each stage's status, time and turns, what it waits for, and a failed stage's",
  'note and report. Use it when the user asks about a pipeline (its status, why it failed) instead of guessing.',
].join(' ');

export const RESUME_PIPELINE_DESCRIPTION = [
  "Go on with this chat's latest pipeline that failed, was stopped, or is paused on a failed stage: the stage it ended on",
  'runs again; finished stages are not repeated. Use it when the user asks to continue or retry, after fixing what made it',
  "fail. Pass the user's instructions (what to do differently) in their words: the next agent gets them once, inside its",
  'own earlier session when it ran before. The user is always asked first.',
].join(' ');

const abortSignalOf = (extra: unknown): AbortSignal => {
  const signal = (extra as { signal?: unknown } | null)?.signal;
  return signal instanceof AbortSignal ? signal : new AbortController().signal;
};

const text = (value: string, isError = false) => ({ content: [{ type: 'text' as const, text: value }], ...(isError ? { isError: true } : {}) });

/** The chat's pipeline tools, answered inside the current turn with no extra model call. */
export function pipelineServer(pipelines: PipelineSummary[], handlers: PipelineToolHandlers): McpSdkServerConfigWithInstance {
  return createSdkMcpServer({
    name: PIPELINE_SERVER,
    version: '1.0.0',
    tools: [
      tool(
        'run_pipeline',
        pipelineToolDescription(pipelines),
        {
          name: z.string().describe('The pipeline name'),
          inputs: z.record(z.string(), z.union([z.string(), z.boolean()])).describe("The pipeline's inputs by name"),
          repo: z.string().optional().describe('Only for onboarding: the absolute path of the one repo to onboard'),
        },
        async ({ name, inputs, repo }) => {
          try {
            return text(await handlers.propose(name, inputs, repo ?? null));
          } catch (error) {
            return text(`Not started: ${(error as Error).message}`, true);
          }
        },
      ),
      tool(
        'pipeline_status',
        PIPELINE_STATUS_DESCRIPTION,
        { run: z.string().optional().describe("A run id; omitted: this chat's latest run") },
        async ({ run }) => {
          try {
            return text(await handlers.status(run ?? null));
          } catch (error) {
            return text((error as Error).message, true);
          }
        },
      ),
      tool(
        'resume_pipeline',
        RESUME_PIPELINE_DESCRIPTION,
        {
          instructions: z.string().optional().describe('What the user wants done differently, for the next agent'),
          run: z.string().optional().describe("A run id; omitted: this chat's latest run that can go on"),
        },
        async ({ instructions, run }, extra) => {
          try {
            return text(await handlers.resume(instructions ?? '', run ?? null, abortSignalOf(extra)));
          } catch (error) {
            return text(`Not resumed: ${(error as Error).message}`, true);
          }
        },
      ),
    ],
  });
}
