import { getVersion } from '@tauri-apps/api/app';
import { openUrl } from '@tauri-apps/plugin-opener';
import { useEffect, useState } from 'react';
import { inDesktopShell } from '../../bridge/tauri.ts';
import about from './about.json';
import { MODEL_GROUPS } from './modelsLogic.ts';

/** Settings → About: what CuciCode is, what it does, what it is built with, and the running version. */
export function AboutSettings() {
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    if (inDesktopShell()) {
      void getVersion().then(setVersion).catch(() => setVersion(null));
    }
  }, []);

  return (
    <section className="min-w-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-4xl">
        <div className="flex items-baseline gap-3">
          <h2 className="text-base font-semibold">CuciCode</h2>
          {version && <span className="font-mono text-muted">v{version}</span>}
        </div>
        <p className="mb-3">{about.tagline}</p>
        <p className="mb-4 text-muted">{about.summary}</p>

        <h3 className="mb-2 font-semibold">What it does</h3>
        <ul className="mb-4 grid gap-2 sm:grid-cols-2">
          {about.capabilities.map((item) => (
            <li key={item.title} className="rounded border border-line p-3">
              <div className="font-semibold">{item.title}</div>
              <p className="text-muted">{item.text}</p>
            </li>
          ))}
        </ul>

        <h3 className="mb-2 font-semibold">Built with</h3>
        <table className="mb-4 w-full border-collapse">
          <tbody>
            {about.stack.map((row) => (
              <tr key={row.layer} className="border-b border-line">
                <th scope="row" className="w-48 py-1 pr-3 text-left font-normal text-muted">
                  {row.layer}
                </th>
                <td className="py-1">{row.technology}</td>
              </tr>
            ))}
          </tbody>
        </table>

        <h3 className="mb-2 font-semibold">Models</h3>
        <div className="mb-4 grid gap-2 sm:grid-cols-3">
          {MODEL_GROUPS.map((group) => (
            <section key={group.title} className="rounded border border-line p-3">
              <div className="font-semibold">{group.title}</div>
              <p className="mb-2 text-muted">{group.note}</p>
              <ul>
                {group.models.map((model) => (
                  <li key={model.name}>
                    {model.name}
                    {model.id && <span className="ml-2 font-mono text-[11px] text-muted">{model.id}</span>}
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>

        <div className="flex flex-wrap items-center gap-3 text-muted">
          <span>Created by {about.author}</span>
          <button type="button" className="text-accent hover:underline" onClick={() => void openUrl(about.repository).catch(() => undefined)}>
            Source code on GitHub
          </button>
        </div>
      </div>
    </section>
  );
}
