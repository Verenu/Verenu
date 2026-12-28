// @vitest-environment happy-dom
import { tick } from 'svelte';
import { cleanup, fireEvent, render, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.fn();
const listeners = new Map<string, Set<(event: { payload: unknown }) => void>>();
vi.mock('../tauri', () => ({
  invoke: (...args: unknown[]) => invoke(...args),
  emit: async () => {},
  isTauriRuntime: () => true,
  listen: async (name: string, handler: (event: { payload: unknown }) => void) => {
    const set = listeners.get(name) ?? new Set();
    listeners.set(name, set.add(handler));
    return () => { set.delete(handler); };
  },
}));

import SetupFlowHarness from './SetupFlowHarness.svelte';
import type { SetupFlow } from './setupFlow.svelte';
import type { TryRecorder } from './tryRecorder.svelte';
import { appStore } from '../stores';
import { localSttStore } from '../localSttStore.svelte';
import { SETUP_PROGRESS_VERSION } from './setupProgress';

const model = (id: string, size_mb: number) => ({ id, name: id, size_mb, is_downloaded: false, is_downloading: false, install_kind: 'managed' });

/** Backend double. Downloads wait until the test finishes them. */
function backend(options: { settings?: Record<string, unknown>; keys?: Record<string, boolean>; validation?: string; local?: boolean } = {}) {
  const settings: Record<string, unknown> = { ...options.settings };
  const keys: Record<string, boolean> = { ...options.keys };
  const models = [model('parakeet-v3', 456), model('moonshine-small', 99), model('sense-voice', 152), model('whisper-small', 465)];
  const downloads: Array<{ id: string; finish: () => void; fail: (why: string) => void }> = [];
  let downloading: string | null = null;
  invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    switch (command) {
      case 'get_all_settings': return { ...settings };
      case 'get_setting': return settings[args.key as string] ?? null;
      case 'set_setting': case 'save_setting': settings[args.key as string] = args.value; return undefined;
      case 'save_model_settings_if_unchanged': {
        for (const [key, value] of Object.entries(args.expected as object)) {
          if (JSON.stringify(settings[key] ?? null) !== JSON.stringify(value)) throw new Error('Settings changed while you were editing. Reload them before saving.');
        }
        Object.assign(settings, args.values);
        return undefined;
      }
      case 'get_api_key_status': return { ...keys };
      case 'save_api_key': keys[args.provider as string] = true; return undefined;
      case 'validate_api_key': return { ok: options.validation !== 'invalid', status: options.validation ?? 'valid', message: '' };
      case 'local_models_supported_on_this_platform': return options.local ?? true;
      case 'get_hardware_capabilities': return { total_ram_mb: 16000, free_ram_mb: 8000, gpus: [] };
      case 'list_local_stt_models': return models.map((entry) => ({ ...entry, is_downloading: entry.id === downloading }));
      case 'get_local_transcription_state': return { current_model_id: null, is_loaded: false, is_loading: false, is_downloading: downloading !== null, downloading_model_id: downloading };
      case 'download_local_stt_model': {
        const id = args.modelId as string;
        downloading = id;
        return new Promise<void>((resolve, reject) => downloads.push({
          id,
          finish: () => { downloading = null; models.find((entry) => entry.id === id)!.is_downloaded = true; resolve(); },
          fail: (why) => { downloading = null; reject(new Error(why)); },
        }));
      }
      default: return undefined;
    }
  });
  return { settings, downloads };
}

async function start(): Promise<{ flow: SetupFlow; recorder: TryRecorder }> {
  let made: { flow: SetupFlow; recorder: TryRecorder } | undefined;
  render(SetupFlowHarness, { expose: (flow: SetupFlow, recorder: TryRecorder) => { made = { flow, recorder }; } });
  await made!.flow.load();
  return made!;
}

const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
const say = (name: string, payload: unknown) => listeners.get(name)?.forEach((handler) => handler({ payload }));

beforeEach(() => {
  invoke.mockReset();
  listeners.clear();
  localStorage.clear();
  appStore.isOnline = true;
  appStore.setupComplete = false;
  localSttStore.models = [];
  localSttStore.downloadError = {};
  localSttStore.state = { current_model_id: null, is_loaded: false, is_loading: false, is_downloading: false, downloading_model_id: null };
});
afterEach(cleanup);

/** Holding on longer than a tap. */
const sentence = () => new Promise((done) => setTimeout(done, 740));

describe('on-device speech', () => {
  it('downloads nothing until it is chosen', async () => {
    const { downloads } = backend();
    const { flow } = await start();
    expect(flow.engine).toBeNull();
    expect(flow.plan?.main.id).toBe('parakeet-v3');
    expect(downloads).toHaveLength(0);
    expect(flow.canDictate).toBe(false);
  });

  it('unlocks dictation on the starter model, then fetches the main one behind it', async () => {
    const { downloads, settings } = backend();
    const { flow } = await start();
    flow.chooseDevice();
    flow.go('try');
    await waitFor(() => expect(downloads.map((item) => item.id)).toEqual(['moonshine-small']));
    expect(flow.canDictate).toBe(false);
    downloads[0].finish();
    await waitFor(() => expect(flow.canDictate).toBe(true));
    expect(settings.transcription_default_model).toBe('local/parakeet-v3');
    expect(settings.transcription_fallback_models).toEqual(['local/moonshine-small']);
    expect(settings.cleanup_intensity).toBe('rules');
    await waitFor(() => expect(downloads.map((item) => item.id)).toEqual(['moonshine-small', 'parakeet-v3']));
    downloads[1].finish();
    await waitFor(() => expect(localSttStore.models.find((entry) => entry.id === 'parakeet-v3')?.is_downloaded).toBe(true));
    expect(downloads).toHaveLength(2);
  });

  it('waits after a failed download and picks up again when the connection returns', async () => {
    const { downloads } = backend();
    const { flow } = await start();
    flow.chooseDevice();
    await waitFor(() => expect(downloads).toHaveLength(1));
    appStore.isOnline = false;
    downloads[0].fail('No internet connection');
    await waitFor(() => expect(flow.failedDownload?.id).toBe('moonshine-small'));
    expect(downloads).toHaveLength(1);
    appStore.isOnline = true;
    await waitFor(() => expect(downloads).toHaveLength(2));
    expect(downloads[1].id).toBe('moonshine-small');
  });

  it('continues the download for someone who quit halfway', async () => {
    const { downloads } = backend({ settings: { setup_progress: { version: 2, step: 4, provider: 'local', downloading: true } } });
    const { flow } = await start();
    expect(flow.scene).toBe('try');
    expect(flow.engine).toBe('device');
    await waitFor(() => expect(downloads).toHaveLength(1));
  });

  it('offers Intel Macs the one model that runs there', async () => {
    backend({ local: false });
    const { flow } = await start();
    expect(flow.plan).toEqual({ main: { id: 'whisper-small', sizeMb: 465 }, starter: null });
  });
});

describe('saved progress', () => {
  const progress = (step: number, provider: string) => ({ settings: { setup_progress: { version: SETUP_PROGRESS_VERSION, step, provider, downloading: provider === 'local' } } });
  /** Holds back the first answer about saved keys. */
  function slowKeys() {
    const answer = invoke.getMockImplementation()!;
    let release!: () => void;
    const held = new Promise<void>((resolve) => { release = resolve; });
    let first = true;
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command !== 'get_api_key_status' || !first) return answer(command, args);
      first = false;
      const before = await answer(command, args);
      await held;
      return before;
    });
    return release;
  }

  it('resumes a local setup without waiting for the credential store', async () => {
    backend(progress(4, 'local'));
    slowKeys();
    const { flow } = await start();
    expect(flow.scene).toBe('try');
  });

  it('keeps the further step while the saved key cannot be read, until they move on', async () => {
    const { settings } = backend({ ...progress(4, 'groq'), keys: { groq: true } });
    const release = slowKeys();
    const { flow } = await start();
    expect(flow.scene).toBe('engine');
    await tick();
    expect(settings.setup_progress).toMatchObject({ step: 4, provider: 'groq' });
    release();
    await waitFor(() => expect(flow.engineReady).toBe(true));
    expect(settings.setup_progress).toMatchObject({ step: 4, provider: 'groq' });
    flow.go('key');
    await waitFor(() => expect(settings.setup_progress).toMatchObject({ step: 2, provider: 'groq' }));
  });

  it('ignores an old answer about keys once a newer one arrived', async () => {
    backend(progress(2, 'groq'));
    const release = slowKeys();
    const { flow } = await start();
    expect(await flow.saveKey('gsk_test')).toBe(true);
    release();
    await new Promise((done) => setTimeout(done, 20));
    expect(flow.hasKey).toBe(true);
  });

  it.each([{ step: 5, provider: 'local' }, { version: 2, step: 6, provider: 'local' }])('starts no download that was not agreed to: %j', async (saved) => {
    const { downloads } = backend({ settings: { setup_progress: saved } });
    const { flow } = await start();
    expect(flow.scene).toBe('engine');
    await new Promise((done) => setTimeout(done, 20));
    expect(downloads).toHaveLength(0);
  });
});

describe('terms', () => {
  it('takes only the first answer', async () => {
    backend();
    const { flow } = await start();
    const accepted = flow.answerTerms(true);
    expect(flow.answering).toBe(true);
    expect(await flow.answerTerms(false)).toBe(false);
    await accepted;
    expect(calls('skip_consent')).toHaveLength(0);
    expect(flow.answering).toBe(false);
  });
});

describe('own key', () => {
  it('unlocks dictation once the key is saved', async () => {
    const { settings } = backend();
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    expect(flow.readiness.kind).toBe('needs-key');
    expect(await flow.saveKey('  gsk_test  ')).toBe(true);
    expect(calls('save_api_key')).toEqual([{ provider: 'groq', key: 'gsk_test' }]);
    await waitFor(() => expect(flow.canDictate).toBe(true));
    expect(settings.transcription_default_model).toBe('groq/whisper-large-v3-turbo');
    expect(settings.cleanup_intensity).toBe('medium');
  });

  it('stays locked when the provider refuses the key', async () => {
    backend({ validation: 'invalid' });
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    expect(await flow.saveKey('gsk_wrong')).toBe(false);
    expect(flow.readiness.kind).toBe('key-rejected');
    expect(flow.canDictate).toBe(false);
  });

  it('accepts a key that cannot be checked right now', async () => {
    backend({ validation: 'unknown' });
    const { flow } = await start();
    flow.chooseKey('google');
    expect(await flow.saveKey('key')).toBe(true);
  });
});

describe('saved settings', () => {
  const saved = { transcription_default_model: 'groq/whisper-large-v3', cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_enabled: false, cleanup_intensity: 'high' };

  it('keeps the models someone already chose', async () => {
    const { settings } = backend({ settings: saved, keys: { groq: true } });
    const { flow } = await start();
    expect(flow.engine).toBe('saved');
    expect(flow.cleanupLevel).toBe('none');
    expect(await flow.finish()).toBe(true);
    expect(settings.transcription_default_model).toBe('groq/whisper-large-v3');
    expect(settings.cleanup_intensity).toBe('high');
    expect(settings.cleanup_enabled).toBe(false);
  });

  it('refuses to overwrite a change made outside setup', async () => {
    const { settings } = backend({ settings: saved, keys: { groq: true } });
    const { flow } = await start();
    settings.default_tone = 'formal';
    expect(await flow.finish()).toBe(false);
    expect(flow.conflict).toBe(true);
    // A later choice must not wipe the message that explains why nothing saves.
    flow.saveChoices();
    expect(flow.saveError).toContain('Settings changed outside setup');
    expect(settings.setup_complete).toBeUndefined();
    expect(appStore.setupComplete).toBe(false);
  });
});

describe('finishing', () => {
  it('remembers the main model when setup ends before it arrives', async () => {
    const { downloads, settings } = backend();
    const { flow } = await start();
    flow.chooseDevice();
    flow.go('try');
    await waitFor(() => expect(downloads).toHaveLength(1));
    downloads[0].finish();
    await waitFor(() => expect(flow.canDictate).toBe(true));
    expect(await flow.finish()).toBe(true);
    expect(settings.setup_complete).toBe(true);
    expect(localStorage.getItem('verenu-speech-upgrade')).toBe('parakeet-v3');
  });

  it('lets someone leave without an engine and writes no models', async () => {
    const { settings } = backend();
    const { flow } = await start();
    expect(await flow.finish()).toBe(true);
    expect(settings.transcription_default_model).toBeUndefined();
    expect(settings.setup_complete).toBe(true);
  });
});

describe('after a restart', () => {
  it('still knows which model to fetch once the starter works', async () => {
    const { downloads } = backend();
    const { flow } = await start();
    flow.chooseDevice();
    flow.go('try');
    await waitFor(() => expect(downloads).toHaveLength(1));
    downloads[0].finish();
    await waitFor(() => expect(flow.canDictate).toBe(true));
    expect(localStorage.getItem('verenu-speech-upgrade')).toBe('parakeet-v3');
  });

  it('does not ask for the same test twice, but still asks for the first choices', async () => {
    const { settings } = backend({ keys: { groq: true } });
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('try');
    flow.firstWords = 'Hello there.';
    await waitFor(() => expect(settings.setup_progress).toEqual({ version: 2, step: 5, provider: 'groq' }));
  });
});

describe('test dictation', () => {
  async function ready() {
    backend({ keys: { groq: true } });
    const made = await start();
    made.flow.chooseKey('groq');
    made.flow.go('try');
    await waitFor(() => expect(made.flow.canDictate).toBe(true));
    return made;
  }

  it('never records without an engine', async () => {
    backend();
    const { recorder } = await start();
    await recorder.start();
    expect(calls('start_setup_try_recording')).toHaveLength(0);
  });

  it('allows practice while the model downloads, and throws that audio away', async () => {
    const { downloads } = backend();
    const { flow, recorder } = await start();
    flow.chooseDevice();
    flow.go('try');
    await waitFor(() => expect(downloads).toHaveLength(1));
    await recorder.start();
    expect(recorder.practicing).toBe(true);
    await sentence();
    await recorder.stop();
    expect(recorder.practiced).toBe(1);
    expect(calls('discard_setup_try_recording')).toHaveLength(1);
    expect(calls('stop_setup_try_recording')).toHaveLength(0);
  });

  it('writes what was said when the model arrives during practice', async () => {
    const { downloads } = backend();
    const { flow, recorder } = await start();
    flow.chooseDevice();
    flow.go('try');
    await waitFor(() => expect(downloads).toHaveLength(1));
    await recorder.start();
    downloads[0].finish();
    await waitFor(() => expect(flow.canDictate).toBe(true));
    await sentence();
    await recorder.stop();
    expect(calls('stop_setup_try_recording')).toHaveLength(1);
  });

  it('records while the shortcut is held and shows the text', async () => {
    const { flow, recorder } = await ready();
    const { hotkeyCodes } = await import('../hotkey.svelte');
    for (const code of hotkeyCodes()) await fireEvent.keyDown(window, { code });
    await waitFor(() => expect(recorder.phase).toBe('listening'));
    await sentence();
    await fireEvent.keyUp(window, { code: hotkeyCodes()[0] });
    await waitFor(() => expect(calls('stop_setup_try_recording')).toHaveLength(1));
    expect(recorder.phase).toBe('working');
    say('verenu:transcribed', 'Hello there.');
    expect(recorder.phase).toBe('done');
    expect(flow.firstWords).toBe('Hello there.');
  });

  it('throws a quick tap away instead of transcribing it', async () => {
    const { recorder } = await ready();
    await recorder.start();
    await recorder.stop();
    expect(recorder.phase).toBe('idle');
    expect(calls('discard_setup_try_recording')).toHaveLength(1);
    expect(calls('stop_setup_try_recording')).toHaveLength(0);
    await waitFor(() => expect(recorder.tooQuick).toBe(true));
    await recorder.start();
    expect(recorder.tooQuick).toBe(false);
  });

  it('does not call a double-tap or a lost window too quick', async () => {
    const { recorder } = await ready();
    const settled = () => new Promise((done) => setTimeout(done, 600));
    await recorder.start(); await recorder.stop();
    await recorder.start(); await recorder.stop();
    await settled();
    expect(recorder.tooQuick).toBe(false);
    await recorder.start();
    await fireEvent.blur(window);
    await settled();
    expect(recorder.tooQuick).toBe(false);
    await recorder.start(); await recorder.stop();
    await waitFor(() => expect(recorder.tooQuick).toBe(true));
  });

  it('explains a tap that only the system-wide shortcut saw', async () => {
    const { recorder } = await ready();
    say('verenu:tap-hint', null);
    expect(recorder.tooQuick).toBe(true);
  });

  it('calls a recording the pipeline found too short a quick tap, not a failure', async () => {
    const { recorder } = await ready();
    await recorder.start();
    await sentence();
    await recorder.stop();
    say('verenu:error', 'Recording too short');
    expect(recorder.phase).toBe('idle');
    await waitFor(() => expect(recorder.tooQuick).toBe(true));
  });

  it('throws away a recording that was still starting when they left', async () => {
    const { recorder } = await ready();
    const answer = invoke.getMockImplementation()!;
    let opened!: (id: number) => void;
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => command === 'start_setup_try_recording'
      ? new Promise<number>((resolve) => { opened = resolve; }) : answer(command, args));
    recorder.visit(true);
    const starting = recorder.start();
    recorder.visit(false);
    opened(7);
    await starting;
    expect(calls('discard_setup_try_recording')).toEqual([{ recording: 7 }]);
    expect(recorder.phase).toBe('idle');
  });

  it('ends a recording that the native shortcut started when they leave', async () => {
    const { recorder } = await ready();
    say('pill-state', 'handsfree');
    expect(recorder.phase).toBe('listening');
    recorder.visit(false);
    expect(calls('discard_setup_try_recording')).toEqual([{ recording: null }]);
    recorder.visit(true);
    recorder.visit(false);
    expect(calls('discard_setup_try_recording')).toHaveLength(1);
  });

  it('does not show text from a try they left behind', async () => {
    const { flow, recorder } = await ready();
    await recorder.start();
    await sentence();
    await recorder.stop();
    recorder.visit(false);
    recorder.visit(true);
    say('verenu:transcribed', 'Too late.');
    expect(flow.firstWords).toBe('');
    expect(recorder.phase).toBe('idle');
  });

  it.each([['verenu:setup-try-ended', null], ['pill-snapshot', { state: 'idle' }]])('stops waiting when a try ends without text or an error (%s)', async (event, payload) => {
    const { flow, recorder } = await ready();
    await recorder.start();
    await sentence();
    await recorder.stop();
    expect(recorder.phase).toBe('working');
    say(event, payload);
    expect(recorder.phase).toBe('failed');
    expect(recorder.error?.kind).toBe('nothing-transcribed');
    await recorder.start();
    await sentence();
    await recorder.stop();
    say('verenu:transcribed', 'Second time lucky.');
    say(event, payload);
    expect(recorder.phase).toBe('done');
    expect(flow.firstWords).toBe('Second time lucky.');
  });

  it('keeps the reason when an error comes before the end of a try', async () => {
    const { recorder } = await ready();
    await recorder.start();
    await sentence();
    await recorder.stop();
    say('verenu:error', 'No speech detected');
    say('verenu:setup-try-ended', null);
    expect(recorder.error?.kind).toBe('no-speech');
  });

  it('explains a failure and can start over', async () => {
    const { recorder } = await ready();
    await recorder.start();
    await sentence();
    await recorder.stop();
    say('verenu:error', 'No speech detected');
    expect(recorder.phase).toBe('failed');
    expect(recorder.error?.message).toBeTruthy();
    await recorder.start();
    expect(recorder.error).toBeNull();
    expect(recorder.phase).toBe('listening');
  });
});
