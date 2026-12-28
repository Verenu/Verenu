import { invoke } from '../../tauri';
import type { ProviderId } from '../../settings';
import { isAndroid } from '../../platform';
import { getTranscriptionLanguageLabel } from '../../transcriptionLanguages';
import { getLanguageSupport } from '../../transcriptionLanguageSupport';
import { isTrustworthy, type ModelCatalogCache } from '../../modelCatalogStore.svelte';
import type { LocalSttModelInfo } from '../../tauri';
import type { CustomProvider } from '../../customProviders.svelte';
import {
  modelId,
  recommendedModels,
  CATALOG,
  providerSections,
  splitModelId,
  type TaskType,
  type UiProviderId,
} from './models';

export type Hardware = {
  isAndroid?: boolean;
  totalRamMb: number;
  freeRamMb: number;
  gpus: { vramTotalMb: number; vramUsedMb: number }[];
  unknown: boolean;
};

export type RequiredLocalModel = { task: TaskType; id: string; sizeMb: number };

export type PresetTarget = {
  transcriptionDefaultModel: string;
  cleanupEnabled: boolean;
  cleanupDefaultModel: string | null;
  dualTranscription: boolean;
  transcriptionFallbacks: string[];
  cleanupFallbacks: string[];
  requiredLocalModels: RequiredLocalModel[];
};

export type Preset = {
  id: string;
  kind: 'preset' | 'add-key';
  name: string;
  tagline: string;
  position: number;
  offline: boolean;
  target: PresetTarget | null;
};

export type ActiveConfig = {
  transcriptionDefaultModel: string;
  cleanupEnabled: boolean;
  cleanupDefaultModel: string;
  dualTranscription: boolean;
  transcriptionFallbacks: string[];
  cleanupFallbacks: string[];
};

export type ModelPerformance = {
  task: TaskType;
  id: string;
  samples: number;
  failures: number;
  latency_ms: number;
  updated_at_ms: number;
};

export type PresetOptions = {
  language?: string;
  localModels?: LocalSttModelInfo[];
  installedLocal?: { transcription: string[]; cleanup: string[] };
  localCleanupReady?: boolean;
  includeTranscriptionOnly?: boolean;
  localOnly?: boolean;
  cache?: ModelCatalogCache;
  performance?: ModelPerformance[];
  customProviders?: CustomProvider[];
  /** Put this service first wherever it can do the job. The other connected services become backups. */
  preferProvider?: ProviderId;
};

export function modelLabel(id: string): string {
  const parsed = splitModelId(id);
  const label = CATALOG.find(entry => entry.provider === parsed?.provider && entry.id === parsed.model)?.label ?? parsed?.model ?? id;
  const provider = parsed?.provider === 'local' ? 'Local' : providerSections.find(provider => provider.id === parsed?.provider)?.label ?? parsed?.provider;
  return provider ? `${provider}: ${label}` : label;
}

export function supportsLocalLanguage(id: string, options: PresetOptions): boolean {
  const model = options.localModels?.find(model => model.id === id);
  if (id === 'fluid-english-booster' || model?.engine_type === 'ctc_booster') return false;
  if (!options.language || options.language === 'auto') return true;
  const languages = model?.supported_languages;
  const wildcard = languages?.some(language => /^(multilingual|system languages)$/i.test(language));
  if (!languages || wildcard) {
    const support = getLanguageSupport('local', id);
    return support === 'all' || support.some(code => code === options.language);
  }
  return languages.some(language => language.toLowerCase() === getTranscriptionLanguageLabel(options.language!).toLowerCase());
}

function usableRecommendation(id: string, task: TaskType, options: PresetOptions): boolean {
  const parsed = splitModelId(id);
  if (!parsed) return false;
  if (task === 'transcription' && options.language && options.language !== 'auto') {
    const support = getLanguageSupport(parsed.provider, parsed.model);
    if (support !== 'all' && !support.some(code => code === options.language)) return false;
  }
  const cache = options.cache?.[parsed.provider];
  const metadata = cache?.metadata?.[parsed.model];
  if (metadata && !metadata.tasks.includes(task)) return false;
  return !(isTrustworthy(cache) && !cache!.ids.includes(parsed.model) && (cache!.missing[id]?.count ?? 0) >= 2);
}

function measuredOrder(ids: string[], task: TaskType, options: PresetOptions): string[] {
  const measurement = (id: string) => options.performance?.find(sample => sample.id === id && sample.task === task && sample.samples >= 3 && Date.now() - sample.updated_at_ms < 7 * 86400000);
  const unhealthy = (id: string) => { const sample = measurement(id); return !!sample && sample.failures * 2 >= sample.samples; };
  const ordered = [...new Set(ids)].sort((a, b) => Number(unhealthy(a)) - Number(unhealthy(b)));
  for (const failed of [false, true]) {
    const measured = ordered.map((id, index) => ({ id, index, sample: measurement(id) }))
      .filter(row => row.sample && unhealthy(row.id) === failed);
    const sorted = [...measured].sort((a, b) => a.sample!.latency_ms - b.sample!.latency_ms);
    measured.forEach((row, index) => { ordered[row.index] = sorted[index].id; });
  }
  return ordered;
}

const CAPABLE_DEFAULT: Hardware = { totalRamMb: 16384, freeRamMb: 12288, gpus: [], unknown: true };

type RawHardware = {
  is_android?: boolean;
  total_ram_mb?: number;
  free_ram_mb?: number;
  gpus?: { vram_total_mb?: number; vram_used_mb?: number }[];
};

export async function getHardware(): Promise<Hardware> {
  try {
    const raw = await invoke<RawHardware>('get_hardware_capabilities');
    if (!raw || !raw.total_ram_mb) return { ...CAPABLE_DEFAULT, isAndroid: raw?.is_android ?? false };
    return {
      isAndroid: raw.is_android ?? false,
      totalRamMb: raw.total_ram_mb,
      freeRamMb: raw.free_ram_mb ?? 0,
      gpus: (raw.gpus ?? []).map((gpu) => ({
        vramTotalMb: gpu.vram_total_mb ?? 0,
        vramUsedMb: gpu.vram_used_mb ?? 0,
      })),
      unknown: false,
    };
  } catch {
    return { ...CAPABLE_DEFAULT, isAndroid };
  }
}

const OS_HEADROOM_MB = 3000;
const RAM_FACTOR = 1.3;

export function ramNeededMb(sizesMb: number[]): number {
  const total = sizesMb.reduce((sum, size) => sum + size, 0);
  return Math.round(total * RAM_FACTOR) + OS_HEADROOM_MB;
}

export function fitsHardware(hardware: Hardware, sizesMb: number[]): boolean {
  return hardware.unknown || hardware.totalRamMb >= ramNeededMb(sizesMb);
}

const STT_PARAKEET_V3 = { id: 'parakeet-v3', sizeMb: 456 };
const STT_MOONSHINE_TINY = { id: 'moonshine-tiny', sizeMb: 31 };
const STT_COHERE = { id: 'cohere', sizeMb: 1708 };

const LLM_QWEN_1_5B = { id: 'qwen2.5-1.5b-instruct', sizeMb: 1080 };
const LLM_QWEN_3B = { id: 'qwen2.5-3b-instruct', sizeMb: 1960 };
const LLM_QWEN_7B = { id: 'qwen2.5-7b-instruct', sizeMb: 4680 };
const LLM_QWEN_0_5B = { id: 'qwen2.5-0.5b-instruct', sizeMb: 430 };

type LocalTier = {
  key: string;
  name: string;
  tagline: string;
  position: number;
  stt: { id: string; sizeMb: number };
  llm: { id: string; sizeMb: number } | null;
};

const LOCAL_TIERS: LocalTier[] = [
  {
    key: 'fastest',
    name: 'Fastest',
    tagline: 'Fast and light. Runs entirely on your device, private and offline.',
    position: 0.8,
    stt: STT_PARAKEET_V3,
    llm: LLM_QWEN_1_5B,
  },
  {
    key: 'balanced',
    name: 'Balanced',
    tagline: 'A good mix of speed and accuracy. Runs entirely on your device, private and offline.',
    position: 0.5,
    stt: STT_PARAKEET_V3,
    llm: LLM_QWEN_3B,
  },
  {
    key: 'accurate',
    name: 'Quality',
    tagline: 'Stronger speech and cleanup models. Private and offline.',
    position: 0.2,
    stt: STT_COHERE,
    llm: LLM_QWEN_7B,
  },
];

const ANDROID_LOCAL_TIERS: LocalTier[] = [
  {
    key: 'fastest', name: 'Fastest',
    tagline: 'Small English speech and cleanup models. Private and offline.',
    position: 0.85, stt: STT_MOONSHINE_TINY, llm: LLM_QWEN_0_5B,
  },
];

function localTiers(hardware: Hardware): LocalTier[] {
  if (hardware.isAndroid) return ANDROID_LOCAL_TIERS;
  return LOCAL_TIERS;
}

function localTierSizes(tier: LocalTier): number[] {
  return tier.llm ? [tier.stt.sizeMb, tier.llm.sizeMb] : [tier.stt.sizeMb];
}

function localTierTarget(tier: LocalTier): PresetTarget {
  const required: RequiredLocalModel[] = [{ task: 'transcription', id: tier.stt.id, sizeMb: tier.stt.sizeMb }];
  if (tier.llm) required.push({ task: 'cleanup', id: tier.llm.id, sizeMb: tier.llm.sizeMb });
  return {
    transcriptionDefaultModel: modelId('local', tier.stt.id),
    cleanupEnabled: tier.llm !== null,
    cleanupDefaultModel: tier.llm ? modelId('local', tier.llm.id) : null,
    dualTranscription: false,
    transcriptionFallbacks: [],
    cleanupFallbacks: [],
    requiredLocalModels: required,
  };
}

function localTierPreset(tier: LocalTier, idPrefix: string): Preset {
  return {
    id: `${idPrefix}-${tier.key}`,
    kind: 'preset',
    name: tier.name,
    tagline: tier.tagline,
    position: tier.position,
    offline: true,
    target: localTierTarget(tier),
  };
}

function transcriptionOnlyPreset(hardware: Hardware): Preset {
  const stt = !hardware.isAndroid && fitsHardware(hardware, [STT_PARAKEET_V3.sizeMb]) ? STT_PARAKEET_V3 : STT_MOONSHINE_TINY;
  return {
    id: 'local-transcription-only',
    kind: 'preset',
    name: 'Transcription only',
    tagline: 'Local AI for speech-to-text. Runs entirely on your device, private and offline.',
    position: 0.9,
    offline: true,
    target: {
      transcriptionDefaultModel: modelId('local', stt.id),
      cleanupEnabled: false,
      cleanupDefaultModel: null,
      dualTranscription: false,
      transcriptionFallbacks: [],
      cleanupFallbacks: [],
      requiredLocalModels: [{ task: 'transcription', id: stt.id, sizeMb: stt.sizeMb }],
    },
  };
}

type KeyStatus = Record<Exclude<ProviderId, 'apple-intelligence'>, boolean>;

const CLOUD_PROVIDERS: UiProviderId[] = ['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'];

function hasCloudKey(status: KeyStatus): boolean {
  return CLOUD_PROVIDERS.some((provider) => status[provider]);
}

function transcriptionModelFor(provider: UiProviderId, tier: 'standard' | 'premium'): string {
  const entry = recommendedModels.transcription[provider]!;
  return modelId(provider, entry[tier] ?? entry.standard ?? entry.premium);
}

function cleanupModelFor(provider: UiProviderId | undefined, tier: 'standard' | 'premium'): string | null {
  if (!provider) return null;
  const entry = recommendedModels.cleanup[provider];
  if (!entry) return null;
  return modelId(provider, entry[tier] ?? entry.standard ?? entry.premium);
}

export function eligibleSystemSpeechId(options: PresetOptions): string | null {
  const model = options.localModels?.find(m => m.engine_type === 'apple_speech' && m.install_kind === 'system_managed');
  return model && supportsLocalLanguage(model.id, options) ? model.id : null;
}

function systemSpeechPreset(id: string): Preset {
  return {
    id: 'local-transcription-only',
    kind: 'preset',
    name: 'Transcription only',
    tagline: 'Apple Speech on this Mac. No model download; macOS may ask for speech permission.',
    position: 0.9,
    offline: true,
    target: {
      transcriptionDefaultModel: modelId('local', id),
      cleanupEnabled: false,
      cleanupDefaultModel: null,
      dualTranscription: false,
      transcriptionFallbacks: [],
      cleanupFallbacks: [],
      requiredLocalModels: [],
    },
  };
}

export function buildPresets(status: KeyStatus, hardware: Hardware, localSupported: boolean, options: PresetOptions = {}): Preset[] {
  const systemSpeech = localSupported ? null : eligibleSystemSpeechId(options);
  const gatedOptions: PresetOptions = {
    ...options,
    installedLocal: systemSpeech && options.installedLocal?.transcription.includes(systemSpeech)
      ? { transcription: [systemSpeech], cleanup: [] }
      : undefined,
  };
  if (options.localOnly) {
    if (!localSupported) return systemSpeech ? [systemSpeechPreset(systemSpeech)] : [addKeyPreset()];
    const local = buildLocalOnlyPresets(hardware, options);
    if (!options.includeTranscriptionOnly || local.some(preset => preset.id === 'local-transcription-only')) return local;
    return [transcriptionOnlyPreset(hardware), ...local];
  }
  if (hasCloudKey(status) || options.customProviders?.some(provider => provider.supports_transcription && (!provider.requires_key || status[provider.id]))) {
    return [
      ...buildCloudPresets(status, localSupported ? options : gatedOptions),
      ...(localSupported ? buildLocalOnlyPresets(hardware, options) : systemSpeech ? [systemSpeechPreset(systemSpeech)] : []),
    ];
  }
  if (localSupported) {
    return buildLocalOnlyPresets(hardware, options);
  }
  return systemSpeech ? [systemSpeechPreset(systemSpeech)] : [addKeyPreset()];
}

const TRANSCRIPTION_ORDER: UiProviderId[] = ['groq', 'openai', 'google', 'assemblyai', 'openrouter', 'xai'];
const CLEANUP_FAST_ORDER: UiProviderId[] = ['openai', 'openrouter', 'google', 'groq', 'xai'];
const CLEANUP_ACCURATE_ORDER: UiProviderId[] = ['openai', 'google', 'groq', 'openrouter', 'xai'];

function cloudCandidates(status: KeyStatus, task: TaskType, tier: 'standard' | 'premium', options: PresetOptions): string[] {
  const order = task === 'transcription' ? TRANSCRIPTION_ORDER : tier === 'premium' ? CLEANUP_ACCURATE_ORDER : CLEANUP_FAST_ORDER;
  const ids = order.filter(provider => status[provider]).flatMap(provider => {
    const preferred = recommendedModels[task][provider]
      ? task === 'transcription' ? transcriptionModelFor(provider, tier) : cleanupModelFor(provider, tier)
      : null;
    const siblings = CATALOG.filter(entry => entry.provider === provider && entry.tasks.includes(task))
      .map(entry => modelId(provider, entry.id));
    return [...new Set([...(preferred ? [preferred] : []), ...siblings])]
      .filter(id => usableRecommendation(id, task, options)).slice(0, 1);
  });
  const custom = (options.customProviders ?? []).filter(provider => !provider.requires_key || status[provider.id])
    .filter(provider => task === 'transcription' ? provider.supports_transcription : provider.supports_cleanup)
    .flatMap(provider => (task === 'transcription' ? provider.transcription_models : provider.cleanup_models).map(id => modelId(provider.id, id)));
  const all = [...measuredOrder(ids, task, options), ...custom];
  const preferred = (id: string) => splitModelId(id)?.provider === options.preferProvider;
  return options.preferProvider ? [...all.filter(preferred), ...all.filter(id => !preferred(id))] : all;
}

export function installedLocalFallbacks(task: TaskType, options: PresetOptions): string[] {
  if (task === 'cleanup' && options.localCleanupReady === false) return [];
  const ids = (options.installedLocal?.[task] ?? []).filter(id => {
    if (task === 'transcription') return supportsLocalLanguage(id, options);
    return CATALOG.some(entry => entry.provider === 'local' && entry.id === id && entry.tasks.includes(task));
  });
  return measuredOrder(ids.map(id => modelId('local', id)), task, options);
}

function buildCloudPresets(status: KeyStatus, options: PresetOptions): Preset[] {
  const localSpeech = installedLocalFallbacks('transcription', options);
  const localCleanup = installedLocalFallbacks('cleanup', options);
  return (['fastest', 'balanced', 'accurate'] as const).flatMap((key): Preset[] => {
    const tier = key === 'fastest' ? 'standard' : 'premium';
    const speech = cloudCandidates(status, 'transcription', tier, options);
    const cleanup = cloudCandidates(status, 'cleanup', key === 'accurate' ? 'premium' : 'standard', options);
    if (!speech.length) return [];
    const secondary = key === 'accurate'
      ? cloudCandidates(status, 'transcription', 'standard', options).filter(id => id !== speech[0])
      : [];
    const transcriptionFallbacks = [...new Set([...secondary.slice(0, 1), ...speech.slice(1), ...secondary.slice(1), ...localSpeech])];
    return [{
      id: `cloud-${key}`, kind: 'preset',
      name: key === 'fastest' ? 'Fastest' : key === 'balanced' ? 'Balanced' : 'Quality',
      tagline: key === 'accurate' ? (transcriptionFallbacks.length ? 'Always compares two speech models to reduce hallucinated additions.' : 'The strongest models for speech and cleanup.') : key === 'fastest' ? 'Lighter models for short response times.' : 'Stronger speech recognition with lightweight cleanup.',
      position: key === 'fastest' ? 0.88 : key === 'balanced' ? 0.5 : 0.12,
      offline: false,
      target: cloudTarget({
        transcriptionDefaultModel: speech[0],
        transcriptionFallbacks,
        cleanupDefaultModel: cleanup[0] ?? localCleanup[0] ?? null,
        cleanupFallbacks: [...cleanup.slice(1), ...localCleanup].filter(id => id !== (cleanup[0] ?? localCleanup[0])),
        dualTranscription: key === 'accurate' && transcriptionFallbacks.length > 0,
      }),
    }];
  });
}

function cloudTarget(opts: {
  transcriptionDefaultModel: string;
  transcriptionFallbacks: string[];
  cleanupDefaultModel: string | null;
  cleanupFallbacks: string[];
  dualTranscription: boolean;
}): PresetTarget {
  const cleanupEnabled = opts.cleanupDefaultModel !== null;
  return {
    transcriptionDefaultModel: opts.transcriptionDefaultModel,
    cleanupEnabled,
    cleanupDefaultModel: opts.cleanupDefaultModel,
    dualTranscription: opts.dualTranscription,
    transcriptionFallbacks: opts.transcriptionFallbacks,
    cleanupFallbacks: cleanupEnabled ? opts.cleanupFallbacks : [],
    requiredLocalModels: [],
  };
}

function buildLocalOnlyPresets(hardware: Hardware, options: PresetOptions): Preset[] {
  const viable = localTiers(hardware).filter((tier) => fitsHardware(hardware, localTierSizes(tier)) && supportsLocalLanguage(tier.stt.id, options));
  if (viable.length === 0) {
    const installed = installedLocalFallbacks('transcription', options)[0];
    if (installed) return [{ ...transcriptionOnlyPreset(hardware), target: { ...transcriptionOnlyPreset(hardware).target!, transcriptionDefaultModel: installed, requiredLocalModels: [] } }];
    const floor = transcriptionOnlyPreset(hardware);
    return supportsLocalLanguage(floor.target!.requiredLocalModels[0].id, options) ? [floor] : [];
  }
  return viable.map(original => {
    let tier = original;
    if (tier.key === 'fastest') {
      const measured = (options.localModels ?? []).filter(model => model.is_downloaded && supportsLocalLanguage(model.id, options) && fitsHardware(hardware, [model.size_mb, ...(tier.llm ? [tier.llm.sizeMb] : [])]))
        .map(model => ({ model, sample: options.performance?.find(sample => sample.task === 'transcription' && sample.id === modelId('local', model.id) && sample.samples >= 3 && sample.failures === 0 && Date.now() - sample.updated_at_ms < 7 * 86400000) }))
        .filter(row => row.sample && row.sample.latency_ms <= 10_000)
        .sort((a, b) => a.sample!.latency_ms - b.sample!.latency_ms)[0];
      if (measured) tier = { ...tier, stt: { id: measured.model.id, sizeMb: measured.model.size_mb } };
    }
    const preset = localTierPreset(tier, 'local');
    if (tier.key === 'accurate') {
      preset.target!.dualTranscription = true;
      if (supportsLocalLanguage(STT_PARAKEET_V3.id, options) && fitsHardware(hardware, [...localTierSizes(tier), STT_PARAKEET_V3.sizeMb])) {
        preset.target!.transcriptionFallbacks = [modelId('local', STT_PARAKEET_V3.id)];
        preset.target!.requiredLocalModels.push({ task: 'transcription', ...STT_PARAKEET_V3 });
      }
    }
    const otherSpeech = installedLocalFallbacks('transcription', options).filter(id => id !== preset.target!.transcriptionDefaultModel);
    preset.target!.transcriptionFallbacks = [...new Set([...preset.target!.transcriptionFallbacks, ...otherSpeech])];
    preset.target!.cleanupFallbacks = installedLocalFallbacks('cleanup', options).filter(id => id !== preset.target!.cleanupDefaultModel);
    return preset;
  });
}

function addKeyPreset(): Preset {
  return {
    id: 'add-key',
    kind: 'add-key',
    name: 'Add an API key',
    tagline: 'Add a Groq, OpenAI, or Gemini key to start dictating. Groq is free and recommended.',
    position: 0.5,
    offline: false,
    target: null,
  };
}

function sameFallbacks(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  return a.every((value, index) => value === b[index]);
}

/** Leaves out a preset that, once chosen, would show up as an earlier one, such as when a service has one speech model. */
export function distinctPresets(presets: Preset[]): Preset[] {
  return presets.filter(({ id, target }) => target
    && matchActivePreset(presets, { ...target, cleanupDefaultModel: target.cleanupDefaultModel ?? '' }) === id);
}

const compares = (config: Pick<ActiveConfig, 'dualTranscription' | 'transcriptionFallbacks'>) => config.dualTranscription && config.transcriptionFallbacks.length > 0;

/**
 * The speed whose models do the work now, whichever service does the cleanup. Backups do not count, for a page that
 * shows them as a choice of their own.
 */
export function matchSpeed(presets: Preset[], current: ActiveConfig): string | null {
  return presets.find(({ target }) => target
    && target.transcriptionDefaultModel === current.transcriptionDefaultModel
    && compares(target) === compares(current)
    // The first of the others is no backup when two speech models are compared.
    && (!compares(target) || target.transcriptionFallbacks.includes(current.transcriptionFallbacks[0]))
    && target.cleanupEnabled === current.cleanupEnabled
    && (!target.cleanupEnabled || [target.cleanupDefaultModel, ...target.cleanupFallbacks].includes(current.cleanupDefaultModel)))?.id ?? null;
}

export function matchActivePreset(presets: Preset[], current: ActiveConfig): string | null {
  for (const preset of presets) {
    const target = preset.target;
    if (!target) continue;
    if (target.transcriptionDefaultModel !== current.transcriptionDefaultModel) continue;
    if (compares(target) !== compares(current)) continue;
    if (target.cleanupEnabled !== current.cleanupEnabled) continue;
    if (target.cleanupEnabled && target.cleanupDefaultModel !== current.cleanupDefaultModel) continue;
    const relevant = (ids: string[]) => preset.offline ? ids : ids.filter(id => !id.startsWith('local/'));
    if (!sameFallbacks(relevant(target.transcriptionFallbacks), relevant(current.transcriptionFallbacks))) continue;
    if (target.cleanupEnabled && !sameFallbacks(relevant(target.cleanupFallbacks), relevant(current.cleanupFallbacks))) continue;
    return preset.id;
  }
  return null;
}
