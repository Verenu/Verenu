import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Preset } from './modelPresets';

const invoke = vi.hoisted(() => vi.fn());
const settings = vi.hoisted(() => ({ all: {} as Record<string, unknown> }));
vi.mock('../../tauri', () => ({ invoke, listen: vi.fn(async () => () => {}) }));
vi.mock('../../settings', async (original) => ({ ...await original<object>(), loadSettingsSnapshot: vi.fn(async () => ({ ...settings.all })) }));
vi.mock('../../transcriptionModelStore.svelte', () => ({ refreshTranscriptionModel: vi.fn(async () => {}) }));

import { localLlmStore } from '../../localLlmStore.svelte';
import { localSttStore } from '../../localSttStore.svelte';
import { localModelDownloads } from './localModelDownloads';
import { presetDownload } from './presetDownload.svelte';

const chosen = { speech: 'groq/whisper-large-v3-turbo', cleanup: 'groq/qwen/qwen3.8-27b' };
const speech = { task: 'transcription', id: 'parakeet-v3', name: 'Parakeet', sizeMb: 1 } as const;
const cleanup = { task: 'cleanup', id: 'gemma-4-e2b', name: 'Gemma', sizeMb: 1 } as const;
const preset = {
  id: 'local-fastest', offline: true,
  target: {
    transcriptionDefaultModel: 'local/parakeet-v3', transcriptionFallbacks: [], dualTranscription: false,
    cleanupDefaultModel: 'local/gemma-4-e2b', cleanupFallbacks: [], cleanupEnabled: true, requiredLocalModels: [speech, cleanup],
  },
} as unknown as Preset;

const files = { speech: true, cleanup: false };
let save: () => unknown;
const saves = () => invoke.mock.calls.filter(([command]) => command === 'save_model_settings_if_unchanged').map(([, args]) => args.values.transcription_default_model);
const conflict = () => { throw 'Settings changed while you were editing. Reload them before saving.'; };
const settled = async () => { await vi.waitFor(() => expect(presetDownload.preset).toBeNull()); await presetDownload.saving; };

beforeEach(() => {
  settings.all = { transcription_default_model: chosen.speech, cleanup_default_model: chosen.cleanup, cleanup_enabled: true };
  Object.assign(files, { speech: true, cleanup: false });
  save = () => null;
  localSttStore.models = [{ id: speech.id, is_downloaded: true, is_downloading: false }] as unknown as typeof localSttStore.models;
  localLlmStore.models = [{ id: cleanup.id, is_downloaded: false, is_downloading: false }] as unknown as typeof localLlmStore.models;
  localLlmStore.runtime = { installed: true, is_downloading: false } as unknown as typeof localLlmStore.runtime;
  invoke.mockReset().mockImplementation(async (command: string) => {
    if (command === 'list_local_stt_models') return [{ id: speech.id, is_downloaded: files.speech, is_downloading: false }];
    if (command === 'list_local_llm_models') return [{ id: cleanup.id, is_downloaded: files.cleanup, is_downloading: false }];
    if (command === 'get_local_llm_runtime_info') return { installed: true, is_downloading: false };
    return command === 'save_model_settings_if_unchanged' ? save() : null;
  });
  vi.spyOn(localModelDownloads.cleanup, 'download').mockImplementation(async () => { files.cleanup = true; return true; });
});

describe('a preset that finishes downloading while the page is closed', () => {
  it('is used, also when something else was saved at the same moment', async () => {
    save = () => { save = () => null; return conflict(); };
    presetDownload.start(preset, [cleanup], true, chosen);
    await settled();
    expect(saves()).toEqual(['local/parakeet-v3', 'local/parakeet-v3']);
  });

  it('never replaces a model that was chosen while it was being saved', async () => {
    save = () => { settings.all.transcription_default_model = 'openai/gpt-4o-transcribe'; return conflict(); };
    presetDownload.start(preset, [cleanup], true, chosen);
    await settled();
    expect(saves()).toHaveLength(1);
  });

  it('makes a page that opens wait until it is saved', async () => {
    let finish = () => {};
    save = () => new Promise<void>((resolve) => { finish = resolve; });
    presetDownload.start(preset, [cleanup], true, chosen);
    await vi.waitFor(() => expect(saves()).toHaveLength(1));
    let opened = false;
    const page = presetDownload.saving.then(() => { opened = true; });
    await new Promise(resolve => setTimeout(resolve));
    expect(opened).toBe(false);
    finish();
    await page;
  });

  it('waits for what the closing page is still saving, and gives way to it', async () => {
    let finish = () => {};
    const slow = new Promise<void>((resolve) => { finish = resolve; });
    const close = presetDownload.attach({ saved: () => slow });
    vi.mocked(localModelDownloads.cleanup.download).mockImplementationOnce(async () => { files.cleanup = true; close(); return true; });
    presetDownload.start(preset, [cleanup], true, chosen);
    await vi.waitFor(() => expect(presetDownload.preset).toBeNull());
    await new Promise(resolve => setTimeout(resolve));
    expect(saves()).toEqual([]);
    settings.all.transcription_default_model = 'openai/gpt-4o-transcribe';
    finish();
    await presetDownload.saving;
    expect(saves()).toEqual([]);
  });

  it('is checked again when it had to wait for a page that then closed', async () => {
    const close = presetDownload.attach({ saved: async () => {} });
    presetDownload.start(preset, [cleanup], true, chosen);
    await vi.waitFor(() => expect(presetDownload.ready).not.toBeNull());
    files.speech = false;
    close();
    await settled();
    expect(saves()).toEqual([]);
  });

  it('is used when the saved choice is an older name of the same model', async () => {
    settings.all.transcription_default_model = 'google/gemini-2.5-flash';
    presetDownload.start(preset, [cleanup], true, { ...chosen, speech: 'google/gemini-3.5-flash-lite' });
    await settled();
    expect(saves()).toEqual(['local/parakeet-v3']);
  });

  it('gives way to a choice made elsewhere that the page only noticed later', () => {
    vi.mocked(localModelDownloads.cleanup.download).mockReturnValueOnce(new Promise(() => {}));
    presetDownload.start(preset, [cleanup], true, chosen);
    presetDownload.rebase({ ...chosen, speech: 'google/gemini-3.5-flash' });
    presetDownload.compare({ ...chosen, speech: 'google/gemini-3.5-flash' });
    expect(presetDownload.preset).toBe(preset);
    presetDownload.compare({ ...chosen, speech: 'openai/gpt-4o-transcribe' });
    expect(presetDownload.preset).toBeNull();
  });

  it('is not used when the files of another model were removed meanwhile', async () => {
    files.speech = false;
    presetDownload.start(preset, [cleanup], true, chosen);
    await settled();
    expect(saves()).toEqual([]);
  });
});

describe('how a download is going', () => {
  const sizes = [{ ...speech, sizeMb: 100 }, { ...cleanup, sizeMb: 300 }];

  it('counts the files by their size, and is done when every one is here', async () => {
    let finish = () => {};
    vi.spyOn(localModelDownloads.cleanup, 'download').mockImplementation(() => new Promise(resolve => { finish = () => { files.cleanup = true; resolve(true); }; }));
    presetDownload.start(preset, sizes, true, chosen);
    expect(presetDownload.progress).toBeCloseTo(0.25);
    localLlmStore.downloadProgress = { [cleanup.id]: { progress: 0.5 } } as unknown as typeof localLlmStore.downloadProgress;
    expect(presetDownload.progress).toBeCloseTo(0.625);
    finish();
    await settled();
    expect(presetDownload.failed).toBe(false);
  });

  it('says that it failed, until it is started again or put away', async () => {
    vi.spyOn(localModelDownloads.cleanup, 'download').mockResolvedValue(false);
    presetDownload.start(preset, sizes, true, chosen);
    await settled();
    expect(presetDownload.failed).toBe(true);
    expect(saves()).toEqual([]);
    presetDownload.clear();
    expect(presetDownload.failed).toBe(false);
  });

  it('is not a failure when someone stops it', async () => {
    let finish = () => {};
    vi.spyOn(localModelDownloads.cleanup, 'download').mockImplementation(() => new Promise(resolve => { finish = () => resolve(false); }));
    presetDownload.start(preset, sizes, true, chosen);
    presetDownload.clear();
    finish();
    await settled();
    expect(presetDownload.failed).toBe(false);
  });
});
