import type { Mockup, MockupSection, PullOutcome } from '../../bridge/bindings.ts';

/** How often the list is read again while the page is open, so an agent's edits show up. */
export const MOCKUPS_POLL_MS = 2000;
const SECOND_MS = 1000;
const MINUTE_S = 60;
const HOUR_S = 3600;
const DAY_S = 86400;
const MOCKUPS_SUFFIX = /\/\.mockups$/;

/** The sections worth showing: a repo's `.mockups/` only when it holds one; the locations always (their status and Update). */
export function visibleSections(sections: MockupSection[]): MockupSection[] {
  return sections.filter((section) => section.source !== 'repo' || section.mockups.length > 0);
}

/** A section's heading. */
export function sectionTitle(section: MockupSection): string {
  if (section.source === 'location') return 'Mockups location';
  if (section.source === 'import') return 'Import location';
  return section.label.replace(MOCKUPS_SUFFIX, '');
}

/** The selected mockup, else the first listed. */
export function selectedMockup(sections: MockupSection[], file: string | null): Mockup | null {
  const all = sections.flatMap((section) => section.mockups);
  return all.find((mockup) => mockup.file === file) ?? all[0] ?? null;
}

/** The section a mockup is listed in. */
export function sectionOf(sections: MockupSection[], file: string): MockupSection | null {
  return sections.find((section) => section.mockups.some((mockup) => mockup.file === file)) ?? null;
}

/** How long ago a moment was, in words. */
export function ago(ms: number, now: number): string {
  const seconds = Math.max(0, Math.round((now - ms) / SECOND_MS));
  if (seconds < MINUTE_S) return 'just now';
  if (seconds < HOUR_S) return `${Math.round(seconds / MINUTE_S)} min ago`;
  if (seconds < DAY_S) return `${Math.round(seconds / HOUR_S)} h ago`;
  return new Date(ms).toLocaleDateString();
}

/** What pulling a ticket's mockups did, for the note under the toolbar. */
export function pullNote(outcome: PullOutcome, ticket: string): { text: string; bad: boolean } {
  if (outcome.error) return { text: outcome.error, bad: true };
  const count = outcome.mockups.length;
  return { text: `Pulled ${count} mockup${count === 1 ? '' : 's'} from ${ticket}.`, bad: false };
}
