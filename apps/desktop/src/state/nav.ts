import { create } from 'zustand';

export type UsageTab = 'figures' | 'tips';

export type RailSection = 'projects' | 'graph' | 'stories' | 'activity' | 'toolkit' | 'usage' | 'concepts' | 'settings';

export const SETTINGS_TABS = ['claude', 'team', 'personal', 'workflow', 'memory', 'addons', 'app', 'about'] as const;
export type SettingsTab = (typeof SETTINGS_TABS)[number];
export const SETTINGS_TAB_LABEL: Record<SettingsTab, string> = {
  claude: 'Claude Code settings',
  team: 'Team plugin',
  personal: 'Personal projects',
  workflow: 'Workflow (CuciCode)',
  memory: 'Memory',
  addons: 'Add-ons',
  app: 'CuciCode app',
  about: 'About',
};

interface NavState {
  section: RailSection;
  creatingProject: boolean;
  usageTab: UsageTab;
  settingsTab: SettingsTab;
  go: (section: RailSection) => void;
  setUsageTab: (tab: UsageTab) => void;
  showUsageTips: () => void;
  openSettings: (tab: SettingsTab) => void;
  setCreatingProject: (value: boolean) => void;
}

const SECTIONS: readonly RailSection[] = ['projects', 'graph', 'activity', 'toolkit', 'usage', 'concepts', 'settings'];

/** Development aid: `VITE_START_SECTION=toolkit npm run dev` opens the app on that section. */
function initialSection(): RailSection {
  const requested = import.meta.env.VITE_START_SECTION as string | undefined;
  return SECTIONS.find((section) => section === requested) ?? 'projects';
}

/** Development aid: `VITE_START_SETTINGS_TAB=workflow npm run dev` opens Settings on that tab. */
function initialSettingsTab(): SettingsTab {
  const requested = import.meta.env.VITE_START_SETTINGS_TAB as string | undefined;
  return SETTINGS_TABS.find((tab) => tab === requested) ?? 'claude';
}

export const useNav = create<NavState>((set) => ({
  section: initialSection(),
  creatingProject: false,
  usageTab: 'figures',
  settingsTab: initialSettingsTab(),
  setUsageTab: (usageTab) => set({ usageTab }),
  showUsageTips: () => set({ section: 'usage', usageTab: 'tips' }),
  openSettings: (settingsTab) => set({ section: 'settings', settingsTab }),
  setCreatingProject: (creatingProject) => set({ creatingProject, section: 'projects' }),
  go: (section) => set(section === 'usage' ? { section, usageTab: 'figures' } : { section }),
}));
