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
import Choices from './scenes/Choices.svelte';
import type { SetupFlow } from './setupFlow.svelte';
import type { TryRecorder } from './tryRecorder.svelte';
import { appStore } from '../stores';
import { localSttStore } from '../localSttStore.svelte';
import { cancelLocalLlmRuntimeDownload, localLlmStore, startLocalLlmListeners } from '../localLlmStore.svelte';
import { cleanupDownload, resumeCleanupDownload } from './cleanupDownload.svelte';
import Key from './scenes/Key.svelte';
import Extras from './scenes/Extras.svelte';
import CleanupModel from './scenes/CleanupModel.svelte';
import { SETUP_PROGRESS_VERSION } from './setupProgress';

const model = (id: string, size_mb: number) => ({ id, name: id, size_mb, is_downloaded: false, is_downloading: false, install_kind: 'managed' });

/** Backend double. Downloads wait until the test finishes them. */
function backend(options: { settings?: Record<string, unknown>; keys?: Record<string, boolean>; validation?: string; local?: boolean; ramMb?: number; cleanupHere?: string; engineHere?: boolean } = {}) {
  const settings: Record<string, unknown> = { ...options.settings };
  const keys: Record<string, boolean> = { ...options.keys };
  const models = [model('parakeet-v3', 456), model('moonshine-small', 99), model('sense-voice', 152), model('whisper-small', 465)];
  const downloads: Array<{ id: string; finish: () => void; fail: (why: string) => void }> = [];
  let downloading: string | null = null;
  const cleanupModels = [['qwen2.5-3b-instruct', 1960], ['qwen2.5-1.5b-instruct', 1080], ['qwen2.5-0.5b-instruct', 430]]
    .map(([id, size]) => ({ ...model(id as string, size as number), is_downloaded: id === options.cleanupHere }));
  const engine = { installed: options.engineHere ?? false, is_downloading: false, backend: 'vulkan', approx_download_mb: 30 };
  let cleanupDownloading: string | null = null;
  /** The engine and the model arrive, or fail, on their own. */
  const ai = {
    async end(part: 'model' | 'engine', error?: string) {
      const id = cleanupDownloading;
      if (part === 'engine') { engine.is_downloading = false; engine.installed = !error; } else {
        cleanupDownloading = null;
        if (!error) cleanupModels.find((entry) => entry.id === id)!.is_downloaded = true;
      }
      say(`local-llm-${part === 'engine' ? 'runtime' : 'model'}-download-${error ? 'failed' : 'complete'}`, { model_id: id, error: error ?? null });
      await sentence();
    },
  };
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
      case 'get_hardware_capabilities': return { total_ram_mb: options.ramMb ?? 16000, free_ram_mb: 8000, gpus: [] };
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
      case 'list_local_llm_models': return cleanupModels.map((entry) => ({ ...entry, is_downloading: entry.id === cleanupDownloading }));
      case 'get_local_llm_state': return { current_model_id: null, is_loaded: false, is_loading: false, is_downloading: cleanupDownloading !== null, downloading_model_id: cleanupDownloading, endpoint: null };
      case 'get_local_llm_runtime_info': return { ...engine };
      case 'download_local_llm_model': {
        if (!engine.installed) engine.is_downloading = true;
        if (!cleanupModels.find((entry) => entry.id === args.modelId)!.is_downloaded) cleanupDownloading = args.modelId as string;
        return undefined;
      }
      case 'cancel_local_llm_model_download': if (cleanupDownloading) void ai.end('model', 'Download cancelled'); return undefined;
      case 'cancel_local_llm_runtime_download': if (engine.is_downloading) void ai.end('engine', 'Download cancelled'); return undefined;
      case 'get_default_cleanup_prompt': return `Rule for ${args.intensity}`;
      default: return undefined;
    }
  });
  return { settings, downloads, ai };
}

async function start({ shown = true } = {}): Promise<{ flow: SetupFlow; recorder: TryRecorder }> {
  let made: { flow: SetupFlow; recorder: TryRecorder } | undefined;
  render(SetupFlowHarness, { shown, expose: (flow: SetupFlow, recorder: TryRecorder) => { made = { flow, recorder }; } });
  await made!.flow.load();
  return made!;
}

const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
const say = (name: string, payload: unknown) => listeners.get(name)?.forEach((handler) => handler({ payload }));

beforeEach(() => {
  // happy-dom's Web Animations reject when Svelte cancels a transition; finish them at once instead.
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation;
  };
  invoke.mockReset();
  listeners.clear();
  localStorage.clear();
  appStore.isOnline = true;
  appStore.setupComplete = false;
  localSttStore.models = [];
  cleanupDownload.forget();
  Object.assign(localLlmStore, { models: [], downloadError: {}, runtimeError: undefined, downloadProgress: {}, downloadStage: {} });
  localLlmStore.state = { current_model_id: null, is_loaded: false, is_loading: false, is_downloading: false, downloading_model_id: null, endpoint: null };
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
    const { downloads } = backend({ settings: { setup_progress: { version: 2, step: 4, provider: 'local', downloading: ['moonshine-small', 'parakeet-v3'] } } });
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

describe('changing the language after choosing on-device speech', () => {
  /** Too little memory for Whisper, the only model here that knows Swahili. */
  const small = { ramMb: 3300 };
  const settled = () => new Promise((done) => setTimeout(done, 20));
  async function speaking(options: Parameters<typeof backend>[0] = {}) {
    const made = backend(options);
    const { flow, recorder } = await start();
    flow.chooseDevice();
    flow.go('try');
    // Every model the plan names arrives, one after the other.
    for (let done = 0; done < (flow.plan?.starter ? 2 : 1); done++) {
      await waitFor(() => expect(made.downloads).toHaveLength(done + 1));
      made.downloads[done].finish();
    }
    await waitFor(() => expect(flow.canDictate).toBe(true));
    flow.firstWords = 'Hello there.';
    flow.go('choices');
    return { ...made, flow, recorder };
  }
  const choices = (flow: SetupFlow, onkey = vi.fn()) => ({ onkey, ...render(Choices, { flow, onnext: vi.fn(), onkey }) });

  it('never saves a cloud service because the language has no model here', async () => {
    const { flow, settings } = await speaking(small);
    const before = settings.transcription_default_model;
    expect(before).toMatch(/^local\//);
    flow.language = 'sw';
    await settled();
    expect(flow.plan).toBeNull();
    expect(await flow.finish()).toBe(false);
    expect(flow.saveError).toContain('Swahili');
    expect(settings.transcription_default_model).toBe(before);
    expect(settings.transcription_provider).toBe('local');
    expect(settings.setup_complete).toBeUndefined();
    expect(appStore.setupComplete).toBe(false);
  });

  it('keeps them on the step and says why, until they pick another language or a service', async () => {
    const { flow } = await speaking(small);
    const { getByRole, getByTestId, queryByTestId, onkey } = choices(flow);
    const next = getByRole('button', { name: 'Continue' }) as HTMLButtonElement;
    expect(next.disabled).toBe(false);
    flow.language = 'sw';
    await tick();
    expect(next.disabled).toBe(true);
    expect(getByTestId('language-blocked').textContent).toContain('understands Swahili');
    await fireEvent.click(getByRole('button', { name: 'Use a cloud service' }));
    expect(onkey).toHaveBeenCalledOnce();
    flow.language = 'en';
    await tick();
    expect(next.disabled).toBe(false);
    expect(queryByTestId('language-blocked')).toBeNull();
  });

  it('writes a service only once they choose one', async () => {
    const { flow, settings } = await speaking({ ...small, keys: { groq: true } });
    flow.language = 'sw';
    await settled();
    expect(settings.transcription_provider).toBe('local');
    flow.chooseKey('groq');
    await waitFor(() => expect(settings.transcription_default_model).toBe('groq/whisper-large-v3-turbo'));
    expect(await flow.finish()).toBe(true);
  });

  it('says so on the first choice too, before anything was downloaded', async () => {
    backend(small);
    const { flow } = await start();
    flow.language = 'sw';
    await tick();
    expect(flow.unsupportedLanguage).toBe('Swahili');
    flow.language = 'en';
    await tick();
    expect(flow.unsupportedLanguage).toBe('');
  });

  it('asks before downloading a model for another language', async () => {
    const { flow, downloads } = await speaking();
    const before = downloads.length;
    const { getByRole, getByTestId } = choices(flow);
    flow.language = 'ja';
    await settled();
    expect(flow.plan?.main.id).toBe('sense-voice');
    expect(downloads).toHaveLength(before);
    expect((getByRole('button', { name: 'Continue' }) as HTMLButtonElement).disabled).toBe(true);
    expect(getByTestId('language-download').textContent).toContain('Japanese');
    await fireEvent.click(getByRole('button', { name: 'Download, 152 MB' }));
    await waitFor(() => expect(downloads[before]?.id).toBe('sense-voice'));
    expect((getByRole('button', { name: 'Continue' }) as HTMLButtonElement).disabled).toBe(false);
  });

  it('downloads nothing for a language changed on the way back to the first choice', async () => {
    const { downloads } = backend();
    const { flow } = await start();
    flow.chooseDevice();
    flow.go('try');
    await waitFor(() => expect(downloads.map((item) => item.id)).toEqual(['moonshine-small']));
    flow.go('engine', 'jumped');
    flow.language = 'ja';
    downloads[0].finish();
    await settled();
    expect(downloads).toHaveLength(1);
    expect(await flow.finish()).toBe(true);
    expect(localStorage.getItem('verenu-speech-upgrade')).not.toBe('sense-voice');
  });

  it('forgets no approval and assumes none after a restart', async () => {
    const { settings } = await speaking();
    await waitFor(() => expect(settings.setup_progress).toMatchObject({ downloading: ['moonshine-small', 'parakeet-v3'] }));
    cleanup();
    const { downloads } = backend({ settings: { transcription_language: 'ja', setup_progress: settings.setup_progress } });
    const { flow } = await start();
    await settled();
    expect(downloads).toHaveLength(0);
    expect(flow.scene).toBe('engine');
  });
});

describe('saved progress', () => {
  const progress = (step: number, provider: string) => ({ settings: { setup_progress: { version: SETUP_PROGRESS_VERSION, step, provider, ...(provider === 'local' ? { downloading: ['moonshine-small', 'parakeet-v3'] } : {}) } } });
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

describe('on-device AI clean-up', () => {
  const READY = { setup_progress: { version: 3, step: 5, provider: 'local', downloading: ['parakeet-v3'] } };
  const open = async (options: Parameters<typeof backend>[0] = {}) => {
    const made = backend({ ...options, settings: { ...READY, ...options.settings } });
    const stop = startLocalLlmListeners();
    await tick();
    const { flow } = await start();
    flow.chooseDevice();
    // Dictation works from here on, which is what lets the choices be saved.
    await waitFor(() => expect(made.downloads.length).toBeGreaterThan(0));
    made.downloads[0].finish();
    await waitFor(() => expect(flow.engineReady).toBe(true));
    return { ...made, flow, stop };
  };
  const asked = () => calls('download_local_llm_model').map((args) => args.modelId);

  it('fetches nothing by itself, and skipping it leaves the built-in rules', async () => {
    const { flow, settings, stop } = await open();
    expect(flow.cleanupOffer?.id).toBe('qwen2.5-3b-instruct');
    expect(cleanupDownload.missingMb(flow.cleanupOffer!)).toBe(1990);
    expect(await flow.finish()).toBe(true);
    expect(asked()).toEqual([]);
    expect(settings.cleanup_intensity).toBe('rules');
    stop();
  });

  it('can be used for the choices at once, and is ready only with its engine', async () => {
    const { flow, settings, ai, stop } = await open();
    flow.downloadCleanup();
    expect(flow.cleanupLevel).toBe('medium');
    expect(flow.canRewrite).toBe(true);
    await waitFor(() => expect(settings.cleanup_intensity).toBe('medium'));
    expect(settings.cleanup_default_model).toBe('local/qwen2.5-3b-instruct');
    await ai.end('model');
    expect(flow.localCleanupReady).toBe(false);
    expect(cleanupDownload.running).toBe(true);
    await ai.end('engine');
    expect(flow.localCleanupReady).toBe(true);
    expect(asked()).toHaveLength(1);
    stop();
  });

  it('says why it stopped, waits for the person, and fetches only what is missing', async () => {
    const { flow, ai, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await ai.end('model');
    await ai.end('engine', 'no space left on device');
    expect(cleanupDownload.error).toBeTruthy();
    expect(asked()).toHaveLength(1);
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    expect(cleanupDownload.error).toBeNull();
    await ai.end('engine');
    expect(flow.localCleanupReady).toBe(true);
    stop();
  });

  it('offers to try the engine again while the model still comes down', async () => {
    const { flow, ai, stop } = await open();
    const row = render(CleanupModel, { flow });
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await ai.end('engine', 'no space left on device');
    expect(localLlmStore.state.is_downloading).toBe(true);
    expect(row.container.textContent).toContain('Basic clean-up runs');
    flow.cleanup = 'none';
    await waitFor(() => expect(row.container.textContent).not.toContain('Basic clean-up runs'));
    flow.cleanup = 'medium';
    await fireEvent.click(row.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    expect(row.queryByRole('button', { name: 'Try again' })).toBeNull();
    expect(calls('cancel_local_llm_model_download')).toHaveLength(0);
    await ai.end('engine');
    await ai.end('model');
    expect(flow.localCleanupReady).toBe(true);
    stop();
  });

  it('goes back to the built-in rules when cancelled, and stays cancelled', async () => {
    const { flow, settings, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    flow.cancelCleanup();
    await sentence();
    expect(calls('cancel_local_llm_model_download')).toHaveLength(1);
    expect(calls('cancel_local_llm_runtime_download')).toHaveLength(1);
    expect(cleanupDownload.error).toBeNull();
    expect(asked()).toHaveLength(1);
    await waitFor(() => expect(settings.cleanup_intensity).toBe('rules'));
    expect(localStorage.getItem('verenu-cleanup-download')).toBeNull();
    stop();
  });

  it('stops a download that was only just asked for, and can start it again', async () => {
    const { flow, stop } = await open();
    const backendAnswer = invoke.getMockImplementation()!;
    let accept = () => {};
    invoke.mockImplementation(async (command: string, args: Record<string, unknown>) => {
      if (command === 'download_local_llm_model') await new Promise<void>((resolve) => { accept = resolve; });
      return backendAnswer(command, args);
    });
    flow.downloadCleanup();
    await waitFor(() => expect(asked()).toHaveLength(1));
    flow.cancelCleanup();
    await sentence();
    expect(calls('cancel_local_llm_model_download')).toHaveLength(0);
    accept();
    await waitFor(() => expect(calls('cancel_local_llm_model_download')).toHaveLength(1));
    expect(calls('cancel_local_llm_runtime_download')).toHaveLength(1);
    await sentence();
    expect(localLlmStore.state.is_downloading).toBe(false);
    expect(cleanupDownload.planned).toBeNull();
    invoke.mockImplementation(backendAnswer);
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    expect(asked()).toHaveLength(2);
    stop();
  });

  it('goes back to no clean-up at all when that is what they had', async () => {
    const { flow, stop } = await open();
    flow.cleanup = 'none';
    flow.downloadCleanup();
    expect(flow.cleanupLevel).toBe('medium');
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await waitFor(() => expect(flow.save).toBe('saved'));
    cleanup();
    const again = (await start()).flow;
    expect(again.cleanupLevel).toBe('medium');
    again.cancelCleanup();
    expect(again.cleanupLevel).toBe('none');
    await sentence();
    again.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await cancelLocalLlmRuntimeDownload();
    await waitFor(() => expect(again.cleanupLevel).toBe('none'));
    await sentence();
    stop();
  });

  it('keeps the level when they quit while looking at services', async () => {
    const { flow, settings, stop } = await open();
    flow.downloadCleanup();
    flow.cleanup = 'high';
    await waitFor(() => expect(settings.cleanup_intensity).toBe('high'));
    flow.chooseKey('groq');
    flow.go('key');
    await sentence();
    cleanup();
    expect((await start()).flow.cleanupLevel).toBe('high');
    stop();
  });

  it('does not fetch the engine again after it was stopped in Settings', async () => {
    const { flow, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await cancelLocalLlmRuntimeDownload();
    await sentence();
    expect(calls('cancel_local_llm_model_download')).toHaveLength(1);
    expect(localLlmStore.state.is_downloading).toBe(false);
    expect(asked()).toHaveLength(1);
    expect(flow.canRewrite).toBe(false);
    expect(flow.cleanupLevel).toBe('rules');
    expect(cleanupDownload.planned).toBeNull();
    stop();
  });

  it('waits for a cancelled download to end before it starts another', async () => {
    const { flow, ai, stop } = await open();
    const backendAnswer = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (command: string, args: Record<string, unknown>) =>
      command.startsWith('cancel_local_llm') ? undefined : backendAnswer(command, args));
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    flow.cancelCleanup();
    await waitFor(() => expect(calls('cancel_local_llm_model_download')).toHaveLength(1));
    flow.downloadCleanup();
    await sentence();
    expect(asked()).toHaveLength(1);
    await ai.end('model', 'Download cancelled');
    await ai.end('engine', 'Download cancelled');
    await waitFor(() => expect(asked()).toHaveLength(2));
    expect(cleanupDownload.error).toBeNull();
    stop();
  });

  it('keeps an unsaved level when the cleanup model arrives before the speech model', async () => {
    const { ai } = backend({ settings: READY });
    const stop = startLocalLlmListeners();
    await tick();
    const { flow } = await start();
    flow.chooseDevice();
    flow.downloadCleanup();
    flow.cleanup = 'high';
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await ai.end('model');
    await ai.end('engine');
    cleanupDownload.settle();
    expect(cleanupDownload.planned).toBeNull();
    cleanup();
    const again = await start();
    expect(again.flow.cleanupLevel).toBe('high');
    stop();
  });

  it('tries once more when it fails from a connection that is already back', async () => {
    const { flow, ai, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    cleanupDownload.reconnected();
    await ai.end('model', 'connection lost');
    cleanupDownload.settle();
    expect(asked()).toHaveLength(1);
    await ai.end('engine', 'connection lost');
    cleanupDownload.settle();
    await waitFor(() => expect(asked()).toHaveLength(2));
    await ai.end('model', 'connection lost');
    await ai.end('engine', 'connection lost');
    cleanupDownload.settle();
    await sentence();
    expect(asked()).toHaveLength(2);
    stop();
  });

  it('comes back to the level they wanted when it was not saved yet', async () => {
    cleanupDownload.planned = 'qwen2.5-3b-instruct';
    cleanupDownload.rememberLevel('medium');
    const { settings } = backend({ settings: {
      transcription_default_model: 'groq/whisper-large-v3', cleanup_default_model: 'local/qwen2.5-3b-instruct', cleanup_intensity: 'rules',
    }, keys: { groq: true } });
    const { flow } = await start();
    flow.go('choices');
    expect(flow.cleanupLevel).toBe('medium');
    await waitFor(() => expect(settings.cleanup_intensity).toBe('medium'));
  });

  it('tries again each time the connection returns after setup', async () => {
    const { flow, ai, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    expect(await flow.finish()).toBe(true);
    cleanup();
    await resumeCleanupDownload(false);
    expect(asked()).toHaveLength(1);
    await ai.end('model', 'connection lost');
    await ai.end('engine', 'connection lost');
    expect(cleanupDownload.error).toBeTruthy();
    await resumeCleanupDownload(false);
    expect(asked()).toHaveLength(1);
    await resumeCleanupDownload(true);
    expect(asked()).toHaveLength(2);
    stop();
  });

  it('tries a failed engine once more after a reconnect, when the model is done too', async () => {
    const { flow, ai, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    appStore.isOnline = false;
    await ai.end('engine', 'connection lost');
    appStore.isOnline = true;
    await sentence();
    cleanupDownload.settle();
    expect(asked()).toHaveLength(1);
    expect(cleanupDownload.error).toBeTruthy();
    appStore.isOnline = false; // gone again, so a try now would be wasted
    await ai.end('model');
    cleanupDownload.settle();
    await sentence();
    expect(asked()).toHaveLength(1);
    appStore.isOnline = true;
    await waitFor(() => expect(asked()).toHaveLength(2));
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await ai.end('engine', 'connection lost');
    cleanupDownload.settle();
    await sentence();
    expect(asked()).toHaveLength(2);
    stop();
  });

  it('drops the download after a restart when another model was chosen in between', async () => {
    const { flow, settings, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(settings.cleanup_default_model).toBe('local/qwen2.5-3b-instruct'));
    await waitFor(() => expect(flow.save).toBe('saved'));
    cleanup();
    settings.cleanup_default_model = 'local/qwen2.5-0.5b-instruct';
    const again = await start();
    expect(cleanupDownload.planned).toBeNull();
    again.flow.go('choices');
    await sentence();
    expect(settings.cleanup_default_model).toBe('local/qwen2.5-0.5b-instruct');
    stop();
  });

  it('continues after a restart, with the saved models left alone', async () => {
    cleanupDownload.planned = 'qwen2.5-1.5b-instruct';
    const { settings } = backend({ settings: {
      transcription_default_model: 'groq/whisper-large-v3', cleanup_default_model: 'local/qwen2.5-3b-instruct', cleanup_intensity: 'high',
    }, keys: { groq: true } });
    const { flow } = await start();
    expect(flow.engine).toBe('saved');
    await waitFor(() => expect(asked()).toEqual(['qwen2.5-1.5b-instruct']));
    flow.go('choices');
    await waitFor(() => expect(settings.cleanup_default_model).toBe('local/qwen2.5-1.5b-instruct'));
    expect(settings.transcription_default_model).toBe('groq/whisper-large-v3');
    expect(settings.cleanup_intensity).toBe('high');
  });

  it('drops the download when another cleanup model is chosen in Settings', async () => {
    const { flow, settings, stop } = await open();
    flow.downloadCleanup();
    await waitFor(() => expect(settings.cleanup_intensity).toBe('medium'));
    Object.assign(settings, { cleanup_provider: 'groq', cleanup_model: 'groq/qwen/qwen3.8-27b', cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_intensity: 'high' });
    await flow.adoptSettings();
    await sentence();
    expect(cleanupDownload.planned).toBeNull();
    expect(settings.cleanup_default_model).toBe('groq/qwen/qwen3.8-27b');
    expect(flow.cleanupLevel).toBe('high');
    stop();
  });

  it.each([[5100, 'qwen2.5-1.5b-instruct'], [4200, 'qwen2.5-0.5b-instruct'], [3400, null]])('with %i MB of memory it offers %s', async (ramMb, id) => {
    backend({ ramMb, settings: READY });
    const { flow } = await start();
    flow.chooseDevice();
    expect(flow.cleanupOffer?.id ?? null).toBe(id);
  });

  it('offers a smaller model when the language brings a larger speech model', async () => {
    backend({ ramMb: 4800, settings: { ...READY, transcription_language: 'zh' } });
    const stop = startLocalLlmListeners();
    await tick();
    const { flow } = await start();
    flow.chooseDevice();
    expect(flow.cleanupOffer?.id).toBe('qwen2.5-1.5b-instruct');
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    flow.language = 'en';
    await waitFor(() => expect(cleanupDownload.planned).toBeNull());
    expect(flow.cleanupOffer?.id).toBe('qwen2.5-0.5b-instruct');
    await sentence();
    stop();
  });

  it('does not use a model that is here but too large', async () => {
    backend({ ramMb: 3400, cleanupHere: 'qwen2.5-3b-instruct', engineHere: true, settings: READY });
    const { flow } = await start();
    flow.chooseDevice();
    expect(flow.cleanupOffer).toBeNull();
    expect(flow.localCleanupReady).toBe(false);
    expect(flow.cleanupLevel).toBe('rules');
  });

  it('uses a model that is here already without a download', async () => {
    backend({ cleanupHere: 'qwen2.5-1.5b-instruct', engineHere: true, settings: READY });
    const { flow } = await start();
    flow.chooseDevice();
    expect(flow.localCleanupReady).toBe(true);
    expect(flow.cleanupLevel).toBe('medium');
    expect(asked()).toEqual([]);
  });

  it('offers the model next to Apple Intelligence until that is turned on', async () => {
    backend({ settings: READY });
    const answer = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (command: string, args: Record<string, unknown>) =>
      command === 'get_apple_intelligence_availability' ? { state: 'available', available: true, message: '' } : answer(command, args));
    const stop = startLocalLlmListeners();
    await tick();
    const { flow } = await start();
    flow.chooseDevice();
    const view = render(Choices, { flow, onnext: () => {}, onkey: () => {} });
    await waitFor(() => expect(view.getByLabelText('Use Apple Intelligence')).toBeTruthy());
    await fireEvent.click(view.getByRole('button', { name: /^Download, / }));
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    await fireEvent.click(view.getByLabelText('Use Apple Intelligence'));
    await waitFor(() => expect(view.queryByText('AI clean-up')).toBeNull());
    expect(cleanupDownload.planned).toBeNull();
    expect(flow.cleanupLevel).toBe('medium');
    await sentence();
    stop();
  });

  it('shows the rule behind a level, or the instructions someone wrote for it', async () => {
    const { settings } = backend({ cleanupHere: 'qwen2.5-3b-instruct', engineHere: true, settings: { ...READY, style_prompt_instructions: { high: 'Write like a pirate' } } });
    const { flow } = await start();
    flow.chooseDevice();
    render(Choices, { flow, onnext: () => {}, onkey: () => {} });
    await waitFor(() => expect(document.querySelector('[data-testid="setup-rule"]')?.textContent).toBe('Rule for medium'));
    flow.cleanup = 'high';
    await waitFor(() => expect(document.querySelector('[data-testid="setup-rule"]')?.textContent).toBe('Write like a pirate'));
    settings.style_prompt_instructions = { high: 'Write like a poet' };
    window.dispatchEvent(new Event('verenu:setting-saved'));
    await waitFor(() => expect(document.querySelector('[data-testid="setup-rule"]')?.textContent).toBe('Write like a poet'));
  });
});

it('shows the send phrase a paired device brings', async () => {
  const { settings } = backend();
  const view = render(Extras);
  await waitFor(() => expect(view.getByRole('button', { name: 'Turn it on' })).toBeTruthy());
  Object.assign(settings, { send_phrase: 'over and out', send_phrase_enabled: true });
  for (const heard of listeners.get('verenu:sync-data-changed') ?? []) heard({ payload: null });
  await waitFor(() => expect(view.getByTestId('setup-extras').textContent).toContain('End with "over and out"'));
  expect(view.getByTestId('setup-extras').textContent).toContain('It is on.');
});

describe('services', () => {
  it('asks a service that only hears for speech and never sends the writing to another one', async () => {
    const { settings } = backend({ keys: { groq: true } });
    const { flow } = await start();
    flow.chooseKey('assemblyai');
    flow.go('key');
    expect(await flow.saveKey('0123456789abcdef0123456789abcdef')).toBe(true);
    flow.go('choices');
    await waitFor(() => expect(settings.transcription_default_model).toBe('assemblyai/universal-3-6-pro'));
    expect(settings.cleanup_default_model).toBe('local/qwen2.5-3b-instruct');
    expect(settings.cleanup_intensity).toBe('rules');
    expect(flow.wantsLocalCleanup).toBe(true);
  });

  it('stops the cleanup download for a service that rewrites too', async () => {
    backend({ settings: { setup_progress: { version: 3, step: 5, provider: 'local' } } });
    const { flow } = await start();
    flow.chooseDevice();
    flow.downloadCleanup();
    flow.go('key');
    flow.chooseKey('xai');
    await sentence();
    expect(cleanupDownload.planned).not.toBeNull(); // only looking
    expect(calls('cancel_local_llm_model_download')).toHaveLength(0);
    expect(await flow.saveKey('xai-placeholder')).toBe(true);
    flow.go('try');
    await waitFor(() => expect(cleanupDownload.planned).toBeNull());
    expect(flow.cleanupLevel).toBe('medium');
    await sentence();
    expect(localLlmStore.state.is_downloading).toBe(false);
  });

  it('keeps the cleanup download for someone who looks at services and stays on the device', async () => {
    backend({ settings: { setup_progress: { version: 3, step: 5, provider: 'local' } } });
    const { flow } = await start();
    flow.chooseDevice();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    flow.go('key');
    flow.chooseKey('groq');
    await sentence();
    flow.chooseDevice();
    flow.go('try');
    await sentence();
    expect(cleanupDownload.running).toBe(true);
    expect(calls('cancel_local_llm_model_download')).toHaveLength(0);
  });

  it('goes back to what was chosen when they leave the services without picking one', async () => {
    const { settings } = backend({ keys: { groq: true }, settings: { setup_progress: { version: 3, step: 5, provider: 'local' } } });
    const { flow } = await start();
    flow.chooseDevice();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    flow.chooseKey(flow.keyProvider);
    flow.go('key');
    flow.chooseKey('groq');
    await sentence();
    expect(String(settings.transcription_default_model ?? '')).not.toContain('groq/');
    flow.go('engine');
    flow.go('welcome');
    await sentence();
    expect(flow.engine).toBe('device');
    expect(flow.cleanupLevel).toBe('medium');
    expect(cleanupDownload.running).toBe(true);
    expect(calls('cancel_local_llm_model_download')).toHaveLength(0);
  });

  it('keeps what was chosen for someone who finishes later or quits while looking at services', async () => {
    const { settings } = backend({ keys: { groq: true }, settings: { setup_progress: { version: 3, step: 5, provider: 'local' } } });
    const { flow } = await start();
    flow.chooseDevice();
    flow.downloadCleanup();
    await waitFor(() => expect(cleanupDownload.running).toBe(true));
    flow.chooseKey(flow.keyProvider);
    flow.go('key');
    await waitFor(() => expect(settings.setup_progress).toMatchObject({ step: 2, provider: 'local' }));
    flow.go('done', 'skipped');
    await sentence();
    expect(flow.engine).toBe('device');
    expect(cleanupDownload.running).toBe(true);
  });

  it('keeps the models picked in Settings when they then leave the services', async () => {
    const { settings } = backend({ keys: { groq: true } });
    const { flow } = await start();
    flow.chooseDevice();
    flow.chooseKey('groq');
    flow.go('key');
    Object.assign(settings, { transcription_default_model: 'openai/gpt-4o-mini-transcribe', cleanup_default_model: 'openai/gpt-5-mini' });
    await flow.adoptSettings();
    flow.chooseKey('groq');
    flow.go('engine', 'jumped');
    expect(flow.engine).toBe('saved');
    await sentence();
    expect(settings.transcription_default_model).toBe('openai/gpt-4o-mini-transcribe');
  });

  it('does not blame one service for what another said about its key', async () => {
    backend({ keys: { groq: true }, validation: 'invalid' });
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    flow.go('try');
    flow.chooseKey('groq');
    flow.go('key');
    flow.chooseKey('openai');
    expect(await flow.saveKey('sk-placeholder')).toBe(false);
    flow.go('engine', 'jumped');
    expect(flow.keyProvider).toBe('groq');
    expect(flow.keyCheck.status).toBe('idle');
  });

  it('still knows a key was refused after they looked at another service', async () => {
    backend({ validation: 'invalid' });
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    expect(await flow.saveKey('gsk_placeholder')).toBe(false);
    flow.go('done', 'skipped');
    flow.go('key');
    flow.chooseKey('openai');
    flow.chooseKey('groq');
    flow.go('done', 'skipped');
    expect(flow.readiness.kind).toBe('key-rejected');
    flow.go('key');
    flow.chooseKey('openai');
    flow.go('done', 'skipped');
    expect(flow.keyProvider).toBe('groq');
    expect(flow.readiness.kind).toBe('key-rejected');

    flow.go('key');
    const view = render(Key, { flow, onnext: () => {}, ondevice: () => {} });
    await fireEvent.click(view.getByRole('radio', { name: /OpenAI/ }));
    await fireEvent.click(view.getByRole('radio', { name: /Groq/ }));
    expect(view.getByRole('alert').textContent).toContain("Groq didn't accept that key");
    expect(view.queryByRole('button', { name: 'Continue' })).toBeNull();
    await fireEvent.input(view.getByLabelText('Groq API key'), { target: { value: 'gsk_placeholder' } });
    flow.keyError = 'Could not save your key on this device';
    await invoke('save_api_key', { provider: 'groq', key: 'gsk_from_settings' });
    window.dispatchEvent(new CustomEvent('verenu:api-key-saved', { detail: { provider: 'groq' } }));
    await waitFor(() => expect(view.getByRole('button', { name: 'Continue' })).toBeTruthy());
    expect((view.getByLabelText('Groq API key') as HTMLInputElement).value).toBe('');
    expect(view.queryByRole('alert')).toBeNull();
  });

  it('chooses no service for someone who quits before going on with one', async () => {
    const { settings } = backend({ keys: { groq: true } });
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    await waitFor(() => expect(settings.setup_progress).toMatchObject({ step: 2 }));
    expect(settings.setup_progress).not.toHaveProperty('provider');
    cleanup();
    const again = (await start()).flow;
    expect(again.scene).toBe('key');
    await sentence();
    expect(settings.transcription_default_model).toBeUndefined();
    expect(await again.saveKey('gsk_placeholder')).toBe(true);
    again.go('try');
    await waitFor(() => expect(String(settings.transcription_default_model)).toContain('groq/'));
  });

  it('moves the focus to the services it unfolds, and picks none of them', async () => {
    backend();
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    const view = render(Key, { flow, onnext: () => {}, ondevice: () => {} });
    await fireEvent.click(view.getByRole('button', { name: /AssemblyAI, xAI/ }));
    await waitFor(() => expect(document.activeElement).toBe(view.getByRole('radio', { name: /AssemblyAI/ })));
    expect(flow.keyProvider).toBe('groq');
  });

  it('keeps three in view, unfolds the rest, and finds the one a key belongs to', async () => {
    backend();
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    const view = render(Key, { flow, onnext: () => {}, ondevice: () => {} });
    expect(view.getAllByRole('radio')).toHaveLength(3);
    await fireEvent.input(view.getByLabelText('Groq API key'), { target: { value: 'sk-or-v1-placeholder' } });
    expect(view.getAllByRole('radio')).toHaveLength(6);
    expect(flow.keyProvider).toBe('openrouter');
    expect(view.getByLabelText('OpenRouter API key')).toBeTruthy();
  });
});

describe('own key', () => {
  it('does not hand a key to a service it cannot be from', async () => {
    backend();
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    const view = render(Key, { flow, onnext: () => {}, ondevice: () => {} });
    await fireEvent.input(view.getByLabelText('Groq API key'), { target: { value: '0123456789abcdef0123456789abcdef' } });
    await fireEvent.click(view.getByRole('button', { name: 'Use this key' }));
    expect(view.getByRole('alert').textContent).toContain('not a key from Groq');
    await fireEvent.input(view.getByLabelText('Groq API key'), { target: { value: 'sk-placeholder' } });
    expect(flow.keyProvider).toBe('groq');
    await fireEvent.click(view.getByRole('button', { name: 'Use this key' }));
    expect(view.getByRole('alert').textContent).toContain('not a key from Groq');
    expect(calls('save_api_key')).toEqual([]);
    await fireEvent.click(view.getByRole('radio', { name: /OpenAI/ }));
    await fireEvent.click(view.getByRole('button', { name: 'Use this key' }));
    await waitFor(() => expect(calls('save_api_key')).toEqual([{ provider: 'openai', key: 'sk-placeholder' }]));
    await fireEvent.input(view.getByLabelText('OpenAI API key'), { target: { value: 'sk-or-v1-placeholder' } });
    await fireEvent.click(view.getByRole('radio', { name: /OpenAI/ }));
    await fireEvent.click(view.getByRole('button', { name: 'Use this key' }));
    expect(view.getByRole('alert').textContent).toContain('not a key from OpenAI');
    await fireEvent.input(view.getByLabelText('OpenAI API key'), { target: { value: 'sk-ant-placeholder' } });
    await fireEvent.click(view.getByRole('button', { name: 'Use this key' }));
    expect(view.getByRole('alert').textContent).toContain('from Anthropic');
    expect(calls('save_api_key')).toHaveLength(1);
  });

  it('unlocks dictation once the key is saved', async () => {
    const { settings } = backend();
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    expect(flow.readiness.kind).toBe('needs-key');
    expect(await flow.saveKey('  gsk_test  ')).toBe(true);
    expect(calls('save_api_key')).toEqual([{ provider: 'groq', key: 'gsk_test' }]);
    flow.go('try');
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
    expect(calls('save_api_key')).toEqual([]);
  });

  it('keeps the key that works when a new one is refused', async () => {
    backend({ keys: { groq: true }, validation: 'invalid' });
    const { flow } = await start();
    flow.chooseKey('groq');
    flow.go('key');
    const view = render(Key, { flow, onnext: () => {}, ondevice: () => {} });
    const field = view.getByLabelText('Groq API key');
    await fireEvent.input(field, { target: { value: 'gsk_wrong' } });
    await fireEvent.click(view.getByRole('button', { name: 'Use this key' }));
    await waitFor(() => expect(view.getByRole('alert').textContent).toContain("didn't accept that key"));
    expect(calls('save_api_key')).toEqual([]);
    await fireEvent.input(field, { target: { value: '' } });
    expect(view.queryByRole('alert')).toBeNull();
    expect(view.getByRole('button', { name: 'Continue' })).toBeTruthy();
    flow.go('try');
    expect(flow.readiness.kind).toBe('ready');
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

  it('finishes with the settings a paired device just brought', async () => {
    const { settings } = backend({ settings: saved, keys: { groq: true } });
    const { flow } = await start();
    settings.default_tone = 'formal';
    void flow.adoptSettings();
    expect(await flow.finish()).toBe(true);
    expect(settings.default_tone).toBe('formal');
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
    await waitFor(() => expect(settings.setup_progress).toEqual({ version: 3, step: 5, provider: 'groq' }));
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
  });

  it('ends a native recording whose microphone was still opening when they left', async () => {
    // The shortcut was pressed, and the pill has not said so yet.
    const { recorder } = await ready();
    expect(recorder.phase).toBe('idle');
    recorder.visit(false);
    expect(calls('discard_setup_try_recording')).toEqual([{ recording: null }]);
    recorder.visit(false);
    expect(calls('discard_setup_try_recording')).toHaveLength(1);
  });

  it('ends a native recording that won the race against the window when they leave', async () => {
    const { recorder } = await ready();
    const answer = invoke.getMockImplementation()!;
    let refuse!: (why: unknown) => void;
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => command === 'start_setup_try_recording'
      ? new Promise<number>((_, reject) => { refuse = reject; }) : answer(command, args));
    const starting = recorder.start();
    recorder.visit(false);
    refuse('Already recording');
    await starting;
    expect(calls('discard_setup_try_recording')).toEqual([{ recording: null }]);
  });

  it('asks for nothing before the test was ever shown', async () => {
    backend();
    const { recorder } = await start({ shown: false });
    recorder.visit(false);
    expect(calls('discard_setup_try_recording')).toHaveLength(0);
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
