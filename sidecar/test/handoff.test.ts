import { describe, expect, it } from 'vitest';
import { withoutHandoff } from '../src/handoff.ts';

describe('withoutHandoff', () => {
  it('leaves out the handed-over conversation', () => {
    expect(withoutHandoff('Started with Claude\n<previous-conversation>\nUser: hi\n</previous-conversation>\n\nWhat next?')).toBe('What next?');
  });

  it('keeps a plain prompt', () => {
    expect(withoutHandoff('plain prompt')).toBe('plain prompt');
  });
});
