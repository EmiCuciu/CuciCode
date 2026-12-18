import { useEffect, useState, type FormEvent } from 'react';
import type { Mockup, MockupSection, MockupSettings } from '../../bridge/bindings.ts';
import { mockupsApi } from '../../bridge/tauri.ts';
import type { Project } from '../../bridge/types.ts';
import { MOCKUPS_POLL_MS, ago, pullNote, sectionOf, sectionTitle, selectedMockup, visibleSections } from './mockupsLogic.ts';
import type { OrchestrationOverview } from './types.ts';

const input = 'min-w-0 rounded border border-line bg-bg px-2 py-1 outline-none focus:border-accent';
const button = 'shrink-0 rounded border border-line px-2 py-1 hover:bg-raised disabled:opacity-40';

type Note = { text: string; bad: boolean } | null;

function SettingsForm({ project, onSaved }: { project: Project; onSaved: () => void }) {
  const [draft, setDraft] = useState<MockupSettings>({ location: null, import: null });
  const [message, setMessage] = useState<Note>(null);
  useEffect(() => {
    void mockupsApi.settings(project.path).then(setDraft, (reason: unknown) => setMessage({ text: String(reason), bad: true }));
  }, [project.path]);
  const save = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    try {
      await mockupsApi.saveSettings(project.path, draft);
      setMessage({ text: 'Saved.', bad: false });
      onSaved();
    } catch (reason) {
      setMessage({ text: String(reason), bad: true });
    }
  };
  const field = (key: keyof MockupSettings, label: string, placeholder: string) => (
    <label className="flex flex-col gap-1">
      <span className="font-medium">{label}</span>
      <input className={input} placeholder={placeholder} value={draft[key] ?? ''} onChange={(event) => setDraft({ ...draft, [key]: event.target.value })} />
    </label>
  );
  return (
    <form className="mb-3 flex flex-col gap-2" onSubmit={(event) => void save(event)}>
      <p className="text-[12px] text-muted">
        Each is a folder on this computer or a Bitbucket link to a folder, e.g. https://bitbucket.org/team/docs/src/main/mockups; CuciCode keeps its own copy of a link up to date.
      </p>
      {field('location', 'Mockups location', "Empty: each repo's .mockups/, never committed")}
      {field('import', 'Import location', 'Empty: none. Its mockups are listed read-only')}
      <div className="flex items-center gap-2">
        <button type="submit" className="rounded bg-accent/20 px-3 py-1 text-accent">Save</button>
        {message && <span className={`text-[12px] ${message.bad ? 'text-bad' : 'text-muted'}`}>{message.text}</span>}
      </div>
    </form>
  );
}

function SectionHeader({ section, busy, onUpdate, onPublish }: { section: MockupSection; busy: boolean; onUpdate: () => void; onPublish: (message: string) => Promise<boolean> }) {
  const [message, setMessage] = useState('');
  const remote = section.remote;
  const publish = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    if (await onPublish(message)) setMessage('');
  };
  return (
    <div className="mt-2 flex flex-col gap-1 border-t border-line pt-2">
      <div className="flex items-center gap-2">
        <span className="text-[12px] font-semibold uppercase text-muted">{sectionTitle(section)}</span>
        <span className={`rounded border px-1 text-[11px] ${remote ? 'border-accent text-accent' : 'border-line text-muted'}`}>{remote ? 'Bitbucket' : 'Local'}</span>
        <span className="ml-auto text-[11px] text-muted">{section.mockups.length}</span>
      </div>
      <span className="font-mono text-[11px] break-all" title={remote?.link ?? section.dir}>
        {section.label}
        {remote?.branch ? ` · ${remote.branch}` : ''}
        {section.readOnly ? ' · read-only' : ''}
      </span>
      {remote && (
        <div className="flex items-center gap-2 text-[11px] text-muted">
          <span>{remote.updatedAtMs ? `Updated ${ago(remote.updatedAtMs, Date.now())}` : 'Not downloaded yet'}</span>
          <button type="button" className={button} disabled={busy} onClick={onUpdate}>Update</button>
        </div>
      )}
      {remote?.error && <span className="text-[11px] whitespace-pre-wrap text-warn">{remote.error}</span>}
      {remote?.kind === 'location' && remote.unpublished.length > 0 && (
        <form className="flex flex-col gap-1" onSubmit={(event) => void publish(event)}>
          <span className="text-[11px] text-warn" title={remote.unpublished.join(', ')}>{remote.unpublished.length} not published</span>
          <div className="flex gap-1">
            <input className={`${input} flex-1`} placeholder="Commit message" aria-label="Commit message" value={message} onChange={(event) => setMessage(event.target.value)} />
            <button type="submit" className={button} disabled={busy}>Publish</button>
          </div>
        </form>
      )}
    </div>
  );
}

function MockupItem({ mockup, selected, onSelect, onOpen }: { mockup: Mockup; selected: boolean; onSelect: () => void; onOpen: () => void }) {
  return (
    <button type="button" title="Double-click to open in the browser" className={`flex flex-col rounded border px-2 py-1 text-left ${selected ? 'border-accent bg-raised' : 'border-transparent hover:bg-raised'}`} onClick={onSelect} onDoubleClick={onOpen}>
      <span className="font-medium">
        {mockup.title}
        {mockup.unpublished && <span className="ml-1 text-warn" title="Not published yet">●</span>}
      </span>
      <span className="text-[11px] text-muted">{mockup.name} · {ago(mockup.modifiedMs, Date.now())}</span>
    </button>
  );
}

/** Settings → Team plugin → Mockups: the project's mockup folders, and what can be done with the one picked; mockups open in the browser. */
export function MockupsCard({ project, overview }: { project: Project; overview: OrchestrationOverview }) {
  const [sections, setSections] = useState<MockupSection[]>([]);
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<Note>(null);
  const [pullTicket, setPullTicket] = useState('');
  const [attachTicket, setAttachTicket] = useState('');
  const canPull = Boolean(overview.manifest.mockups?.pull);
  const canAttach = Boolean(overview.manifest.mockups?.attach);
  const shown = visibleSections(sections);
  const selected = selectedMockup(shown, chosen);
  const section = selected ? sectionOf(shown, selected.file) : null;

  const reload = (): Promise<void> => mockupsApi.list(project.path).then(setSections, () => undefined);
  const call = async <T,>(work: () => Promise<T>, done?: (value: T) => Note): Promise<T | null> => {
    setBusy(true);
    try {
      const value = await work();
      setNote(done?.(value) ?? null);
      await reload();
      return value;
    } catch (reason) {
      setNote({ text: String(reason), bad: true });
      return null;
    } finally {
      setBusy(false);
    }
  };
  const update = (): Promise<unknown> => call(() => mockupsApi.update(project.path));

  useEffect(() => {
    setChosen(null);
    setNote(null);
    void reload();
    void update();
    const timer = setInterval(() => !document.hidden && void reload(), MOCKUPS_POLL_MS);
    return () => clearInterval(timer);
  }, [project.path]);

  const publish = async (message: string): Promise<boolean> => {
    const status = await call(() => mockupsApi.publish(project.path, message));
    if (!status) return false;
    setNote(status.error ? { text: status.error, bad: true } : { text: `Published to ${status.label} on ${status.branch ?? 'its branch'}.`, bad: false });
    return !status.error;
  };
  const importFrom = async (folder: boolean): Promise<void> => {
    const imported = await call(() => mockupsApi.importFrom(project.path, folder), (mockup) => (mockup ? { text: `Imported as ${mockup.name}.`, bad: false } : null));
    if (imported) setChosen(imported.file);
  };
  const pull = async (event: FormEvent): Promise<void> => {
    event.preventDefault();
    const ticket = pullTicket.trim();
    await call(() => mockupsApi.pull(project.path, ticket), (outcome) => pullNote(outcome, ticket));
  };
  const attach = async (event: FormEvent, mockup: Mockup): Promise<void> => {
    event.preventDefault();
    const ticket = attachTicket.trim();
    await call(
      () => mockupsApi.attach(project.path, mockup.file, ticket),
      (outcome) => (outcome.error ? { text: outcome.error, bad: true } : { text: `Attached to ${ticket}.`, bad: false }),
    );
  };

  return (
    <section className="mb-4 rounded border border-line p-3">
      <h3 className="font-semibold">Mockups</h3>
      <p className="mb-2 text-muted">Clickable HTML mockups the plugin's agents draw. Personal, kept in .claude/cucicode/settings.local.json.</p>
      <SettingsForm project={project} onSaved={() => void update()} />
      <div className="mb-2 flex flex-wrap gap-2">
        <button type="button" className={button} disabled={busy} onClick={() => void update()}>Update all</button>
        <button type="button" className={button} disabled={busy} onClick={() => void importFrom(false)}>Import file…</button>
        <button type="button" className={button} disabled={busy} onClick={() => void importFrom(true)}>Import folder…</button>
        {canPull && (
          <form className="flex gap-1" onSubmit={(event) => void pull(event)}>
            <input className={`${input} w-32`} placeholder="Ticket, e.g. WEB-12" aria-label="Ticket to pull mockups from" value={pullTicket} onChange={(event) => setPullTicket(event.target.value)} />
            <button type="submit" className={button} disabled={busy || !pullTicket.trim()}>Pull from ticket</button>
          </form>
        )}
      </div>
      {note && <p role="status" className={`mb-2 text-[12px] ${note.bad ? 'text-bad' : 'text-ok'}`}>{note.text}</p>}
      <div className="grid grid-cols-[14rem_1fr] gap-3">
        <div className="flex max-h-[70vh] flex-col gap-1 overflow-y-auto">
          {shown.length === 0 && <p className="text-[12px] text-muted">No mockups yet. Ask the chat to draw one, import a file, or pull one from a ticket.</p>}
          {shown.map((one) => (
            <div key={one.dir} className="flex flex-col gap-1">
              <SectionHeader section={one} busy={busy} onUpdate={() => void update()} onPublish={publish} />
              {one.mockups.map((mockup) => (
                <MockupItem key={mockup.file} mockup={mockup} selected={mockup.file === selected?.file} onSelect={() => setChosen(mockup.file)} onOpen={() => void call(() => mockupsApi.open(project.path, mockup.file))} />
              ))}
              {one.mockups.length === 0 && <p className="text-[11px] text-muted">Nothing here yet.</p>}
            </div>
          ))}
        </div>
        {selected ? (
          <div className="flex min-w-0 flex-col gap-2">
            <div className="flex flex-wrap items-center gap-1">
              <span className="min-w-0 flex-1 truncate font-medium" title={selected.file}>{selected.title}</span>
              {section && !section.readOnly && (
                <button
                  type="button"
                  className={button}
                  disabled={busy || selected.undoCount === 0}
                  title={selected.undoCount ? `Put back the version before the last change (${selected.undoCount} kept)` : 'No earlier version kept'}
                  onClick={() => void call(() => mockupsApi.undo(project.path, selected.file), (left) => ({ text: `Back to the previous version${left ? ` (${left} more kept)` : ''}.`, bad: false }))}
                >
                  Undo ({selected.undoCount})
                </button>
              )}
              <button type="button" className={button} disabled={busy} onClick={() => void call(() => mockupsApi.saveCopy(project.path, selected.file))}>Save a copy…</button>
              <button type="button" className={button} onClick={() => void call(() => mockupsApi.open(project.path, selected.file))}>Open in browser</button>
            </div>
            {canAttach && (
              <form className="flex gap-1" onSubmit={(event) => void attach(event, selected)}>
                <input className={`${input} w-32`} placeholder="WEB-12" aria-label="Ticket to attach to" value={attachTicket} onChange={(event) => setAttachTicket(event.target.value)} />
                <button type="submit" className={button} disabled={busy || !attachTicket.trim()}>Attach to ticket</button>
              </form>
            )}
          </div>
        ) : (
          <div className="flex items-center justify-center text-muted">Pick a mockup to open it.</div>
        )}
      </div>
    </section>
  );
}
