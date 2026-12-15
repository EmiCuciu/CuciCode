import { describe, expect, it } from 'vitest';
import { keepUnsent, unsentText } from './unsentLogic.ts';

describe('unsent text', () => {
  it('keeps each chat its own unsent message and forgets an empty one', () => {
    keepUnsent('a', 'half a question');
    keepUnsent('b', 'token sk-test');
    expect(unsentText('a')).toBe('half a question');
    expect(unsentText('b')).toBe('token sk-test');
    keepUnsent('a', '');
    expect(unsentText('a')).toBe('');
  });
});
