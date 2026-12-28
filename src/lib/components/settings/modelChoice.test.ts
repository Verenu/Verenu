import { describe, expect, it } from 'vitest';
import type { SettingsSnapshot } from '../../settings';
import { modelSnapshot, presetChoice, presetValues, readChoice, type ModelChoice } from './modelChoice';
import type { Preset } from './modelPresets';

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

  it('keeps a model that was chosen on this computer ahead of its online backups', () => {
    const chosen = local('local-chosen');
    chosen.target!.transcriptionFallbacks = ['groq/whisper-large-v3'];
    expect(presetChoice(chosen, current)).toMatchObject({ mode: 'manual', transcriptionDefaultModel: 'local/parakeet-v3', transcriptionFallbacks: ['groq/whisper-large-v3'] });
  });

  it('keeps cleanup as it was changed while the files downloaded', () => {
    expect(presetChoice(local('local-fastest'), { ...current, cleanupEnabled: false }, { cleanupWas: true }).cleanupEnabled).toBe(false);
    const speechOnly = local('local-fastest');
    speechOnly.target!.cleanupEnabled = false;
    const turnedOn = presetChoice(speechOnly, current, { cleanupWas: false });
    expect([turnedOn.cleanupEnabled, turnedOn.cleanupDefaultModel]).toEqual([true, current.cleanupDefaultModel]);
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

describe('reading the saved models', () => {
  const saved = (values: Record<string, unknown>) => readChoice(values as unknown as SettingsSnapshot);

  it('has nothing to save again when every name is current', () => {
    const { choice, changed } = saved({ transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['openai/gpt-transcribe'], cleanup_default_model: 'openai/gpt-6-luna', model_selection_mode: 'fastest', cleanup_enabled: false });
    expect(choice).toMatchObject({ mode: 'fastest', transcriptionDefaultModel: 'groq/whisper-large-v3', transcriptionFallbacks: ['openai/gpt-transcribe'], cleanupDefaultModel: 'openai/gpt-6-luna', cleanupEnabled: false });
    expect(changed).toBe(false);
  });

  it('understands settings from before models had a provider in their name', () => {
    const { choice, maps, changed } = saved({ transcription_model: 'whisper-large-v3', transcription_provider: 'groq', model_selection_mode: 'other' });
    expect(choice).toMatchObject({ mode: 'manual', transcriptionDefaultModel: 'groq/whisper-large-v3', cleanupEnabled: true });
    expect(maps.transcription.groq).toContain('whisper-large-v3');
    expect(changed).toBe(true);
  });

  it('leaves out backups that are not a model of any provider', () => {
    const { choice, changed } = saved({ transcription_default_model: 'groq/whisper-large-v3', transcription_fallback_models: ['nonsense', 'openai/gpt-transcribe'], cleanup_default_model: 'openai/gpt-6-luna', cleanup_fallback_models: ['openai/gpt-6-luna'] });
    expect(choice.transcriptionFallbacks).toEqual(['openai/gpt-transcribe']);
    expect(choice.cleanupFallbacks).toEqual([]);
    expect(changed).toBe(true);
  });
});
