/** One entry of a searchable select. */
export interface SelectOption {
  value: string;
  label: string;
}

const WORD_SEPARATOR = /\s+/;

/** The options whose label holds every word of the query, in any order and ignoring case; all of them for an empty query. */
export function filterOptions(options: readonly SelectOption[], query: string): SelectOption[] {
  const words = query.toLowerCase().split(WORD_SEPARATOR).filter(Boolean);
  if (words.length === 0) {
    return [...options];
  }
  return options.filter((option) => {
    const label = option.label.toLowerCase();
    return words.every((word) => label.includes(word));
  });
}

/** The label to show for `value`: its option's label, else the raw value, else the fallback. */
export function labelOf(options: readonly SelectOption[], value: string, fallback: string): string {
  return options.find((option) => option.value === value)?.label ?? (value || fallback);
}

/** The index after moving `step` places from `current` inside `count` entries, stopping at both ends. */
export function moveIndex(current: number, step: number, count: number): number {
  return count === 0 ? 0 : Math.min(count - 1, Math.max(0, current + step));
}
