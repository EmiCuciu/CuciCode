import { describe, expect, it } from 'vitest';
import type { Mockup, MockupSection } from '../../bridge/bindings.ts';
import { ago, pullNote, sectionOf, sectionTitle, selectedMockup, visibleSections } from './mockupsLogic.ts';

const mockup = (file: string, modifiedMs = 0): Mockup => ({ name: file, title: file, file, modifiedMs, size: 1, undoCount: 0, unpublished: false });
const section = (source: MockupSection['source'], label: string, mockups: Mockup[]): MockupSection => ({ dir: label, label, source, readOnly: source === 'import', remote: null, mockups });

describe('sections', () => {
  const sections = [section('location', 'docs/mockups', []), section('repo', 'ui/.mockups', []), section('repo', 'api/.mockups', [mockup('a')]), section('import', 'shared', [mockup('b')])];

  it('hides empty repo folders only', () => {
    expect(visibleSections(sections).map((one) => one.label)).toEqual(['docs/mockups', 'api/.mockups', 'shared']);
  });

  it('titles each section', () => {
    expect(sections.map(sectionTitle)).toEqual(['Mockups location', 'ui', 'api', 'Import location']);
  });

  it('selects the chosen mockup, else the first, and finds its section', () => {
    expect(selectedMockup(sections, 'b')?.file).toBe('b');
    expect(selectedMockup(sections, 'gone')?.file).toBe('a');
    expect(selectedMockup([], null)).toBeNull();
    expect(sectionOf(sections, 'b')?.source).toBe('import');
  });
});

describe('notes', () => {
  it('says how long ago', () => {
    expect(ago(0, 30_000)).toBe('just now');
    expect(ago(0, 5 * 60_000)).toBe('5 min ago');
    expect(ago(0, 3 * 3_600_000)).toBe('3 h ago');
  });

  it('reports a pull', () => {
    expect(pullNote({ mockups: [], error: 'WEB-1 has no HTML mockups attached.' }, 'WEB-1')).toEqual({ text: 'WEB-1 has no HTML mockups attached.', bad: true });
    expect(pullNote({ mockups: [{ name: 'a', title: 'A', file: 'a.html', status: 'new' }], error: null }, 'WEB-1')).toEqual({ text: 'Pulled 1 mockup from WEB-1.', bad: false });
  });
});
