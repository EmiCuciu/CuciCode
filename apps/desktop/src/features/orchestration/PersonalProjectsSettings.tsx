import { useEffect, useState } from 'react';
import { orchestrationApi } from '../../bridge/tauri.ts';
import type { Project } from '../../bridge/types.ts';
import { useOrchestration } from './orchestrationStore.ts';
import { TeamPluginSettings } from './TeamPluginSettings.tsx';
import { PERSONAL_PLUGIN } from './orchestrationLogic.ts';

/** Settings → Personal projects: turns the GitHub workflow of cucicode-extras on for a project, then shows its settings. */
export function PersonalProjectsSettings({ project }: { project: Project | null }) {
  const [on, setOn] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const load = useOrchestration((state) => state.load);
  const pluginName = useOrchestration((state) => (project ? (state.projects[project.id]?.overview?.plugin.name ?? null) : null));
  useEffect(() => {
    setMessage(null);
    if (project) {
      void orchestrationApi.personal(project.path).then(setOn, (reason) => setMessage(String(reason)));
    }
  }, [project?.id]);
  const toggle = async (next: boolean): Promise<void> => {
    if (!project) {
      return;
    }
    try {
      await orchestrationApi.setPersonal(project.path, next);
      setOn(next);
      await load(project.id);
    } catch (reason) {
      setMessage(String(reason));
    }
  };
  return (
    <div className="flex min-w-0 flex-1 flex-col overflow-y-auto">
      <div className="mx-auto w-full max-w-3xl px-4 pt-4">
        <section className="rounded border border-line p-3">
          <h3 className="font-semibold">Personal projects (GitHub)</h3>
          <p className="mb-2 text-muted">
            For your own projects, without the team's Bitbucket and tracker: pipelines branch, implement, test, review, commit and open a GitHub pull request, and GitHub Issues are the tickets. It uses the <span className="font-mono">gh</span> CLI and its login, so it needs no keys here: run <span className="font-mono">gh auth login</span> once. When on, it replaces the team plugin in this project only.
          </p>
          {project ? (
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={on} onChange={(event) => void toggle(event.target.checked)} />
              Use the GitHub workflow in {project.name}
            </label>
          ) : (
            <p className="text-muted">Select a project to turn the GitHub workflow on for it.</p>
          )}
          {on && pluginName !== null && pluginName !== PERSONAL_PLUGIN && <p className="mt-1 text-warn">A local plugin folder is chosen in Team plugin, so it still drives this project.</p>}
          {on && pluginName === null && <p className="mt-1 text-warn">The cucicode-extras plugin is not enabled in this project. Install or enable it in Add-ons.</p>}
          {message && <p className="mt-1 text-bad">{message}</p>}
        </section>
      </div>
      {on && pluginName === PERSONAL_PLUGIN && <TeamPluginSettings project={project} />}
    </div>
  );
}
