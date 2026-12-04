import type { CliScope } from '../../bridge/tauri.ts';
import type { PluginInfo } from '../../bridge/types.ts';
import catalogData from './catalog.json';

export interface Addon {
  id: string;
  plugin: string;
  marketplace: string;
  repo: string;
  commit: string;
  version: string;
  group: 'coding' | 'style';
  title: string;
  summary: string;
  hooks: string;
  advice: string;
}

export interface AddonProfile {
  id: string;
  title: string;
  summary: string;
  enabled: string[];
}

export interface Catalog {
  addons: Addon[];
  profiles: AddonProfile[];
}

export type AddonState = 'missing' | 'off' | 'on';

export interface AddonStep {
  action: 'enable' | 'disable';
  plugin: string;
  scope: CliScope;
}

export const CATALOG = catalogData as Catalog;

export function pluginId(addon: Addon): string {
  return `${addon.plugin}@${addon.marketplace}`;
}

/** The marketplace source pinned to the reviewed commit, so an install gets exactly the code that was checked. */
export function pinnedSource(addon: Addon): string {
  return `${addon.repo}#${addon.commit}`;
}

export function addonState(addon: Addon, plugins: PluginInfo[]): AddonState {
  const matches = plugins.filter((plugin) => plugin.id === pluginId(addon));
  if (matches.length === 0) {
    return 'missing';
  }
  return matches.some((plugin) => plugin.enabled) ? 'on' : 'off';
}

/** What turning one add-on on or off takes: turning a style on turns the other enabled styles off, so only one shapes the answers. */
export function toggleSteps(catalog: Catalog, addon: Addon, enable: boolean, scope: CliScope, plugins: PluginInfo[]): AddonStep[] {
  const steps: AddonStep[] = [{ action: enable ? 'enable' : 'disable', plugin: pluginId(addon), scope }];
  if (enable && addon.group === 'style') {
    for (const other of catalog.addons) {
      if (other.id !== addon.id && other.group === 'style' && addonState(other, plugins) === 'on') {
        steps.push({ action: 'disable', plugin: pluginId(other), scope });
      }
    }
  }
  return steps;
}

/** What applying a profile takes: installed add-ons outside it go off, those in it go on; ones not installed are reported, not installed. */
export function profileSteps(catalog: Catalog, profile: AddonProfile, scope: CliScope, plugins: PluginInfo[]): { steps: AddonStep[]; missing: Addon[] } {
  const steps: AddonStep[] = [];
  const missing: Addon[] = [];
  for (const addon of catalog.addons) {
    const wanted = profile.enabled.includes(addon.id);
    const state = addonState(addon, plugins);
    if (state === 'missing') {
      if (wanted) {
        missing.push(addon);
      }
      continue;
    }
    if (wanted !== (state === 'on')) {
      steps.push({ action: wanted ? 'enable' : 'disable', plugin: pluginId(addon), scope });
    }
  }
  return { steps, missing };
}

/** Profiles may not turn on two answer styles at once. */
export function profileProblems(catalog: Catalog): string[] {
  return catalog.profiles.flatMap((profile) => {
    const styles = profile.enabled.filter((id) => catalog.addons.find((addon) => addon.id === id)?.group === 'style');
    const unknown = profile.enabled.filter((id) => !catalog.addons.some((addon) => addon.id === id));
    return [...(styles.length > 1 ? [`${profile.title} turns on more than one answer style`] : []), ...unknown.map((id) => `${profile.title} names an unknown add-on ${id}`)];
  });
}
