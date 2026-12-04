import { useEffect, useState } from 'react';
import { pluginApi, type CliScope } from '../../bridge/tauri.ts';
import type { PluginInfo, Project } from '../../bridge/types.ts';
import { useToolkit } from '../toolkit/toolkitStore.ts';
import { addonState, CATALOG, pinnedSource, pluginId, profileSteps, toggleSteps, type Addon, type AddonStep } from './addonsLogic.ts';

const NO_PLUGINS: PluginInfo[] = [];
const STATE_LABEL = { missing: 'not installed', off: 'installed, off', on: 'on' } as const;
const button = 'rounded border border-line px-2 py-0.5 text-[12px] hover:bg-raised disabled:opacity-40';

function InstallConfirm({ addon, onConfirm, onCancel }: { addon: Addon; onConfirm: () => void; onCancel: () => void }) {
  return (
    <div className="mt-2 rounded border border-warn/60 bg-warn/10 p-2 text-[12px]">
      <p className="font-semibold text-warn">This installs code written by someone else.</p>
      <p className="mt-1">
        Source: <span className="font-mono">github.com/{addon.repo}</span> at commit <span className="font-mono">{addon.commit.slice(0, 12)}</span> (version {addon.version}), the one CuciCode was checked against.
      </p>
      <p className="mt-1">What runs: {addon.hooks}</p>
      <p className="mt-1">It is installed for your user and left off; you turn it on here when you want it.</p>
      <div className="mt-2 flex gap-2">
        <button type="button" className="rounded bg-warn/20 px-2 py-0.5 text-warn hover:bg-warn/30" onClick={onConfirm}>
          Install {addon.title}
        </button>
        <button type="button" className={button} onClick={onCancel}>
          Cancel
        </button>
      </div>
    </div>
  );
}

/** Settings → Add-ons: a short, reviewed list of third-party plugins, installed pinned on request, off until turned on, with one answer style at a time. */
export function AddonsSettings({ project }: { project: Project | null }) {
  const projectPath = project?.path ?? null;
  const plugins = useToolkit((state) => state.scan?.plugins ?? NO_PLUGINS);
  const load = useToolkit((state) => state.load);
  const [scope, setScope] = useState<CliScope>('user');
  const [busy, setBusy] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  useEffect(() => {
    void load(projectPath);
  }, [load, projectPath]);

  useEffect(() => {
    setScope('user');
  }, [projectPath]);

  const run = async (label: string, work: () => Promise<void>, done: string): Promise<void> => {
    setBusy(label);
    setMessage(null);
    try {
      await work();
      setMessage({ ok: true, text: done });
    } catch (reason) {
      setMessage({ ok: false, text: String(reason) });
    } finally {
      setBusy(null);
      setConfirming(null);
      await load(projectPath);
    }
  };
  const apply = async (steps: AddonStep[]): Promise<void> => {
    for (const step of steps) {
      await pluginApi.act(step.action, step.plugin, step.scope, projectPath);
    }
  };
  const install = (addon: Addon): Promise<void> =>
    run(
      `install ${addon.id}`,
      async () => {
        await pluginApi.addMarketplace(pinnedSource(addon), 'user', projectPath);
        await pluginApi.act('install', pluginId(addon), 'user', projectPath);
        await pluginApi.act('disable', pluginId(addon), 'user', projectPath);
      },
      `${addon.title} is installed and off. Turn it on when you want it; new sessions pick it up.`,
    );

  const where = scope === 'local' ? 'in this project, for you' : 'in all your projects';
  return (
    <section className="min-w-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-4xl">
        <h2 className="text-base font-semibold">Add-ons</h2>
        <p className="mb-3 text-muted">A few third-party plugins that make Claude cheaper or easier to read. Nothing is installed until you ask, and everything starts off. Only one answer style (caveman or i-have-adhd) is on at a time; for both in one, pick ADHD Caveman in the chat's style menu. Switches default to all your projects, so pipeline stages, which load only project settings, are not affected.</p>
        <div className="mb-3 flex flex-wrap items-center gap-2">
          <span>Turn on and off</span>
          <select aria-label="Where switches apply" className="rounded border border-line bg-bg px-2 py-1" value={scope} onChange={(event) => setScope(event.target.value as CliScope)}>
            {projectPath && <option value="local">in this project, for me</option>}
            <option value="user">in all my projects</option>
          </select>
        </div>
        {message && <div className={`mb-3 ${message.ok ? 'text-ok' : 'text-bad'}`}>{message.text}</div>}

        <section className="mb-4 rounded border border-line p-3">
          <h3 className="font-semibold">Profiles</h3>
          <div className="mt-2 flex flex-wrap gap-2">
            {CATALOG.profiles.map((profile) => {
              const plan = profileSteps(CATALOG, profile, scope, plugins);
              return (
                <button
                  key={profile.id}
                  type="button"
                  disabled={busy !== null || plan.steps.length === 0}
                  title={plan.missing.length > 0 ? `Install first: ${plan.missing.map((addon) => addon.title).join(', ')}` : profile.summary}
                  className={button}
                  onClick={() => void run(`profile ${profile.id}`, () => apply(plan.steps), `${profile.title} applied ${where}.${plan.missing.length > 0 ? ` Not installed, so left out: ${plan.missing.map((addon) => addon.title).join(', ')}.` : ''}`)}
                >
                  {profile.title}
                  <span className="ml-2 text-muted">{profile.summary}</span>
                </button>
              );
            })}
          </div>
        </section>

        <ul className="flex flex-col gap-3">
          {CATALOG.addons.map((addon) => {
            const state = addonState(addon, plugins);
            return (
              <li key={addon.id} className="rounded border border-line p-3">
                <div className="flex flex-wrap items-baseline gap-2">
                  <h3 className="font-semibold">{addon.title}</h3>
                  <span className="text-[11px] text-muted">{addon.group === 'style' ? 'answer style' : 'coding'}</span>
                  <span className="font-mono text-[11px] text-muted">
                    {addon.repo} · {addon.version}
                  </span>
                  <span className="flex-1" />
                  <span className={`text-[12px] ${state === 'on' ? 'text-ok' : 'text-muted'}`}>{STATE_LABEL[state]}</span>
                </div>
                <p className="mt-1">{addon.summary}</p>
                <p className="mt-1 text-[12px] text-muted">{addon.advice}</p>
                <div className="mt-2 flex flex-wrap gap-2">
                  {state === 'missing' && (
                    <button type="button" disabled={busy !== null} className={button} onClick={() => setConfirming(addon.id)}>
                      Install…
                    </button>
                  )}
                  {state !== 'missing' && (
                    <button
                      type="button"
                      disabled={busy !== null}
                      className={button}
                      onClick={() => void run(`toggle ${addon.id}`, () => apply(toggleSteps(CATALOG, addon, state !== 'on', scope, plugins)), `${addon.title} turned ${state === 'on' ? 'off' : 'on'} ${where}. New sessions pick it up.`)}
                    >
                      {state === 'on' ? 'Turn off' : 'Turn on'}
                    </button>
                  )}
                  {state !== 'missing' && (
                    <button type="button" disabled={busy !== null} className={button} onClick={() => void run(`uninstall ${addon.id}`, () => pluginApi.act('uninstall', pluginId(addon), 'user', projectPath).then(() => undefined), `${addon.title} uninstalled.`)}>
                      Uninstall
                    </button>
                  )}
                  {busy?.endsWith(addon.id) && <span className="text-[12px] text-muted">working…</span>}
                </div>
                {confirming === addon.id && <InstallConfirm addon={addon} onConfirm={() => void install(addon)} onCancel={() => setConfirming(null)} />}
              </li>
            );
          })}
        </ul>
      </div>
    </section>
  );
}
