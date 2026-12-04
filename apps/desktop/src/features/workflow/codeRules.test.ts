import { describe, expect, it } from 'vitest';
import { DEFAULT_GUIDANCE, missingFromPreset, parseGuidance, renderGuidance, RULE_PRESETS, rulesPath, withPreset } from './codeRules.ts';

describe('code rules file', () => {
  it('round-trips the rules through the markdown file', () => {
    const content = renderGuidance(DEFAULT_GUIDANCE);
    expect(content.startsWith('# Code Rules')).toBe(true);
    expect(parseGuidance(content)).toEqual(DEFAULT_GUIDANCE);
  });

  it('reads top-level bullets only, with either marker, and drops empty rules when writing', () => {
    expect(parseGuidance('# Rules\n\nIntro text\n- one\n* two\n    - nested is not a rule\n-not a bullet\n')).toEqual(['one', 'two']);
    expect(renderGuidance(['  spaced   out  ', '', 'b'])).toContain('- spaced out\n- b\n');
  });

  it('adds a preset once, keeping the rules already there', () => {
    const preset = { id: 'p', title: 'P', summary: '', rules: ['Use  final  everywhere.', 'New rule.'] };
    const rules = ['Existing.', 'use final everywhere.'];
    expect(withPreset(rules, preset)).toEqual(['Existing.', 'use final everywhere.', 'New rule.']);
    expect(missingFromPreset(rules, preset)).toBe(1);
    expect(missingFromPreset(withPreset(rules, preset), preset)).toBe(0);
  });

  it('ships presets with distinct ids and rules that survive the markdown file', () => {
    const ids = RULE_PRESETS.presets.map((preset) => preset.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const preset of RULE_PRESETS.presets) {
      expect(preset.rules.length).toBeGreaterThan(0);
      expect(parseGuidance(renderGuidance(preset.rules))).toEqual(preset.rules);
    }
  });

  it('builds the path with the separator the project path uses', () => {
    expect(rulesPath('C:\\work\\app')).toBe('C:\\work\\app\\.claude\\rules\\cucicode-code-rules.md');
    expect(rulesPath('/home/me/app/')).toBe('/home/me/app/.claude/rules/cucicode-code-rules.md');
  });
});
