import { describe, expect, it } from 'vitest';
import { joinSections, newSection, sectionOfLine, sectionStarts, sectionTitle, splitSections, paneShare, caretLine, insertSuggestion, storyAtLine, suggestions, typedReference, hasBlocking, isStoryChat, lineOffset, outcomeText, withLoaded, parseIds, storyChatId, storyChatProject, isStorySession, pickableTickets, sectionsToSave } from './storiesLogic.ts';

describe('write stories', () => {
  it('names the story chat after its project', () => {
    expect(storyChatId('p1')).toBe('p1:stories');
    expect(isStoryChat('p1:stories')).toBe(true);
    expect(isStoryChat('p1')).toBe(false);
    expect(storyChatProject('p1:stories')).toBe('p1');
    expect(storyChatProject('p1')).toBeNull();
  });

  it('reads ticket ids separated by commas or spaces, once each', () => {
    expect(parseIds(' NEX-1, NEX-2  #3,NEX-1 ')).toEqual(['NEX-1', 'NEX-2', '#3']);
    expect(parseIds('  ')).toEqual([]);
  });

  it('tells blocking problems from warnings', () => {
    expect(hasBlocking([{ line: 1, message: 'no description', blocking: false }])).toBe(false);
    expect(hasBlocking([{ line: 1, message: 'cycle', blocking: true }])).toBe(true);
  });

  it('sums up a publish and says where it stopped', () => {
    const outcome = { document: '', created: [{ draftId: 'S1', ticketId: 'NEX-9' }], updated: ['NEX-1'], linked: 2, notes: [], error: null };
    expect(outcomeText(outcome)).toBe('Created 1, updated 1, linked 2.');
    expect(outcomeText({ ...outcome, error: 'timeout' })).toBe('Created 1, updated 1, linked 2. Stopped: timeout');
  });

  it('finds where a line starts', () => {
    expect(lineOffset('a\nbc\nd', 1)).toBe(0);
    expect(lineOffset('a\nbc\nd', 3)).toBe(5);
    expect(lineOffset('a', 4)).toBe(1);
  });

  it('adds loaded tickets after the document', () => {
    expect(withLoaded('  ', '## NEX-1 A')).toBe('## NEX-1 A');
    expect(withLoaded('## S1 B\n', '## NEX-1 A')).toBe('## S1 B\n\n## NEX-1 A');
  });

  it('suggests story and ticket ids on relation lines', () => {
    expect(typedReference('blocks: S1, NE', 14)).toBe('NE');
    expect(typedReference('labels: Fr', 10)).toBeNull();
    const text = '## S1 A\nblocks: \n## S2 B\nparent: ';
    expect(caretLine(text, 16)).toEqual({ line: 'blocks: ', column: 8, index: 1 });
    expect(storyAtLine(text, 3)).toBe('S2');
    const offered = suggestions('', 'S2', [{ id: 'S1', title: 'A' }, { id: 'S2', title: 'B' }], [{ id: 'NEX-1', title: 'Old', draft: false }, { id: 'S1', title: 'A', draft: true }]);
    expect(offered.map((item) => item.id)).toEqual(['S1', 'NEX-1']);
    expect(insertSuggestion('blocks: S1, NE', 14, 'NEX-12')).toEqual({ text: 'blocks: S1, NEX-12', caret: 18 });
    expect(insertSuggestion('parent:', 7, 'NEX-5')).toEqual({ text: 'parent: NEX-5', caret: 13 });
  });

  it('keeps both panes visible while dragging a divider', () => {
    expect(paneShare(300, 600)).toBe(0.5);
    expect(paneShare(0, 600)).toBe(0.15);
    expect(paneShare(600, 600)).toBe(0.85);
    expect(paneShare(10, 0)).toBe(0.5);
  });

  it('splits the document into one tab per story and joins it back', () => {
    const document = 'Intro\n## S1 A\nlabels: x\n\nBody\n\n## NEX-4 B\nBody B\n';
    const sections = splitSections(document);
    expect(sections).toEqual(['Intro\n## S1 A\nlabels: x\n\nBody', '## NEX-4 B\nBody B']);
    const joined = joinSections(sections);
    expect(joined).toBe(document);
    const starts = sectionStarts(sections);
    expect(starts).toEqual([1, 7]);
    expect(sectionOfLine(starts, 8)).toEqual({ index: 1, line: 2 });
    expect(newSection(joined)).toBe('## S2 ');
    expect(sectionTitle('## S2 ')).toBe('New story');
    expect(sectionTitle(sections[1] ?? '')).toBe('NEX-4 B');
    expect(splitSections('')).toEqual([]);
    expect(joinSections([''])).toBe('');
  });
});

describe('saved stories and sessions', () => {
  it('recognises story chat sessions by their first message or title', () => {
    expect(isStorySession({ title: 'Mock story', firstPrompt: "(You are helping the user write tickets on CuciCode's Write Stories screen." })).toBe(true);
    expect(isStorySession({ title: '(You are helping the user write…', firstPrompt: null })).toBe(true);
    expect(isStorySession({ title: 'say hi', firstPrompt: 'say hi' })).toBe(false);
  });

  it('offers only tracker tickets that are not open yet', () => {
    const nodes = [{ id: 'NEX-1' }, { id: 'NEX-2' }, { id: 'S1', draft: true }];
    expect(pickableTickets(nodes, ['NEX-2']).map((node) => node.id)).toEqual(['NEX-1']);
  });

  it('saves nothing once the tabs match what was published', () => {
    expect(sectionsToSave(['## #3 A'], '## #3 A', '## #3 A')).toEqual([]);
    expect(sectionsToSave(['## S1 A'], '## S1 A', null)).toEqual(['## S1 A']);
  });
});
