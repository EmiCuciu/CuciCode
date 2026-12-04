import { describe, expect, it } from 'vitest';
import type { RustModeStatus } from '../../bridge/tauri.ts';
import { defaultConfig, resolveConfig, withRustMode } from './config.ts';
import { rustModeSummary } from './rustMode.ts';

const status = (change: Partial<RustModeStatus>): RustModeStatus => ({ setting: 'auto', strict: false, cargo: true, workspace: false, active: true, ...change });

describe('Rust Mode settings', () => {
  it('defaults to automatic and reads the personal file over the shared one', () => {
    expect(defaultConfig().rust).toEqual({ mode: 'auto', strict: false });
    expect(resolveConfig({ rust: { mode: 'off', strict: true } }, { rust: { mode: 'on' } }).rust).toEqual({ mode: 'on', strict: true });
    expect(resolveConfig({ rust: { mode: 'sometimes', strict: 'yes' } }, null).rust).toEqual({ mode: 'auto', strict: false });
  });

  it('strict mode stops at every checkpoint only while it is active', () => {
    const config = defaultConfig();
    expect(withRustMode(config, null)).toBe(config);
    expect(withRustMode(config, { active: true, strict: false })).toBe(config);
    expect(withRustMode(config, { active: false, strict: true })).toBe(config);
    const strict = withRustMode(config, { active: true, strict: true });
    expect(Object.values(strict.pipeline.approvals).every(Boolean)).toBe(true);
    expect(config.pipeline.approvals.checks).toBe(false);
  });
});

describe('rustModeSummary', () => {
  it('says whether it is on and why', () => {
    expect(rustModeSummary(null)).toMatch(/not available/);
    expect(rustModeSummary(status({ workspace: true }))).toBe('Active: on because the project has a Cargo workspace.');
    expect(rustModeSummary(status({ setting: 'on', cargo: false, strict: true }))).toMatch(/^Active: turned on\. Strict mode is on\. Without a Cargo\.toml/);
    expect(rustModeSummary(status({ active: false, cargo: false }))).toBe('Inactive: the project has no Cargo.toml at its root.');
    expect(rustModeSummary(status({ setting: 'off', active: false }))).toBe('Off for this project (it has a Cargo.toml).');
  });
});
