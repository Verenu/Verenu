import { describe, expect, it } from 'vitest';
import { isSettingsSectionId, SETTINGS_SECTION_ORDER, settingsPage, visibleSettingsSections } from './settingsSections';

const ids = (opts: Parameters<typeof visibleSettingsSections>[0]) =>
  visibleSettingsSections(opts).flatMap((group) => group.items).map((item) => item.id);

describe('settings navigation', () => {
  it('shows Sync without enabling developer features', () => {
    expect(ids({ isMac: false, devMode: false })).toContain('sync');
  });

  it('puts what most people need first', () => {
    const dictation = visibleSettingsSections({ isMac: false, devMode: false }).find((group) => group.group === 'Dictation');
    expect(dictation?.items.map((item) => item.id).slice(0, 4)).toEqual(['general', 'models', 'advanced', 'text']);
  });

  it('opens Models & providers for links to the old Providers page', () => {
    expect(ids({ isMac: true, devMode: true, legacyMode: true })).not.toContain('keys');
    expect(isSettingsSectionId('keys')).toBe(true);
    expect(settingsPage('keys')).toBe('models');
    expect(settingsPage('text')).toBe('text');
  });

  it('keeps Appearance and About in the App group', () => {
    const app = visibleSettingsSections({ isMac: false, devMode: false }).find((group) => group.group === 'App');
    expect(app?.items.map((item) => item.id)).toEqual(['appearance', 'about']);
  });

  it('gives every section a unique id and label', () => {
    const sections = visibleSettingsSections({ isMac: true, devMode: true, legacyMode: true }).flatMap((group) => group.items);
    expect(new Set(sections.map((item) => item.id)).size).toBe(sections.length);
    expect(new Set(sections.map((item) => item.label)).size).toBe(sections.length);
    expect(SETTINGS_SECTION_ORDER).toEqual(sections.map((item) => item.id));
  });
});
