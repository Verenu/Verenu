import { refreshAppleIntelligence } from './appleIntelligence.svelte';
import type { AppMapping } from './appMappings';
import {
  hasCleanupIntensityOverride,
  hasReachableOffCleanupOverride,
  readinessModel,
  type ReadinessCustomProvider,
  type ReadinessInput,
} from './dictationReadiness';
import type { Context, ContextSubApp, ContextTarget, ContextWebsiteTarget } from './stores';
import { invoke, type LocalLlmModelInfo, type LocalLlmRuntimeInfo, type LocalSttModelInfo } from './tauri';

/** Reads everything the readiness check needs. Home and the model settings share it, so they always agree. */
export async function loadReadinessInput(isOnline: boolean): Promise<ReadinessInput> {
  const setting = <T,>(key: string) => invoke<T | null>('get_setting', { key });
  const [
    contexts, targets, websites, subApps, appMappings, speech, cleanup, speechProvider, cleanupProvider, legacySpeech, legacyCleanup,
    speechFallbacks, cleanupFallbacks, enabled, intensity, dualTranscriptionEnabled, keys, customProviders,
    speechModels, cleanupModels, engine,
    appleIntelligence,
  ] = await Promise.all([
    invoke<Pick<Context, 'id' | 'is_everywhere' | 'cleanup_intensity'>[]>('get_contexts'),
    invoke<ContextTarget[]>('get_context_targets', { contextId: null }),
    invoke<ContextWebsiteTarget[]>('get_context_websites', { contextId: null }),
    invoke<ContextSubApp[]>('get_sub_apps'),
    setting<AppMapping[]>('app_mappings'),
    setting<string>('transcription_default_model'),
    setting<string>('cleanup_default_model'),
    setting<string>('transcription_provider'),
    setting<string>('cleanup_provider'),
    setting<string>('transcription_model'),
    setting<string>('cleanup_model'),
    setting<string[]>('transcription_fallback_models'),
    setting<string[]>('cleanup_fallback_models'),
    setting<boolean>('cleanup_enabled'),
    setting<string>('cleanup_intensity'),
    setting<boolean>('dual_transcription_enabled'),
    invoke<Record<string, boolean>>('get_api_key_status'),
    setting<ReadinessCustomProvider[]>('custom_providers'),
    invoke<LocalSttModelInfo[]>('list_local_stt_models'),
    invoke<LocalLlmModelInfo[]>('list_local_llm_models'),
    invoke<LocalLlmRuntimeInfo>('get_local_llm_runtime_info'),
    refreshAppleIntelligence(),
  ]);
  const cleanupAssignments = [...(targets ?? []), ...(websites ?? []), ...(subApps ?? [])];
  return {
    transcriptionModel: readinessModel('transcription', speech, legacySpeech, speechProvider),
    cleanupModel: readinessModel('cleanup', cleanup, legacyCleanup, cleanupProvider),
    transcriptionFallbacks: speechFallbacks ?? [],
    cleanupFallbacks: cleanupFallbacks ?? [],
    cleanupEnabled: enabled ?? true,
    cleanupIntensity: intensity,
    cleanupIntensityOverrideMayBeUsed: hasCleanupIntensityOverride(contexts ?? [], appMappings ?? [], cleanupAssignments),
    cleanupOffContextMayBeUsed: hasReachableOffCleanupOverride(contexts ?? [], appMappings ?? [], cleanupAssignments),
    dualTranscriptionEnabled: dualTranscriptionEnabled ?? false,
    isOnline,
    keys,
    customProviders: customProviders ?? [],
    speechModels,
    cleanupModels,
    cleanupEngineInstalled: engine.installed,
    appleIntelligence,
  };
}
