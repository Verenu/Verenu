import { readinessModel } from '../../dictationReadiness';
import type { ProviderId, ProviderModelMap, SettingsSnapshot } from '../../settings';
import type { ActiveConfig, Preset, PresetTarget } from './modelPresets';
import { mergeProviderModelMap, migrateSpeechPicks, splitModelId, type TaskType } from './models';

export type ModelSelectionMode = 'manual' | 'fastest' | 'balanced' | 'quality';
/** Everything that decides which models a dictation uses. */
export type ModelChoice = ActiveConfig & { mode: ModelSelectionMode };
type ModelMaps = { transcription: ProviderModelMap; cleanup: ProviderModelMap };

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
    transcriptionFallbacks: [...others(current.transcriptionFallbacks), target.transcriptionDefaultModel, ...target.transcriptionFallbacks],
    cleanupFallbacks: [...others(current.cleanupFallbacks), ...(target.cleanupDefaultModel && current.cleanupDefaultModel !== target.cleanupDefaultModel ? [target.cleanupDefaultModel] : [])],
  };
}

/** The id of a preset that stands for exact models someone picked before their files were here. */
export const PICKED = 'picked';

/** What is chosen now, with only the models that had to be downloaded in their place. */
function withPicked(target: PresetTarget, current: ModelChoice, cleanupWas: boolean): ModelChoice {
  const picked = (task: TaskType) => target.requiredLocalModels.some(model => model.task === task);
  const next = { ...current, mode: 'manual' as const };
  if (picked('transcription')) {
    next.transcriptionDefaultModel = target.transcriptionDefaultModel;
    next.transcriptionFallbacks = current.transcriptionFallbacks.filter(id => id !== target.transcriptionDefaultModel);
  }
  if (picked('cleanup') && target.cleanupDefaultModel) {
    next.cleanupDefaultModel = target.cleanupDefaultModel;
    next.cleanupFallbacks = current.cleanupFallbacks.filter(id => id !== target.cleanupDefaultModel);
    // Choosing what does cleanup also turns it on, unless it was switched while the file downloaded.
    if (current.cleanupEnabled === cleanupWas) next.cleanupEnabled = true;
  }
  return next;
}

/**
 * The choice a preset makes of what is chosen now. A download can sit between choosing a preset and using it, so
 * `cleanupWas` says whether cleanup was on back then: turning it on or off in the meantime wins. With `cleanupMoves` a
 * cleanup that is off follows the preset too, so turning it on later does not bring back the service someone left.
 */
export function presetChoice(preset: Preset, current: ModelChoice, { pickFastest = false, cleanupWas = current.cleanupEnabled, cleanupMoves = false } = {}): ModelChoice {
  const target = preset.target!;
  if (preset.id.startsWith('fallback-')) return withOfflineBackup(target, current);
  if (preset.id === PICKED) return withPicked(target, current, cleanupWas);
  const ranked = (main: string | null, backups: string[]) => !!main && isCloudModel(main)
    && backups.some(id => isCloudModel(id) && splitModelId(id)?.provider !== splitModelId(main)?.provider);
  const others = ranked(target.transcriptionDefaultModel, target.transcriptionFallbacks) || ranked(target.cleanupDefaultModel, target.cleanupFallbacks);
  return {
    // The automatic modes run whichever cloud service answered fastest, so naming one service has to save its order as is.
    mode: others && !pickFastest
      ? 'manual'
      : preset.id.endsWith('-accurate') ? 'quality' : preset.id.endsWith('-balanced') ? 'balanced' : 'fastest',
    transcriptionDefaultModel: target.transcriptionDefaultModel,
    transcriptionFallbacks: [...target.transcriptionFallbacks],
    dualTranscription: target.dualTranscription,
    cleanupDefaultModel: ((target.cleanupEnabled || (cleanupMoves && isCloudModel(target.cleanupDefaultModel ?? ''))) && target.cleanupDefaultModel) || current.cleanupDefaultModel,
    cleanupFallbacks: [...target.cleanupFallbacks],
    cleanupEnabled: current.cleanupEnabled === cleanupWas ? target.cleanupEnabled : current.cleanupEnabled,
  };
}

/**
 * A ready-made speed for the services that are chosen now. It changes which model of a service is used, but no service
 * joins, leaves or changes places, and a backup picked by hand stays that exact model. `readyMade` are the presets that
 * the other backups can have come from.
 */
export function keepServices(preset: Preset, current: ActiveConfig, readyMade: Preset[]): Preset {
  const target = preset.target;
  if (!target) return preset;
  const provider = (id: string | null | undefined) => (id ? splitModelId(id)?.provider : undefined);
  const known = new Set(readyMade.flatMap(({ target: of }) => (of
    ? [of.transcriptionDefaultModel, ...of.transcriptionFallbacks, of.cleanupDefaultModel, ...of.cleanupFallbacks] : [])));
  /** The model this speed uses for the service of `id`. One on this device stays, because speeds are about services. */
  const swap = (id: string, offered: string[]) => (isCloudModel(id) ? offered.find(other => provider(other) === provider(id)) : id);
  const backups = (main: string | null, offered: string[], mine: string[], first: string[] = []) =>
    [...new Set([...first, ...mine.map(id => (known.has(id) && swap(id, offered)) || id)])].filter(id => id !== main);

  const speech = [target.transcriptionDefaultModel, ...target.transcriptionFallbacks];
  // The model that was compared with another one of the same service was never a backup.
  const [partner, ...rest] = current.transcriptionFallbacks;
  const compared = current.dualTranscription && known.has(partner) && provider(partner) === provider(current.transcriptionDefaultModel);
  const cleanup = target.cleanupDefaultModel ? [target.cleanupDefaultModel, ...target.cleanupFallbacks] : [];
  const cleanupMain = cleanup.length ? swap(current.cleanupDefaultModel, cleanup) ?? target.cleanupDefaultModel : target.cleanupDefaultModel;
  return { ...preset, target: {
    ...target,
    transcriptionFallbacks: backups(target.transcriptionDefaultModel, speech, compared ? rest : current.transcriptionFallbacks, target.dualTranscription ? target.transcriptionFallbacks.slice(0, 1) : []),
    cleanupDefaultModel: cleanupMain,
    cleanupFallbacks: backups(cleanupMain, cleanup, current.cleanupFallbacks),
  } };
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

function withModels(map: ProviderModelMap, ids: string[]): ProviderModelMap {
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
