import type { ProviderId, ProviderModelMap } from '../../settings';
import { customProvider, isCustomProviderId } from '../../customProviders.svelte';

export type TaskType = 'transcription' | 'cleanup';
export type UiProviderId = 'groq' | 'openai' | 'google' | 'assemblyai' | 'openrouter' | 'xai';

export const ALL_PROVIDER_IDS: ProviderId[] = [
  'groq',
  'openai',
  'google',
  'assemblyai',
  'openrouter',
  'xai',
  'local',
  'apple-intelligence',
];

export const GROQ_GPT_OSS_20B_MODEL = 'openai/gpt-oss-20b';
export const GROQ_QWEN_3_6_27B_MODEL = 'qwen/qwen3.6-27b';
export const GROQ_QWEN_3_8_27B_MODEL = 'qwen/qwen3.8-27b';
const DEPRECATED_GROQ_LLAMA_8B_MODEL = 'llama-3.1-8b-instant';
const DEPRECATED_GROQ_LLAMA_70B_MODEL = 'llama-3.3-70b-versatile';

export type ProviderSection = {
  id: UiProviderId;
  label: string;
  storeProvider: ProviderId;
  tasks: TaskType[];
};

export const providerSections: ProviderSection[] = [
  { id: 'groq', label: 'Groq', storeProvider: 'groq', tasks: ['transcription', 'cleanup'] },
  { id: 'openai', label: 'OpenAI', storeProvider: 'openai', tasks: ['transcription', 'cleanup'] },
  { id: 'google', label: 'Gemini', storeProvider: 'google', tasks: ['transcription', 'cleanup'] },
  { id: 'assemblyai', label: 'AssemblyAI', storeProvider: 'assemblyai', tasks: ['transcription'] },
  { id: 'openrouter', label: 'OpenRouter', storeProvider: 'openrouter', tasks: ['transcription', 'cleanup'] },
  { id: 'xai', label: 'xAI', storeProvider: 'xai', tasks: ['transcription', 'cleanup'] },
];

export type ModelTag = 'accurate' | 'fast' | 'cheap';
export type ModelTier = 'premium' | 'standard';

export type CatalogEntry = {
  provider: ProviderId;
  id: string;
  label: string;
  tasks: TaskType[];
  tags: ModelTag[];
  tier?: ModelTier;
};

export const CATALOG: CatalogEntry[] = [
  { provider: 'apple-intelligence', id: 'system', label: 'Apple Intelligence', tasks: ['cleanup'], tags: [] },
  { provider: 'groq', id: 'whisper-large-v3', label: 'Whisper Large v3', tasks: ['transcription'], tags: ['accurate'], tier: 'premium' },
  { provider: 'groq', id: 'whisper-large-v3-turbo', label: 'Whisper Large v3 Turbo', tasks: ['transcription'], tags: ['fast', 'cheap'], tier: 'standard' },
  { provider: 'groq', id: GROQ_QWEN_3_8_27B_MODEL, label: 'Qwen3.8 27B', tasks: ['cleanup'], tags: ['fast'], tier: 'standard' },
  { provider: 'openai', id: 'gpt-transcribe', label: 'GPT Transcribe', tasks: ['transcription'], tags: ['accurate'], tier: 'standard' },
  { provider: 'openai', id: 'gpt-6-luna', label: 'GPT-6 Luna', tasks: ['cleanup'], tags: ['fast', 'cheap'], tier: 'standard' },
  { provider: 'openai', id: 'gpt-6.1-terra', label: 'GPT-6.1 Terra', tasks: ['cleanup'], tags: ['accurate'], tier: 'premium' },
  { provider: 'google', id: 'gemini-3.5-transcribe', label: 'Gemini 3.5 Transcribe', tasks: ['transcription'], tags: ['accurate'], tier: 'premium' },
  { provider: 'google', id: 'gemini-helium', label: 'Gemini Helium', tasks: ['cleanup'], tags: ['accurate'], tier: 'premium' },
  { provider: 'google', id: 'gemini-3.5-flash-lite', label: 'Gemini 3.5 Flash Lite', tasks: ['transcription', 'cleanup'], tags: ['fast', 'cheap'], tier: 'standard' },
  { provider: 'assemblyai', id: 'universal-3-6-pro', label: 'Universal-3.6 Pro (Sync)', tasks: ['transcription'], tags: ['fast', 'accurate'], tier: 'premium' },
  { provider: 'assemblyai', id: 'assemblyai-stt-3-7', label: 'AssemblyAI-STT-3.7', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'assemblyai', id: 'universal-2', label: 'Universal-2', tasks: ['transcription'], tags: ['fast', 'cheap'], tier: 'standard' },
  { provider: 'openrouter', id: 'openai/whisper-large-v3', label: 'Whisper Large v3', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'openrouter', id: 'openai/gpt-6-luna', label: 'GPT-6 Luna', tasks: ['cleanup'], tags: ['fast', 'cheap'], tier: 'standard' },
  { provider: 'openrouter', id: 'deepseek/deepseek-v4.1-flash-1214', label: 'DeepSeek V4.1 Flash 1214', tasks: ['cleanup'], tags: ['fast', 'cheap'] },
  { provider: 'openrouter', id: 'nvidia/nemotron-3.5-lightning', label: 'Nemotron 3.5 Lightning', tasks: ['cleanup'], tags: ['fast', 'cheap'] },
  { provider: 'xai', id: 'grok-voice-transcribe-2.0', label: 'Grok Voice Transcribe 2.0', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'xai', id: 'grok-4.3', label: 'Grok 4.3', tasks: ['cleanup'], tags: ['fast'], tier: 'standard' },
  { provider: 'local', id: 'parakeet-v3', label: 'Parakeet V3', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'local', id: 'apple-speech', label: 'Apple Speech', tasks: ['transcription'], tags: [] },
  { provider: 'local', id: 'whisper-small', label: 'Whisper Small', tasks: ['transcription'], tags: [] },
  { provider: 'local', id: 'whisper-large-v3-turbo', label: 'Whisper Large V3 Turbo', tasks: ['transcription'], tags: [] },
  { provider: 'local', id: 'fluid-parakeet-ultra', label: 'Parakeet Ultra · CoreML', tasks: ['transcription'], tags: [] },
  { provider: 'local', id: 'fluid-parakeet-110m', label: 'Parakeet 110M · CoreML', tasks: ['transcription'], tags: [] },
  { provider: 'local', id: 'fluid-parakeet-ja', label: 'Parakeet Japanese · CoreML', tasks: ['transcription'], tags: [] },
  { provider: 'local', id: 'parakeet-v2', label: 'Parakeet V2', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'local', id: 'moonshine-base', label: 'Moonshine Base', tasks: ['transcription'], tags: ['fast'] },
  { provider: 'local', id: 'moonshine-tiny', label: 'Moonshine Tiny', tasks: ['transcription'], tags: ['fast'] },
  { provider: 'local', id: 'moonshine-small', label: 'Moonshine Small', tasks: ['transcription'], tags: ['fast'] },
  { provider: 'local', id: 'moonshine-medium', label: 'Moonshine Medium', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'local', id: 'sense-voice', label: 'SenseVoice', tasks: ['transcription'], tags: ['fast'] },
  { provider: 'local', id: 'gigaam-v3', label: 'GigaAM v3', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'local', id: 'canary-180m-flash', label: 'Canary 180M Flash', tasks: ['transcription'], tags: ['fast'] },
  { provider: 'local', id: 'canary-1b-v2', label: 'Canary 1B v2', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'local', id: 'cohere', label: 'Cohere', tasks: ['transcription'], tags: ['accurate'] },
  { provider: 'local', id: 'gemma-4-e2b', label: 'Gemma 4 E2B', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'gemma-4-e4b', label: 'Gemma 4 E4B', tasks: ['cleanup'], tags: ['accurate'] },
  { provider: 'local', id: 'qwen2.5-0.5b-instruct', label: 'Qwen 2.5 0.5B Instruct', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'qwen2.5-1.5b-instruct', label: 'Qwen 2.5 1.5B Instruct', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'qwen2.5-3b-instruct', label: 'Qwen 2.5 3B Instruct', tasks: ['cleanup'], tags: ['accurate'] },
  { provider: 'local', id: 'qwen2.5-7b-instruct', label: 'Qwen 2.5 7B Instruct', tasks: ['cleanup'], tags: ['accurate'] },
  { provider: 'local', id: 'phi-3-mini-4k-instruct', label: 'Phi-3 Mini 4K Instruct', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'smollm2-360m-instruct', label: 'SmolLM2 360M Instruct', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'smollm2-1.7b-instruct', label: 'SmolLM2 1.7B Instruct', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'granite-3.3-2b-instruct', label: 'Granite 3.3 2B Instruct', tasks: ['cleanup'], tags: ['fast'] },
  { provider: 'local', id: 'granite-3.3-8b-instruct', label: 'Granite 3.3 8B Instruct', tasks: ['cleanup'], tags: ['accurate'] },
];

const CATALOG_BY_KEY = new Map(CATALOG.map((entry) => [`${entry.provider}/${entry.id}`, entry]));

export function catalogEntry(provider: ProviderId, model: string): CatalogEntry | undefined {
  return CATALOG_BY_KEY.get(`${provider}/${model.trim()}`);
}

export function catalogFor(task: TaskType, provider?: ProviderId): CatalogEntry[] {
  return CATALOG.filter(
    (entry) => entry.tasks.includes(task) && (!provider || entry.provider === provider),
  );
}

export function buildRecommended(
  catalog: CatalogEntry[],
): Record<TaskType, Partial<Record<UiProviderId, { premium: string; standard: string }>>> {
  const built: Record<string, Record<string, Record<string, string>>> = {
    transcription: {},
    cleanup: {},
  };

  for (const entry of catalog) {
    if (!entry.tier || entry.provider === 'local') continue;
    for (const task of entry.tasks) {
      const provider = (built[task][entry.provider] ??= {});
      if (provider[entry.tier]) {
        throw new Error(
          `Two ${entry.tier} models for ${entry.provider} ${task}: ${provider[entry.tier]} and ${entry.id}`,
        );
      }
      provider[entry.tier] = entry.id;
    }
  }

  return built as Record<
    TaskType,
    Partial<Record<UiProviderId, { premium: string; standard: string }>>
  >;
}

export const recommendedModels = buildRecommended(CATALOG);

export function migrateDeprecatedGroqCleanupModel(model: string): string {
  const normalized = model.trim();
  if (
    normalized === DEPRECATED_GROQ_LLAMA_8B_MODEL
    || normalized === DEPRECATED_GROQ_LLAMA_70B_MODEL
    || normalized === GROQ_GPT_OSS_20B_MODEL
    || normalized === 'openai/gpt-oss-120b'
    || normalized === GROQ_QWEN_3_6_27B_MODEL
  ) {
    return GROQ_QWEN_3_8_27B_MODEL;
  }
  return normalized;
}

export function migrateDeprecatedGoogleModel(model: string): string {
  const normalized = model.trim();
  return normalized === 'gemini-3.7-flash' || normalized === 'gemini-2.5-pro' || normalized === 'gemini-2.5-flash'
    ? 'gemini-3.5-flash-lite'
    : normalized;
}

export function migrateDeprecatedCleanupModel(provider: ProviderId, model: string): string {
  if (provider === 'groq') return migrateDeprecatedGroqCleanupModel(model);
  if (provider === 'google') return model === 'gemini-3.5-flash' ? 'gemini-helium' : migrateDeprecatedGoogleModel(model);
  if (provider === 'openai' && [
    'gpt-4o', 'gpt-4o-2024-08-06', 'gpt-4o-2024-11-20',
    'gpt-4o-mini', 'gpt-4o-mini-2024-07-18',
    'gpt-4.1', 'gpt-4.1-2025-04-14', 'gpt-4.1-mini', 'gpt-4.1-mini-2025-04-14',
  ].includes(model)) {
    return 'gpt-6-luna';
  }
  if (provider === 'xai' && ['grok-4-fast-non-reasoning', 'grok-4-1-fast-non-reasoning'].includes(model)) {
    return 'grok-4.3';
  }
  return model;
}

/** What a speech model that is being shut off is replaced with, or the model itself. */
export function currentSpeechModel(provider: ProviderId, model: string): string {
  const id = model.trim();
  // OpenAI shuts these off on February 26, 2027. Dated versions end in -YYYY-MM-DD.
  if (provider === 'openai' && /^(?:gpt-4o(?:-mini)?-transcribe|whisper-1)(?:-\d{4}-\d{2}-\d{2})?$/.test(id)) return 'gpt-transcribe';
  // AssemblyAI retires these in February and March 2027.
  if (provider === 'assemblyai' && ['universal-3-5-pro', 'universal-3-pro'].includes(id)) return 'assemblyai-stt-3-7';
  return provider === 'google' ? migrateDeprecatedGoogleModel(id) : id;
}

export function isRetiredSpeechModel(provider: ProviderId, model: string): boolean {
  return ['openai', 'assemblyai'].includes(provider) && currentSpeechModel(provider, model) !== model.trim();
}

export function migrateSpeechModelId(id: string): string {
  const parsed = splitModelId(id);
  return parsed ? modelId(parsed.provider, currentSpeechModel(parsed.provider, parsed.model)) : id;
}

/** Comparing needs two different models, so it turns off when every saved backup became the main model. */
export function migrateSpeechPicks(savedMain: string, savedFallbacks: string[], dual: boolean) {
  const main = migrateSpeechModelId(savedMain);
  const fallbacks = [...new Set(savedFallbacks.map(migrateSpeechModelId))].filter(id => id !== main);
  return { main, fallbacks, dual: dual && (fallbacks.length > 0 || savedFallbacks.length === 0) };
}

export function migrateCleanupModelId(id: string): string {
  const parsed = splitModelId(id);
  return parsed ? modelId(parsed.provider, migrateDeprecatedCleanupModel(parsed.provider, parsed.model)) : id;
}

export const emptyProviderModelMap = (): ProviderModelMap => ({
  groq: [],
  openai: [],
  google: [],
  assemblyai: [],
  openrouter: [],
  xai: [],
  local: [],
  'apple-intelligence': [],
});

export function modelId(provider: ProviderId, modelName: string): string {
  return `${provider}/${modelName.trim()}`;
}

export function splitModelId(id: string): { provider: ProviderId; model: string } | null {
  const idx = id.indexOf('/');
  if (idx <= 0) return null;

  const provider = id.slice(0, idx) as ProviderId;
  const model = id.slice(idx + 1).trim();
  if ((!ALL_PROVIDER_IDS.includes(provider) && !isCustomProviderId(provider)) || !model) return null;

  return { provider, model };
}

export function mergeProviderModelMap(raw: unknown): ProviderModelMap {
  const base = emptyProviderModelMap();
  if (!raw || typeof raw !== 'object') return base;

  for (const provider of [...ALL_PROVIDER_IDS, ...Object.keys(raw).filter(isCustomProviderId)]) {
    const values = (raw as Record<string, unknown>)[provider];
    if (Array.isArray(values)) {
      base[provider] = values
        .map((value) => String(value).trim())
        .filter(Boolean)
        .map((value) => currentSpeechModel(provider as ProviderId, value))
        .filter((value, index, models) => models.indexOf(value) === index);
    }
  }

  return base;
}

export function taskLabel(type: TaskType): string {
  return type === 'transcription' ? 'Transcription' : 'Cleanup';
}

export function providerDisplayLabel(provider: ProviderId): string {
  if (isCustomProviderId(provider)) return customProvider(provider)?.name ?? 'Removed provider';
  switch (provider) {
    case 'openai':
      return 'OpenAI';
    case 'google':
      return 'Gemini';
    case 'assemblyai':
      return 'AssemblyAI';
    case 'openrouter':
      return 'OpenRouter';
    case 'xai':
      return 'xAI';
    case 'local':
      return 'Local';
    case 'apple-intelligence':
      return 'Apple Intelligence';
    default:
      return 'Groq';
  }
}

export function qualifiedModelLabel(provider: ProviderId, model: string): string {
  const label = modelDisplayLabel(provider, model);
  const prefix = providerDisplayLabel(provider);
  return label.toLowerCase().startsWith(prefix.toLowerCase()) ? label : `${prefix} ${label}`;
}

export function modelDisplayLabel(provider: ProviderId, model: string): string {
  return catalogEntry(provider, model)?.label ?? model;
}
