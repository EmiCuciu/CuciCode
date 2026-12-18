import { useEffect, useState, type ReactNode } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import { orchestrationApi, secretsApi } from '../../bridge/tauri.ts';
import type { Project } from '../../bridge/types.ts';
import { useNav } from '../../state/nav.ts';
import { MockupsCard } from './MockupsCard.tsx';
import { parseOptions, repoDetails, visibleSettings } from './orchestrationLogic.ts';
import { useOrchestration } from './orchestrationStore.ts';
import type { OrchestrationOverview, PluginSecret, PluginSetting, RepoState, SettingOption } from './types.ts';

const input = 'rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent';

function Card({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section className="mb-4 rounded border border-line p-3">
      <h3 className="font-semibold">{title}</h3>
      {note && <p className="mb-2 text-muted">{note}</p>}
      {children}
    </section>
  );
}

/** One keychain secret: its name, whether it is set, where to get it, and fields to save or remove it. */
export function SecretRow({ secret, stored, onChanged }: { secret: PluginSecret; stored: boolean; onChanged: () => void }) {
  const [value, setValue] = useState('');
  const [message, setMessage] = useState<string | null>(null);
  const save = async (): Promise<void> => {
    try {
      await secretsApi.set(secret.env, value.trim());
      setValue('');
      setMessage('Saved in the OS keychain.');
      onChanged();
    } catch (reason) {
      setMessage(String(reason));
    }
  };
  const remove = async (): Promise<void> => {
    try {
      await secretsApi.remove(secret.env);
      setMessage('Removed.');
      onChanged();
    } catch (reason) {
      setMessage(String(reason));
    }
  };
  return (
    <div className="border-t border-line py-2 first:border-t-0">
      <div className="flex items-center gap-2">
        <label htmlFor={`secret-${secret.env}`} className="font-medium">{secret.label}</label>
        <span className="font-mono text-[11px] text-muted">{secret.env}</span>
        <span className={`font-mono text-[11px] ${stored ? 'text-ok' : 'text-warn'}`}>{stored ? 'set' : 'not set'}</span>
        {secret.url && (
          <button type="button" className="text-[12px] text-accent hover:underline" onClick={() => void openUrl(secret.url ?? '')}>
            where to get it
          </button>
        )}
      </div>
      {secret.help && <p className="text-[12px] text-muted">{secret.help}</p>}
      <div className="mt-1 flex gap-2">
        <input
          id={`secret-${secret.env}`}
          type={secret.masked ? 'password' : 'text'}
          autoComplete="off"
          className={`${input} flex-1`}
          placeholder={stored ? 'Enter a new value to replace it' : 'Paste the value'}
          value={value}
          onChange={(event) => setValue(event.target.value)}
        />
        <button type="button" disabled={!value.trim()} className="rounded bg-accent/20 px-3 py-1 text-accent disabled:opacity-40" onClick={() => void save()}>
          Save
        </button>
        {stored && (
          <button type="button" className="rounded border border-line px-3 py-1 hover:bg-raised" onClick={() => void remove()}>
            Remove
          </button>
        )}
      </div>
      {message && <p className="text-[12px] text-muted">{message}</p>}
    </div>
  );
}

function SettingRow({ project, setting, value }: { project: Project; setting: PluginSetting; value: string | number | boolean }) {
  const setValue = useOrchestration((state) => state.setValue);
  const [options, setOptions] = useState<SettingOption[]>(() => setting.options.map((option) => ({ value: option, label: option })));
  const [problem, setProblem] = useState<string | null>(null);
  const script = setting.optionsScript;
  const scriptKey = script ? JSON.stringify(script) : null;
  useEffect(() => {
    if (!scriptKey) {
      return;
    }
    const { script: path, args } = JSON.parse(scriptKey) as { script: string; args: Record<string, string> };
    let cancelled = false;
    orchestrationApi
      .jsonScript(project.path, path, args)
      .then((result) => {
        if (!cancelled) {
          setOptions(parseOptions(result.data));
          setProblem(result.error);
        }
      })
      .catch((reason: unknown) => !cancelled && setProblem(String(reason)));
    return () => {
      cancelled = true;
    };
  }, [project.path, scriptKey]);
  const id = `setting-${setting.id}`;
  const change = (next: unknown): void => void setValue(project.id, setting.id, next);
  return (
    <div className="border-t border-line py-2 first:border-t-0">
      <div className="flex items-center gap-2">
        <label htmlFor={id} className="font-medium">{setting.label}</label>
        {setting.env && <span className="font-mono text-[11px] text-muted">${setting.env}</span>}
        {setting.context && <span className="font-mono text-[11px] text-accent" title="Also told to the project's agents">told to agents</span>}
      </div>
      {setting.help && <p className="text-[12px] text-muted">{setting.help}</p>}
      {setting.type === 'toggle' ? (
        <input id={id} type="checkbox" checked={value === true} onChange={(event) => change(event.target.checked)} />
      ) : setting.type === 'select' ? (
        <select id={id} className={`${input} mt-1 w-full`} value={String(value)} onChange={(event) => change(event.target.value)}>
          {script && <option value="">{setting.placeholder || 'Not chosen'}</option>}
          {String(value) !== '' && !options.some((option) => option.value === String(value)) && <option value={String(value)}>{String(value)}</option>}
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      ) : (
        <input
          id={id}
          type={setting.type === 'number' ? 'number' : 'text'}
          className={`${input} mt-1 w-full`}
          placeholder={setting.placeholder}
          defaultValue={String(value)}
          onBlur={(event) => change(setting.type === 'number' ? Number(event.target.value) : event.target.value)}
        />
      )}
      {problem && <p className="text-[12px] text-warn">{problem}</p>}
    </div>
  );
}

function RepoRow({ project, repo, onChanged }: { project: Project; repo: RepoState; onChanged: () => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const toggle = async (): Promise<void> => {
    try {
      await orchestrationApi.setRepo(project.path, repo.path, !repo.included);
      setProblem(null);
      onChanged();
    } catch (reason) {
      setProblem(String(reason));
    }
  };
  const status = !repo.git ? "no git: pipelines can't work here" : !repo.included ? 'removed from this project' : repo.onboarded ? 'onboarded' : 'not onboarded';
  const tone = !repo.git || !repo.included ? 'text-muted' : repo.onboarded ? 'text-ok' : 'text-warn';
  return (
    <div className={`flex items-start gap-3 border-t border-line py-2 first:border-t-0 ${repo.included ? '' : 'opacity-70'}`}>
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-baseline gap-2">
          <span className="font-mono font-medium">{repo.name}</span>
          <span className={`font-mono text-[11px] ${tone}`}>{status}</span>
          {repo.added && <span className="font-mono text-[11px] text-accent">added</span>}
        </div>
        <div className="font-mono text-[11px] break-all text-muted">{repo.path}</div>
        {repo.included &&
          repoDetails(repo).map((line) => (
            <div key={line} className="text-[12px] text-muted">
              {line}
            </div>
          ))}
        {problem && <div className="text-[12px] text-bad">{problem}</div>}
      </div>
      {repo.git && (
        <button type="button" className="shrink-0 rounded border border-line px-3 py-1 hover:bg-raised" aria-label={`${repo.included ? 'Remove' : 'Keep'} ${repo.name}`} onClick={() => void toggle()}>
          {repo.included ? '× Remove' : '+ Keep'}
        </button>
      )}
    </div>
  );
}

function ReposCard({ project, overview, onChanged }: { project: Project; overview: OrchestrationOverview; onChanged: () => void }) {
  const [problem, setProblem] = useState<string | null>(null);
  const add = async (): Promise<void> => {
    try {
      if (await orchestrationApi.addRepo(project.path)) {
        setProblem(null);
        onChanged();
      }
    } catch (reason) {
      setProblem(String(reason));
    }
  };
  const kept = overview.repos.filter((repo) => repo.git && repo.included).length;
  return (
    <Card
      title="Repos"
      note="The repos pipelines, scripts and the code map work in. A folder that is not a git repo stands for the repos inside it; remove the ones you don't need. Personal, kept in .claude/cucicode/settings.local.json."
    >
      <div className="mb-2 flex items-center gap-2">
        <span className="text-muted">{kept} of {overview.repos.length} in use</span>
        <span className="flex-1" />
        <button type="button" className="rounded border border-line px-3 py-1 hover:bg-raised" onClick={() => void add()}>
          + Add repo
        </button>
      </div>
      {overview.repos.length === 0 && <p className="text-warn">No folder or git repo found in this project.</p>}
      {overview.repos.map((repo) => (
        <RepoRow key={repo.path} project={project} repo={repo} onChanged={onChanged} />
      ))}
      {problem && <p className="mt-1 text-bad">{problem}</p>}
    </Card>
  );
}

function PluginSource({ overview, onChanged }: { overview: OrchestrationOverview | null; onChanged: () => void }) {
  const [message, setMessage] = useState<string | null>(null);
  const choose = async (): Promise<void> => {
    try {
      if (await orchestrationApi.chooseFolder()) {
        setMessage(null);
        onChanged();
      }
    } catch (reason) {
      setMessage(String(reason));
    }
  };
  const reset = async (): Promise<void> => {
    await orchestrationApi.clearFolder();
    onChanged();
  };
  return (
    <Card
      title="Team plugin"
      note="CuciCode runs the commands, pipelines, keys and settings of the enabled Claude Code plugin that ships orchestration.json. The plugin still works unchanged in a terminal; projects without one keep CuciCode's own story pipeline."
    >
      {overview ? (
        <div className="grid grid-cols-[8rem_1fr] gap-x-3 gap-y-1">
          <span className="text-muted">Plugin</span>
          <span>{overview.plugin.name} {overview.plugin.version ?? ''}</span>
          <span className="text-muted">Source</span>
          <span>{overview.plugin.source === 'installed' ? 'installed and enabled in Claude Code' : 'a local folder (for working on the plugin)'}</span>
          <span className="text-muted">Folder</span>
          <span className="font-mono text-[12px] break-all">{overview.plugin.path}</span>
        </div>
      ) : (
        <p>
          No enabled plugin ships orchestration.json. Install the team's marketplace and plugin in{' '}
          <button type="button" className="text-accent hover:underline" onClick={() => useNav.getState().go('toolkit')}>
            Toolkit → Plugins
          </button>{' '}
          (marketplace <span className="font-mono">nexttech</span>, plugin <span className="font-mono">nexttech-toolkit</span>), or choose a local plugin folder.
        </p>
      )}
      <div className="mt-2 flex gap-2">
        <button type="button" className="rounded border border-line px-3 py-1 hover:bg-raised" onClick={() => void choose()}>
          Use a local plugin folder…
        </button>
        {overview?.plugin.source === 'folder' && (
          <button type="button" className="rounded border border-line px-3 py-1 hover:bg-raised" onClick={() => void reset()}>
            Use the installed plugin
          </button>
        )}
      </div>
      {message && <p className="mt-1 text-bad">{message}</p>}
    </Card>
  );
}

/** Settings → Team plugin: where the plugin comes from, its keys (same for every project), the project's plugin settings, repos and mockups. */
export function TeamPluginSettings({ project }: { project: Project | null }) {
  const projectOverview = useOrchestration((state) => (project ? (state.projects[project.id]?.overview ?? null) : null));
  const load = useOrchestration((state) => state.load);
  const [globalOverview, setGlobalOverview] = useState<OrchestrationOverview | null>(null);
  const overview = projectOverview ?? globalOverview;
  const refresh = (): void => {
    if (project) {
      void load(project.id);
    } else {
      void orchestrationApi.view(null).then(setGlobalOverview);
    }
  };
  useEffect(refresh, [project?.id]);
  return (
    <div className="flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-3xl">
        <PluginSource overview={overview} onChanged={refresh} />
        {overview && overview.manifest.secrets.length > 0 && (
          <Card title="Keys" note="The same for every project. Stored in the OS keychain and passed only to the sessions and scripts CuciCode starts, as environment variables. Agents can read their own environment.">
            {overview.manifest.secrets.map((secret) => (
              <SecretRow key={secret.env} secret={secret} stored={overview.secretsSet.includes(secret.env)} onChanged={refresh} />
            ))}
            {overview.manifest.derived.map((derived) => (
              <p key={derived.env} className="mt-1 text-[12px] text-muted">
                <span className="font-mono">{derived.env}</span> is worked out from {derived.basic.join(' and ')}.
              </p>
            ))}
          </Card>
        )}
        {overview && project && overview.manifest.settings.length > 0 && (
          <Card title={`Settings for ${project.name}`} note="Personal, kept in .claude/cucicode/settings.local.json. They reach sessions and scripts started after the change.">
            {visibleSettings(overview).map((setting) => (
              <SettingRow key={setting.id} project={project} setting={setting} value={overview.values[setting.id] ?? setting.default} />
            ))}
          </Card>
        )}
        {overview && project && <ReposCard project={project} overview={overview} onChanged={refresh} />}
        {overview && project && <MockupsCard project={project} overview={overview} />}
        {!project && overview && <p className="text-muted">Select a project to change its plugin settings.</p>}
      </div>
    </div>
  );
}
