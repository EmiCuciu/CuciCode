import { useEffect, useState } from 'react';
import { inDesktopShell, onSidecarEvent } from './bridge/tauri.ts';
import { ChatView } from './features/chat/ChatView.tsx';
import { Inspector } from './features/inspector/Inspector.tsx';
import { LeftRail, sectionPhase } from './features/layout/LeftRail.tsx';
import { TopBar } from './features/layout/TopBar.tsx';
import { SidePanel } from './features/layout/SidePanel.tsx';
import { useZoom } from './features/layout/useZoom.ts';
import { ProjectsSidebar } from './features/projects/ProjectsSidebar.tsx';
import { AppSettingsView } from './features/settings/AppSettingsView.tsx';
import { SettingsView } from './features/settings/SettingsView.tsx';
import { ToolkitView } from './features/toolkit/ToolkitView.tsx';
import { NewProjectWizard } from './features/projects/NewProjectWizard.tsx';
import { UsageScreen } from './features/usage/UsageScreen.tsx';
import { ConceptsView } from './features/learn/ConceptsView.tsx';
import { ActivityView } from './features/activity/ActivityView.tsx';
import { useActivity } from './features/activity/activityStore.ts';
import { UpdateBanner } from './features/updates/UpdateBanner.tsx';
import { useUpdates } from './features/updates/updateStore.ts';
import { WorkflowSettings } from './features/workflow/WorkflowSettings.tsx';
import { MemorySettings } from './features/memory/MemorySettings.tsx';
import { AddonsSettings } from './features/addons/AddonsSettings.tsx';
import { CommandForm } from './features/orchestration/CommandForm.tsx';
import { useOrchestration } from './features/orchestration/orchestrationStore.ts';
import { TeamPluginSettings } from './features/orchestration/TeamPluginSettings.tsx';
import { useWorkflow } from './features/workflow/workflowStore.ts';
import { useNav } from './state/nav.ts';
import { selectChat, useApp } from './state/store.ts';

type Theme = 'dark' | 'light';
const THEME_KEY = 'cucicode.theme';
const SETTINGS_TABS = ['claude', 'team', 'workflow', 'memory', 'addons', 'app'] as const;
type SettingsTab = (typeof SETTINGS_TABS)[number];
const SETTINGS_TAB_LABEL: Record<SettingsTab, string> = {
  claude: 'Claude Code settings',
  team: 'Team plugin',
  workflow: 'Workflow (CuciCode)',
  memory: 'Memory',
  addons: 'Add-ons',
  app: 'CuciCode app',
};

function storedTheme(): Theme {
  return localStorage.getItem(THEME_KEY) === 'light' ? 'light' : 'dark';
}

export function App() {
  const section = useNav((state) => state.section);
  const setSection = useNav((state) => state.go);
  const creatingProject = useNav((state) => state.creatingProject);
  const [theme, setTheme] = useState<Theme>(storedTheme);
  const activeId = useApp((state) => state.activeProjectId);
  const project = useApp((state) => state.projects.find((item) => item.id === state.activeProjectId) ?? null);
  const chat = useApp(selectChat(activeId));
  const error = useApp((state) => state.error);
  const dismissError = useApp((state) => state.dismissError);
  const desktop = inDesktopShell();
  const [settingsTab, setSettingsTab] = useState<SettingsTab>(import.meta.env.VITE_START_SETTINGS_TAB === 'workflow' ? 'workflow' : 'claude');
  const workflowError = useWorkflow((state) => state.error);
  const orchestrationError = useOrchestration((state) => state.error);

  useEffect(() => {
    if (desktop && activeId) {
      void useWorkflow.getState().load(activeId);
      void useOrchestration.getState().load(activeId);
    }
  }, [desktop, activeId]);

  useZoom(desktop);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem(THEME_KEY, theme);
  }, [theme]);

  useEffect(() => {
    if (!desktop) {
      return;
    }
    const { receive, loadProjects } = useApp.getState();
    void useActivity.getState().load();
    if (import.meta.env.PROD) {
      void useUpdates.getState().checkForUpdate();
    }
    const unlisten = onSidecarEvent(receive);
    void loadProjects();
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, [desktop]);

  return (
    <div className="flex h-full flex-col">
      <TopBar project={project} chat={chat} theme={theme} onToggleTheme={() => setTheme(theme === 'dark' ? 'light' : 'dark')} />
      <UpdateBanner />
      {!desktop && <div className="bg-warn/15 px-3 py-1 text-warn">Running in a browser without the desktop shell: start the app with "npm run dev" from the repository root.</div>}
      {workflowError && (
        <div className="flex items-center gap-3 bg-bad/15 px-3 py-1 text-bad">
          <span className="min-w-0 flex-1 truncate">{workflowError}</span>
          <button type="button" onClick={() => useWorkflow.getState().dismissError()}>
            dismiss
          </button>
        </div>
      )}
      {orchestrationError && (
        <div className="flex items-center gap-3 bg-bad/15 px-3 py-1 text-bad">
          <span className="min-w-0 flex-1 truncate">{orchestrationError}</span>
          <button type="button" onClick={() => useOrchestration.getState().dismissError()}>
            dismiss
          </button>
        </div>
      )}
      {error && (
        <div className="flex items-center gap-3 bg-bad/15 px-3 py-1 text-bad">
          <span className="min-w-0 flex-1 truncate">{error}</span>
          <button type="button" onClick={dismissError}>
            dismiss
          </button>
        </div>
      )}
      <div className="flex min-h-0 flex-1">
        <LeftRail active={section} onSelect={setSection} />
        {section === 'projects' && (
          <>
            <SidePanel id="projects" side="left" label="Projects">
              <ProjectsSidebar />
            </SidePanel>
            {creatingProject ? (
              <NewProjectWizard onClose={() => useNav.getState().setCreatingProject(false)} />
            ) : activeId ? (
              <>
                <ChatView projectId={activeId} />
                <SidePanel id="inspector" side="right" label="Inspector">
                  <Inspector projectId={activeId} />
                </SidePanel>
              </>
            ) : (
              <div className="flex flex-1 items-center justify-center text-muted">Add a folder with +, create a project with New, or select one.</div>
            )}
          </>
        )}
        {section === 'settings' && (
          <div className="flex min-w-0 flex-1 flex-col">
            <div className="flex gap-1 border-b border-line px-3 py-1">
              {SETTINGS_TABS.map((tab) => (
                <button key={tab} type="button" aria-current={settingsTab === tab} className={`rounded px-2 py-1 ${settingsTab === tab ? 'bg-raised text-fg' : 'text-muted hover:text-fg'}`} onClick={() => setSettingsTab(tab)}>
                  {SETTINGS_TAB_LABEL[tab]}
                </button>
              ))}
            </div>
            <div className="flex min-h-0 flex-1">{settingsTab === 'claude' && <SettingsView project={project} />}
              {settingsTab === 'team' && <TeamPluginSettings project={project} />}
              {settingsTab === 'workflow' && <WorkflowSettings project={project} />}
              {settingsTab === 'memory' && <MemorySettings project={project} />}
              {settingsTab === 'addons' && <AddonsSettings project={project} />}
              {settingsTab === 'app' && <AppSettingsView />}</div>
          </div>
        )}
        {section === 'toolkit' && <ToolkitView />}
        <CommandForm />
        {section === 'usage' && <UsageScreen />}
        {section === 'concepts' && <ConceptsView />}
        {section === 'activity' && <ActivityView />}
        {section !== 'projects' && section !== 'settings' && section !== 'toolkit' && section !== 'usage' && section !== 'concepts' && section !== 'activity' && (
          <div className="flex flex-1 items-center justify-center text-muted">This section arrives in Phase {sectionPhase(section)}.</div>
        )}
      </div>
    </div>
  );
}
