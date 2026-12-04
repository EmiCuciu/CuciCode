import { create } from 'zustand';

export type UsageTab = 'figures' | 'tips';

export type RailSection = 'projects' | 'activity' | 'toolkit' | 'usage' | 'concepts' | 'settings';

interface NavState {
  section: RailSection;
  creatingProject: boolean;
  usageTab: UsageTab;
  go: (section: RailSection) => void;
  setUsageTab: (tab: UsageTab) => void;
  showUsageTips: () => void;
  setCreatingProject: (value: boolean) => void;
}

const SECTIONS: readonly RailSection[] = ['projects', 'activity', 'toolkit', 'usage', 'concepts', 'settings'];

/** Development aid: `VITE_START_SECTION=toolkit npm run dev` opens the app on that section. */
function initialSection(): RailSection {
  const requested = import.meta.env.VITE_START_SECTION as string | undefined;
  return SECTIONS.find((section) => section === requested) ?? 'projects';
}

export const useNav = create<NavState>((set) => ({
  section: initialSection(),
  creatingProject: false,
  usageTab: 'figures',
  setUsageTab: (usageTab) => set({ usageTab }),
  showUsageTips: () => set({ section: 'usage', usageTab: 'tips' }),
  setCreatingProject: (creatingProject) => set({ creatingProject, section: 'projects' }),
  go: (section) => set(section === 'usage' ? { section, usageTab: 'figures' } : { section }),
}));
