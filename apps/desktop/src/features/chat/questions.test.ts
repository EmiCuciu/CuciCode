import { describe, expect, it } from 'vitest';
import { answerText, collectAnswers, parseQuestions, toggleOption } from './questions.ts';

const input = {
  questions: [
    { question: 'Which parts may agents work on?', header: 'Workable', multiSelect: true, options: [{ label: 'demo/', description: 'source and tests' }, { label: 'outbox/', description: '' }, { label: 'config', description: '' }] },
    { question: 'Which database?', header: 'DB', multiSelect: false, options: [{ label: 'Postgres', description: '' }, { label: 'MySQL', description: '' }] },
    { header: 'broken' },
  ],
};

describe('AskUserQuestion answers', () => {
  const questions = parseQuestions(input);

  it('reads the questions and skips malformed ones', () => {
    expect(questions.map((question) => question.header)).toEqual(['Workable', 'DB']);
    expect(parseQuestions(null)).toEqual([]);
  });

  it('keeps one choice for a single-choice question and toggles many in option order', () => {
    const [multi, single] = questions;
    let draft = { selected: [] as string[], other: '' };
    draft = toggleOption(multi!, draft, 'config');
    draft = toggleOption(multi!, draft, 'demo/');
    expect(draft.selected).toEqual(['demo/', 'config']);
    expect(toggleOption(multi!, draft, 'demo/').selected).toEqual(['config']);
    expect(toggleOption(single!, { selected: ['Postgres'], other: '' }, 'MySQL').selected).toEqual(['MySQL']);
  });

  it('ties every answer to its own question and waits until all are answered', () => {
    const drafts = { 'Which parts may agents work on?': { selected: ['demo/', 'outbox/'], other: '  not migrations ' } };
    expect(collectAnswers(questions, drafts)).toBeNull();
    const all = { ...drafts, 'Which database?': { selected: [], other: 'SQLite for tests' } };
    expect(collectAnswers(questions, all)).toEqual({ 'Which parts may agents work on?': 'demo/, outbox/, not migrations', 'Which database?': 'SQLite for tests' });
    expect(answerText(undefined)).toBe('');
  });
});
