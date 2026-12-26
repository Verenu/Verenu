import { describe, expect, it } from 'vitest';
import { providerUse, usageLevel } from './providerUsage';

const settings = {
  transcription_default_model: 'groq/whisper-large-v3-turbo',
  transcription_fallback_models: ['openai/gpt-4o-mini-transcribe'],
  cleanup_default_model: 'groq/qwen/qwen3.8-27b',
  cleanup_fallback_models: ['custom:12345678-1234-1234-8234-1234567890ab/llama3.2'],
  cleanup_enabled: true,
};

describe('providerUse', () => {
  it('reports the provider that runs both tasks', () => {
    const use = providerUse('groq', settings);
    expect(use).toEqual({ transcription: 'main', cleanup: 'main' });
    expect(usageLevel(use)).toBe('main');
  });

  it('reports a provider that only appears in a fallback chain', () => {
    const use = providerUse('openai', settings);
    expect(use).toEqual({ transcription: 'backup', cleanup: null });
    expect(usageLevel(use)).toBe('backup');
    expect(providerUse('custom:12345678-1234-1234-8234-1234567890ab', settings)).toEqual({ transcription: null, cleanup: 'backup' });
  });

  it('reports a provider that runs one task and backs up the other', () => {
    const use = providerUse('groq', { ...settings, cleanup_default_model: 'openai/gpt-5-mini', cleanup_fallback_models: ['groq/qwen/qwen3.8-27b'] });
    expect(use).toEqual({ transcription: 'main', cleanup: 'backup' });
  });

  it('ignores cleanup models while cleanup is turned off', () => {
    const use = providerUse('groq', { ...settings, transcription_default_model: 'openai/whisper-1', cleanup_enabled: false });
    expect(use).toEqual({ transcription: null, cleanup: null });
    expect(usageLevel(use)).toBe('idle');
  });

  it('treats missing settings as not in use', () => {
    expect(usageLevel(providerUse('xai', {}))).toBe('idle');
  });

  it('falls back to the older model and provider fields the way the backend does', () => {
    expect(providerUse('groq', {})).toEqual({ transcription: 'main', cleanup: 'main' });
    const legacy = { transcription_model: 'openai/whisper-1', cleanup_model: 'gpt-5-mini', cleanup_provider: 'openai' };
    // An unset older model is a Groq model in the backend, whatever provider is saved beside it.
    expect(providerUse('openai', { transcription_provider: 'openai' }).transcription).toBeNull();
    expect(providerUse('openai', { transcription_default_model: ' OpenAI/whisper-1' }).transcription).toBe('main');
    expect(providerUse('openai', legacy)).toEqual({ transcription: 'main', cleanup: 'main' });
    expect(usageLevel(providerUse('groq', legacy))).toBe('idle');
  });

  it('counts the first fallback as running transcription when two models are compared', () => {
    const dual = { ...settings, transcription_fallback_models: ['openai/gpt-4o-mini-transcribe', 'xai/grok-stt'], dual_transcription_enabled: true };
    expect(providerUse('openai', dual).transcription).toBe('main');
    expect(providerUse('xai', dual).transcription).toBe('backup');
    expect(providerUse('openai', { ...dual, dual_transcription_enabled: false }).transcription).toBe('backup');
  });

  it('treats every cloud provider as running when an automatic mode orders models by speed', () => {
    const auto = { ...settings, transcription_fallback_models: ['openai/gpt-4o-mini-transcribe', 'local/parakeet-v3', 'xai/grok-stt'], model_selection_mode: 'balanced' };
    expect(providerUse('openai', auto).transcription).toBe('main');
    expect(providerUse('xai', auto).transcription).toBe('main');
    expect(providerUse('local', auto).transcription).toBe('backup');
    // Quality keeps its first two speech models in order; the second runs only when two are compared.
    const quality = { ...auto, model_selection_mode: 'quality', dual_transcription_enabled: true };
    expect(providerUse('openai', quality).transcription).toBe('main');
    expect(providerUse('openai', { ...quality, dual_transcription_enabled: false }).transcription).toBe('backup');
    expect(providerUse('xai', quality).transcription).toBe('backup');
    expect(providerUse('custom:12345678-1234-1234-8234-1234567890ab', quality).cleanup).toBe('main');
  });

  it('counts on-device models as running in an automatic mode when there is nothing in the cloud', () => {
    const local = { transcription_default_model: 'local/parakeet-v3', cleanup_default_model: 'local/qwen2.5-1.5b-instruct', model_selection_mode: 'fastest' };
    expect(providerUse('local', local)).toEqual({ transcription: 'main', cleanup: 'main' });
  });

  it('keeps cloud cleanup as a backup behind a selected Apple Intelligence model in every mode', () => {
    const apple = { ...settings, cleanup_default_model: 'apple-intelligence/system', cleanup_fallback_models: ['openai/gpt-5-mini', 'groq/qwen/qwen3.8-27b'] };
    for (const model_selection_mode of ['manual', 'fastest', 'balanced', 'quality']) {
      expect(providerUse('openai', { ...apple, model_selection_mode }).cleanup).toBe('backup');
      expect(providerUse('groq', { ...apple, model_selection_mode }).cleanup).toBe('backup');
    }
  });
});
