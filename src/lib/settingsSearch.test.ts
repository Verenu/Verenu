import { beforeEach, describe, expect, it, vi } from 'vitest';
import { SETTINGS_SEARCH_ENTRIES, searchReason, searchSettings, searchStarts } from './settingsSearch.svelte';
import { SETTINGS_SECTION_ORDER } from './settingsSections';

const platform = vi.hoisted(() => ({ android: false }));
vi.mock('./platform', async (importOriginal) => ({
  ...await importOriginal<typeof import('./platform')>(),
  get isAndroid() { return platform.android; },
  isLinux: true,
}));
beforeEach(() => { platform.android = false; });

const visibleSections = ['general', 'text', 'keys', 'models', 'privacy', 'advanced', 'appearance', 'about'] as const;

describe('settings search', () => {
  it('keeps the offline pill setting out of desktop search', () => {
    const targets = searchSettings('hide pill', visibleSections).map((result) => result.target);
    expect(targets).not.toContain('general-hide-pill-offline');
  });

  it('finds the offline pill setting on Android', () => {
    platform.android = true;
    expect(searchSettings('hide pill', visibleSections)[0]).toMatchObject({
      target: 'general-hide-pill-offline',
    });
  });
  it('finds app access everywhere and browser apps only on desktop', () => {
    const targets = (query: string) => searchSettings(query, ['integrations']).map((entry) => entry.target);
    expect(targets('remove access')).toContain('app-access');
    expect(targets('browser apps')[0]).toBe('browser-apps');
    expect(targets('browser extension')[0]).toBe('browser-extension');
    expect(targets('agent prompt')[0]).toBe('agent-setup');
    platform.android = true;
    expect(targets('browser extension')).not.toContain('browser-extension');
    expect(targets('agent prompt')).not.toContain('agent-setup');
    expect(targets('remove access')).toContain('app-access');
    expect(targets('browser apps')).not.toContain('browser-apps');
  });

  it('says why a setting is listed only when its name does not', () => {
    const starts = searchStarts('muting my music');
    expect(starts).toEqual(expect.arrayContaining(['muting', 'mut', 'music']));
    const entry = { id: 'x', section: 'advanced' as const, label: 'Other sound', description: 'Lower or mute it while you talk', target: 'x', formerly: ['Mute audio'] };
    expect(searchReason(entry, starts)).toBe('Was called Mute audio');
    expect(searchReason({ ...entry, formerly: undefined }, starts)).toBe('Lower or mute it while you talk');
    expect(searchReason({ ...entry, label: 'Mute other sound' }, starts)).toBe('');
  });

  it('finds setting content instead of only section names', () => {
    expect(searchSettings('hotkey', visibleSections)[0]).toMatchObject({
      section: 'general',
      target: 'general-hotkey',
    });
  });

  it('routes voice command searches to the Text voice commands row', () => {
    for (const query of ['voice commands', 'spoken punctuation', 'scratch that', 'line break']) {
      expect(searchSettings(query, visibleSections)[0]).toMatchObject({
        section: 'text',
        target: 'text-voice-commands',
      });
    }
  });

  it('finds a specific model and routes it to the relevant model task', () => {
    expect(searchSettings('gpt transcribe', visibleSections)[0]).toMatchObject({
      label: 'GPT Transcribe',
      section: 'models',
      target: 'models-transcription',
    });
  });

  it('routes color searches to the accent picker', () => {
    expect(searchSettings('orange', visibleSections)[0]).toMatchObject({
      section: 'appearance',
      target: 'appearance-accent-card',
    });
  });

  it('keeps the theme gallery out of Android search, where it is not shown', () => {
    platform.android = true;
    expect(searchSettings('create theme', visibleSections).map((entry) => entry.target)).not.toContain('appearance-themes');
  });

  it('routes theme and font searches to the Appearance section', () => {
    expect(searchSettings('create theme', visibleSections)[0]).toMatchObject({ section: 'appearance', target: 'appearance-themes' });
    expect(searchSettings('monospace', visibleSections)[0]).toMatchObject({ section: 'appearance', target: 'appearance-font' });
    expect(searchSettings('dark mode', visibleSections).map((entry) => entry.section)).toContain('appearance');
  });

  it('does not return results from hidden settings sections', () => {
    expect(searchSettings('notification test', visibleSections)).toEqual([]);
  });

  it('routes microphone mute-button dictation to Microphone and sound', () => {
    expect(searchSettings('mute button dictation', visibleSections)[0]).toMatchObject({
      section: 'advanced',
      target: 'audio-mic-mute-button',
    });
  });

  it('finds renamed settings by the name they used to have', () => {
    for (const [query, target] of [
      ['Automatic caps lock detection', 'text-caps-lock'],
      ['Mute PC audio', 'audio-system-mute'],
      ['Volume of audio while dictating', 'audio-system-mute'],
      ['Pause media while dictating', 'audio-system-mute'],
      ['Start on boot', 'general-startup'],
      ['Microphone device', 'general-microphone'],
      ['Allow Verenu service checks', 'privacy-service-checks'],
      ['Share pseudonymous product analytics', 'privacy-analytics'],
      ['App Mappings', 'general-legacy'],
      ['Snippets', 'general-legacy'],
    ] as const) {
      const [first] = searchSettings(query, visibleSections);
      expect(first?.target, query).toBe(target);
    }
  });

  it('answers a plain sentence with the closest settings', () => {
    const targets = (query: string) => searchSettings(query, visibleSections).slice(0, 3).map((entry) => entry.target);
    expect(targets('stop it muting my music')).toContain('audio-system-mute');
    expect(targets('turn off cleanup')[0]).toBe('text-cleanup');
    expect(targets('why does it not work')[0]).toBe('models-status');
    expect(targets('delete history')[0]).toBe('privacy-history');
    expect(targets('gemini')[0]).toBe('api-key-google');
    expect(targets('stop it muting my music')).toContain('audio-system-mute');
    expect(targets('how do i change my shortcut')).toContain('general-hotkey');
    expect(searchSettings('zzzz qqqq', visibleSections)).toEqual([]);
  });

  it('finds synchronous muting by its name and routes it to sync', () => {
    expect(searchSettings('synchronous muting', ['sync'])[0]).toMatchObject({
      label: 'Silence my other devices while I dictate',
      section: 'sync',
      target: 'sync-muting',
    });
  });

  it.each(['let other devices mute this one', 'mute this device', 'allow mute'])('finds the permission to be muted with "%s"', (query) => {
    expect(searchSettings(query, ['sync'])[0]).toMatchObject({ label: 'Let my other devices silence this one', section: 'sync', target: 'sync-mute-allowed' });
  });

  it.each(['pause music on this device', 'when silenced', 'only mute'])('finds what happens to a silenced device with "%s"', (query) => {
    expect(searchSettings(query, ['sync'])[0]).toMatchObject({ section: 'sync', target: 'sync-pause-media' });
  });

  it('offers both directions to someone who only types "mute"', () => {
    const labels = searchSettings('mute my devices', ['sync']).map((entry) => entry.label);
    expect(labels).toEqual(expect.arrayContaining(['Silence my other devices while I dictate', 'Let my other devices silence this one']));
  });

  it('routes LAN device sync search to paired devices', () => {
    expect(searchSettings('LAN device sync', ['sync'])[0]).toMatchObject({
      label: 'LAN device sync',
      section: 'sync',
      target: 'sync-paired',
    });
  });

  it('finds the Android pill settings only on Android', () => {
    expect(searchSettings('pill', visibleSections, 24, true).map((entry) => entry.id)).toEqual(
      expect.arrayContaining(['general-pill-position', 'general-pill-dock-position']),
    );
    expect(searchSettings('pill', visibleSections, 24, false).map((entry) => entry.id)).toEqual(['appearance-pill-edge']);
    expect(searchSettings('pill', visibleSections, 24, true).map((entry) => entry.id)).not.toContain('appearance-pill-edge');
    expect(searchSettings('gboard mic button', visibleSections, 24, true)[0].target).toBe('general-pill-position');
    expect(searchSettings('Pill position without a keyboard', visibleSections, 24, true)[0].target).toBe('general-pill-dock-position');
    for (const query of ['Open at startup', 'Open models folder', 'Add another service', 'Copy last dictation', 'Capitals while Caps Lock is on']) {
      expect(searchSettings(query, visibleSections, 24, true).map((entry) => entry.target)).not.toContain(searchSettings(query, visibleSections, 24, false)[0].target);
    }
  });
});

const sources = Object.values(
  import.meta.glob(['./components/**/*.svelte', './legal/*.svelte', './views/Style.svelte'], { query: '?raw', import: 'default', eager: true }),
).join('\n');

describe('settings search targets', () => {
  // These two rows build their target from the task name.
  const entries = SETTINGS_SEARCH_ENTRIES.filter((entry) => !['models-transcription', 'models-cleanup'].includes(entry.target));

  it('points every entry at a known section', () => {
    for (const entry of SETTINGS_SEARCH_ENTRIES) {
      expect(SETTINGS_SECTION_ORDER, entry.id).toContain(entry.section);
    }
  });

  it('points every entry at a data-setting-target rendered by a component', () => {
    const missing = entries.filter((entry) => {
      if (entry.target.startsWith('api-key-')) return !sources.includes('api-key-${');
      // A row component can receive the target as a prop instead of rendering the attribute itself.
      return !sources.includes(`data-setting-target="${entry.target}"`) && !sources.includes(`target="${entry.target}"`) && !sources.includes(`target: '${entry.target}'`);
    });
    expect(missing.map((entry) => `${entry.id} -> ${entry.target}`)).toEqual([]);
  });
});
