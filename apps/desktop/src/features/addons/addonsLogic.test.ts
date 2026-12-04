import { describe, expect, it } from 'vitest';
import type { PluginInfo } from '../../bridge/types.ts';
import { addonState, CATALOG, pinnedSource, pluginId, profileProblems, profileSteps, toggleSteps, type Addon } from './addonsLogic.ts';

const addon = (id: string): Addon => CATALOG.addons.find((entry) => entry.id === id) as Addon;
const installed = (id: string, enabled: boolean): PluginInfo => ({ id: pluginId(addon(id)), name: id, marketplace: id, scope: 'user', version: null, path: '', enabled });

describe('add-on catalog', () => {
  it('pins every add-on to a full commit and keeps profiles consistent', () => {
    for (const entry of CATALOG.addons) {
      expect(entry.commit).toMatch(/^[0-9a-f]{40}$/);
      expect(pinnedSource(entry)).toBe(`${entry.repo}#${entry.commit}`);
    }
    expect(profileProblems(CATALOG)).toEqual([]);
    expect(profileProblems({ ...CATALOG, profiles: [{ id: 'x', title: 'X', summary: '', enabled: ['caveman', 'i-have-adhd', 'nope'] }] })).toEqual(['X turns on more than one answer style', 'X names an unknown add-on nope']);
  });

  it('reads the state from the installed plugins', () => {
    expect(addonState(addon('caveman'), [])).toBe('missing');
    expect(addonState(addon('caveman'), [installed('caveman', false)])).toBe('off');
    expect(addonState(addon('caveman'), [installed('caveman', true)])).toBe('on');
  });
});

describe('steps', () => {
  it('turning one answer style on turns the other off', () => {
    const plugins = [installed('caveman', false), installed('i-have-adhd', true), installed('ponytail', true)];
    expect(toggleSteps(CATALOG, addon('caveman'), true, 'local', plugins)).toEqual([
      { action: 'enable', plugin: 'caveman@caveman', scope: 'local' },
      { action: 'disable', plugin: 'i-have-adhd@i-have-adhd', scope: 'local' },
    ]);
    expect(toggleSteps(CATALOG, addon('ponytail'), false, 'user', plugins)).toEqual([{ action: 'disable', plugin: 'ponytail@ponytail', scope: 'user' }]);
  });

  it('a profile changes only what differs and reports what is not installed', () => {
    const economic = CATALOG.profiles.find((profile) => profile.id === 'economic');
    const normal = CATALOG.profiles.find((profile) => profile.id === 'normal');
    const plugins = [installed('caveman', false), installed('i-have-adhd', true)];
    const result = profileSteps(CATALOG, economic!, 'local', plugins);
    expect(result.steps).toEqual([
      { action: 'enable', plugin: 'caveman@caveman', scope: 'local' },
      { action: 'disable', plugin: 'i-have-adhd@i-have-adhd', scope: 'local' },
    ]);
    expect(result.missing.map((entry) => entry.id)).toEqual(['ponytail']);
    expect(profileSteps(CATALOG, normal!, 'local', plugins).steps).toEqual([{ action: 'disable', plugin: 'i-have-adhd@i-have-adhd', scope: 'local' }]);
  });
});
