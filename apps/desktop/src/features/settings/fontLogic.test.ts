import { describe, expect, it } from 'vitest';
import { CODE_FONT_FALLBACK, cssFontFamily, FONT_CHOICES, isPresetFont, MAX_FONT_NAME_LENGTH, resolveFont, SYSTEM_DEFAULT_FONT, UI_FONT_FALLBACK } from './fontLogic.ts';

describe('cssFontFamily', () => {
  it('quotes names with spaces and appends the fallback', () => {
    expect(cssFontFamily('JetBrains Mono', UI_FONT_FALLBACK)).toBe(`'JetBrains Mono', ${UI_FONT_FALLBACK}`);
  });

  it('leaves single-word names unquoted', () => {
    expect(cssFontFamily('Consolas', CODE_FONT_FALLBACK)).toBe(`Consolas, ${CODE_FONT_FALLBACK}`);
  });

  it('uses only the fallback for the system default', () => {
    expect(cssFontFamily(SYSTEM_DEFAULT_FONT, UI_FONT_FALLBACK)).toBe(UI_FONT_FALLBACK);
    expect(cssFontFamily('  ', UI_FONT_FALLBACK)).toBe(UI_FONT_FALLBACK);
  });

  it('accepts a typed comma-separated list', () => {
    expect(cssFontFamily('Iosevka Term, Hack', CODE_FONT_FALLBACK)).toBe(`'Iosevka Term', Hack, ${CODE_FONT_FALLBACK}`);
  });

  it('drops quotes and characters that could break the CSS value', () => {
    expect(cssFontFamily('"Fira Code";}', CODE_FONT_FALLBACK)).toBe(`'Fira Code', ${CODE_FONT_FALLBACK}`);
  });
});

describe('isPresetFont', () => {
  it('knows the offered choices and the system default', () => {
    expect(FONT_CHOICES.every(isPresetFont)).toBe(true);
    expect(isPresetFont(SYSTEM_DEFAULT_FONT)).toBe(true);
    expect(isPresetFont('My Custom Font')).toBe(false);
  });
});

describe('resolveFont', () => {
  it('trims strings and falls back on bad values', () => {
    expect(resolveFont('  Hack Nerd Font ', 'x')).toBe('Hack Nerd Font');
    expect(resolveFont(42, 'x')).toBe('x');
    expect(resolveFont('a'.repeat(MAX_FONT_NAME_LENGTH + 1), 'x')).toBe('x');
  });
});
