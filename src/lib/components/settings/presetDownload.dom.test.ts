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

const saves = () => invoke.mock.calls.filter(([command]) => command === 'save_model_settings_if_unchanged').map(([, args]) => args.values.transcription_default_model);
const settled = () => vi.waitFor(() => expect(presetDownload.preset).toBeNull());

beforeEach(() => {
  settings.all = { transcription_default_model: chosen.speech, cleanup_default_model: chosen.cleanup, cleanup_enabled: true };
  localSttStore.models = [{ id: speech.id, is_downloaded: true, is_downloading: false }] as unknown as typeof localSttStore.models;
  localLlmStore.models = [{ id: cleanup.id, is_downloaded: false, is_downloading: false }] as unknown as typeof localLlmStore.models;
  localLlmStore.runtime = { installed: true, is_downloading: false } as unknown as typeof localLlmStore.runtime;
  invoke.mockReset().mockResolvedValue(null);
  vi.spyOn(localModelDownloads.cleanup, 'download').mockImplementation(async () => {
    localLlmStore.models = localLlmStore.models.map(model => ({ ...model, is_downloaded: true }));
    return true;
  });
});

describe('a preset that finishes downloading while the page is closed', () => {
  it('is used, also when something else was saved at the same moment', async () => {
    invoke.mockRejectedValueOnce('Settings changed while you were editing. Reload them before saving.');
    presetDownload.start(preset, [cleanup], true, chosen);
    await settled();
    expect(saves()).toEqual(['local/parakeet-v3', 'local/parakeet-v3']);
  });

  it('never replaces a model that was chosen while it was being saved', async () => {
    invoke.mockImplementationOnce(async () => {
      settings.all.transcription_default_model = 'openai/gpt-4o-transcribe';
      throw 'Settings changed while you were editing. Reload them before saving.';
    });
    presetDownload.start(preset, [cleanup], true, chosen);
    await settled();
    expect(saves()).toHaveLength(1);
  });

  it('can still be cancelled until it is saved', async () => {
    invoke.mockImplementationOnce(async () => {
      expect(presetDownload.preset).toBe(preset);
      presetDownload.clear();
      throw 'Settings changed while you were editing. Reload them before saving.';
    });
    presetDownload.start(preset, [cleanup], true, chosen);
    await vi.waitFor(() => expect(saves()).toHaveLength(1));
    await new Promise(resolve => setTimeout(resolve));
    expect(saves()).toHaveLength(1);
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

  it('is not used when one of its other models was deleted meanwhile', async () => {
    vi.mocked(localModelDownloads.cleanup.download).mockImplementationOnce(async () => {
      localLlmStore.models = localLlmStore.models.map(model => ({ ...model, is_downloaded: true }));
      localSttStore.models = localSttStore.models.map(model => ({ ...model, is_downloaded: false }));
      return true;
    });
    presetDownload.start(preset, [cleanup], true, chosen);
    await settled();
    expect(saves()).toEqual([]);
  });
});
