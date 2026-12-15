import { create } from 'zustand';
import { commands } from '../../bridge/bindings.ts';
import { chatListeners } from '../../state/store.ts';
import { splitSections, storyChatProject } from './storiesLogic.ts';

interface StoriesState {
  /** Each project's stories, one section per tab; the unpublished ones are also saved outside the repository. */
  sections: Record<string, string[]>;
  /** The projects whose saved tabs were read back, so saving cannot overwrite them before that. */
  restored: Record<string, boolean>;
  /** Each project's document as it was last published, which needs no saving. */
  published: Record<string, string | null>;
  setSections: (projectId: string, sections: string[]) => void;
  setDocument: (projectId: string, document: string) => void;
  restore: (projectId: string, projectPath: string) => Promise<void>;
  markPublished: (projectId: string, document: string | null) => void;
}

/** The Write Stories documents, which the user and the story chat's agent both edit. */
export const useStories = create<StoriesState>((set, get) => {
  const setDocument = (projectId: string, document: string): void => set((state) => ({ sections: { ...state.sections, [projectId]: splitSections(document) } }));
  chatListeners.add((chatId, event) => {
    const projectId = storyChatProject(chatId);
    if (projectId !== null && event.kind === 'story_draft') {
      setDocument(projectId, event.text);
    }
  });
  return {
    sections: {},
    restored: {},
    published: {},
    setSections: (projectId, sections) => set((state) => ({ sections: { ...state.sections, [projectId]: sections } })),
    setDocument,
    restore: async (projectId, projectPath) => {
      if (get().restored[projectId]) {
        return;
      }
      const saved = await commands.storiesSaved(projectPath);
      set((state) => ({
        sections: (state.sections[projectId] ?? []).length > 0 || saved.length === 0 ? state.sections : { ...state.sections, [projectId]: saved },
        restored: { ...state.restored, [projectId]: true },
      }));
    },
    markPublished: (projectId, document) => set((state) => ({ published: { ...state.published, [projectId]: document } })),
  };
});
