import { readinessModel } from '../../dictationReadiness';
import type { ProviderId, ProviderModelMap, SettingsSnapshot } from '../../settings';
import type { ActiveConfig, Preset, PresetTarget } from './modelPresets';
import { mergeProviderModelMap, migrateCleanupModelId, migrateDeprecatedCleanupModel, migrateSpeechPicks, splitModelId } from './models';

export type ModelSelectionMode = 'manual' | 'fastest' | 'balanced' | 'quality';
/** Everything that decides which models a dictation uses. */
export type ModelChoice = ActiveConfig & { mode: ModelSelectionMode };
export type ModelMaps = { transcription: ProviderModelMap; cleanup: ProviderModelMap };

/** Anything that is not on-device calls a provider over the network. */
export function isCloudModel(id: string): boolean {
  const provider = splitModelId(id)?.provider;
  return !!provider && provider !== 'local' && provider !== 'apple-intelligence';
}

/** What is chosen now, plus the on-device pair at the end, so dictation keeps working without internet. */
function withOfflineBackup(target: PresetTarget, current: ModelChoice): ModelChoice {
  const others = (ids: string[]) => ids.filter(id => !id.startsWith('local/'));
  return {
    ...current,
    transcriptionFallbacks: [...others(current.transcriptionFallbacks), target.transcriptionDefaultModel, ...target.transcriptionFallbacks].filter(id => id && id !== current.transcriptionDefaultModel),
    cleanupFallbacks: [...others(current.cleanupFallbacks), ...(target.cleanupDefaultModel && current.cleanupDefaultModel !== target.cleanupDefaultModel ? [target.cleanupDefaultModel] : [])],
  };
}

/**
 * The choice a preset makes of what is chosen now. A download can sit between choosing a preset and using it, so
 * `cleanupWas` says whether cleanup was on back then: turning it on or off in the meantime wins.
 */
export function presetChoice(preset: Preset, current: ModelChoice, { pickFastest = false, cleanupWas = current.cleanupEnabled } = {}): ModelChoice {
  const target = preset.target!;
  if (preset.id.startsWith('fallback-')) return withOfflineBackup(target, current);
  const ranked = (main: string | null, backups: string[]) => !!main && isCloudModel(main)
    && backups.some(id => isCloudModel(id) && splitModelId(id)?.provider !== splitModelId(main)?.provider);
  const others = ranked(target.transcriptionDefaultModel, target.transcriptionFallbacks) || ranked(target.cleanupDefaultModel, target.cleanupFallbacks);
  return {
    // The automatic modes run whichever cloud service answered fastest, so naming one service has to save its order as is.
    // A model chosen on this computer changes nothing about that, or its online backups would go first.
    mode: preset.id === 'local-chosen' ? current.mode : others && !pickFastest
      ? 'manual'
      : preset.id.endsWith('-accurate') ? 'quality' : preset.id.endsWith('-balanced') ? 'balanced' : 'fastest',
    transcriptionDefaultModel: target.transcriptionDefaultModel,
    transcriptionFallbacks: [...target.transcriptionFallbacks],
    dualTranscription: target.dualTranscription,
    cleanupDefaultModel: (target.cleanupEnabled && target.cleanupDefaultModel) || current.cleanupDefaultModel,
    cleanupFallbacks: [...target.cleanupFallbacks],
    cleanupEnabled: current.cleanupEnabled === cleanupWas ? target.cleanupEnabled : current.cleanupEnabled,
  };
}

const modelKeys = [
  'transcription_models_by_provider', 'cleanup_models_by_provider',
  'transcription_default_model', 'cleanup_default_model',
  'transcription_fallback_models', 'cleanup_fallback_models',
  'dual_transcription_enabled', 'model_selection_mode',
  'transcription_model', 'cleanup_model', 'transcription_provider', 'cleanup_provider',
  'cleanup_enabled',
] as const;
export const MODEL_KEYS: readonly string[] = modelKeys;

/** The saved model settings, to compare with when saving. The backend refuses a save that is based on older ones. */
export function modelSnapshot(all: SettingsSnapshot): Record<string, unknown> {
  return Object.fromEntries(modelKeys.map(key => [key, all[key] ?? null]));
}

/** A choice in the form the backend saves it, including the older names it still reads. */
export function choiceValues(choice: ModelChoice, maps: ModelMaps) {
  return {
    transcription_models_by_provider: maps.transcription,
    cleanup_models_by_provider: maps.cleanup,
    transcription_default_model: choice.transcriptionDefaultModel,
    cleanup_default_model: choice.cleanupDefaultModel,
    transcription_fallback_models: choice.transcriptionFallbacks,
    dual_transcription_enabled: choice.dualTranscription,
    model_selection_mode: choice.mode,
    cleanup_fallback_models: choice.cleanupFallbacks,
    transcription_model: choice.transcriptionDefaultModel,
    cleanup_model: choice.cleanupDefaultModel,
    transcription_provider: splitModelId(choice.transcriptionDefaultModel)?.provider ?? 'groq',
    cleanup_provider: splitModelId(choice.cleanupDefaultModel)?.provider ?? 'groq',
    cleanup_enabled: choice.cleanupEnabled,
  } satisfies Record<(typeof modelKeys)[number], unknown>;
}

/** The saved models with old names replaced. `changed` says whether anything should be saved again because of that. */
export function readChoice(all: SettingsSnapshot): { choice: ModelChoice; maps: ModelMaps; changed: boolean } {
  const mode = all.model_selection_mode;
  const valid = (ids: string[] | null | undefined) => (ids ?? []).filter(id => !!splitModelId(id));
  const savedMaps = { transcription: mergeProviderModelMap(all.transcription_models_by_provider), cleanup: mergeProviderModelMap(all.cleanup_models_by_provider) };
  const cleanupMap = { ...savedMaps.cleanup };
  for (const provider of Object.keys(cleanupMap) as ProviderId[]) {
    cleanupMap[provider] = [...new Set(cleanupMap[provider].map(id => migrateDeprecatedCleanupModel(provider, id)))];
  }

  const legacy = (model: string | null | undefined, provider: string, fallback: string) => (!model ? fallback : model.includes('/') ? model : `${provider}/${model}`);
  const speech = migrateSpeechPicks(
    all.transcription_default_model ?? legacy(all.transcription_model, all.transcription_provider || 'groq', 'groq/whisper-large-v3-turbo'),
    valid(all.transcription_fallback_models), all.dual_transcription_enabled === true,
  );
  const cleanupDefaultModel = migrateCleanupModelId(all.cleanup_default_model ?? legacy(all.cleanup_model, 'groq', 'groq/qwen/qwen3.8-27b'));
  const cleanupFallbacks = [...new Set(valid(all.cleanup_fallback_models).map(migrateCleanupModelId))].filter(id => id !== cleanupDefaultModel);
  const choice: ModelChoice = {
    mode: mode === 'fastest' || mode === 'balanced' || mode === 'quality' ? mode : 'manual',
    transcriptionDefaultModel: speech.main, transcriptionFallbacks: speech.fallbacks, dualTranscription: speech.dual,
    cleanupDefaultModel, cleanupFallbacks, cleanupEnabled: all.cleanup_enabled !== false,
  };
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  return {
    choice,
    maps: {
      transcription: withModels(savedMaps.transcription, [speech.main, ...speech.fallbacks]),
      cleanup: withModels(cleanupMap, [cleanupDefaultModel, ...cleanupFallbacks]),
    },
    changed: speech.main !== all.transcription_default_model || cleanupDefaultModel !== all.cleanup_default_model
      || !same(speech.fallbacks, all.transcription_fallback_models ?? []) || !same(cleanupFallbacks, all.cleanup_fallback_models ?? [])
      || !same(cleanupMap, savedMaps.cleanup),
  };
}

export function withModels(map: ProviderModelMap, ids: string[]): ProviderModelMap {
  const next = { ...map };
  for (const id of ids) {
    const parsed = splitModelId(id);
    if (parsed && !(next[parsed.provider] ?? []).includes(parsed.model)) next[parsed.provider as ProviderId] = [...(next[parsed.provider] ?? []), parsed.model];
  }
  return next;
}

/** What to save when a preset is used while Models & providers is closed, worked out from the settings alone. */
export function presetValues(preset: Preset, all: SettingsSnapshot, cleanupWas: boolean) {
  const list = (value: unknown) => Array.isArray(value) ? value.filter((id): id is string => typeof id === 'string') : [];
  const mode = all.model_selection_mode;
  const speech = migrateSpeechPicks(
    readinessModel('transcription', all.transcription_default_model ?? null, all.transcription_model ?? null, all.transcription_provider ?? null),
    list(all.transcription_fallback_models), all.dual_transcription_enabled === true,
  );
  const next = presetChoice(preset, {
    mode: mode === 'fastest' || mode === 'balanced' || mode === 'quality' ? mode : 'manual',
    transcriptionDefaultModel: speech.main,
    transcriptionFallbacks: speech.fallbacks,
    dualTranscription: speech.dual,
    cleanupDefaultModel: readinessModel('cleanup', all.cleanup_default_model ?? null, all.cleanup_model ?? null, all.cleanup_provider ?? null),
    cleanupFallbacks: list(all.cleanup_fallback_models),
    cleanupEnabled: all.cleanup_enabled !== false,
  }, { cleanupWas });
  next.transcriptionFallbacks = [...new Set(next.transcriptionFallbacks)].filter(id => id !== next.transcriptionDefaultModel);
  next.cleanupFallbacks = [...new Set(next.cleanupFallbacks)].filter(id => id !== next.cleanupDefaultModel);
  return choiceValues(next, {
    transcription: withModels(mergeProviderModelMap(all.transcription_models_by_provider), [next.transcriptionDefaultModel, ...next.transcriptionFallbacks]),
    cleanup: withModels(mergeProviderModelMap(all.cleanup_models_by_provider), [next.cleanupDefaultModel, ...next.cleanupFallbacks]),
  });
}
