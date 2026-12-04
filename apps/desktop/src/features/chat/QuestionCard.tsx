import { useMemo, useState } from 'react';
import { useApp } from '../../state/store.ts';
import { collectAnswers, parseQuestions, toggleOption, type QuestionDraft } from './questions.ts';

const EMPTY: QuestionDraft = { selected: [], other: '' };

/** Claude's questions as a form: each question has its options and its own text box, so every answer is tied to its question. */
export function QuestionCard({ requestId, input, outcome }: { requestId: string; input: unknown; outcome: string | undefined }) {
  const respond = useApp((state) => state.respondPermission);
  const questions = useMemo(() => parseQuestions(input), [input]);
  const [drafts, setDrafts] = useState<Record<string, QuestionDraft>>({});
  const [sent, setSent] = useState(false);
  const answers = collectAnswers(questions, drafts);
  const done = sent || outcome !== undefined;
  const update = (question: string, change: (draft: QuestionDraft) => QuestionDraft): void => setDrafts((current) => ({ ...current, [question]: change(current[question] ?? EMPTY) }));
  const submit = (): void => {
    if (!answers || done) {
      return;
    }
    setSent(true);
    void respond(requestId, 'allow', false, answers);
  };
  return (
    <form
      className="rounded border border-accent/60 bg-raised p-3"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <span className="font-mono text-[11px] tracking-wide text-accent uppercase">Claude asks</span>
      <fieldset disabled={done} className="mt-1 flex flex-col gap-4 disabled:opacity-70">
        {questions.map((question, index) => {
          const draft = drafts[question.question] ?? EMPTY;
          const name = `${requestId}-q${index}`;
          return (
            <div key={question.question} role="group" aria-labelledby={`${name}-title`}>
              <div id={`${name}-title`} className="flex items-baseline gap-2">
                <span className="font-mono text-[11px] text-muted">{index + 1}.</span>
                {question.header && <span className="rounded bg-accent/15 px-1.5 font-mono text-[11px] text-accent">{question.header}</span>}
                <span className="font-medium">{question.question}</span>
                {question.multiSelect && <span className="text-[11px] text-muted">(choose any)</span>}
              </div>
              <div className="mt-1 ml-5 flex flex-col gap-1">
                {question.options.map((option) => (
                  <label key={option.label} className="flex cursor-pointer items-start gap-2 rounded px-1 py-0.5 hover:bg-bg">
                    <input
                      type={question.multiSelect ? 'checkbox' : 'radio'}
                      name={name}
                      className="mt-1"
                      checked={draft.selected.includes(option.label)}
                      onChange={() => update(question.question, (current) => toggleOption(question, current, option.label))}
                    />
                    <span>
                      {option.label}
                      {option.description && <span className="block text-[12px] text-muted">{option.description}</span>}
                    </span>
                  </label>
                ))}
                <label className="mt-1 block text-[12px] text-muted">
                  Your answer {question.options.length > 0 ? '(optional, added to the choice above)' : ''}
                  <textarea
                    rows={2}
                    className="mt-0.5 w-full rounded border border-line bg-bg px-2 py-1 text-[13px] text-fg outline-none focus:border-accent"
                    value={draft.other}
                    placeholder="Type your own answer to this question"
                    onChange={(event) => {
                      const other = event.target.value;
                      update(question.question, (current) => ({ ...current, other }));
                    }}
                  />
                </label>
              </div>
            </div>
          );
        })}
      </fieldset>
      {done ? (
        <div className="mt-2 font-mono text-[11px] text-muted">{outcome ?? 'answered'}</div>
      ) : (
        <div className="mt-3 flex items-center gap-2">
          <button type="submit" disabled={!answers} className="rounded bg-ok/20 px-3 py-1 text-ok hover:bg-ok/30 disabled:opacity-40">
            Send answers
          </button>
          <button
            type="button"
            className="rounded bg-bad/20 px-3 py-1 text-bad hover:bg-bad/30"
            onClick={() => {
              setSent(true);
              void respond(requestId, 'deny', false);
            }}
          >
            Skip the questions
          </button>
          {!answers && <span className="text-[12px] text-muted">Answer every question to send.</span>}
        </div>
      )}
    </form>
  );
}
