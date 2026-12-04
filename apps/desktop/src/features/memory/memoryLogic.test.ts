import { describe, expect, it } from 'vitest';
import { filesOf, memoryName, sessionTokens, type MemoryFile } from './memoryLogic.ts';

const file = (patch: Partial<MemoryFile>): MemoryFile => ({ group: 'rules', scope: 'project', label: 'x', path: '/x', text: '', tokens: 0, loading: 'always', editable: true, ...patch });

describe('memory overview', () => {
  it('adds up the tokens loaded in every session', () => {
    expect(sessionTokens([file({ tokens: 120 }), file({ tokens: 30, group: 'memory', loading: 'index' }), file({ tokens: 0, loading: 'onDemand' })])).toBe(150);
  });

  it('groups files', () => {
    const files = [file({ label: 'a', group: 'memory' }), file({ label: 'b' }), file({ label: 'c', group: 'memory' })];
    expect(filesOf(files, 'memory').map((entry) => entry.label)).toEqual(['a', 'c']);
  });
});

describe('memoryName', () => {
  it('turns a title into a safe file name', () => {
    expect(memoryName('  Testing notes: run cargo!  ')).toBe('testing-notes-run-cargo');
    expect(memoryName('Ăă ##')).toBeNull();
    expect(memoryName('')).toBeNull();
  });
});
