/** The models CuciCode can use, grouped by where they come from, as shown in Settings → About. */

export interface ModelEntry {
  name: string;
  id: string | null;
}

export interface ModelGroup {
  title: string;
  note: string;
  models: readonly ModelEntry[];
}

export const MODEL_GROUPS: readonly ModelGroup[] = [
  {
    title: 'Claude (Claude Code subscription)',
    note: 'Run through Claude Code with your Claude subscription.',
    models: [
      { name: 'Claude Opus 5.5', id: 'claude-opus-5-5' },
      { name: 'Claude Sonnet 5.5', id: 'claude-sonnet-5-5' },
      { name: 'Claude Haiku 5.5', id: 'claude-haiku-5-5' },
      { name: 'Claude Fable 5.2', id: 'claude-fable-5-2' },
    ],
  },
  {
    title: 'OpenCode · free',
    note: 'The free models OpenCode offers. They change often, so the chat model picker lists them live.',
    models: [{ name: 'Big Pickle', id: null }],
  },
  {
    title: 'NVIDIA NIM',
    note: 'Needs an NVIDIA API key, set in Settings → CuciCode app. These run through OpenCode chats: pick the NVIDIA NIM provider in the OpenCode model picker.',
    models: [
      { name: 'Nemotron 3 Ultra', id: 'nvidia/nemotron-3-ultra-550b-a55b' },
      { name: 'Nemotron 3.5 Super VL', id: 'nvidia/nemotron-3.5-super-vl-120b-a12b' },
      { name: 'Nemotron 3.5 Lightning', id: 'nvidia/nemotron-3.5-lightning-30b-a3b' },
      { name: 'Kimi K3.1 Pro', id: 'moonshotai/kimi-k3.1-pro' },
      { name: 'Mistral Large 4', id: 'mistralai/mistral-large-4-1t-a52b' },
      { name: 'MiniMax M3.1 Flash', id: 'minimaxai/minimax-m3.1-flash' },
      { name: 'GLM 5.3 Flash', id: 'z-ai/glm-5.3-flash' },
    ],
  },
];
