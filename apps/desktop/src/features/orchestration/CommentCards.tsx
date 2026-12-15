import { useState } from 'react';
import { openUrl } from '@tauri-apps/plugin-opener';
import type { DiffExcerpt, ReviewDraft, RunView } from '@cucicode/protocol';
import { commentPlace, postedStatus, sentComments, type CardDraft } from './orchestrationLogic.ts';

const STATUS_TONE = { ok: 'text-ok', muted: 'text-muted', bad: 'text-bad' } as const;

const LINE_TONE: Record<'+' | '-' | ' ', string> = { '+': 'bg-ok/10 text-ok', '-': 'bg-bad/10 text-bad', ' ': 'text-muted' };

function Excerpt({ excerpt }: { excerpt: DiffExcerpt }) {
  const [open, setOpen] = useState(false);
  const around = open ? excerpt.lines : excerpt.lines.filter((_line, index) => Math.abs(index - excerpt.focus) <= 3);
  return (
    <div className="mt-1 rounded border border-line bg-bg">
      <pre className="overflow-x-auto py-1 font-mono text-[11px] leading-snug">
        {around.map((line, index) => {
          const focused = open ? index === excerpt.focus : excerpt.lines.indexOf(line) === excerpt.focus;
          return (
            <div key={`${line.old ?? ''}-${line.new ?? ''}-${index}`} className={`px-2 ${LINE_TONE[line.kind]} ${focused ? 'outline outline-1 outline-accent' : ''}`}>
              <span className="mr-2 inline-block w-8 text-right opacity-60">{line.new ?? line.old ?? ''}</span>
              {line.kind}
              {line.text}
            </div>
          );
        })}
      </pre>
      {excerpt.lines.length > around.length || open ? (
        <button type="button" className="px-2 pb-1 text-[11px] text-accent hover:underline" onClick={() => setOpen(!open)}>
          {open ? 'show less' : 'show the whole hunk'}
        </button>
      ) : null}
    </div>
  );
}

/** Review findings (or a PR's comments to fix) as cards to tick, edit and send; nothing goes out before the user sends. */
export function CommentCards({ waiting, onSend }: { waiting: Extract<NonNullable<RunView['waiting']>, { kind: 'edit' }>; onSend: (comments: { id: string; text: string; blocking: boolean }[] | null) => void }) {
  const fixing = waiting.purpose === 'fix';
  const [drafts, setDrafts] = useState<Record<string, CardDraft>>(() => Object.fromEntries(waiting.comments.map((comment) => [comment.id, { ticked: true, text: comment.text, blocking: comment.blocking }])));
  const chosen = sentComments(waiting.comments, drafts);
  const update = (id: string, change: Partial<CardDraft>): void => setDrafts((current) => ({ ...current, [id]: { ...(current[id] as CardDraft), ...change } }));
  return (
    <div>
      <div className="mb-2 text-warn">{waiting.text}</div>
      <ul className="flex flex-col gap-2">
        {waiting.comments.map((comment: ReviewDraft) => {
          const draft = drafts[comment.id] as CardDraft;
          return (
            <li key={comment.id} className={`rounded border p-2 ${draft.ticked ? 'border-line bg-bg' : 'border-line/50 opacity-60'}`}>
              <label className="flex items-baseline gap-2">
                <input type="checkbox" checked={draft.ticked} onChange={(event) => update(comment.id, { ticked: event.target.checked })} />
                <span className="font-mono text-[12px]">{commentPlace(comment)}</span>
                <span className="text-[11px] text-muted">{comment.reviewer}</span>
                {comment.excerpt && !comment.excerpt.inDiff && <span className="text-[11px] text-warn">outside the diff: goes on the file</span>}
              </label>
              {comment.excerpt && <Excerpt excerpt={comment.excerpt} />}
              <textarea
                rows={3}
                aria-label={`Comment on ${commentPlace(comment)}`}
                className="mt-1 w-full rounded border border-line bg-panel px-2 py-1 outline-none focus:border-accent"
                value={draft.text}
                disabled={!draft.ticked}
                onChange={(event) => update(comment.id, { text: event.target.value })}
              />
              {!fixing && (
                <label className="flex items-center gap-2 text-[12px]">
                  <input type="checkbox" checked={draft.blocking} disabled={!draft.ticked} onChange={(event) => update(comment.id, { blocking: event.target.checked })} />
                  Blocking
                </label>
              )}
            </li>
          );
        })}
      </ul>
      <div className="mt-2 flex gap-2">
        <button type="button" disabled={chosen.length === 0} className="rounded bg-accent/20 px-3 py-1 text-accent hover:bg-accent/30 disabled:opacity-40" onClick={() => onSend(chosen)}>
          {fixing ? `Fix ${chosen.length} comment(s)` : `Add ${chosen.length} comment(s) in Bitbucket`}
        </button>
        <button type="button" className="rounded bg-raised px-3 py-1 hover:bg-bg" onClick={() => onSend(null)}>
          {fixing ? 'Fix none' : "Don't post"}
        </button>
      </div>
    </div>
  );
}

/** What became of each sent comment: posted with its link, already on the PR with who said it and their comment's link, or refused with the reason. */
export function PostedComments({ posted }: { posted: NonNullable<RunView['posted']> }) {
  return (
    <ul className="mt-2 flex flex-col gap-1 text-[12px]">
      {posted.map(({ draft, result }) => (
        <li key={draft.id} className="flex items-baseline gap-2">
          <span className={STATUS_TONE[postedStatus(result).tone]}>{postedStatus(result).label}</span>
          <span className="font-mono">{commentPlace(draft)}</span>
          {result?.url && (
            <button type="button" className="text-accent hover:underline" onClick={() => void openUrl(result.url ?? '')}>
              open
            </button>
          )}
          {result?.error && <span className="text-bad">{result.error}</span>}
        </li>
      ))}
    </ul>
  );
}
