/** One question of an AskUserQuestion request, as the card shows it. */
export interface Question {
  question: string;
  header: string;
  multiSelect: boolean;
  options: { label: string; description: string }[];
}

/** What the user picked for one question and what they typed in its own text box. */
export interface QuestionDraft {
  selected: string[];
  other: string;
}

const text = (value: unknown): string => (typeof value === 'string' ? value : '');

/** The questions of an AskUserQuestion input; malformed entries are skipped. */
export function parseQuestions(input: unknown): Question[] {
  const raw = (input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw.flatMap((item: unknown) => {
    const record = (item ?? {}) as Record<string, unknown>;
    const question = text(record.question);
    if (!question) {
      return [];
    }
    const options = (Array.isArray(record.options) ? record.options : [])
      .map((option: unknown) => {
        const entry = (option ?? {}) as Record<string, unknown>;
        return { label: text(entry.label), description: text(entry.description) };
      })
      .filter((option) => option.label !== '');
    return [{ question, header: text(record.header), multiSelect: record.multiSelect === true, options }];
  });
}

/** Picks an option: a single-choice question keeps only it, a multi-choice one toggles it. */
export function toggleOption(question: Question, draft: QuestionDraft, label: string): QuestionDraft {
  if (!question.multiSelect) {
    return { ...draft, selected: [label] };
  }
  const selected = draft.selected.includes(label) ? draft.selected.filter((item) => item !== label) : [...draft.selected, label];
  return { ...draft, selected: question.options.map((option) => option.label).filter((option) => selected.includes(option)) };
}

/** The answer sent for one question: the picked labels, then the user's own words; empty when nothing was given. */
export function answerText(draft: QuestionDraft | undefined): string {
  if (!draft) {
    return '';
  }
  return [...draft.selected, draft.other.trim()].filter((part) => part !== '').join(', ');
}

/** Answers keyed by question text, or null while a question has no answer yet. */
export function collectAnswers(questions: Question[], drafts: Record<string, QuestionDraft>): Record<string, string> | null {
  const answers = questions.map((question) => [question.question, answerText(drafts[question.question])] as const);
  return answers.every(([, answer]) => answer !== '') ? Object.fromEntries(answers) : null;
}
