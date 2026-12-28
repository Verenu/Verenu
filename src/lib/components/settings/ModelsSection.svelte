<script lang="ts">
  import { refreshAppleIntelligence } from '../../appleIntelligence.svelte';
  import { onDestroy, onMount, tick, untrack } from 'svelte';
  import { beginCustomProviderRefresh, customProviderStore } from '../../customProviders.svelte';
  import { invoke } from '../../tauri';
  import {
    localSttStore,
    refreshLocalModels,
    refreshLocalState,
    downloadLocalModel,
    cancelLocalModelDownload,
    deleteLocalModel,
    openLocalModelsFolder,
  } from '../../localSttStore.svelte';
  import {
    localLlmStore,
    refreshLocalLlmModels,
    refreshLocalLlmState,
    refreshLocalLlmRuntimeInfo,
    downloadLocalLlmModel,
    downloadLocalLlmRuntime,
    cancelLocalLlmRuntimeDownload,
    deleteLocalLlmRuntime,
    cancelLocalLlmModelDownload,
    deleteLocalLlmModel,
  } from '../../localLlmStore.svelte';
  import { MOTION_MS, motionMs, reducedMotionEnabled, unfold } from '../../motion';
  import { fade } from 'svelte/transition';
  import Toggle from '../Toggle.svelte';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import Disclosure from '../Disclosure.svelte';
  import Icon from '../Icon.svelte';
  import InfoTip from '../InfoTip.svelte';
  import Segmented from '../Segmented.svelte';
  import { formatIpcError } from '../../errors';
  import { fmtWait } from '../../views/insights/story';
  import { currentProblems, dictationHealth } from '../../dictationHealthStore.svelte';
  import { presetLogoHtml } from '../../customProviderLogos';
  import { displayHost, presetForUrl } from '../../customProviderPresets';
  import { refreshCustomProviders, type CustomProvider } from '../../customProviders.svelte';
  import { isAndroid } from '../../platform';
  import { getProviderLogo, getProviderPlate } from '../../setup/ProviderLogos';
  import AddServiceDialog from './AddServiceDialog.svelte';
  import { BUILTIN_PROVIDERS, type BuiltinProvider } from './builtinProviders';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import DictationProblems from './DictationProblems.svelte';
  import { alsoHeardBy, dictationRoute, isLoopback, runsHere, THIS_DEVICE, type SharedSpeech } from './dictationRoute';
  import LocalSizes from './LocalSizes.svelte';
  import { formatModelSize, PROVIDER_FACTS, PROVIDER_ORDER } from './providerFacts';
  import { loadKeyStatus, removeProviderKey } from './providerKeys';
  import ProviderTile from './ProviderTile.svelte';
  import { providerUse, usageLevel, type ProviderUse } from './providerUsage';
  import ServiceConnect from './ServiceConnect.svelte';
  import { serviceNavigation } from './serviceNavigation.svelte';
  import ServiceRow, { type Badge } from './ServiceRow.svelte';
  import { appStore, cleanupPromptStore } from '../../stores.svelte';
  import {
    loadSettingsSnapshot,
    saveSetting,
    type LocalModelMemoryPolicy,
    type ProviderId,
    type ProviderModelMap,
    type SettingsSnapshot,
  } from '../../settings';
  import ModelTaskTile from './ModelTaskTile.svelte';
  import { localModelDownloads } from './localModelDownloads';
  import { choiceValues, isCloudModel, MODEL_KEYS, modelSnapshot, presetChoice, type ModelChoice, type ModelSelectionMode } from './modelChoice';
  import { isDownloading, isInstalled, presetDownload } from './presetDownload.svelte';
  import { phone } from '../../phone/phone.svelte';
  import { voiceSentence } from '../../phone/voice';
  import { openSetupSettings } from '../../settingsNavigation';
  import { settingsSearchNavigation } from '../../settingsSearch.svelte';
  import {
    buildPresets,
    getHardware,
    distinctPresets,
    matchActivePreset,
    type ActiveConfig,
    type Hardware,
    type Preset,
    type ModelPerformance,
    supportsLocalLanguage,
  } from './modelPresets';
  import { refreshTranscriptionModel } from '../../transcriptionModelStore.svelte';
  import {
    hydrateCatalogCache,
    modelCatalogStore,
    refreshCatalog,
    refreshStaleCatalogs,
    trackedIds,
  } from '../../modelCatalogStore.svelte';
  import { type LocalControls, type PickerContext } from './modelStates';
  import {
    CATALOG,
    emptyProviderModelMap,
    mergeProviderModelMap,
    modelId,
    recommendedModels,
    migrateCleanupModelId,
    migrateDeprecatedCleanupModel,
    migrateSpeechPicks,
    splitModelId,
    type TaskType,
    type UiProviderId,
  } from './models';

  let apiKeyStatus = $state<Record<ProviderId, boolean>>({
    groq: false,
    openai: false,
    google: false,
    assemblyai: false,
    openrouter: false,
    xai: false,
    local: false,
    'apple-intelligence': false,
  });

  let transcriptionModelsByProvider = $state<ProviderModelMap>(emptyProviderModelMap());
  let cleanupModelsByProvider = $state<ProviderModelMap>(emptyProviderModelMap());

  let transcriptionDefaultModel = $state('groq/whisper-large-v3-turbo');
  let cleanupDefaultModel = $state('groq/qwen/qwen3.8-27b');
  let transcriptionFallbackModels = $state<string[]>([]);
  let dualTranscriptionEnabled = $state(false);
  let cleanupFallbackModels = $state<string[]>([]);
  let cleanupEnabled = $state(true);
  let modelSelectionMode = $state<ModelSelectionMode>('manual');
  let transcriptionLanguage = $state('en');
  let performance = $state<ModelPerformance[]>([]);
  let testingLocal = $state(false);
  let localTest = $state<{ id: string; text: string } | null>(null);

  /** Adds an on-device pair to the end of both chains, so dictation keeps working without internet. */
  function useOfflineFallback(preset: Preset) {
    applyPreset({ ...preset, id: `fallback-${preset.id}`, offline: false });
  }

  async function testLocalSpeed(preset: Preset) {
    if (!preset.target || testingLocal) return;
    testingLocal = true;
    localTest = { id: preset.id, text: 'Testing…' };
    try {
      const result = await invoke<{ initial_ms: number; warm_ms: number; cleanup_ms: number | null; initially_loaded: boolean }>('benchmark_local_models', {
        speechModel: preset.target.transcriptionDefaultModel.slice('local/'.length),
        cleanupModel: preset.target.cleanupEnabled ? preset.target.cleanupDefaultModel?.slice('local/'.length) ?? null : null,
      });
      const text = `${result.initially_loaded ? 'First run' : 'Load and first run'}: ${(result.initial_ms / 1000).toFixed(1)}s. Warm speech: ${(result.warm_ms / 1000).toFixed(1)}s.${result.cleanup_ms === null ? '' : ` Warm cleanup: ${(result.cleanup_ms / 1000).toFixed(1)}s.`} Uses bundled English sample audio; this measures speed, not accuracy.`;
      localTest = { id: preset.id, text };
      performance = (await invoke<ModelPerformance[] | null>('get_model_performance')) ?? [];
    } catch {
      localTest = { id: preset.id, text: 'The local test could not finish. Check that the models and cleanup engine are installed and no dictation is running.' };
    } finally { testingLocal = false; }
  }

  let hardware = $state<Hardware>({ totalRamMb: 16384, freeRamMb: 12288, gpus: [], unknown: true });

  const pendingPreset = $derived(presetDownload.preset);

  const activeConfig = $derived<ActiveConfig>({
    transcriptionDefaultModel,
    cleanupEnabled,
    cleanupDefaultModel,
    dualTranscription: dualTranscriptionEnabled,
    transcriptionFallbacks: transcriptionFallbackModels,
    cleanupFallbacks: cleanupFallbackModels,
  });

  const installedLocal = $derived({
    transcription: localSttStore.models.filter((model) => model.is_downloaded).map((model) => model.id),
    cleanup: localLlmStore.models.filter((model) => model.is_downloaded).map((model) => model.id),
  });
  const presetOptions = $derived({
    language: transcriptionLanguage,
    localModels: localSttStore.models,
    installedLocal,
    localCleanupReady: localLlmStore.runtime?.installed ?? false,
    cache: modelCatalogStore.cache,
    performance,
    customProviders: customProviderStore.providers,
  });

  function localControls(type: TaskType): LocalControls {
    if (type === 'transcription') {
      return {
        supported: localModelsSupported,
        models: localSttStore.models,
        downloadProgress: localSttStore.downloadProgress,
        downloadStage: localSttStore.downloadStage,
        onDownload: (id) => downloadLocalModel(id).catch((err) => console.error('download stt model failed', err)),
        onCancel: (id) => cancelLocalModelDownload(id).catch((err) => console.error('cancel stt download failed', err)),
        onDelete: (id) => handleDeleteTranscriptionModel(id).catch((err) => console.error('delete stt model failed', err)),
      };
    }
    return {
      supported: localModelsSupported,
      models: localLlmStore.models,
      downloadProgress: localLlmStore.downloadProgress,
      downloadStage: localLlmStore.downloadStage,
      onDownload: (id) => downloadLocalLlmModel(id).catch((err) => console.error('download llm model failed', err)),
      onCancel: (id) => cancelLocalLlmModelDownload(id).catch((err) => console.error('cancel llm download failed', err)),
      onDelete: (id) => handleDeleteCleanupModel(id).catch((err) => console.error('delete llm model failed', err)),
      runtime: {
        info: localLlmStore.runtime,
        progress: localLlmStore.runtimeDownloadProgress,
        onDownload: () => downloadLocalLlmRuntime().catch((err) => console.error('download runtime failed', err)),
        onCancel: () => cancelLocalLlmRuntimeDownload().catch((err) => console.error('cancel runtime download failed', err)),
        onDelete: () => deleteLocalLlmRuntime().catch((err) => console.error('delete runtime failed', err)),
      },
    };
  }

  function pickerContext(type: TaskType): PickerContext {
    return {
      task: type,
      apiKeyStatus,
      cache: modelCatalogStore.cache,
      localModels: type === 'transcription' ? localSttStore.models : localLlmStore.models,
      hardware,
    };
  }

  function trackedModelIds(): string[] {
    const selected = [
      transcriptionDefaultModel,
      ...transcriptionFallbackModels,
      cleanupDefaultModel,
      ...cleanupFallbackModels,
    ].filter(Boolean);
    return trackedIds(selected, CATALOG);
  }

  /** Counts choices in the order they were asked for, so a slow one never replaces a newer one. */
  let asked = 0;
  let applied = 0;

  function choiceNow(): ModelChoice {
    return { ...structuredClone($state.snapshot(activeConfig)), mode: modelSelectionMode };
  }
  const chosenNow = () => ({ speech: transcriptionDefaultModel, cleanup: cleanupDefaultModel });
  function setChoice(choice: ModelChoice) {
    modelSelectionMode = choice.mode;
    transcriptionDefaultModel = choice.transcriptionDefaultModel;
    transcriptionFallbackModels = choice.transcriptionFallbacks;
    dualTranscriptionEnabled = choice.dualTranscription;
    cleanupDefaultModel = choice.cleanupDefaultModel;
    cleanupFallbackModels = choice.cleanupFallbacks;
    cleanupEnabled = choice.cleanupEnabled;
  }

  function activatePreset(preset: Preset, cleanupWas = cleanupEnabled) {
    // A download can take a while, so the message and its Undo appear when the switch really happens.
    if (preset.id.startsWith('local-')) rememberSelection(`Dictation now runs on ${THIS_DEVICE}.`);
    setChoice(presetChoice(preset, choiceNow(), { pickFastest, cleanupWas }));
    persistAll().catch((err) => console.error('persist preset failed', err));
  }

  function applyPreset(preset: Preset) {
    if (modelConflict || !preset.target) return;
    // The offline backup goes with any cloud service, so it keeps downloading. A size for this device replaces it.
    if (!offlinePending || preset.offline) presetDownload.clear();
    const missing = preset.target.requiredLocalModels.filter(model => !isInstalled(model));
    if (!missing.length) return activatePreset(preset);
    applied = ++asked;
    presetDownload.start(preset, missing, cleanupEnabled, chosenNow());
  }

  const page = { saved: () => persistChain };
  onDestroy(presetDownload.attach(page));
  $effect(() => {
    const ready = presetDownload.ready;
    if (!ready || !hydrated || modelConflict || !presetDownload.belongsTo(page)) return;
    untrack(() => {
      presetDownload.clear();
      if (!presetDownload.usable(ready, chosenNow())) return;
      const order = applied;
      activatePreset(ready.preset, ready.cleanupWas);
      applied = order;
    });
  });

  /** From the model picker, whose missing keys are fixed in the list above it. */
  function openApiKeysSection() {
    showChoices();
  }

  function cancelPresetDownload(preset: Preset) {
    const target = preset.target;
    if (!target) return;
    if (pendingPreset?.id === preset.id || pendingPreset?.id === `fallback-${preset.id}`) presetDownload.clear();
    for (const model of target.requiredLocalModels) {
      if (!isDownloading(model)) continue;
      localModelDownloads[model.task].cancel(model.id).catch((err) =>
        console.error(model.task === 'transcription' ? 'cancel preset stt download failed' : 'cancel preset llm download failed', err));
    }
  }

  function deletePresetModels(preset: Preset) {
    const target = preset.target;
    if (!target) return;
    for (const model of target.requiredLocalModels) {
      if (!installedLocal[model.task]?.includes(model.id)) continue;
      if (model.task === 'transcription') {
        handleDeleteTranscriptionModel(model.id).catch((err) => console.error('delete preset stt model failed', err));
      } else {
        handleDeleteCleanupModel(model.id).catch((err) => console.error('delete preset llm model failed', err));
      }
    }
  }

  let advancedModelUi = $state(false);
  let localModelMemoryPolicy = $state<LocalModelMemoryPolicy>('unload_after_5m');
  let localModelsSupported = $state(true);
  const localMemoryPolicyOptions: { value: LocalModelMemoryPolicy; label: string }[] = [
    { value: 'unload_immediately', label: 'After every dictation' },
    { value: 'unload_after_5m', label: 'After 5 minutes' },
    { value: 'unload_after_15m', label: 'After 15 minutes' },
    { value: 'keep_loaded', label: 'Never' },
  ];

  function taskMap(type: TaskType): ProviderModelMap {
    return type === 'transcription' ? transcriptionModelsByProvider : cleanupModelsByProvider;
  }

  function setTaskMap(type: TaskType, next: ProviderModelMap) {
    if (type === 'transcription') {
      transcriptionModelsByProvider = next;
    } else {
      cleanupModelsByProvider = next;
    }
  }

  function taskDefault(type: TaskType): string {
    return type === 'transcription' ? transcriptionDefaultModel : cleanupDefaultModel;
  }

  function setTaskDefault(type: TaskType, value: string) {
    if (type === 'transcription') {
      transcriptionDefaultModel = value;
    } else {
      cleanupDefaultModel = value;
    }
  }

  function taskFallbacks(type: TaskType): string[] {
    return type === 'transcription' ? transcriptionFallbackModels : cleanupFallbackModels;
  }

  function setTaskFallbacks(type: TaskType, next: string[]) {
    if (type === 'transcription') {
      transcriptionFallbackModels = next;
    } else {
      cleanupFallbackModels = next;
    }
  }

  function ensureModelsContainSelection(type: TaskType, provider: ProviderId, modelName: string) {
    const map = taskMap(type);
    if (!(map[provider] ?? []).includes(modelName)) {
      setTaskMap(type, { ...map, [provider]: [...(map[provider] ?? []), modelName] });
    }
  }

  function pickLocalReplacementDefault(type: TaskType, excludeLocalId: string): string {
    const localModels = type === 'transcription' ? localSttStore.models : localLlmStore.models;
    const otherLocal = localModels.find((model) => model.is_downloaded && model.id !== excludeLocalId && (type === 'cleanup' || supportsLocalLanguage(model.id, presetOptions)));
    if (otherLocal) {
      return modelId('local', otherLocal.id);
    }
    return modelId('local', excludeLocalId);
  }

  function reassignAfterLocalModelDeleted(type: TaskType, deletedLocalId: string) {
    const deletedId = modelId('local', deletedLocalId);
    const remainingFallbacks = taskFallbacks(type).filter((id) => id !== deletedId);

    if (taskDefault(type) === deletedId) {
      if (remainingFallbacks.length > 0) {
        const [nextActive, ...rest] = remainingFallbacks;
        setTaskDefault(type, nextActive);
        setTaskFallbacks(type, rest);
      } else {
        setTaskDefault(type, pickLocalReplacementDefault(type, deletedLocalId));
        setTaskFallbacks(type, remainingFallbacks);
      }
    } else if (remainingFallbacks.length !== taskFallbacks(type).length) {
      setTaskFallbacks(type, remainingFallbacks);
    }

    const map = taskMap(type);
    if (map.local?.includes(deletedLocalId)) {
      setTaskMap(type, { ...map, local: map.local.filter((id) => id !== deletedLocalId) });
    }

    persistAll().catch((err) => console.error('persist after local model delete failed', err));
  }

  async function handleDeleteTranscriptionModel(localModelId: string) {
    await deleteLocalModel(localModelId);
    const stillDownloaded = localSttStore.models.some(
      (model) => model.id === localModelId && model.is_downloaded,
    );
    if (!stillDownloaded) {
      reassignAfterLocalModelDeleted('transcription', localModelId);
    }
  }

  async function handleDeleteCleanupModel(localModelId: string) {
    await deleteLocalLlmModel(localModelId);
    const stillDownloaded = localLlmStore.models.some(
      (model) => model.id === localModelId && model.is_downloaded,
    );
    if (!stillDownloaded) {
      reassignAfterLocalModelDeleted('cleanup', localModelId);
    }
  }

  function ensureDefaultAndFallbacks() {
    for (const type of ['transcription', 'cleanup'] as TaskType[]) {
      const defaultParsed = splitModelId(taskDefault(type));
      if (!defaultParsed) continue;

      ensureModelsContainSelection(type, defaultParsed.provider, defaultParsed.model);

      const normalizedFallbacks = taskFallbacks(type)
        .map(splitModelId)
        .filter((parsed): parsed is { provider: ProviderId; model: string } => !!parsed)
        .map((parsed) => {
          ensureModelsContainSelection(type, parsed.provider, parsed.model);
          return modelId(parsed.provider, parsed.model);
        })
        .filter((id, index, all) => all.indexOf(id) === index)
        .filter((id) => id !== taskDefault(type));

      setTaskFallbacks(type, normalizedFallbacks);
    }
  }

  function modelState() {
    return structuredClone($state.snapshot({
      transcriptionModelsByProvider, cleanupModelsByProvider, transcriptionDefaultModel, cleanupDefaultModel,
      transcriptionFallbackModels, cleanupFallbackModels, dualTranscriptionEnabled, modelSelectionMode, cleanupEnabled,
    }));
  }
  /** The choice that is really saved, to go back to when saving a new one fails. */
  let savedState: ReturnType<typeof modelState> | null = null;
  let persistVersion = 0;

  function restoreSavedState() {
    if (savedState) ({ transcriptionModelsByProvider, cleanupModelsByProvider, transcriptionDefaultModel, cleanupDefaultModel,
      transcriptionFallbackModels, cleanupFallbackModels, dualTranscriptionEnabled, modelSelectionMode, cleanupEnabled } = structuredClone(savedState));
    undo = null;
    presetDownload.rebase(chosenNow());
    pageError = 'Could not save this choice. Try again.';
  }

  let persistChain: Promise<void> = Promise.resolve();
  const modelRelatedKeys: readonly string[] = [
    ...MODEL_KEYS, 'custom_providers', 'local_model_memory_policy', 'transcription_language',
    'advanced_model_ui', 'cleanup_prompt_override',
  ];
  let modelBaseline: Record<string, unknown> | null = null;
  let modelConflict = $state(false);
  let agentChangeVersion = 0;
  let advancedModelUiVersion = 0;

  function persistAll(): Promise<void> {
    ensureDefaultAndFallbacks();
    applied = ++asked;
    presetDownload.rebase(chosenNow());
    // Undo goes back to before one switch. After another change it would throw that change away.
    if (undoIsNew) undoIsNew = false;
    else undo = null;
    const snapshot = structuredClone($state.snapshot(choiceValues(choiceNow(), { transcription: transcriptionModelsByProvider, cleanup: cleanupModelsByProvider })));
    const state = modelState();
    const saveVersion = ++persistVersion;
    pageError = '';
    const writeSnapshot = async () => {
      if (!modelBaseline || modelConflict) throw new Error('Reload model settings before saving.');
      const version = agentChangeVersion;
      const cleanupVersion = ++appStore.cleanupChangeVersion;
      try {
        await invoke('save_model_settings_if_unchanged', { expected: modelBaseline, values: snapshot });
        modelBaseline = snapshot;
        savedState = state;
        window.dispatchEvent(new Event('verenu:models-changed'));
        if (version === agentChangeVersion && cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = snapshot.cleanup_enabled;
        void refreshTranscriptionModel();
        window.dispatchEvent(new Event('verenu:setting-saved'));
      } catch (error) {
        if (String(error).includes('changed while you were editing')) modelConflict = true;
        // A newer choice is still on its way and includes this one.
        else if (saveVersion === persistVersion) restoreSavedState();
        throw error;
      }
    };

    persistChain = persistChain.then(writeSnapshot, writeSnapshot);
    return persistChain;
  }

  async function migrateAndLoad(readOnly = false) {
    await presetDownload.saving;
    const version = agentChangeVersion;
    const cleanupVersion = appStore.cleanupChangeVersion;
    const advancedVersion = advancedModelUiVersion;
    const applyCustomProviders = beginCustomProviderRefresh();
    void refreshAppleIntelligence();
    const [all, keyStatus] = await Promise.all([
      loadSettingsSnapshot(),
      invoke<Record<ProviderId, boolean>>('get_api_key_status'),
    ]);
    const { advanced_model_ui: advancedRaw, cleanup_enabled: cleanupRaw,
      transcription_language: language, model_selection_mode: selectionMode } = all;
    modelBaseline = modelSnapshot(all);
    // What Undo would go back to is older than the change made elsewhere.
    if (modelConflict) undo = null;

    apiKeyStatus = { ...apiKeyStatus, ...keyStatus, local: true };
    transcriptionLanguage = language ?? 'en';
    modelSelectionMode = selectionMode === 'fastest' || selectionMode === 'balanced' || selectionMode === 'quality' ? selectionMode : 'manual';
    invoke<ModelPerformance[] | null>('get_model_performance').then(value => { performance = value ?? []; }).catch(() => {});
    applyCustomProviders(all.custom_providers ?? []);
    hydrateCatalogCache(all.provider_model_cache);
    if (typeof cleanupRaw === 'boolean') {
      cleanupEnabled = cleanupRaw;
      if (version === agentChangeVersion && cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = cleanupRaw;
    }
    transcriptionModelsByProvider = mergeProviderModelMap(all.transcription_models_by_provider);
    const rawCleanupModelsByProvider = mergeProviderModelMap(all.cleanup_models_by_provider);
    const migratedCleanupModels = { ...rawCleanupModelsByProvider };
    for (const provider of Object.keys(migratedCleanupModels) as ProviderId[]) {
      migratedCleanupModels[provider] = [...new Set(rawCleanupModelsByProvider[provider]
        .map(id => migrateDeprecatedCleanupModel(provider, id)))];
    }
    cleanupModelsByProvider = migratedCleanupModels;
    const cleanupModelMapChanged = JSON.stringify(cleanupModelsByProvider) !== JSON.stringify(rawCleanupModelsByProvider);

    const rawLegacyCleanup = String(all.cleanup_model ?? '');
    const legacyCleanup = rawLegacyCleanup
      ? (rawLegacyCleanup.includes('/') ? rawLegacyCleanup : `groq/${rawLegacyCleanup}`)
      : 'groq/qwen/qwen3.8-27b';

    const rawLegacySpeech = String(all.transcription_model ?? '');
    const legacySpeech = rawLegacySpeech
      ? (rawLegacySpeech.includes('/') ? rawLegacySpeech : `${all.transcription_provider || 'groq'}/${rawLegacySpeech}`)
      : 'groq/whisper-large-v3-turbo';
    const savedSpeech = all.transcription_default_model ?? legacySpeech;
    const savedSpeechFallbacks = (all.transcription_fallback_models ?? transcriptionFallbackModels).filter((id) => !!splitModelId(id));
    const speech = migrateSpeechPicks(savedSpeech, savedSpeechFallbacks, all.dual_transcription_enabled === true);
    transcriptionDefaultModel = speech.main;
    transcriptionFallbackModels = speech.fallbacks;
    dualTranscriptionEnabled = speech.dual;
    const speechPicksChanged = speech.main !== all.transcription_default_model || JSON.stringify(speech.fallbacks) !== JSON.stringify(savedSpeechFallbacks);
    cleanupDefaultModel = migrateCleanupModelId(all.cleanup_default_model ?? legacyCleanup);
    if (Array.isArray(all.cleanup_fallback_models)) {
      cleanupFallbackModels = [...new Set(all.cleanup_fallback_models
        .filter((id) => !!splitModelId(id))
        .map(migrateCleanupModelId))].filter(id => id !== cleanupDefaultModel);
    }
    // A load that started before the person opened or closed More options must not undo that.
    if (typeof advancedRaw === 'boolean' && advancedVersion === advancedModelUiVersion) {
      advancedModelUi = advancedRaw;
    }
    if (
      all.local_model_memory_policy === 'keep_loaded'
      || all.local_model_memory_policy === 'unload_after_5m'
      || all.local_model_memory_policy === 'unload_after_15m'
      || all.local_model_memory_policy === 'unload_immediately'
    ) {
      localModelMemoryPolicy = all.local_model_memory_policy;
    }
    cleanupPromptStore.override =
      typeof all.cleanup_prompt_override === 'string' ? all.cleanup_prompt_override : '';

    const preTranscriptionDefault = transcriptionDefaultModel;
    const preCleanupDefault = cleanupDefaultModel;
    const preTranscriptionFallbackCount = transcriptionFallbackModels.length;
    const preCleanupFallbackCount = cleanupFallbackModels.length;
    const preCleanupFallbackModels = [...cleanupFallbackModels];
    const needsMigration =
      !all.transcription_default_model
      || !splitModelId(all.transcription_default_model)
      || !all.cleanup_default_model
      || !splitModelId(all.cleanup_default_model);

    ensureDefaultAndFallbacks();
    savedState = modelState();
    presetDownload.compare(chosenNow());

    const changed =
      needsMigration
      || transcriptionDefaultModel !== preTranscriptionDefault
      || cleanupDefaultModel !== preCleanupDefault
      || transcriptionFallbackModels.length !== preTranscriptionFallbackCount
      || cleanupFallbackModels.length !== preCleanupFallbackCount
      || JSON.stringify(cleanupFallbackModels) !== JSON.stringify(preCleanupFallbackModels)
      || cleanupModelMapChanged
      || speechPicksChanged;

    if (changed && !readOnly) {
      await persistAll();
    }

    await Promise.all([
      refreshLocalModels(),
      refreshLocalState(),
      refreshLocalLlmModels(),
      refreshLocalLlmState(),
    ]);

    await refreshTranscriptionModel();
    if (version === agentChangeVersion) modelConflict = false;
  }

  function selectModel(type: TaskType, id: string) {
    const parsed = splitModelId(id);
    if (!parsed) return;
    modelSelectionMode = 'manual';
    // An exact choice is newer than a size that is still downloading. The files stay, but Verenu does not switch to them.
    if (!offlinePending) presetDownload.clear();
    ensureModelsContainSelection(type, parsed.provider, parsed.model);
    setTaskFallbacks(type, taskFallbacks(type).filter((entry) => entry !== id));
    setTaskDefault(type, id);
    persistAll().catch((err) => console.error('persist model selection failed', err));
  }

  function addFallbackModel(type: TaskType, id: string) {
    modelSelectionMode = 'manual';
    const parsed = splitModelId(id);
    if (!parsed) return;
    if (taskDefault(type) === id || taskFallbacks(type).includes(id)) return;
    ensureModelsContainSelection(type, parsed.provider, parsed.model);
    setTaskFallbacks(type, [...taskFallbacks(type), id]);
    persistAll().catch((err) => console.error('persist fallback add failed', err));
  }

  function removeFallbackModel(type: TaskType, id: string) {
    modelSelectionMode = 'manual';
    setTaskFallbacks(type, taskFallbacks(type).filter((entry) => entry !== id));
    persistAll().catch((err) => console.error('persist fallback removal failed', err));
  }

  function moveFallbackModel(type: TaskType, id: string, delta: -1 | 1) {
    modelSelectionMode = 'manual';
    const chain = [...taskFallbacks(type)];
    const index = chain.indexOf(id);
    const next = index + delta;
    if (index === -1 || next < 0 || next >= chain.length) return;
    [chain[index], chain[next]] = [chain[next], chain[index]];
    setTaskFallbacks(type, chain);
    persistAll().catch((err) => console.error('persist fallback reorder failed', err));
  }

  function addCustomModelForTask(type: TaskType, draft: string) {
    const raw = draft.trim();
    if (!raw) return;
    const parsed = splitModelId(raw) ?? {
      provider: splitModelId(taskDefault(type))?.provider ?? 'groq',
      model: raw,
    };
    if (!parsed.model) return;
    ensureModelsContainSelection(type, parsed.provider, parsed.model);
    selectModel(type, modelId(parsed.provider, parsed.model));
  }

  let advancedModelUiError = $state(false);

  async function handleAdvancedModelUi(value: boolean) {
    advancedModelUiVersion += 1;
    advancedModelUi = value;
    try {
      await saveSetting('advanced_model_ui', value);
    } catch (err) {
      advancedModelUi = !value;
      advancedModelUiError = true;
      console.error('save advanced_model_ui failed:', err);
    }
  }

  const ADVANCED_ONLY_TARGETS = [...(phone.on ? ['models-transcription', 'models-cleanup'] : []), 'models-automatic', 'models-strategy', 'models-memory', 'models-folder', 'advanced-models'];

  $effect(() => {
    const target = settingsSearchNavigation.request?.target;
    if (target && ADVANCED_ONLY_TARGETS.includes(target) && !advancedModelUi) {
      void handleAdvancedModelUi(true);
    }
    if (target?.startsWith('api-key-')) openRow = target.slice('api-key-'.length);
    if (target === 'model-presets') openRow = 'local';
    if (target === 'models-active' && speechProvider && phone.on) openRow = speechProvider;
    if (target === 'custom-providers') showAll = true;
  });

  function handleDualTranscription(value: boolean) {
    modelSelectionMode = 'manual';
    dualTranscriptionEnabled = value;
    persistAll().catch((err) => console.error('save dual transcription setting failed:', err));
  }

  async function updateLocalMemoryPolicy(policy: LocalModelMemoryPolicy) {
    localModelMemoryPolicy = policy;
    try {
      await saveSetting('local_model_memory_policy', policy);
    } catch (err) {
      console.error('save local model memory policy failed', err);
    }
  }

  onMount(() => {
    const onAgentSettingsChanged = (event: Event) => {
      const keys = (event as CustomEvent<string[] | null>).detail;
      agentChangeVersion += 1;
      if (!keys || keys.some(key => modelRelatedKeys.includes(key))) modelConflict = true;
      void invoke<Record<ProviderId, boolean>>('get_api_key_status')
        .then(status => { apiKeyStatus = { ...apiKeyStatus, ...status, local: true }; })
        .catch(err => console.error('refresh API key status failed', err));
    };
    window.addEventListener('verenu:agent-settings-changed', onAgentSettingsChanged);
    refreshLocalModels().catch((err) => console.error('refresh local models failed', err));
    refreshLocalState().catch((err) => console.error('refresh local state failed', err));
    refreshLocalLlmModels().catch((err) => console.error('refresh local cleanup models failed', err));
    refreshLocalLlmState().catch((err) => console.error('refresh local cleanup state failed', err));
    refreshLocalLlmRuntimeInfo().catch((err) => console.error('refresh local cleanup runtime info failed', err));
    invoke<boolean>('local_models_supported_on_this_platform')
      .then((supported) => {
        if (supported === false) localModelsSupported = false;
      })
      .catch((err) => console.error('check local models platform support failed', err));
    getHardware()
      .then((hw) => (hardware = hw))
      .catch((err) => console.error('read hardware capabilities failed', err));

    const onKeySaved = async (event: Event) => {
      const provider = (event as CustomEvent<{ provider: ProviderId }>).detail?.provider;
      if (!provider) return;
      apiKeyStatus = { ...apiKeyStatus, [provider]: true };
      await refreshCatalog(provider, trackedModelIds());
    };
    const onKeyDeleted = (event: Event) => {
      const provider = (event as CustomEvent<{ provider: ProviderId }>).detail?.provider;
      if (provider) apiKeyStatus = { ...apiKeyStatus, [provider]: false };
    };
    window.addEventListener('verenu:api-key-saved', onKeySaved);
    window.addEventListener('verenu:api-key-deleted', onKeyDeleted);
    return () => {
      window.removeEventListener('verenu:agent-settings-changed', onAgentSettingsChanged);
      window.removeEventListener('verenu:api-key-saved', onKeySaved);
      window.removeEventListener('verenu:api-key-deleted', onKeyDeleted);
    };
  });

  $effect(() => {
    refreshStaleCatalogs(apiKeyStatus, trackedModelIds()).catch((err) =>
      console.error('refresh model catalogs failed', err),
    );
  });

  // Until saved settings arrive the tiles hold built-in defaults, which showed a wrong selection and a
  // missing-key warning that then vanished. Keep the section invisible until it shows real state.
  let hydrated = $state(false);
  migrateAndLoad()
    .catch((err) => console.error('load models failed', err))
    .finally(() => { hydrated = true; });

  /** The services list and what each row says and does. */
  type Service = {
    id: ProviderId;
    name: string;
    builtin?: BuiltinProvider;
    custom?: CustomProvider;
    connected: boolean;
    cost: string;
    voice: string;
  };

  const services = $derived<Service[]>([
    ...PROVIDER_ORDER.map(id => BUILTIN_PROVIDERS.find(entry => entry.id === id)!).map(builtin => ({
      id: builtin.id, name: builtin.label, builtin, connected: apiKeyStatus[builtin.id] === true,
      cost: PROVIDER_FACTS[builtin.id].cost, voice: builtin.id === 'google' ? 'Goes to Google' : `Goes to ${builtin.label}`,
    })),
    ...customProviderStore.providers.map(custom => ({
      id: custom.id, name: custom.name, custom, connected: !custom.requires_key || apiKeyStatus[custom.id] === true,
      cost: isLoopback(custom.base_url) ? 'Depends on the app' : 'Billed by them',
      voice: `Goes to ${displayHost(custom.base_url)}`,
    })),
  ]);

  /** Services nobody has touched stay behind "More services", so the first look is short. */
  const FIRST_LOOK: ProviderId[] = ['groq', 'google', 'openai'];
  let showAll = $state(false);
  const shownServices = $derived(services.filter(service =>
    showAll || service.connected || service.custom || FIRST_LOOK.includes(service.id) || openRow === service.id || usageLevel(useOf(service.id)) !== 'idle'));
  const hiddenCount = $derived(services.length - shownServices.length);

  const usage = $derived({
    transcription_default_model: transcriptionDefaultModel,
    transcription_fallback_models: transcriptionFallbackModels,
    cleanup_default_model: cleanupDefaultModel,
    cleanup_fallback_models: cleanupFallbackModels,
    cleanup_enabled: cleanupEnabled,
    dual_transcription_enabled: dualTranscriptionEnabled,
    model_selection_mode: modelSelectionMode,
  });
  const useOf = (id: string): ProviderUse => providerUse(id, usage);
  const problems = $derived(currentProblems());
  const blocked = $derived(problems.some((problem) => problem.level === 'blocked'));

  function badgeFor(service: Pick<Service, 'id' | 'connected' | 'custom'>): Badge | null {
    const use = useOf(service.id);
    const problem = problems.find(entry => entry.provider === service.id);
    if (usageLevel(use) !== 'idle' && !service.connected) return { tone: 'bad', text: 'Not connected' };
    if (problem?.fix?.kind === 'connect') return { tone: 'bad', text: 'Key not accepted' };
    if (problem && service.id !== 'local') return { tone: 'warn', text: 'Having problems' };
    if (use.transcription === 'main' && (use.cleanup === 'main' || !cleanupEnabled)) return { tone: 'ok', text: 'In use' };
    if (use.transcription === 'main') return { tone: 'ok', text: 'Does speech' };
    if (use.cleanup === 'main') return { tone: 'ok', text: 'Does cleanup' };
    if (usageLevel(use) === 'backup') return { tone: 'plain', text: 'Backup' };
    return null;
  }

  let openRow = $state<string | null>(null);
  let listEl = $state<HTMLElement | null>(null);
  /** The row whose key field takes the keyboard, because someone pressed Connect or Replace key. */
  let typingKeyFor = $state<string | null>(null);
  const toggleRow = (id: string) => { openRow = openRow === id ? null : id; replacingKey = false; typingKeyFor = null; };
  const connectRow = (id: string) => { toggleRow(id); typingKeyFor = id; };

  function showChoices() {
    listEl?.scrollIntoView({ block: 'start', behavior: reducedMotionEnabled() ? 'auto' : 'smooth' });
    listEl?.querySelector<HTMLElement>('.hit')?.focus({ preventScroll: true });
  }

  let runningEl = $state<HTMLElement | null>(null);
  /** The order lives with the models. The phone keeps those under More options. */
  function changeOrder() {
    if (phone.on) { if (!advancedModelUi) void handleAdvancedModelUi(true); return; }
    runningEl?.scrollIntoView({ block: 'nearest', behavior: reducedMotionEnabled() ? 'auto' : 'smooth' });
    // Never land on Remove, where one more press of Enter would drop the backup. With nothing to move, the list itself takes the focus.
    const target = runningEl?.querySelector<HTMLElement>('.fallback-list button[aria-label^="Move"]:not(:disabled)')
      ?? runningEl?.querySelector<HTMLElement>('.fallback-list');
    target?.focus({ preventScroll: true });
  }

  let handledNavigation = serviceNavigation.nonce;
  if (serviceNavigation.id) openRow = serviceNavigation.id;
  $effect(() => {
    if (serviceNavigation.nonce === handledNavigation) return;
    handledNavigation = serviceNavigation.nonce;
    if (serviceNavigation.id) openRow = serviceNavigation.id;
    showChoices();
  });

  /** Leaves cleanup off for someone who turned it off, and skips downloading a model it would not use. */
  function respectCleanup(preset: Preset): Preset {
    if (cleanupEnabled || !preset.target?.cleanupEnabled) return preset;
    return { ...preset, target: {
      ...preset.target, cleanupEnabled: false,
      requiredLocalModels: preset.target.requiredLocalModels.filter(model => model.task !== 'cleanup'),
    } };
  }

  const LEVELS = ['fastest', 'balanced', 'accurate'] as const;
  type Level = (typeof LEVELS)[number];
  const levelOptions: { value: Level; label: string }[] = [
    { value: 'fastest', label: 'Fastest' }, { value: 'balanced', label: 'Balanced' }, { value: 'accurate', label: 'Quality' },
  ];
  const LEVEL_NOTE: Record<Level, string> = {
    fastest: 'Lighter models that answer quickest.',
    balanced: 'Stronger speech recognition with quick cleanup.',
    accurate: 'Compares two speech models to catch mistakes. Slower, and uses about twice as much of your plan.',
  };

  /** Quality with a single speech model has nothing to compare. */
  const ONE_MODEL_QUALITY_NOTE = 'The strongest models for speech and cleanup.';

  function cloudPresets(prefer?: ProviderId): Preset[] {
    return buildPresets(apiKeyStatus, hardware, localModelsSupported, { ...presetOptions, preferProvider: prefer })
      .filter(preset => !preset.offline && preset.target && (!prefer || splitModelId(preset.target.transcriptionDefaultModel)?.provider === prefer))
      .map(respectCleanup);
  }
  const localPresets = $derived(buildPresets({ ...apiKeyStatus }, hardware, localModelsSupported, { ...presetOptions, localOnly: true })
    .filter(preset => preset.offline).map(respectCleanup));
  const activeLocalId = $derived(matchActivePreset(localPresets, activeConfig));

  /** A backup on this device only counts once its files are here. */
  const usable = (type: TaskType) => (id: string) => !id.startsWith('local/') || installedLocal[type].includes(id.slice('local/'.length));
  /** Dictation skips a model that is not downloaded or not connected and goes on to the next, so only these count. */
  function runnable(type: TaskType, chain: string[]): string[] {
    return chain.filter((id) => {
      const provider = splitModelId(id)?.provider;
      if (provider === 'apple-intelligence') return true;
      if (provider === 'local') return usable(type)(id) && (type === 'transcription' || localLlmStore.runtime?.installed === true);
      const service = services.find(entry => entry.id === provider);
      const able = type === 'transcription' ? service?.builtin?.transcription ?? service?.custom?.supports_transcription : service?.builtin?.cleanup ?? service?.custom?.supports_cleanup;
      return !!service?.connected && !!able;
    });
  }
  const speechChain = $derived(runnable('transcription', [transcriptionDefaultModel, ...transcriptionFallbackModels]));
  const firstSpeech = $derived(speechChain[0] ?? transcriptionDefaultModel);
  const cleanupChain = $derived(cleanupEnabled ? runnable('cleanup', [cleanupDefaultModel, ...cleanupFallbackModels]) : []);
  const firstCleanup = $derived(cleanupEnabled ? cleanupChain[0] ?? cleanupDefaultModel : null);
  const speechProvider = $derived(splitModelId(transcriptionDefaultModel)?.provider ?? null);
  const speechInCloud = $derived(isCloudModel(transcriptionDefaultModel));
  const connectedSpeech = $derived(services.filter(service => service.connected && (service.builtin?.transcription ?? service.custom?.supports_transcription)));
  let pickFastest = $state(false);
  const severalServices = (chain: string[]) => new Set(chain.filter(isCloudModel).map(id => splitModelId(id)?.provider)).size > 1;
  /** There is only an order to pick when more than one service in the cloud is chosen for the same step. */
  const canPickFastest = $derived(severalServices(speechChain) || severalServices(cleanupChain));
  /** Quality keeps speech in order, because it compares the first two, so the switch would break it and is not shown. */
  const automatic = $derived((modelSelectionMode === 'fastest' || modelSelectionMode === 'balanced') && canPickFastest);
  /** Automatic modes put the cloud before this device, so turning one on must not send speech away that stays here now. */
  const offerFastest = $derived(automatic || (modelSelectionMode === 'manual' && canPickFastest && (isCloudModel(firstSpeech) || !speechChain.some(isCloudModel))));

  /** Only levels that differ, so a choice never shows up as another one with the same models. */
  function levelsFor(provider: ProviderId) {
    const offered = distinctPresets(cloudPresets(provider)).map(preset => preset.id);
    return levelOptions.filter(option => offered.includes(`cloud-${option.value}`));
  }

  function levelOf(provider: ProviderId): Level | null {
    const match = matchActivePreset(cloudPresets(provider), activeConfig) ?? matchActivePreset(cloudPresets(), activeConfig);
    return levelsFor(provider).find(option => match === `cloud-${option.value}`)?.value ?? null;
  }

  /** The service that turns speech into text, when it offers more than one speed. */
  const levelService = $derived(services.find(service => service.id === speechProvider && service.connected && levelsFor(service.id).length > 1) ?? null);
  /** How long a model took lately on this device, once it has been used enough to say. */
  function usualTime(type: TaskType, id: string): string {
    const measured = performance.find(entry => entry.task === type && entry.id === id && entry.samples >= 3);
    return measured ? `Takes ${fmtWait(measured.latency_ms)}` : '';
  }

  let undo = $state<{ label: string; selection: ModelChoice } | null>(null);
  let undoIsNew = false;
  function rememberSelection(label: string) {
    undo = { label, selection: choiceNow() };
    undoIsNew = true;
  }
  function undoSelection() {
    if (!undo) return;
    setChoice(undo.selection);
    if (!offlinePending) presetDownload.clear();
    persistAll().catch((err) => console.error('undo model choice failed', err));
  }

  /** Makes one service do everything it can. Other connected services stay as backups. */
  function useService(service: Service, level: Level = 'balanced') {
    if (modelConflict) return;
    const custom = service.custom;
    if (custom && !custom.supports_transcription) {
      if (!cleanupEnabled || !custom.cleanup_models[0]) return;
      rememberSelection(`${service.name} now does cleanup.`);
      selectModel('cleanup', modelId(service.id, custom.cleanup_models[0]));
      return;
    }
    const presets = cloudPresets(service.id);
    const preset = presets.find(entry => entry.id === `cloud-${level}`) ?? presets[0];
    if (!preset) return;
    rememberSelection(service.id === speechProvider ? `${service.name} is now set to ${levelOptions.find(option => option.value === level)?.label}.` : `Switched to ${service.name}.`);
    pickFastest = false;
    applyPreset(preset);
  }

  function chooseLevel(service: Service, level: Level) {
    // With one speech service, its level must not hand speech to another one.
    if (!automatic || !severalServices(speechChain) || level === 'accurate') return useService(service, level);
    const preset = cloudPresets().find(entry => entry.id === `cloud-${level}`);
    if (!preset) return;
    pickFastest = true;
    applyPreset(preset);
  }

  /** Changes only who goes first. The exact models and backups stay as they are. */
  function setPickFastest(on: boolean) {
    const service = services.find(entry => entry.id === speechProvider);
    rememberSelection(on ? 'Verenu now picks the fastest service.' : `Verenu now starts with ${service?.name ?? 'the first service'}.`);
    modelSelectionMode = !on ? 'manual' : service && levelOf(service.id) === 'balanced' ? 'balanced' : 'fastest';
    pickFastest = on;
    persistAll().catch((err) => console.error('persist service order failed', err));
  }

  function addBackup(service: Service) {
    const target = cloudPresets(service.id).find(preset => preset.id === 'cloud-fastest')?.target;
    const speech = target?.transcriptionDefaultModel;
    const cleanup = target?.cleanupDefaultModel ?? (service.custom?.cleanup_models[0] ? modelId(service.id, service.custom.cleanup_models[0]) : null);
    if (speech) addFallbackModel('transcription', speech);
    if (cleanup && splitModelId(cleanup)?.provider === service.id) addFallbackModel('cleanup', cleanup);
  }
  function removeBackup(id: string) {
    modelSelectionMode = 'manual';
    for (const type of ['transcription', 'cleanup'] as const) setTaskFallbacks(type, taskFallbacks(type).filter(entry => splitModelId(entry)?.provider !== id));
    persistAll().catch((err) => console.error('persist backup removal failed', err));
  }

  /** Services that can take over from the one this step uses. Another model of the same service goes down with it. */
  const backupsFor = (type: TaskType, main: string) => [...new Set(runnable(type, taskFallbacks(type))
    .map(id => splitModelId(id)?.provider)
    .filter((id): id is ProviderId => !!id && id !== splitModelId(main)?.provider))]
    .map(id => id === 'local' ? THIS_DEVICE : services.find(service => service.id === id)?.name ?? id);
  const speechBackups = $derived(backupsFor('transcription', transcriptionDefaultModel));
  const cleanupBackups = $derived(cleanupEnabled ? backupsFor('cleanup', cleanupDefaultModel) : []);
  const hasBackup = $derived(speechBackups.length + cleanupBackups.length > 0);
  /** Speech and cleanup each have their own order, so two different orders are never written as one. */
  const backupText = $derived.by(() => {
    const [speech, cleanup] = [speechBackups.join(', then '), cleanupBackups.join(', then ')];
    if (!cleanup || speech === cleanup) return speech || 'None';
    return speech ? `Speech: ${speech}. Cleanup: ${cleanup}.` : `Cleanup: ${cleanup}`;
  });
  function withoutService(service: Service): string {
    const left = (chain: string[]) => chain.some(id => splitModelId(id)?.provider !== service.id);
    const until = 'until you connect it again or choose something else.';
    const uses = useOf(service.id);
    if (uses.transcription !== 'main') return `Cleanup uses ${service.name} now, so ${left(cleanupChain) ? 'it moves to your backup' : 'your text is not tidied up'} ${until}`;
    if (!left(speechChain)) return `Dictation uses ${service.name} now, so it stops working ${until}`;
    return `Dictation uses ${service.name} now, so it moves to your backup${uses.cleanup === 'main' && !left(cleanupChain) ? ', and your text is not tidied up,' : ''} ${until}`;
  }
  const canReorder = $derived(transcriptionFallbackModels.length > 1 || cleanupFallbackModels.length > 1);
  /** Connected and able to do speech, but not used for anything yet. */
  const spareService = $derived(connectedSpeech.find(service => usageLevel(useOf(service.id)) === 'idle'));
  const offlinePreset = $derived(localPresets.find(preset => preset.id === 'local-fastest') ?? localPresets[0]);
  const offlineReady = $derived(transcriptionFallbackModels.some(id => id.startsWith('local/') && installedLocal.transcription.includes(id.slice('local/'.length))));
  const offlinePending = $derived(pendingPreset?.id.startsWith('fallback-') ?? false);
  const offlineDownloadMb = $derived((offlinePreset?.target?.requiredLocalModels ?? [])
    .filter(model => !installedLocal[model.task].includes(model.id)).reduce((sum, model) => sum + model.sizeMb, 0));

  function setOffline(on: boolean) {
    if (!on) {
      if (pendingPreset && offlinePending) cancelPresetDownload(pendingPreset);
      return removeBackup('local');
    }
    if (offlinePreset) useOfflineFallback(offlinePreset);
  }

  /** The chains as they will really run, for working out who goes first. */
  const running = $derived({
    ...usage,
    transcription_default_model: firstSpeech, transcription_fallback_models: speechChain.slice(1),
    cleanup_default_model: firstCleanup ?? cleanupDefaultModel, cleanup_fallback_models: cleanupChain.slice(1),
  });
  const goesFirst = (task: 'transcription' | 'cleanup') => services.filter(service => service.connected && providerUse(service.id, running)[task] === 'main').map(service => service.id);
  /** Two compared models, or every service an automatic mode may start with. */
  const sharedSpeech = $derived<SharedSpeech>({ providers: goesFirst('transcription'), how: dualTranscriptionEnabled ? 'compared' : 'fastest' });
  /** An automatic mode may start cleanup with any service too, also with one that speech never uses. */
  const cleanupDown = $derived(cleanupEnabled && !cleanupChain.length);
  const cleaners = $derived.by<ProviderId[]>(() => {
    if (cleanupDown) return [];
    const services = goesFirst('cleanup');
    const first = firstCleanup ? splitModelId(firstCleanup)?.provider : null;
    return services.length || !first ? services : [first];
  });
  const away = (chain: string[]) => [...new Set(chain.map(id => splitModelId(id)?.provider).filter((id): id is ProviderId => !!id && !runsHere(id)))];
  const route = $derived(dictationRoute(firstSpeech, cleaners, sharedSpeech, { speech: away(speechChain.slice(1)), cleanup: away(cleanupChain.slice(1)) }, cleanupDown));

  /** One service for everything is already marked In use in the list. The card is for when the answer is longer than that. */
  const split = $derived.by(() => {
    const first = splitModelId(firstSpeech)?.provider;
    return !!first && (alsoHeardBy(first, sharedSpeech).length > 0 || cleaners.some(id => id !== first));
  });

  let replacingKey = $state(false);
  let removing = $state<Service | null>(null);
  let notice = $state('');
  let pageError = $state('');
  const statusShown = $derived(split || !!undo || !!notice || !!pageError || problems.length > 0);
  let adding = $state<AddServiceDialog | null>(null);

  async function refreshServices() {
    if (!isAndroid) await refreshCustomProviders();
    apiKeyStatus = { ...apiKeyStatus, ...await loadKeyStatus() };
  }

  /**
   * Runs when a key is submitted and returns what to do once it is saved. Checking a key takes a while, so whether to
   * switch is settled by what the button said, and a choice made in the meantime wins.
   */
  function connectService(service: Service, use: boolean): (message: string) => void {
    const order = ++asked;
    return (message) => {
      const takesOver = use && order > applied;
      afterKeySaved(service, takesOver, message);
      if (takesOver) applied = order;
    };
  }

  function afterKeySaved(service: Service, use: boolean, message: string) {
    replacingKey = false;
    notice = message;
    if (use) useService(service);
    focusRow(service.id);
  }

  function focusRow(id: string) {
    void tick().then(() => listEl?.querySelector<HTMLElement>(`[data-setting-target="api-key-${id}"] .hit`)?.focus({ preventScroll: true }));
  }

  async function removeService(service: Service) {
    removing = null;
    pageError = '';
    try {
      if (service.builtin) await removeProviderKey(service.builtin.id);
      else {
        await invoke('delete_custom_provider', { provider: service.id });
        undo = null;
        await migrateAndLoad();
      }
      await refreshServices();
      openRow = null;
      notice = `${service.name} was removed.`;
    } catch (e) {
      pageError = formatIpcError(e, `Could not remove ${service.name}`);
    }
  }
</script>

{#snippet serviceMark(service: Service)}
  {@const match = service.custom ? presetForUrl(service.custom.base_url, service.custom.protocol) : null}
  <ProviderTile name={service.name} logo={service.custom ? presetLogoHtml(match?.id) : getProviderLogo(service.id)} plate={service.custom ? 'none' : getProviderPlate(service.id)} color={match?.color} />
{/snippet}

{#snippet tiles()}
  <ModelTaskTile
    type="transcription"
    {advancedModelUi}
    {apiKeyStatus}
    context={pickerContext('transcription')}
    defaultModel={transcriptionDefaultModel}
    fallbackModels={transcriptionFallbackModels}
    onSelectModel={selectModel}
    onAddFallback={addFallbackModel}
    onRemoveFallback={removeFallbackModel}
    onMoveFallback={moveFallbackModel}
    onAddCustomModel={addCustomModelForTask}
    onOpenApiKeys={openApiKeysSection}
    local={localControls('transcription')}
    time={phone.on ? '' : usualTime('transcription', transcriptionDefaultModel)}
    role={phone.on ? '' : 'Turns your voice into text'}
    inUse={phone.on ? undefined : speechChain[0] ?? null}
  />
  <ModelTaskTile
    type="cleanup"
    enabled={cleanupEnabled}
    {advancedModelUi}
    {apiKeyStatus}
    context={pickerContext('cleanup')}
    defaultModel={cleanupDefaultModel}
    fallbackModels={cleanupFallbackModels}
    onSelectModel={selectModel}
    onAddFallback={addFallbackModel}
    onRemoveFallback={removeFallbackModel}
    onMoveFallback={moveFallbackModel}
    onAddCustomModel={addCustomModelForTask}
    onOpenApiKeys={openApiKeysSection}
    local={localControls('cleanup')}
    time={phone.on ? '' : usualTime('cleanup', cleanupDefaultModel)}
    role={phone.on ? '' : 'Tidies the text up'}
    inUse={phone.on || !cleanupEnabled ? undefined : cleanupChain[0] ?? null}
  />
{/snippet}

{#snippet levels(service: Service)}
  {@const options = levelsFor(service.id)}
  {@const current = levelOf(service.id)}
  <div class="level" data-setting-target="models-active">
    <Segmented value={current ?? 'custom'} options={current ? options : [...options, { value: 'custom', label: 'Custom' }]} label="Speed or quality" onchange={(next) => { if (next !== 'custom') chooseLevel(service, next); }} />
    <p class="body-text level-note">{!current ? 'You picked these models yourself.' : current === 'accurate' && !(dualTranscriptionEnabled && speechChain.length > 1) ? ONE_MODEL_QUALITY_NOTE : LEVEL_NOTE[current]}</p>
  </div>
{/snippet}

<h2 class="settings-h">Models &amp; providers</h2>

{#if modelConflict}
  <div class="models-conflict">
    <Callout
      severity="warning"
      role="alert"
      action={{ label: 'Reload model settings', onclick: () => { undo = null; void persistChain.catch(() => {}).then(() => migrateAndLoad(true)); } }}
    >Model settings changed outside this screen. Reload to use the latest settings; unsaved selections here will be discarded.</Callout>
  </div>
{/if}

<div class="models-body" class:hydrating={!hydrated || !dictationHealth.checked} inert={modelConflict || !hydrated}>
<div class="status" data-testid="dictation-status">
  <DictationProblems onchoose={showChoices} onconnected={() => (notice = 'Key saved. Try a dictation.')} />
  {#if phone.on}
    {#if !blocked}<p class="ph-say">{voiceSentence(dictationHealth.input, null, automatic ? 'fastest' : 'manual')}</p>{/if}
    {#if undo && !blocked}<button type="button" class="btn-ghost phone-undo" onclick={undoSelection}><Icon name="undo" size={18} />Undo the change</button>{/if}
  {:else}
    <h3 class="settings-subhead" class:first={!problems.length} id="models-running">In use now</h3>
    <div class="ui-card running" role="group" aria-labelledby="models-running" bind:this={runningEl}>
      {@render tiles()}
      {#if levelService}
        {@render levels(levelService)}
      {/if}
      {#if !blocked}
        <div class="route">
          <Icon name={route.headline.startsWith('Your voice stays') ? 'lock' : 'globe'} size={15} />
          <p><span class="route-title">{route.headline.replace(/\.?$/, '.')}</span> <span class="route-detail">{route.detail}</span></p>
          {#if undo}<button type="button" class="btn-ghost btn-compact route-undo" onclick={undoSelection} in:fade={{ duration: motionMs(MOTION_MS.base) }}><Icon name="undo" size={14} />Undo</button>{/if}
        </div>
      {/if}
    </div>
  {/if}
  <!-- The card above already names the new choice, so the switch is only announced. -->
  <p class="sr-only" role="status">{undo?.label ?? ''}</p>
  {#if notice || (undo && blocked)}
    <p class="after" role="status" transition:unfold>
      <Icon name="check" size={14} />
      <span>{undo && blocked ? undo.label : ''} {notice}</span>
      {#if undo && blocked}<button type="button" class="ui-link" onclick={undoSelection}>Undo</button>{/if}
    </p>
  {/if}
  {#if pageError}<div class="page-error"><Callout severity="error" compact>{pageError}</Callout></div>{/if}
</div>

<h3 class="settings-subhead" class:first={phone.on && !statusShown} id="models-choices">Services</h3>
<ul class="ui-card services" aria-labelledby="models-choices" data-setting-target="models-status" bind:this={listEl}>
  {#if localModelsSupported || localPresets.length}
    <ServiceRow
      name={THIS_DEVICE === 'this phone' ? 'This phone' : 'This computer'}
      cost="Free"
      voice="Stays here"
      target="model-presets"
      badge={badgeFor({ id: 'local', connected: true })}
      open={openRow === 'local'}
      ontoggle={() => toggleRow('local')}
      action={usageLevel(useOf('local')) === 'main' ? null : { label: 'Set up', onclick: () => toggleRow('local') }}
    >
      {#snippet mark()}<span class="device-mark"><Icon name={isAndroid ? 'phone' : 'laptop'} size={20} /></span>{/snippet}
      <p class="body-text">Works without internet after one download.</p>
      {#if localPresets.length}
        <LocalSizes
          presets={localPresets}
          activeId={activeLocalId}
          {hardware}
          installed={installedLocal}
          pendingId={pendingPreset?.id ?? null}
          testing={testingLocal}
          test={localTest}
          engineReady={localLlmStore.runtime.installed}
          onuse={applyPreset}
          oncancel={cancelPresetDownload}
          ondelete={deletePresetModels}
          ontest={testLocalSpeed}
        />
      {:else}
        <p class="body-text">None of the ready-made sizes supports your spoken language here. You can still choose an exact model under More options.</p>
      {/if}
    </ServiceRow>
  {/if}

  {#each shownServices as service (service.id)}
    {@const use = useOf(service.id)}
    {@const level = usageLevel(use)}
    {@const facts = service.builtin ? PROVIDER_FACTS[service.builtin.id] : null}
    {@const doesSpeech = service.builtin?.transcription ?? service.custom?.supports_transcription ?? false}
    {@const doesCleanup = service.builtin?.cleanup ?? service.custom?.supports_cleanup ?? false}
    <ServiceRow
      name={service.name}
      cost={service.cost}
      voice={service.voice}
      target={`api-key-${service.id}`}
      badge={badgeFor(service)}
      open={openRow === service.id}
      ontoggle={() => toggleRow(service.id)}
      action={!service.connected ? { label: 'Connect', onclick: () => connectRow(service.id) } : level === 'main' || (!doesSpeech && !cleanupEnabled) ? null : { label: 'Use', onclick: () => useService(service) }}
    >
      {#snippet mark()}{@render serviceMark(service)}{/snippet}
      {#if facts}
        <p class="body-text">{facts.costDetail} {facts.privacy}</p>
      {:else if service.custom}
        <p class="body-text">{doesSpeech && doesCleanup ? 'Speech and cleanup' : doesSpeech ? 'Speech only' : 'Cleanup only'} through {displayHost(service.custom.base_url)}.</p>
      {/if}
      {#if service.connected && doesSpeech && !doesCleanup && cleanupEnabled && !cloudPresets(service.id)[0]?.target?.cleanupEnabled}
        <p class="body-text">It cannot do cleanup, and nothing else is connected for that, so your words would be typed as you say them.</p>
      {/if}

      {#if service.connected && !doesSpeech && !cleanupEnabled}
        <p class="body-text">Cleanup is off, so nothing uses it. <button type="button" class="ui-link" onclick={() => openSetupSettings('text')}>Open Text settings</button></p>
      {/if}

      {#if service.builtin && (!service.connected || replacingKey)}
        {@const builtin = service.builtin}
        {@const takesOver = !service.connected && blocked && use.transcription !== 'main'}
        <ServiceConnect
          provider={builtin}
          replacing={service.connected}
          autofocus={typingKeyFor === service.id}
          submitLabel={service.connected ? 'Check and save' : takesOver || level === 'main' ? `Connect and use ${service.name}` : `Connect ${service.name}`}
          oncancel={service.connected ? () => (replacingKey = false) : undefined}
          onconnect={() => connectService(service, takesOver)}
        />
      {:else}
        {#if phone.on && use.transcription === 'main' && levelsFor(service.id).length > 1}{@render levels(service)}{/if}
        <div class="body-actions">
          {#if level !== 'main' && service.connected && (doesSpeech || cleanupEnabled)}
            <button type="button" class="btn-primary btn-compact" onclick={() => useService(service)}>{doesSpeech ? `Use ${service.name}` : 'Use for cleanup'}</button>
            {#if level === 'backup'}
              <button type="button" class="btn-ghost btn-compact" onclick={() => removeBackup(service.id)}>Stop using as backup</button>
            {:else}
              <button type="button" class="btn-ghost btn-compact" onclick={() => addBackup(service)}>Use as a backup</button>
            {/if}
          {/if}
          {#if service.builtin}
            <button type="button" class="btn-ghost btn-compact" aria-label={`Replace ${service.name} key`} onclick={() => { replacingKey = true; typingKeyFor = service.id; }}>Replace key</button>
          {:else if service.custom}
            {@const custom = service.custom}
            <button type="button" class="btn-ghost btn-compact" aria-label={`Edit ${service.name}`} onclick={() => adding?.edit(custom)}>{service.connected ? 'Edit' : 'Add its key'}</button>
          {/if}
          <button type="button" class="btn-quiet btn-compact" aria-label={`Remove ${service.name}`} onclick={() => (removing = service)}>{service.builtin ? 'Remove key' : 'Remove'}</button>
        </div>
      {/if}
    </ServiceRow>
  {/each}

  <li class="more-row" data-setting-target="custom-providers">
    {#if hiddenCount}<button type="button" class="btn-quiet btn-compact" onclick={() => (showAll = true)}>Show {hiddenCount} more</button>{/if}
    {#if !isAndroid}<button type="button" class="btn-quiet btn-compact" onclick={() => adding?.openPicker()}>Add another service</button>{/if}
  </li>
</ul>

{#if speechInCloud && hydrated}
  <h3 class="settings-subhead">If {automatic ? 'a service' : services.find(service => service.id === speechProvider)?.name ?? 'it'} is down</h3>
  <div class="setting-row" data-setting-target="models-backups">
    <div>
      <div class="label">Backup</div>
      <div class="desc">{backupText}</div>
    </div>
    {#if hasBackup}
      <button type="button" class="btn-ghost btn-compact" onclick={changeOrder}>{canReorder ? 'Change order' : 'Change'}</button>
    {:else if spareService}
      <button type="button" class="btn-ghost btn-compact" aria-label="Use {spareService.name} as a backup" onclick={() => addBackup(spareService)}>Use {spareService.name}</button>
    {/if}
  </div>
  {#if offlinePreset}
    <div class="setting-row" data-setting-target="models-offline">
      <div>
        <div class="label">Keep working offline</div>
        <div class="desc">{offlinePending ? 'Downloading. You can leave this page.' : offlineReady || !offlineDownloadMb ? '' : `${formatModelSize(offlineDownloadMb)} download`}</div>
      </div>
      <Toggle checked={offlineReady || offlinePending} disabled={pendingPreset !== null && !offlinePending} label="Keep working offline" onchange={setOffline} />
    </div>
  {/if}
{/if}

<div class="settings-fold" data-setting-target="advanced-models">
  <Disclosure label="More options" id="models-fine-tune" bind:open={() => advancedModelUi, (value) => { void handleAdvancedModelUi(value); }}>
    {#if advancedModelUiError}<Callout severity="error" compact>Could not remember that this is open.</Callout>{/if}
    {#if phone.on}<div class="flow">{@render tiles()}</div>{/if}
    <div class="fine-rows">
      {#if offerFastest}
        <div class="setting-row" data-setting-target="models-automatic">
          <div>
            <div class="label">Pick the fastest service <InfoTip text="Verenu times each dictation and tries the service that has answered fastest lately. Turn it off to always start with the one you chose." label="About Pick the fastest service" /></div>
          </div>
          <Toggle checked={automatic} label="Pick the fastest service" onchange={setPickFastest} />
        </div>
      {/if}
      <div class="setting-row" data-setting-target="models-strategy">
        <div>
          <div class="label">Compare two speech models</div>
          <div class="desc">Slower, and both are billed.</div>
        </div>
        <Toggle checked={dualTranscriptionEnabled} label="Compare two speech models" onchange={handleDualTranscription} />
      </div>
      <div class="setting-row" data-setting-target="models-memory">
        <div>
          <div class="label">Free up memory</div>
        </div>
        <CompactSelect
          value={localModelMemoryPolicy}
          options={localMemoryPolicyOptions}
          label="Free up memory"
          menuId="models-local-memory-policy-menu"
          width={196}
          onchange={updateLocalMemoryPolicy}
        />
      </div>
      {#if !hardware.isAndroid}
        <div class="setting-row" data-setting-target="models-folder">
          <div>
            <div class="label">Downloaded models</div>
          </div>
          <button class="btn-ghost btn-compact" type="button" onclick={openLocalModelsFolder}>Open folder</button>
        </div>
      {/if}
    </div>
    <p class="fineprint">Prices were checked in December 2026 and can change. Logos belong to their owners. Verenu is not affiliated with these companies.</p>
  </Disclosure>
</div>
</div>

<AddServiceDialog
  bind:this={adding}
  builtins={BUILTIN_PROVIDERS.filter(item => !apiKeyStatus[item.id])}
  listed={FIRST_LOOK}
  keyStatus={apiKeyStatus}
  allowCustom={!isAndroid && customProviderStore.providers.length < 12}
  connectBuiltin={(id) => {
    const service = services.find(item => item.id === id)!;
    const saved = connectService(service, false);
    return (message) => { openRow = id; saved(message); };
  }}
  onchange={async () => { await refreshServices(); if (modelBaseline) await migrateAndLoad(true); }}
  onsaved={(id, message) => { notice = message; openRow = id; focusRow(id); }}
/>

{#if removing}
  {@const service = removing}
  <ConfirmDialog
    title={service.builtin ? `Remove your ${service.name} key?` : `Remove ${service.name}?`}
    body={usageLevel(useOf(service.id)) === 'main'
      ? withoutService(service)
      : service.builtin ? 'You can connect it again at any time with a new key.' : 'Its address, models and saved key are deleted from Verenu.'}
    confirmLabel={service.builtin ? 'Remove key' : 'Remove'}
    danger
    oncancel={() => (removing = null)}
    onconfirm={() => removeService(service)}
  />
{/if}

<style>
  .models-conflict { margin: 0 0 16px; }
  .models-body { transition: opacity var(--ui-duration-base) var(--ui-ease-out); }
  .models-body.hydrating { opacity: 0; }

  /* The two steps every dictation goes through, how hard they try, and where the words end up. */
  .running :global(.task-tile) { padding: 12px 14px; border: 0; border-radius: 0; background: none; }
  .running :global(.task-tile + .task-tile) { border-top: 1px solid var(--line-soft); }
  .running .level { display: flex; align-items: center; gap: var(--s-2) var(--s-4); flex-wrap: wrap; margin: 0; padding: 10px 14px; border-top: 1px solid var(--line-soft); }
  .running .level-note { flex: 1 1 200px; color: var(--ink-mute); }
  .route { display: flex; align-items: center; gap: 10px; min-height: 44px; padding: 8px 14px; border-top: 1px solid var(--line-soft); color: var(--ink-mute); }
  .route > :global(svg) { flex: 0 0 auto; }
  .route p { margin: 0; font-size: var(--fs-small); line-height: 1.5; text-wrap: pretty; }
  .phone-undo { margin-bottom: 8px; }
  .route-undo { margin-left: auto; }
  .route-title { color: var(--ink-soft); font-weight: 500; }
  .after { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin: 8px 2px 0; color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.45; }
  .page-error { margin-top: 8px; }

  .services { list-style: none; margin: 0; padding: 0; scroll-margin-top: 48px; }
  .device-mark { display: grid; place-items: center; width: 36px; height: 36px; color: var(--ink-soft); }
  .body-text { margin: 0 0 var(--s-3); color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.5; max-width: 62ch; text-wrap: pretty; }
  .body-actions { display: flex; flex-wrap: wrap; gap: 6px; }
  .level { display: grid; justify-items: start; gap: 8px; margin-bottom: var(--s-3); }
  .level-note { margin: 0; }
  .more-row { position: relative; display: flex; flex-wrap: wrap; gap: 4px; padding: 8px; border-top: 1px solid var(--line-soft); }

  .fine-rows { margin-top: var(--s-3); }
  .fineprint { margin: 20px 2px 0; color: var(--ink-mute); font-size: var(--fs-caption); line-height: 1.5; }
</style>
