import type { RustModeStatus } from '../../bridge/tauri.ts';

/** One line saying whether Rust Mode is on for the project, and why. */
export function rustModeSummary(status: RustModeStatus | null): string {
  if (status === null) {
    return 'Rust Mode status is not available.';
  }
  const project = status.workspace ? 'a Cargo workspace' : status.cargo ? 'a Cargo.toml' : 'no Cargo.toml at its root';
  if (!status.active) {
    return status.setting === 'off' ? `Off for this project (it has ${project}).` : `Inactive: the project has ${project}.`;
  }
  const why = status.setting === 'on' ? 'turned on' : `on because the project has ${project}`;
  const strict = status.strict ? ' Strict mode is on.' : '';
  const checks = status.cargo ? '' : ' Without a Cargo.toml at the root, the detected checks stay as they are.';
  return `Active: ${why}.${strict}${checks}`;
}
