import { describe, expect, it } from 'vitest';
import {
  buildRecommended,
  CATALOG,
  catalogFor,
  migrateCleanupModelId,
  migrateDeprecatedGroqCleanupModel,
  migrateDeprecatedGoogleModel,
  migrateSpeechModelId,
  migrateSpeechPicks,
  mergeProviderModelMap,
  modelDisplayLabel,
  providerSections,
  recommendedModels,
  type CatalogEntry,
} from './models';

describe('buildRecommended', () => {
  it('gives every built-in cleanup provider a standard recommendation', () => {
    for (const section of providerSections) {
      if (!section.tasks.includes('cleanup')) continue;
      expect(recommendedModels.cleanup[section.id]?.standard, section.id).toBeTruthy();
    }
  });

  it('never lets catalog order silently pick a tier winner', () => {
    const duplicated: CatalogEntry[] = [
      ...CATALOG,
      {
        provider: 'groq',
        id: 'some-other-model',
        label: 'Some Other Model',
        tasks: ['transcription'],
        tags: ['accurate'],
        tier: 'premium',
      },
    ];
    expect(() => buildRecommended(duplicated)).toThrow(/Two premium models for groq transcription/);
  });

  it('leaves local models out of preset matching', () => {
    expect(Object.keys(recommendedModels.transcription)).not.toContain('local');
    expect(CATALOG.some((entry) => entry.provider === 'local' && entry.tier)).toBe(false);
  });
});

describe('catalogFor', () => {
  it('only returns models that declare the task', () => {
    expect(catalogFor('cleanup').every((entry) => entry.tasks.includes('cleanup'))).toBe(true);
    expect(catalogFor('cleanup', 'assemblyai')).toEqual([]);
  });

  it('recommends Helium for quality cleanup and retains Flash-Lite for speech and standard cleanup', () => {
    const ids = (task: 'transcription' | 'cleanup') =>
      catalogFor(task, 'google').map((entry) => entry.id);
    expect(ids('transcription')).toContain('gemini-3.5-flash-lite');
    expect(ids('cleanup')).toContain('gemini-3.5-flash-lite');
    expect(ids('cleanup')).toContain('gemini-helium');
    expect(ids('transcription')).not.toContain('gemini-helium');
    expect(ids('cleanup')).not.toContain('gemini-2.5-flash-lite');
    expect(ids('cleanup')).not.toContain('gemini-3.7-flash');
    expect(recommendedModels.cleanup.google).toEqual({
      premium: 'gemini-helium',
      standard: 'gemini-3.5-flash-lite',
    });
    expect(recommendedModels.cleanup.groq).toEqual({
      standard: 'qwen/qwen3.8-27b',
    });
  });

  it.each([
    ['openai/gpt-4o-mini-2024-07-18', 'openai/gpt-6-luna'],
    ['openai/gpt-4o-mini-transcribe', 'openai/gpt-4o-mini-transcribe'],
    ['openrouter/openai/gpt-4o-mini', 'openrouter/openai/gpt-4o-mini'],
    ['google/gemini-3.5-flash', 'google/gemini-helium'],
    ['xai/grok-4-fast-non-reasoning', 'xai/grok-4.3'],
  ])('normalizes saved cleanup ID %s to %s', (saved, expected) => {
    expect(migrateCleanupModelId(saved)).toBe(expected);
  });

  it('offers only gpt-transcribe for OpenAI speech', () => {
    expect(catalogFor('transcription', 'openai').map((entry) => entry.id)).toEqual(['gpt-transcribe']);
  });

  it.each([
    ['openai/gpt-4o-transcribe', 'openai/gpt-transcribe'],
    ['openai/gpt-4o-mini-transcribe', 'openai/gpt-transcribe'],
    ['openai/gpt-4o-mini-transcribe-2025-03-20', 'openai/gpt-transcribe'],
    ['openai/gpt-4o-mini-transcribe-2025-12-15', 'openai/gpt-transcribe'],
    ['openai/whisper-1', 'openai/gpt-transcribe'],
    ['openai/gpt-4o-transcribe-diarize', 'openai/gpt-4o-transcribe-diarize'],
    ['assemblyai/universal-3-5-pro', 'assemblyai/assemblyai-stt-3-7'],
    ['assemblyai/universal-3-pro', 'assemblyai/assemblyai-stt-3-7'],
    ['assemblyai/universal-2', 'assemblyai/universal-2'],
    ['assemblyai/universal-3-6-pro', 'assemblyai/universal-3-6-pro'],
    ['openrouter/assemblyai/universal-3-5-pro', 'openrouter/assemblyai/universal-3-5-pro'],
    ['groq/whisper-large-v3', 'groq/whisper-large-v3'],
    ['openrouter/openai/whisper-1', 'openrouter/openai/whisper-1'],
    ['custom:4c28f3de-9e72-46e8-9f80-2680b9028d1b/whisper-1', 'custom:4c28f3de-9e72-46e8-9f80-2680b9028d1b/whisper-1'],
  ])('normalizes saved speech ID %s to %s', (saved, expected) => {
    expect(migrateSpeechModelId(saved)).toBe(expected);
  });

  it('drops duplicate speech picks and compares only when a second model is left', () => {
    const main = 'openai/gpt-transcribe';
    expect(migrateSpeechPicks('openai/gpt-4o-transcribe', ['openai/gpt-4o-mini-transcribe', 'openai/whisper-1'], true))
      .toEqual({ main, fallbacks: [], dual: false });
    expect(migrateSpeechPicks('openai/gpt-4o-transcribe', ['openai/whisper-1', 'local/parakeet-v3'], true))
      .toEqual({ main, fallbacks: ['local/parakeet-v3'], dual: true });
    expect(migrateSpeechPicks('groq/whisper-large-v3', ['openai/whisper-1', 'openai/gpt-4o-transcribe'], true))
      .toEqual({ main: 'groq/whisper-large-v3', fallbacks: [main], dual: true });
    expect(migrateSpeechPicks('groq/whisper-large-v3', [], true).dual).toBe(true);
  });

  it('offers the current AssemblyAI models, the default first', () => {
    expect(catalogFor('transcription', 'assemblyai').map(({ id, label, tags, tier }) => ({ id, label, tags, tier }))).toEqual([
      { id: 'universal-3-6-pro', label: 'Universal-3.6 Pro (Sync)', tags: ['fast', 'accurate'], tier: 'premium' },
      { id: 'assemblyai-stt-3-7', label: 'AssemblyAI-STT-3.7', tags: ['accurate'], tier: undefined },
      { id: 'universal-2', label: 'Universal-2', tags: ['fast', 'cheap'], tier: 'standard' },
    ]);
    expect(mergeProviderModelMap({ assemblyai: ['universal-2', 'universal-3-5-pro', 'assemblyai-stt-3-7'] }).assemblyai).toEqual(['universal-2', 'assemblyai-stt-3-7']);
  });

  it('updates saved OpenAI model lists and leaves other providers alone', () => {
    const custom = 'custom:4c28f3de-9e72-46e8-9f80-2680b9028d1b';
    const map = mergeProviderModelMap({ openai: ['gpt-4o-mini-transcribe', 'whisper-1'], [custom]: ['whisper-1'] });
    expect(map.openai).toEqual(['gpt-transcribe']);
    expect(map[custom as keyof typeof map]).toEqual(['whisper-1']);
  });

  it('migrates unsupported Google cleanup models to Flash-Lite', () => {
    expect(migrateDeprecatedGoogleModel('gemini-3.7-flash')).toBe('gemini-3.5-flash-lite');
    expect(migrateDeprecatedGoogleModel('gemini-2.5-pro')).toBe('gemini-3.5-flash-lite');
    expect(migrateDeprecatedGoogleModel('gemini-2.5-flash')).toBe('gemini-3.5-flash-lite');
    expect(migrateDeprecatedGoogleModel('gemini-3.5-flash')).toBe('gemini-3.5-flash');
  });

  it('migrates deprecated Groq cleanup models to Qwen 3.8', () => {
    expect(migrateDeprecatedGroqCleanupModel('llama-3.1-8b-instant')).toBe('qwen/qwen3.8-27b');
    expect(migrateDeprecatedGroqCleanupModel('openai/gpt-oss-20b')).toBe('qwen/qwen3.8-27b');
    expect(migrateDeprecatedGroqCleanupModel('openai/gpt-oss-120b')).toBe('qwen/qwen3.8-27b');
    expect(migrateDeprecatedGroqCleanupModel('qwen/qwen3.6-27b')).toBe('qwen/qwen3.8-27b');
  });
});

describe('modelDisplayLabel', () => {
  const LEGACY_LABELS: Record<string, string> = {
    'assemblyai/assemblyai-stt-3-7': 'AssemblyAI-STT-3.7',
    'assemblyai/universal-2': 'Universal-2',
    'local/gemma-4-e2b': 'Gemma 4 E2B',
    'local/gemma-4-e4b': 'Gemma 4 E4B',
    'local/parakeet-v3': 'Parakeet V3',
    'local/parakeet-v2': 'Parakeet V2',
    'local/moonshine-base': 'Moonshine Base',
    'local/moonshine-tiny': 'Moonshine Tiny',
    'local/moonshine-small': 'Moonshine Small',
    'local/moonshine-medium': 'Moonshine Medium',
    'local/sense-voice': 'SenseVoice',
    'local/gigaam-v3': 'GigaAM v3',
    'local/canary-180m-flash': 'Canary 180M Flash',
    'local/canary-1b-v2': 'Canary 1B v2',
    'local/cohere': 'Cohere',
    'local/qwen2.5-0.5b-instruct': 'Qwen 2.5 0.5B Instruct',
    'local/qwen2.5-1.5b-instruct': 'Qwen 2.5 1.5B Instruct',
    'local/qwen2.5-3b-instruct': 'Qwen 2.5 3B Instruct',
    'local/qwen2.5-7b-instruct': 'Qwen 2.5 7B Instruct',
    'local/phi-3-mini-4k-instruct': 'Phi-3 Mini 4K Instruct',
    'local/smollm2-360m-instruct': 'SmolLM2 360M Instruct',
    'local/smollm2-1.7b-instruct': 'SmolLM2 1.7B Instruct',
    'local/granite-3.3-2b-instruct': 'Granite 3.3 2B Instruct',
    'local/granite-3.3-8b-instruct': 'Granite 3.3 8B Instruct',
  };

  it('matches every label the old switch produced', () => {
    for (const [key, expected] of Object.entries(LEGACY_LABELS)) {
      const slash = key.indexOf('/');
      const provider = key.slice(0, slash) as CatalogEntry['provider'];
      expect(modelDisplayLabel(provider, key.slice(slash + 1)), key).toBe(expected);
    }
  });

  it('falls back to the raw id for models it has never heard of', () => {
    expect(modelDisplayLabel('groq', 'distil-whisper-large-v3-en')).toBe(
      'distil-whisper-large-v3-en',
    );
  });
});
