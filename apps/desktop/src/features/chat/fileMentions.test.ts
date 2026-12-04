import { describe, expect, it } from 'vitest';
import { insertMention, mentionedFiles, mentionQuery, rankFiles } from './fileMentions.ts';

describe('mentionQuery', () => {
  it('finds the reference being typed at the caret', () => {
    expect(mentionQuery('look at @src/ma', 15)).toEqual({ start: 8, query: 'src/ma' });
    expect(mentionQuery('@', 1)).toEqual({ start: 0, query: '' });
    expect(mentionQuery('open @"my fi', 12)).toEqual({ start: 5, query: 'my fi' });
  });

  it('ignores an @ inside a word or after the caret moved past a space', () => {
    expect(mentionQuery('mail me@example', 15)).toBeNull();
    expect(mentionQuery('@src/main.rs and', 16)).toBeNull();
  });
});

describe('rankFiles', () => {
  const files = ['src/main.rs', 'src/lib.rs', 'docs/maintenance.md', 'apps/desktop/src/Main.tsx', 'README.md'];

  it('puts file-name prefixes first, shorter paths first', () => {
    expect(rankFiles(files, 'main', 10)).toEqual(['src/main.rs', 'docs/maintenance.md', 'apps/desktop/src/Main.tsx']);
  });

  it('matches letters in order and respects the limit', () => {
    expect(rankFiles(files, 'srlb', 10)).toEqual(['src/lib.rs']);
    expect(rankFiles(files, '', 2)).toHaveLength(2);
  });
});

describe('insertMention', () => {
  it('replaces the typed reference and moves the caret after it', () => {
    const text = 'see @ma please';
    expect(insertMention(text, { start: 4, query: 'ma' }, 7, 'src/main.rs')).toEqual({ text: 'see @src/main.rs  please', caret: 17 });
  });

  it('quotes paths with spaces', () => {
    expect(insertMention('@my', { start: 0, query: 'my' }, 3, 'docs/my file.md')).toEqual({ text: '@"docs/my file.md" ', caret: 19 });
  });
});

describe('mentionedFiles', () => {
  it('lists known referenced files once, in order', () => {
    const known = new Set(['src/main.rs', 'docs/my file.md']);
    expect(mentionedFiles('@src/main.rs vs @"docs/my file.md" and @src/main.rs, mail a@b', known)).toEqual(['src/main.rs', 'docs/my file.md']);
  });
});
