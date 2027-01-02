import { describe, expect, it } from 'vitest';
import { isSettingsSectionId, SETTINGS_SECTION_ORDER, settingsPage, visibleSettingsSections } from './settingsSections';

const ids = (opts: Parameters<typeof visibleSettingsSections>[0]) =>
  visibleSettingsSections(opts).flatMap((group) => group.items).map((item) => item.id);

describe('settings navigation', () => {
  it('opens Models & providers for links to the old Providers page', () => {
    expect(ids({ isMac: true, devMode: true, legacyMode: true })).not.toContain('keys');
    expect(isSettingsSectionId('keys')).toBe(true);
    expect(settingsPage('keys')).toBe('models');
    expect(settingsPage('text')).toBe('text');
  });

  it('gives every section a unique id and label', () => {
    const sections = visibleSettingsSections({ isMac: true, devMode: true, legacyMode: true }).flatMap((group) => group.items);
    expect(new Set(sections.map((item) => item.id)).size).toBe(sections.length);
    expect(new Set(sections.map((item) => item.label)).size).toBe(sections.length);
    expect(SETTINGS_SECTION_ORDER).toEqual(sections.map((item) => item.id));
  });
});
