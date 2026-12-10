import { create } from 'zustand';

interface ThreadFocusState {
  toolUseId: string | null;
  focus: (toolUseId: string) => void;
  clear: () => void;
}

/** The subagent thread the Inspector asked the chat to open and scroll to, named by the tool call that started it. */
export const useThreadFocus = create<ThreadFocusState>((set) => ({
  toolUseId: null,
  focus: (toolUseId) => set({ toolUseId }),
  clear: () => set({ toolUseId: null }),
}));
