import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ACCENT_PRESETS } from '../accentTheme';
import { CUSTOM_THEME_PRESETS, customPalette } from '../customTheme';
import { searchSettings } from '../settingsSearch.svelte';
import { appStore } from '../stores.svelte';
import { activeNightlyArt, isNightlyBuild, nightlyArtBlock, nightlyArtOffered } from './availability';
import { moonlitLake } from './moonlitLake';

const platform = vi.hoisted(() => ({ android: false }));
vi.mock('../platform', async (importOriginal) => ({
  ...await importOriginal<typeof import('../platform')>(),
  get isAndroid() { return platform.android; },
}));

const theme = CUSTOM_THEME_PRESETS[0].theme;
beforeEach(() => {
  platform.android = false;
  Object.assign(appStore, {
    appVersion: '0.22.0-nightly.20261228', nightlyArtEnabled: true, appearanceMode: 'system', accentColor: null, customTheme: null, omarchyTheme: null,
  });
});

describe('nightly art', () => {
  it('belongs to installed nightlies on a computer', () => {
    for (const version of ['0.22.0-nightly.20261228', '0.22.0-nightly.20261228.1']) expect(isNightlyBuild(version), version).toBe(true);
    for (const version of ['', '0.21.0', '0.21.0-beta.1']) expect(isNightlyBuild(version), version).toBe(false);
    expect(nightlyArtOffered()).toBe(true);
    platform.android = true;
    expect(nightlyArtOffered()).toBe(false);
    expect(activeNightlyArt()).toBeNull();
  });

  it('waits for the saved choice and follows it', () => {
    appStore.nightlyArtEnabled = null;
    expect(activeNightlyArt()).toBeNull();
    appStore.nightlyArtEnabled = false;
    expect(activeNightlyArt()).toBeNull();
  });

  it('is drawn in every accent on offer, and in blue without one', () => {
    for (const { value } of ACCENT_PRESETS) {
      appStore.accentColor = value;
      expect(activeNightlyArt()).toBe(value);
    }
    for (const none of [null, '#FFFFFF', '#000000']) {
      appStore.accentColor = none;
      expect(activeNightlyArt()).toBe('#4F7FD8');
    }
  });

  it('is off for an accent it has not been drawn for, and comes back after', () => {
    appStore.accentColor = '#12AB34';
    expect(nightlyArtBlock()).toBe('accent');
    expect(activeNightlyArt()).toBeNull();
    appStore.accentColor = '#D9733B';
    expect(activeNightlyArt()).toBe('#D9733B');
  });

  it('is off in every theme, also with an accent it has', () => {
    appStore.accentColor = '#4F7FD8';
    appStore.appearanceMode = 'custom';
    appStore.customTheme = theme;
    expect(nightlyArtBlock()).toBe('theme');
    expect(activeNightlyArt()).toBeNull();
    appStore.omarchyTheme = customPalette(theme);
    for (const mode of ['system', 'omarchy'] as const) {
      appStore.appearanceMode = mode;
      expect(nightlyArtBlock()).toBe('omarchy');
      expect(activeNightlyArt()).toBeNull();
    }
    appStore.appearanceMode = 'dark';
    expect(activeNightlyArt()).toBe('#4F7FD8');
  });

  it('is found in search only where it is offered', () => {
    const found = () => searchSettings('nightly art', ['appearance']).map((entry) => entry.id);
    expect(found()).toContain('appearance-nightly-art');
    appStore.appVersion = '0.21.0';
    expect(found()).not.toContain('appearance-nightly-art');
  });

  it('draws the same finished picture every time', () => {
    expect(moonlitLake()).toEqual(moonlitLake());
    const { still, moving } = moonlitLake();
    const picture = still + moving;
    expect(picture).not.toMatch(/NaN|undefined|Infinity/);
    const ids = [...picture.matchAll(/ id="([^"]+)"/g)].map((match) => match[1]);
    expect(new Set(ids).size).toBe(ids.length);
    for (const [, used] of picture.matchAll(/url\(#([^)]+)\)/g)) expect(ids).toContain(used);
  });
});
