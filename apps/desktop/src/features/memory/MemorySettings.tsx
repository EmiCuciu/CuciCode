import { useCallback, useEffect, useMemo, useState } from 'react';
import { memoryApi } from '../../bridge/tauri.ts';
import type { Project } from '../../bridge/types.ts';
import { filesOf, GROUP_NOTE, GROUP_ORDER, GROUP_TITLE, LOADING_LABEL, memoryName, sessionTokens, type MemoryFile, type MemoryOverview } from './memoryLogic.ts';

function Editor({ file, onSave, onDelete }: { file: MemoryFile; onSave: (text: string) => Promise<void>; onDelete: (() => Promise<void>) | null }) {
  const [text, setText] = useState(file.text);
  const [confirming, setConfirming] = useState(false);
  const changed = text !== file.text;
  return (
    <div className="mt-2">
      <textarea
        aria-label={`Contents of ${file.label}`}
        rows={Math.min(24, Math.max(6, file.text.split('\n').length + 1))}
        readOnly={!file.editable}
        className="w-full rounded border border-line bg-bg p-2 font-mono text-[12px] outline-none focus:border-accent"
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <div className="mt-1 flex flex-wrap items-center gap-2">
        {file.editable ? (
          <>
            <button type="button" disabled={!changed} className="rounded bg-accent/20 px-2 py-0.5 text-accent hover:bg-accent/30 disabled:opacity-40" onClick={() => void onSave(text)}>
              Save
            </button>
            <button type="button" disabled={!changed} className="rounded border border-line px-2 py-0.5 hover:bg-raised disabled:opacity-40" onClick={() => setText(file.text)}>
              Discard changes
            </button>
          </>
        ) : (
          <span className="text-[12px] text-muted">Set by your organization; read-only.</span>
        )}
        <span className="flex-1" />
        {onDelete &&
          (confirming ? (
            <>
              <span className="text-[12px] text-bad">Delete this memory permanently?</span>
              <button type="button" className="rounded border border-bad/60 px-2 py-0.5 text-bad hover:bg-bad/10" onClick={() => void onDelete()}>
                Delete
              </button>
              <button type="button" className="rounded border border-line px-2 py-0.5 hover:bg-raised" onClick={() => setConfirming(false)}>
                Keep
              </button>
            </>
          ) : (
            <button type="button" className="text-[12px] text-muted hover:text-bad" onClick={() => setConfirming(true)}>
              Delete…
            </button>
          ))}
      </div>
    </div>
  );
}

function NewMemory({ onCreate }: { onCreate: (name: string, text: string) => Promise<void> }) {
  const [title, setTitle] = useState('');
  const [text, setText] = useState('');
  const name = memoryName(title);
  return (
    <form
      className="mt-2 rounded border border-line p-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (name && text.trim()) {
          void onCreate(name, text).then(() => {
            setTitle('');
            setText('');
          });
        }
      }}
    >
      <input value={title} aria-label="Memory name" placeholder="Name, for example testing-notes" className="w-full rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent" onChange={(event) => setTitle(event.target.value)} />
      <textarea value={text} rows={3} aria-label="What to remember" placeholder="What Claude should remember about this project" className="mt-1 w-full rounded border border-line bg-bg p-2 outline-none focus:border-accent" onChange={(event) => setText(event.target.value)} />
      <div className="flex items-center gap-2">
        <button type="submit" disabled={!name || !text.trim()} className="rounded bg-accent/20 px-2 py-0.5 text-accent hover:bg-accent/30 disabled:opacity-40">
          Add memory
        </button>
        {title && <span className="font-mono text-[11px] text-muted">{name ? `${name}.md, listed in MEMORY.md` : 'use letters or digits in the name'}</span>}
      </div>
    </form>
  );
}

/** Settings → Memory: Claude Code's own memory for the project, the CLAUDE.md files and rules, and what each costs per session. */
export function MemorySettings({ project }: { project: Project | null }) {
  const projectPath = project?.path ?? null;
  const [overview, setOverview] = useState<MemoryOverview | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async (): Promise<void> => {
    try {
      setOverview(await memoryApi.overview(projectPath));
      setError(null);
    } catch (reason) {
      setError(String(reason));
    }
  }, [projectPath]);

  useEffect(() => {
    void load();
  }, [load]);

  const act = async (work: () => Promise<unknown>, done: string): Promise<void> => {
    try {
      await work();
      setNote(done);
      await load();
    } catch (reason) {
      setError(String(reason));
    }
  };

  const files = useMemo(() => overview?.files ?? [], [overview]);
  const total = sessionTokens(files);

  return (
    <section className="min-w-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-4xl">
        <h2 className="text-base font-semibold">Memory</h2>
        <p className="mb-3 text-muted">
          What Claude Code knows about {project ? project.name : 'you'} before you type anything.{' '}
          <span className="font-mono text-fg">~{total.toLocaleString()} tokens</span> load at the start of every session; keep them short.
        </p>
        {!project && <p className="mb-3 text-warn">Select a project to see its memory, CLAUDE.md and rules; user-wide files are shown below.</p>}
        {error && <div className="mb-2 text-bad">{error}</div>}
        {note && <div className="mb-2 text-ok">{note}</div>}
        {GROUP_ORDER.map((group) => {
          const entries = filesOf(files, group);
          if (group === 'memory' && !project) {
            return null;
          }
          return (
            <section key={group} className="mb-4 rounded border border-line p-3">
              <div className="flex items-baseline gap-2">
                <h3 className="font-semibold">{GROUP_TITLE[group]}</h3>
                <span className="font-mono text-[11px] text-muted">~{sessionTokens(entries).toLocaleString()} tokens per session</span>
              </div>
              <p className="mb-2 text-[12px] text-muted">{GROUP_NOTE[group]}</p>
              {entries.length === 0 && <div className="text-muted">{group === 'memory' ? 'Claude Code has not saved anything for this project yet.' : 'None.'}</div>}
              <ul className="flex flex-col">
                {entries.map((file) => (
                  <li key={file.path} className="border-t border-line py-1.5 first:border-t-0">
                    <button type="button" aria-expanded={open === file.path} className="flex w-full items-baseline gap-2 text-left" title={file.path} onClick={() => setOpen(open === file.path ? null : file.path)}>
                      <span className="font-mono text-[12px]">{file.label}</span>
                      <span className="text-[11px] text-muted">{file.scope}</span>
                      <span className="flex-1" />
                      <span className="text-[11px] text-muted">{LOADING_LABEL[file.loading]}</span>
                      <span className="w-24 text-right font-mono text-[11px]">{file.loading === 'onDemand' ? '—' : `~${file.tokens.toLocaleString()}`}</span>
                    </button>
                    {open === file.path && (
                      <Editor
                        key={file.text}
                        file={file}
                        onSave={(text) => act(() => memoryApi.write(projectPath, file.path, text), `Saved ${file.label}. New sessions use it.`)}
                        onDelete={group === 'memory' && file.label !== 'MEMORY.md' && projectPath ? () => act(() => memoryApi.remove(projectPath, file.path), `Deleted ${file.label}.`) : null}
                      />
                    )}
                  </li>
                ))}
              </ul>
              {group === 'memory' && projectPath && <NewMemory onCreate={(name, text) => act(() => memoryApi.create(projectPath, name, text), `Added ${name}.md.`)} />}
            </section>
          );
        })}
        <p className="text-[12px] text-muted">Token counts are estimates (about 4 characters per token). CLAUDE.md files and rules can also be edited in Toolkit.</p>
      </div>
    </section>
  );
}
