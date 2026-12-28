import { describe, expect, it } from 'vitest';
import type { SettingsSnapshot } from '../../settings';
import { keepServices, modelSnapshot, PICKED, presetChoice, presetValues, type ModelChoice } from './modelChoice';
import { buildPresets, matchSpeed, type Hardware, type Preset } from './modelPresets';

const current: ModelChoice = {
  mode: 'manual', transcriptionDefaultModel: 'groq/whisper-large-v3', transcriptionFallbacks: ['openai/gpt-transcribe'],
  dualTranscription: false, cleanupEnabled: true, cleanupDefaultModel: 'groq/qwen/qwen3.8-27b', cleanupFallbacks: [],
};
const local = (id: string): Preset => ({
  id, kind: 'preset', name: 'Fastest', tagline: '', position: 0, offline: true,
  target: {
    transcriptionDefaultModel: 'local/parakeet-v3', cleanupEnabled: true, cleanupDefaultModel: 'local/qwen2.5-1.5b-instruct',
    dualTranscription: false, transcriptionFallbacks: [], cleanupFallbacks: [], requiredLocalModels: [],
  },
});

describe('using a preset', () => {
  it('switches everything to the preset', () => {
    expect(presetChoice(local('local-fastest'), current)).toEqual({
      mode: 'fastest', transcriptionDefaultModel: 'local/parakeet-v3', transcriptionFallbacks: [], dualTranscription: false,
      cleanupEnabled: true, cleanupDefaultModel: 'local/qwen2.5-1.5b-instruct', cleanupFallbacks: [],
    });
  });

  it('only adds an offline backup to what is chosen now', () => {
    expect(presetChoice(local('fallback-local-fastest'), { ...current, dualTranscription: true })).toEqual({
      ...current, dualTranscription: true,
      transcriptionFallbacks: ['openai/gpt-transcribe', 'local/parakeet-v3'], cleanupFallbacks: ['local/qwen2.5-1.5b-instruct'],
    });
  });

  it('keeps cleanup as it was changed while the files downloaded', () => {
    expect(presetChoice(local('local-fastest'), { ...current, cleanupEnabled: false }, { cleanupWas: true }).cleanupEnabled).toBe(false);
    const speechOnly = local('local-fastest');
    speechOnly.target!.cleanupEnabled = false;
    const turnedOn = presetChoice(speechOnly, current, { cleanupWas: false });
    expect([turnedOn.cleanupEnabled, turnedOn.cleanupDefaultModel]).toEqual([true, current.cleanupDefaultModel]);
  });

  it('changes only the step an exact model was picked for', () => {
    const picked = (...tasks: ('transcription' | 'cleanup')[]) => {
      const preset = local(PICKED);
      preset.target!.requiredLocalModels = tasks.map(task => ({ task, id: task === 'cleanup' ? 'qwen2.5-1.5b-instruct' : 'parakeet-v3', sizeMb: 1 }));
      return preset;
    };
    const before = { ...current, mode: 'fastest' as const, transcriptionFallbacks: ['local/parakeet-v3', 'openai/gpt-transcribe'], cleanupEnabled: false };
    expect(presetChoice(picked('transcription'), before)).toEqual({ ...before, mode: 'manual', transcriptionDefaultModel: 'local/parakeet-v3', transcriptionFallbacks: ['openai/gpt-transcribe'] });
    // Picking what does cleanup turns it on, unless it was turned off since.
    expect(presetChoice(picked('cleanup'), before)).toEqual({ ...before, mode: 'manual', cleanupDefaultModel: 'local/qwen2.5-1.5b-instruct', cleanupEnabled: true });
    expect(presetChoice(picked('cleanup'), before, { cleanupWas: true }).cleanupEnabled).toBe(false);
  });

  it('moves a cleanup that is off to the new service, but only where that is asked for and only online', () => {
    const online = local('cloud-openai');
    Object.assign(online.target!, { transcriptionDefaultModel: 'openai/gpt-transcribe', cleanupEnabled: false, cleanupDefaultModel: 'openai/gpt-6-luna' });
    const off = { ...current, cleanupEnabled: false };
    expect(presetChoice(online, off, { cleanupMoves: true })).toMatchObject({ cleanupEnabled: false, cleanupDefaultModel: 'openai/gpt-6-luna' });
    expect(presetChoice(online, off).cleanupDefaultModel).toBe(current.cleanupDefaultModel);
    // Files that were not asked for are not on this computer.
    const here = local('local-fastest');
    here.target!.cleanupEnabled = false;
    expect(presetChoice(here, off, { cleanupMoves: true }).cleanupDefaultModel).toBe(current.cleanupDefaultModel);
  });

  it('works out the same values from the saved settings alone', () => {
    const all = {
      transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe', 'local/cohere'],
      cleanup_default_model: 'groq/qwen/qwen3.8-27b', cleanup_fallback_models: [], cleanup_enabled: true, dual_transcription_enabled: false, model_selection_mode: 'fastest',
      transcription_models_by_provider: { groq: ['whisper-large-v3'] },
    } as unknown as SettingsSnapshot;
    const values = presetValues(local('fallback-local-fastest'), all, true);
    expect(values).toMatchObject({
      transcription_default_model: 'groq/whisper-large-v3', transcription_model: 'groq/whisper-large-v3', transcription_provider: 'groq',
      transcription_fallback_models: ['openai/gpt-transcribe', 'local/parakeet-v3'], cleanup_fallback_models: ['local/qwen2.5-1.5b-instruct'],
      cleanup_enabled: true, model_selection_mode: 'fastest',
    });
    expect(values.transcription_models_by_provider).toMatchObject({ groq: ['whisper-large-v3'], openai: ['gpt-transcribe'], local: ['parakeet-v3'] });
    const retired = presetValues(local('fallback-local-fastest'), {
      ...all, transcription_default_model: 'openai/whisper-1', transcription_fallback_models: ['openai/gpt-4o-transcribe'], dual_transcription_enabled: true,
    } as SettingsSnapshot, true);
    expect(retired).toMatchObject({
      transcription_default_model: 'openai/gpt-transcribe', transcription_fallback_models: ['local/parakeet-v3'], dual_transcription_enabled: false,
    });
    // The backend only accepts a save that names exactly the settings it compares with.
    expect(Object.keys(values).sort()).toEqual(Object.keys(modelSnapshot(all)).sort());
  });
});

describe('changing the speed on the desktop', () => {
  const hardware: Hardware = { totalRamMb: 16384, freeRamMb: 8192, gpus: [], unknown: false, isAndroid: false };
  const keys = (...on: string[]) => Object.fromEntries(['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai', 'local'].map(id => [id, on.includes(id)])) as Parameters<typeof buildPresets>[0];
  const speeds = (...on: string[]) => buildPresets(keys(...on), hardware, false, { preferProvider: 'groq' });
  const at = (level: string, now: ModelChoice, presets = speeds('groq', 'openai', 'google')) => presetChoice(keepServices(presets.find(preset => preset.id === `cloud-${level}`)!, now, presets), now);
  const [groqFast, groqStrong, gemini] = ['groq/whisper-large-v3-turbo', 'groq/whisper-large-v3', 'google/gemini-3.5-transcribe'];
  const fast: ModelChoice = { ...current, transcriptionDefaultModel: groqFast, transcriptionFallbacks: [] };

  it('adds no service that is only connected', () => {
    const balanced = at('balanced', fast);
    expect(balanced).toMatchObject({ transcriptionDefaultModel: groqStrong, transcriptionFallbacks: [], cleanupDefaultModel: fast.cleanupDefaultModel, cleanupFallbacks: [] });
    // Quality compares with another model of the same service.
    const quality = at('accurate', fast);
    expect(quality).toMatchObject({ dualTranscription: true, transcriptionDefaultModel: groqStrong, transcriptionFallbacks: [groqFast] });
    expect(at('balanced', quality).transcriptionFallbacks).toEqual([]);
  });

  it('keeps the order of the backups, the ones picked by hand, and this computer', () => {
    const mine = { ...fast, transcriptionFallbacks: ['local/parakeet-v3', gemini, 'openai/gpt-transcribe', 'groq/some-other-model'] };
    const next = at('balanced', mine).transcriptionFallbacks;
    expect(next.map(id => id.split('/')[0])).toEqual(['local', 'google', 'openai', 'groq']);
    expect(next).toContain('groq/some-other-model');
  });

  it('leaves cleanup with the service that does it, or on this computer', () => {
    expect(at('accurate', { ...fast, cleanupDefaultModel: 'openai/gpt-6-luna' }).cleanupDefaultModel).toMatch(/^openai\//);
    expect(at('balanced', { ...fast, cleanupDefaultModel: 'local/qwen2.5-1.5b-instruct' }).cleanupDefaultModel).toBe('local/qwen2.5-1.5b-instruct');
  });

  it('is still the same speed with other backups or another service for cleanup, but not with another model', () => {
    const presets = speeds('groq', 'openai', 'google');
    for (const level of ['fastest', 'balanced', 'accurate']) expect(matchSpeed(presets, at(level, fast))).toBe(`cloud-${level}`);
    expect(matchSpeed(presets, { ...fast, transcriptionFallbacks: ['local/parakeet-v3'] })).toBe('cloud-fastest');
    expect(matchSpeed(presets, { ...fast, cleanupDefaultModel: 'openai/gpt-6-luna' })).toBe('cloud-fastest');
    expect(matchSpeed(presets, { ...fast, cleanupDefaultModel: 'groq/some-other-model' })).toBeNull();
    expect(matchSpeed(presets, { ...fast, transcriptionDefaultModel: 'groq/some-other-model' })).toBeNull();
  });
});
