import { createSdkMcpServer, tool, type McpSdkServerConfigWithInstance } from '@anthropic-ai/claude-agent-sdk';
import type { PipelineSummary } from '@cucicode/protocol';
import { z } from 'zod';

export const PIPELINE_SERVER = 'cucicode_pipelines';
export const RUN_PIPELINE_TOOL = `mcp__${PIPELINE_SERVER}__run_pipeline`;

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

/** The chat's run_pipeline tool: it proposes inside the current turn, with no extra model call. */
export function pipelineServer(
  pipelines: PipelineSummary[],
  propose: (name: string, inputs: Record<string, string | boolean>, repo: string | null) => Promise<string>,
): McpSdkServerConfigWithInstance {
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
            return { content: [{ type: 'text', text: await propose(name, inputs, repo ?? null) }] };
          } catch (error) {
            return { content: [{ type: 'text', text: `Not started: ${(error as Error).message}` }], isError: true };
          }
        },
      ),
    ],
  });
}
