/**
 * Font choices for the UI and for code, and the CSS font-family strings built from them. Fonts are
 * not bundled: a chosen name only takes effect when that font is installed, otherwise the fallback
 * stack is used.
 */

export const SYSTEM_DEFAULT_FONT = '';

export const FONT_CHOICES: readonly string[] = [
  'Adwaita Mono',
  'Cascadia Code',
  'Cascadia Mono',
  'JetBrains Mono',
  'Fira Code',
  'Hack Nerd Font',
  'JetBrainsMono Nerd Font',
  'FiraCode Nerd Font',
  'Iosevka',
  'Ubuntu Mono',
  'Consolas',
];

export const DEFAULT_UI_FONT = 'JetBrains Mono';
export const DEFAULT_CODE_FONT = 'Cascadia Code';
export const UI_FONT_FALLBACK = 'system-ui, -apple-system, sans-serif';
export const CODE_FONT_FALLBACK = "'SF Mono', Consolas, monospace";
export const MAX_FONT_NAME_LENGTH = 200;

export const UI_FONT_VARIABLE = '--cc-font-ui';
export const CODE_FONT_VARIABLE = '--cc-font-code';

const UNQUOTED_FAMILY = /^[A-Za-z][\w-]*$/;
const UNSAFE_CHARACTERS = /["'\\;{}]/g;

function familyName(name: string): string {
  return UNQUOTED_FAMILY.test(name) ? name : `'${name}'`;
}

/** The CSS font-family value for a typed font (one name or a comma-separated list) with the fallback stack after it. */
export function cssFontFamily(font: string, fallback: string): string {
  const names = font
    .replace(UNSAFE_CHARACTERS, '')
    .split(',')
    .map((name) => name.trim())
    .filter((name) => name !== '');
  return [...names.map(familyName), fallback].join(', ');
}

/** Whether a stored font is one of the offered choices (or the system default) rather than a custom name. */
export function isPresetFont(font: string): boolean {
  return font === SYSTEM_DEFAULT_FONT || FONT_CHOICES.includes(font);
}

/** A stored font value cleaned up: trimmed, and the fallback when it is not a string or too long. */
export function resolveFont(value: unknown, fallback: string): string {
  if (typeof value !== 'string') return fallback;
  const font = value.trim();
  return font.length > MAX_FONT_NAME_LENGTH ? fallback : font;
}
