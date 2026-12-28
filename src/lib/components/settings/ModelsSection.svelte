<script lang="ts" module>
  const LEVELS = ['fastest', 'balanced', 'accurate'] as const;
  type Level = (typeof LEVELS)[number];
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
  /** Kept while the app runs, so going somewhere else and back gives someone what they had, also after leaving the page. */
  const memory = $state<{
    /** The speed someone had or chose last. */
    level: Level | null;
    /** The speed the last switch had to use, because the new service does not offer the one above. */
    landed: Level | null;
    /** The service that did speech before this computer took over, and what stood behind it. */
    online: { main: string; speech: string[]; cleanup: string[] } | null;
    /** The backups from before working offline was turned off, with this computer among them. */
    offline: { speech: string[]; cleanup: string[] } | null;
    /** What each Use left behind, for as long as nothing else was changed since. `now` is the choice after the last one. */
    trail: { left: ModelChoice[]; now: string };
  }>({ level: null, landed: null, online: null, offline: null, trail: { left: [], now: '' } });
</script>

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
  import { reducedMotionEnabled, unfold } from '../../motion';
  import Toggle from '../Toggle.svelte';
  import Callout from '../Callout.svelte';
  import CompactSelect from '../CompactSelect.svelte';
  import Disclosure from '../Disclosure.svelte';
  import Icon from '../Icon.svelte';
  import InfoTip from '../InfoTip.svelte';
  import Notice from '../Notice.svelte';
  import Segmented from '../Segmented.svelte';
  import { formatIpcError } from '../../errors';
  import { setupProblem } from '../../dictationHealth';
  import { overlayOpen } from '../../overlays';
  import { currentProblems, dictationHealth } from '../../dictationHealthStore.svelte';
  import { cleanupMayBeUsed } from '../../dictationReadiness';
  import { presetLogoHtml } from '../../customProviderLogos';
  import { displayHost, presetForUrl } from '../../customProviderPresets';
  import { refreshCustomProviders, type CustomProvider } from '../../customProviders.svelte';
  import { isAndroid } from '../../platform';
  import { getProviderLogo, getProviderPlate } from '../../setup/ProviderLogos';
  import AddServiceDialog from './AddServiceDialog.svelte';
  import { BUILTIN_PROVIDERS, type BuiltinProvider } from './builtinProviders';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import DictationProblems from './DictationProblems.svelte';
  import { alsoHeardBy, doerName, isLoopback, join, refusedRoute, runsHere, stepRoute, THIS_DEVICE, type SharedSpeech } from './dictationRoute';
  import LocalSizes from './LocalSizes.svelte';
  import { formatModelSize, PROVIDER_FACTS, PROVIDER_ORDER } from './providerFacts';
  import { loadKeyStatus, removeProviderKey } from './providerKeys';
  import ProviderTile from './ProviderTile.svelte';
  import { providerUse, usageLevel, type ProviderUse } from './providerUsage';
  import ServiceConnect from './ServiceConnect.svelte';
  import { serviceNavigation } from './serviceNavigation.svelte';
  import ServiceRow, { type Badge } from './ServiceRow.svelte';
  import StepRow from './StepRow.svelte';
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
  import { choiceValues, isCloudModel, keepServices, MODEL_KEYS, modelSnapshot, PICKED, presetChoice, type ModelChoice, type ModelSelectionMode } from './modelChoice';
  import { downloadPercent, isDownloading, isInstalled, presetDownload } from './presetDownload.svelte';
  import { phone } from '../../phone/phone.svelte';
  import { voiceSentence } from '../../phone/voice';
  import { openSetupSettings } from '../../settingsNavigation';
  import { settingsSearchNavigation } from '../../settingsSearch.svelte';
  import {
    buildPresets,
    getHardware,
    distinctPresets,
    matchActivePreset,
    matchSpeed,
    type ActiveConfig,
    type Hardware,
    type Preset,
    type RequiredLocalModel,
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
    modelDisplayLabel,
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

  const BUILT_IN = { speech: 'groq/whisper-large-v3-turbo', cleanup: 'groq/qwen/qwen3.8-27b' };
  let transcriptionDefaultModel = $state(BUILT_IN.speech);
  let cleanupDefaultModel = $state(BUILT_IN.cleanup);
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
      const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;
      const text = `Speech took ${seconds(result.warm_ms)}${result.cleanup_ms === null ? '' : ` and cleanup ${seconds(result.cleanup_ms)}`}. ${result.initially_loaded ? 'The first try' : 'The first dictation after a start'} took ${seconds(result.initial_ms)}. Measured with a short English recording, so it says nothing about how accurate it is.`;
      localTest = { id: preset.id, text };
      performance = (await invoke<ModelPerformance[] | null>('get_model_performance')) ?? [];
    } catch {
      localTest = { id: preset.id, text: 'The local test could not finish. Check that the models and cleanup engine are installed and no dictation is running.' };
    } finally { testingLocal = false; }
  }

  let hardware = $state<Hardware>({ totalRamMb: 16384, freeRamMb: 12288, gpus: [], unknown: true });

  const pendingPreset = $derived(presetDownload.preset);
  /** Whether a download that is under way will change this step when it is done. */
  const comingFor = (type: TaskType) => !!pendingPreset && (pendingPreset.id !== PICKED || pendingPreset.target!.requiredLocalModels.some(model => model.task === type));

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

  /** The phone keeps the order it had. */
  const suggested = (type: TaskType) => phone.on ? [] : localSizes.flatMap(preset => preset.target!.requiredLocalModels).filter(model => model.task === type).map(model => model.id);

  function localControls(type: TaskType): LocalControls {
    if (type === 'transcription') {
      return {
        supported: localModelsSupported,
        models: localSttStore.models,
        suggested: suggested(type),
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
      suggested: suggested(type),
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
    if (preset.id === PICKED) return usePicked(preset, cleanupWas);
    // A download can take a while, so the message and its Undo appear when the switch really happens.
    const toHere = preset.id.startsWith('local-');
    const [wasOnline, hadBackups, hadLocal] = [speechInCloud, [...speechChain.slice(1), ...cleanupChain.slice(1)].some(isCloudModel), localBackups()];
    if (toHere) {
      rememberOnline();
      rememberSelection(!phone.on && speechProvider === 'local' ? `Set to ${preset.name}.` : `Dictation now runs on ${THIS_DEVICE}.`);
    }
    setChoice(presetChoice(preset, choiceNow(), { pickFastest, cleanupWas, cleanupMoves: !phone.on }));
    persistAll().catch((err) => console.error('persist preset failed', err));
    if (!toHere || phone.on || !undo) return;
    if (wasOnline && hadBackups) undo.label += ' Your online backups are off, so nothing goes online.';
    else if (localBackups() > hadLocal) undo.label += ' The other models you downloaded are its backups.';
  }
  /** Without the one that speech is compared with, which hears every dictation. */
  const localBackups = () => [...transcriptionFallbackModels.slice(comparing ? 1 : 0), ...cleanupFallbackModels].filter(id => id.startsWith('local/')).length;

  /** What to go back to when someone returns to the service they had before this computer. */
  function rememberOnline() {
    if (phone.on || !speechInCloud || !speechProvider) return;
    wantedLevel();
    memory.online = { main: speechProvider, speech: transcriptionFallbackModels.filter(id => id !== comparedOnly), cleanup: [cleanupDefaultModel, ...cleanupFallbackModels] };
  }

  /** Exact models that were picked before they were here, and are here now. */
  function usePicked(preset: Preset, cleanupWas: boolean) {
    const models = preset.target!.requiredLocalModels;
    const first = fresh;
    memory.level = memory.landed = null;
    rememberSelection(models.map(model => pickedText(model.task, `local/${model.id}`)).join(' '));
    sayWhatElse('local', () => {
      setChoice(presetChoice(preset, choiceNow(), { cleanupWas }));
      if (first) skipCleanup();
      persistAll().catch((err) => console.error('persist picked model failed', err));
    });
    if (first && !cleanupEnabled && undo) undo.label += CLEANUP_LATER;
  }
  const CLEANUP_LATER = ' Cleanup is off until you choose something for it.';
  /** Someone who only chose what does speech never asked for the built-in cleanup service, so nothing complains that it has no key. */
  function skipCleanup() {
    if (!runnable('cleanup', [cleanupDefaultModel, ...cleanupFallbackModels]).length) cleanupEnabled = false;
  }

  function applyPreset(preset: Preset) {
    if (modelConflict || !preset.target) return;
    // The offline backup goes with any cloud service, so it keeps downloading. A size for this device replaces it.
    if (!offlinePending || preset.offline) presetDownload.clear();
    const missing = preset.target.requiredLocalModels.filter(model => !isInstalled(model));
    if (!missing.length) return activatePreset(preset);
    if (preset.id.startsWith('local-')) rememberOnline();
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

  /** Two sizes can share a model, so deleting one of them must not take the model the other one is using. */
  const localInUse = (model: RequiredLocalModel) => (model.task === 'transcription' ? transcriptionDefaultModel : cleanupDefaultModel) === `local/${model.id}`;
  /** While this computer does everything there is no offline backup to lose. */
  const localAsBackup = (model: RequiredLocalModel) => speechInCloud && taskFallbacks(model.task).includes(`local/${model.id}`);

  async function deletePresetModels(preset: Preset) {
    const gone = (preset.target?.requiredLocalModels ?? []).filter(model => installedLocal[model.task]?.includes(model.id) && !localInUse(model));
    const wasOffline = offlineReady;
    await Promise.all(gone.map(model => (model.task === 'transcription' ? handleDeleteTranscriptionModel(model.id) : handleDeleteCleanupModel(model.id))
      .catch((err) => console.error('delete preset model failed', err))));
    if (!phone.on && !gone.some(isInstalled)) notice = `The ${preset.name} files are deleted.${wasOffline && !offlineReady ? ' Dictation no longer works offline.' : ''}`;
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
    if (!changingLevel) before = { had: {}, automatic: false };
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
    if (!offlinePending && comingFor(type)) presetDownload.clear();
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

  function addCustomModelForTask(type: TaskType, draft: string, use = selectModel) {
    const raw = draft.trim();
    if (!raw) return;
    const parsed = splitModelId(raw) ?? {
      provider: splitModelId(taskDefault(type))?.provider ?? 'groq',
      model: raw,
    };
    if (!parsed.model) return;
    ensureModelsContainSelection(type, parsed.provider, parsed.model);
    use(type, modelId(parsed.provider, parsed.model));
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
  const ready = $derived(hydrated && dictationHealth.checked);

  /** Services nobody has touched stay behind "More services", so the first look is short. */
  const FIRST_LOOK: ProviderId[] = ['groq', 'google', 'openai'];
  /** On the desktop the others come after these, so showing them pushes nothing apart. */
  const order = $derived(phone.on ? PROVIDER_ORDER : [...PROVIDER_ORDER].sort((a, b) => Number(FIRST_LOOK.includes(b)) - Number(FIRST_LOOK.includes(a))));
  const services = $derived<Service[]>([
    ...order.map(id => BUILTIN_PROVIDERS.find(entry => entry.id === id)!).map(builtin => ({
      id: builtin.id, name: builtin.label, builtin, connected: apiKeyStatus[builtin.id] === true,
      cost: PROVIDER_FACTS[builtin.id].cost, voice: builtin.id === 'google' ? 'Goes to Google' : `Goes to ${builtin.label}`,
    })),
    ...customProviderStore.providers.map(custom => ({
      id: custom.id, name: custom.name, custom, connected: !custom.requires_key || apiKeyStatus[custom.id] === true,
      cost: isLoopback(custom.base_url) ? 'Depends on the app' : 'Billed by them',
      voice: `Goes to ${displayHost(custom.base_url)}`,
    })),
  ]);

  let showAll = $state(false);
  const isListed = (service: Service) => service.connected || !!service.custom || FIRST_LOOK.includes(service.id) || openRow === service.id || usageLevel(useOf(service.id)) !== 'idle';
  const shownServices = $derived(services.filter(service => showAll || isListed(service)));
  /** The button goes away, so the keyboard goes to the first service it brought. */
  function showMore() {
    const known = shownServices.map(service => service.id);
    showAll = true;
    const first = shownServices.find(service => !known.includes(service.id));
    if (first && !phone.on) focusRow(first.id);
  }
  const hiddenCount = $derived(services.length - shownServices.length);
  const canFold = $derived(showAll && !phone.on && services.some(service => !isListed(service)));

  /** The last check, with what is chosen on this page now. A check follows a save, so on its own it still names what was just fixed. */
  const chosenInput = $derived(dictationHealth.input && {
    ...dictationHealth.input,
    keys: apiKeyStatus, customProviders: customProviderStore.providers,
    transcriptionModel: transcriptionDefaultModel, transcriptionFallbacks: transcriptionFallbackModels, dualTranscriptionEnabled,
    cleanupModel: cleanupDefaultModel, cleanupFallbacks: cleanupFallbackModels, cleanupEnabled,
    speechModels: localSttStore.models, cleanupModels: localLlmStore.models, cleanupEngineInstalled: localLlmStore.runtime?.installed ?? false,
  });

  /** Cleanup is on, but Style is set to leave the words alone everywhere, so no model is asked and no text is sent. */
  const styleSkips = $derived(!phone.on && cleanupEnabled && !!chosenInput && !cleanupMayBeUsed(chosenInput));
  /** The same setting, but two speech models are compared, and cleanup is what makes one text of both. */
  const onlyMerges = $derived(!phone.on && cleanupEnabled && !styleSkips && !!chosenInput && !cleanupMayBeUsed({ ...chosenInput, dualTranscriptionEnabled: false }));
  const cleanupUsed = $derived(cleanupEnabled && !styleSkips);

  const usage = $derived({
    transcription_default_model: transcriptionDefaultModel,
    transcription_fallback_models: transcriptionFallbackModels,
    cleanup_default_model: cleanupDefaultModel,
    cleanup_fallback_models: cleanupFallbackModels,
    cleanup_enabled: cleanupUsed,
    dual_transcription_enabled: dualTranscriptionEnabled,
    model_selection_mode: modelSelectionMode,
  });
  const useOf = (id: string): ProviderUse => providerUse(id, usage);
  const problems = $derived(phone.on ? currentProblems() : currentProblems(chosenInput));
  const blocked = $derived(problems.some((problem) => problem.level === 'blocked'));

  function badgeFor(service: Pick<Service, 'id' | 'connected' | 'custom'>): Badge | null {
    const use = useOf(service.id);
    const problem = problems.find(entry => entry.provider === service.id);
    // On the desktop the box above says it, and this row offers the fix.
    if (usageLevel(use) !== 'idle' && !service.connected) return phone.on ? { tone: 'bad', text: 'Not connected' } : null;
    if (problem?.fix?.kind === 'connect' || turnedDown.includes(service.id)) return { tone: phone.on || blocked ? 'bad' : 'warn', text: 'Key not accepted' };
    if (problem && service.id !== 'local') return { tone: 'warn', text: 'Having problems' };
    const [forSpeech, forCleanup] = [speechStandIn === service.id, cleanupStandIn === service.id];
    if (forSpeech) return { tone: 'ok', text: forCleanup || use.cleanup === 'main' || !cleanupUsed ? 'In use for now' : 'Does speech for now' };
    if (forCleanup && use.transcription !== 'main') return { tone: 'ok', text: 'Does cleanup for now' };
    if (use.transcription === 'main' && (forCleanup || use.cleanup === 'main' || !cleanupUsed)) return { tone: 'ok', text: 'In use' };
    if (use.transcription === 'main') return { tone: 'ok', text: 'Does speech' };
    if (use.cleanup === 'main') return { tone: 'ok', text: 'Does cleanup' };
    if (usageLevel(use) === 'backup') return { tone: 'plain', text: 'Backup' };
    return null;
  }

  let openRow = $state<string | null>(null);
  let listEl = $state<HTMLElement | null>(null);
  /** The row whose key field takes the keyboard, because someone pressed Connect or Replace key. */
  let typingKeyFor = $state<string | null>(null);
  /** The service whose key is being typed in the box at the top. Its row and the box do not both ask for it. */
  let keyInBox = $state<string | null>(null);
  $effect(() => {
    if (phone.on || !keyInBox || untrack(() => openRow) !== keyInBox) return;
    if (untrack(() => services.find(service => service.id === keyInBox)?.connected)) replacingKey = false;
    else openRow = null;
  });
  const leaveBox = (id: string) => { if (!phone.on && keyInBox === id) keyInBox = null; };
  const toggleRow = (id: string) => { if (!services.find(service => service.id === id)?.connected) leaveBox(id); openRow = openRow === id ? null : id; replacingKey = false; typingKeyFor = null; };
  const connectRow = (id: string) => { toggleRow(id); typingKeyFor = id; };
  const replaceKey = (id: string) => { leaveBox(id); openRow = id; replacingKey = true; typingKeyFor = id; };

  /** A double-click is one press. The first click often brings another button under the pointer, such as Cancel after Download, and the second one is not meant for that. */
  function onePress(event: MouseEvent) {
    const button = event.target instanceof Element ? event.target.closest('button, [role="button"]') : null;
    if (phone.on || event.detail < 2 || !button || button.matches('[role="switch"], [role="radio"]')) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  }

  /** Escape leaves Settings, but not while a key that was pasted waits to be saved. Many services show it only once. */
  function keepKey(event: KeyboardEvent) {
    if (phone.on || event.key !== 'Escape' || event.defaultPrevented || overlayOpen()) return;
    if ([...document.querySelectorAll<HTMLInputElement>('.models-body .key-field input')].some(field => field.value)) event.preventDefault();
  }

  let foundTimer: ReturnType<typeof setTimeout> | undefined;
  onDestroy(() => clearTimeout(foundTimer));
  /** The list lights up like a setting that a search opened. On a tall window nothing scrolls, so nothing else would show where the button led. */
  function showChoices(point = !phone.on) {
    listEl?.scrollIntoView({ block: 'start', behavior: reducedMotionEnabled() ? 'auto' : 'smooth' });
    listEl?.querySelector<HTMLElement>('.hit')?.focus({ preventScroll: true });
    if (!point || !listEl) return;
    clearTimeout(foundTimer);
    listEl.classList.remove('settings-search-hit');
    void listEl.offsetWidth;
    listEl.classList.add('settings-search-hit');
    foundTimer = setTimeout(() => listEl?.classList.remove('settings-search-hit'), 2600);
  }

  /** The phone keeps the backup order with the models, under More options. */
  function changeOrder() {
    if (!advancedModelUi) void handleAdvancedModelUi(true);
  }

  let handledNavigation = serviceNavigation.nonce;
  if (serviceNavigation.id) openRow = serviceNavigation.id;
  $effect(() => {
    if (serviceNavigation.nonce === handledNavigation) return;
    handledNavigation = serviceNavigation.nonce;
    if (serviceNavigation.id) openRow = serviceNavigation.id;
    showChoices(!phone.on && !serviceNavigation.id);
  });

  /** Leaves cleanup off for someone who turned it off, and skips downloading a model it would not use. */
  function respectCleanup(preset: Preset, tidy = cleanupEnabled): Preset {
    if (tidy || !preset.target?.cleanupEnabled) return preset;
    return { ...preset, target: {
      ...preset.target, cleanupEnabled: false,
      requiredLocalModels: preset.target.requiredLocalModels.filter(model => model.task !== 'cleanup'),
    } };
  }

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
  /** On the desktop each note has to fit on the one line under the label. */
  const SPEED_NOTE = {
    fastest: 'Lighter models, quicker answers.',
    balanced: 'Stronger speech, quick cleanup.',
    accurate: 'Slower. Each dictation counts twice.',
    single: 'The strongest models.',
    speechOnly: 'A stronger speech model.',
    same: 'Same as Balanced without cleanup.',
    custom: 'You picked these models yourself.',
    choose: 'Change a model above.',
  };

  function cloudPresets(prefer?: ProviderId, among: (id: string) => boolean = () => true, tidy = cleanupEnabled): Preset[] {
    const status = Object.fromEntries(Object.entries(apiKeyStatus).map(([id, connected]) => [id, connected && among(id)])) as typeof apiKeyStatus;
    return buildPresets(status, hardware, localModelsSupported, { ...presetOptions, customProviders: presetOptions.customProviders.filter(custom => among(custom.id)), preferProvider: prefer })
      .filter(preset => !preset.offline && preset.target && (!prefer || splitModelId(preset.target.transcriptionDefaultModel)?.provider === prefer))
      .map(preset => respectCleanup(preset, tidy));
  }
  const providersOf = (ids: string[]) => new Set<string | undefined>(ids.map(id => splitModelId(id)?.provider));
  /**
   * The speeds of one service together with the services someone already uses. One that is only connected joins when they
   * press Use, and one that only does cleanup is never compared for speech. Without cleanup nothing is compared, because
   * cleanup is what makes one text of two.
   */
  function speedPresets(prefer: ProviderId, tidy = cleanupEnabled): Preset[] {
    const speech = providersOf([transcriptionDefaultModel, ...transcriptionFallbackModels]).add(prefer);
    const cleanup = providersOf([cleanupDefaultModel, ...cleanupFallbackModels]);
    return cloudPresets(prefer, id => speech.has(id) || cleanup.has(id), tidy).map(preset => {
      const target = preset.target!;
      const transcriptionFallbacks = target.transcriptionFallbacks.filter(id => speech.has(splitModelId(id)?.provider));
      return { ...preset, target: { ...target, transcriptionFallbacks, dualTranscription: tidy && target.dualTranscription && transcriptionFallbacks.length > 0 } };
    });
  }
  const localSizes = $derived(buildPresets({ ...apiKeyStatus }, hardware, localModelsSupported, { ...presetOptions, localOnly: true }).filter(preset => preset.offline));
  /** Without cleanup two sizes can be the same speech model, and then the desktop shows it once. */
  const localPresets = $derived.by(() => {
    const files = (preset: Preset) => preset.target!.requiredLocalModels.map(model => model.id).join();
    const sizes = localSizes.map(preset => respectCleanup(preset));
    return phone.on || cleanupEnabled ? sizes : sizes.filter((preset, index) => sizes.findIndex(other => files(other) === files(preset)) === index);
  });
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
  /** Something is here or connected that could tidy the text, whatever is chosen now. */
  const cleanupAble = $derived([cleanupDefaultModel, ...cleanupFallbackModels, ...installedLocal.cleanup.map(id => `local/${id}`)].some(id => runnable('cleanup', [id]).length)
    || services.some(service => service.connected && (service.builtin?.cleanup ?? service.custom?.supports_cleanup)));
  const cleanupChain = $derived(cleanupEnabled ? runnable('cleanup', [cleanupDefaultModel, ...cleanupFallbackModels]) : []);
  const firstCleanup = $derived(cleanupEnabled ? cleanupChain[0] ?? cleanupDefaultModel : null);
  /** Services that turned the key down. They look connected, but every dictation goes past them. */
  const turnedDown = $derived<(string | null)[]>([...problems.filter(problem => problem.fix?.kind === 'connect').map(problem => problem.provider), ...(phone.on ? [] : dictationHealth.refused)]
    .filter(id => services.some(service => service.id === id && service.connected)));
  /** The service that does a step while the chosen one cannot. The phone does not tell these two apart. */
  function standIn(chain: string[], main: string): string | null {
    const chosen = splitModelId(main)?.provider ?? null;
    if (phone.on || !chain.length || (chain.includes(main) && !turnedDown.includes(chosen))) return null;
    return chain.map(id => splitModelId(id)?.provider).find(id => !!id && id !== chosen && !turnedDown.includes(id)) ?? null;
  }
  const speechStandIn = $derived(standIn(speechChain, transcriptionDefaultModel));
  const cleanupStandIn = $derived(cleanupUsed ? standIn(cleanupChain, cleanupDefaultModel) : null);
  /** A model that is still to come is not in use yet, and the box above says what is missing. */
  const localRuns = $derived(phone.on || [...speechChain, ...cleanupChain].some(id => id.startsWith('local/')));
  const localIsMain = $derived(usageLevel(useOf('local')) === 'main');
  const localComing = $derived(!!pendingPreset || localSttStore.models.some(model => model.is_downloading) || localLlmStore.models.some(model => model.is_downloading));
  const localBadge = $derived<Badge | null>(phone.on || (localIsMain ? localRuns : !localComing) ? badgeFor({ id: 'local', connected: true })
    : localComing ? { tone: 'plain', text: 'Downloading' } : null);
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

  /** On the desktop a speed changes the models, and the services stay who they are. */
  const atSpeed = (provider: ProviderId, preset: Preset, from: ActiveConfig = activeConfig, ready = speedPresets(provider)) => keepServices(preset, from, ready);
  const asConfig = ({ target }: Preset): ActiveConfig => ({ ...target!, cleanupDefaultModel: target!.cleanupDefaultModel ?? '' });

  /** Only levels that differ, so a choice never shows up as another one with the same models. */
  function levelsFor(provider: ProviderId) {
    // Turning cleanup off or on must not take a speed out of the row, so on the desktop they are told apart as if it is on.
    const presets = phone.on ? cloudPresets(provider) : speedPresets(provider, true);
    const offered = (phone.on ? distinctPresets(presets) : presets.filter(preset => matchSpeed(presets, asConfig(atSpeed(provider, preset, activeConfig, presets))) === preset.id)).map(preset => preset.id);
    return levelOptions.filter(option => offered.includes(`cloud-${option.value}`));
  }

  function levelOf(provider: ProviderId, config: ActiveConfig = activeConfig): Level | null {
    const offered = levelsFor(provider).map(option => option.value);
    if (phone.on) {
      const match = matchActivePreset(cloudPresets(provider), config) ?? matchActivePreset(cloudPresets(), config);
      return offered.find(level => match === `cloud-${level}`) ?? null;
    }
    // Each step shows its own backups, so changing one does not make the speed a different one.
    const fits = speedPresets(provider, config.cleanupEnabled).filter(preset => matchSpeed([preset], config)).map(preset => preset.id);
    const levels = offered.filter(level => fits.includes(`cloud-${level}`));
    // Without cleanup two speeds can use the same speech model. Then it is the one someone chose.
    const chosen = config.cleanupEnabled ? null : memory.level ?? (modelSelectionMode === 'quality' ? 'accurate' : null);
    return chosen && levels.includes(chosen) ? chosen : levels[0] ?? null;
  }

  /** With cleanup off only the speech model is left to tell two speeds apart. */
  function speechOnlyNote(provider: ProviderId, level: Level): keyof typeof SPEED_NOTE {
    const speech = (of: Level) => speedPresets(provider).find(preset => preset.id === `cloud-${of}`)?.target?.transcriptionDefaultModel;
    return level === 'accurate' ? (speech('balanced') === speech('accurate') ? 'same' : 'single') : 'speechOnly';
  }

  /** The service that turns speech into text, when it offers more than one speed. */
  const levelService = $derived(services.find(service => service.id === speechProvider && service.connected && levelsFor(service.id).length > 1) ?? null);
  /** How long a model took lately on this device, once it has been used enough to say. */
  const usualWait = (type: TaskType, id: string) => performance.find(entry => entry.task === type && entry.id === id && entry.samples >= 3)?.latency_ms ?? null;

  let undo = $state<{ label: string; selection: ModelChoice } | null>(null);
  let undoIsNew = false;
  function rememberSelection(label: string) {
    if (!phone.on) notice = '';
    undo = { label, selection: choiceNow() };
    undoIsNew = true;
  }
  function undoSelection() {
    if (!undo) return;
    memory.level = memory.landed = null;
    setChoice(undo.selection);
    if (!offlinePending) presetDownload.clear();
    persistAll().catch((err) => console.error('undo model choice failed', err));
  }

  const levelMessage = (service: Service, level: Level) => `${phone.on ? `${service.name} is now set` : 'Set'} to ${levelOptions.find(option => option.value === level)?.label}.`;
  /** The speed someone wants, which the service they are on now may not have. */
  function wantedLevel(): Level | null {
    const now = speechProvider ? levelOf(speechProvider) : null;
    if (now && now !== memory.landed) memory.level = now;
    return memory.level;
  }

  /** Makes one service do everything it can. On the desktop what it takes over from stays as a backup, and on the phone every connected service does. */
  function useService(service: Service, level?: Level, first = fresh) {
    if (modelConflict) return;
    const custom = service.custom;
    if (custom && !custom.supports_transcription) {
      if (!cleanupEnabled || !custom.cleanup_models[0]) return;
      rememberSelection(`${service.name} now does cleanup.`);
      selectModel('cleanup', modelId(service.id, custom.cleanup_models[0]));
      return;
    }
    if (!phone.on) return goTo(service, first);
    const presets = cloudPresets(service.id);
    const preset = presets.find(entry => entry.id === `cloud-${level ?? 'balanced'}`) ?? presets[0];
    if (!preset) return;
    rememberSelection(service.id === speechProvider ? levelMessage(service, level ?? 'balanced') : `Switched to ${service.name}.`);
    pickFastest = false;
    applyPreset(preset);
  }

  /** Trying a service and going back to the one before it brings back exactly what was there. The one that was tried does not stay as a backup. */
  function goTo(service: Service, first: boolean) {
    const before = choiceNow();
    const left = JSON.stringify(before) === memory.trail.now ? $state.snapshot(memory.trail.left) as ModelChoice[] : [];
    const at = service.id === speechProvider ? -1 : left.map(choice => splitModelId(choice.transcriptionDefaultModel)?.provider).lastIndexOf(service.id);
    if (at < 0) {
      switchTo(service, first);
      memory.trail = { left: first ? [] : [...left, before], now: JSON.stringify(choiceNow()) };
      return;
    }
    memory.level = memory.landed = null;
    rememberSelection(`Back to ${service.name}, with everything as it was.`);
    sayWhatElse(service.id, () => {
      setChoice(left[at]);
      persistAll().catch((err) => console.error('go back to a service failed', err));
    });
    memory.trail = { left: left.slice(0, at), now: JSON.stringify(choiceNow()) };
  }

  function switchTo(service: Service, first: boolean) {
    const presets = speedPresets(service.id);
    const both = usageLevel(useOf(service.id)) === 'main';
    const want = wantedLevel();
    const own = presets.filter(({ target }) => !target!.dualTranscription || splitModelId(target!.transcriptionFallbacks[0])?.provider === service.id);
    const preset = own.find(entry => entry.id === `cloud-${want ?? 'balanced'}`) ?? own.find(entry => entry.id === 'cloud-balanced') ?? presets[0];
    if (!preset?.target) return;
    let target = preset.target;
    // Nothing in use can do cleanup for it, so another service that is connected does.
    const other = target.cleanupEnabled ? null : cloudPresets(service.id).find(entry => entry.id === preset.id)?.target;
    if (other?.cleanupEnabled) target = { ...target, cleanupEnabled: true, cleanupDefaultModel: other.cleanupDefaultModel };
    const tidies = splitModelId(target.cleanupDefaultModel ?? '')?.provider === service.id;
    // A model that was only there to be compared with, and a service that turned its key down, are no use as a backup.
    const works = (id: string) => id !== comparedOnly && !turnedDown.includes(splitModelId(id)?.provider ?? null);
    // Back from this computer to the service that was there before it, everything that stood behind that service stands there again.
    const had = speechProvider === 'local' && memory.online?.main === service.id ? memory.online : null;
    const rejoin = (before: string[] | undefined, chain: string[]) => [...(before ?? []), ...chain.filter(id => isCloudModel(id) || !before?.some(entry => !isCloudModel(entry)))];
    const tidied = cleanupUsed ? cleaners : [];
    rememberSelection(first ? `Dictation now uses ${service.name}.` : both ? `${service.name} now does both steps.` : tidies || !cleanupUsed ? `Switched to ${service.name}.` : `${service.name} now does speech.`);
    pickFastest = false;
    sayWhatElse(service.id, () => applyPreset(atSpeed(service.id, { ...preset, target }, {
      ...activeConfig, dualTranscription: false,
      transcriptionFallbacks: runnable('transcription', rejoin(had?.speech, speechChain)).filter(works),
      cleanupDefaultModel: tidies ? target.cleanupDefaultModel! : cleanupDefaultModel,
      cleanupFallbacks: runnable('cleanup', rejoin(had?.cleanup, tidies ? [cleanupDefaultModel, ...cleanupFallbackModels] : cleanupFallbackModels)).filter(works),
    })));
    const level = levelOf(service.id);
    memory.landed = level;
    if (!undo) return;
    if (first) {
      // There was nothing before this to go back to.
      notice = `${undo.label}${cleanupEnabled ? '' : CLEANUP_LATER}`;
      undo = null;
      return;
    }
    // The one it took speech over from can still have the other step.
    const still = tidies || !cleanupUsed ? [] : cleaners.filter(id => tidied.includes(id));
    if (still.length) undo.label += ` ${join(still, 'and')} still ${still.length > 1 ? 'do' : 'does'} cleanup${still.length === 1 && speechChain.slice(1).some(id => splitModelId(id)?.provider === still[0]) ? ', and is the backup for speech' : ''}.`;
    if (!level || level === want || levelsFor(service.id).length < 2) return;
    const second = want === 'accurate' ? presets.find(entry => entry.id === 'cloud-accurate' && entry.target!.dualTranscription)?.target?.transcriptionFallbacks[0] : null;
    undo.label += ` It is set to ${levelOptions.find(option => option.value === level)?.label}${second ? `, because Quality would compare it with ${doerName(splitModelId(second)!.provider)}` : want === 'accurate' ? ', because Quality needs a second speech model' : ''}.`;
  }

  /** An exact model from the list. */
  function pickModel(type: TaskType, id: string) {
    const parsed = splitModelId(id);
    if (!parsed) return;
    const file = parsed.provider === 'local' ? (type === 'transcription' ? localSttStore : localLlmStore).models.find(model => model.id === parsed.model) : null;
    if (file && !isInstalled({ task: type, id: file.id, sizeMb: file.size_mb })) return fetchPicked(type, { task: type, id: file.id, sizeMb: file.size_mb });
    const first = fresh && type === 'transcription';
    const news = orderNews(type);
    const before = starts(type);
    memory.level = memory.landed = null;
    rememberSelection(pickedText(type, id));
    sayWhatElse(parsed.provider, () => {
      if (first) skipCleanup();
      if (type === 'cleanup') cleanupEnabled = true;
      selectModel(type, id);
    });
    if (first && !cleanupEnabled && undo) undo.label += CLEANUP_LATER;
    if (!undo) return;
    const left = before.filter(id => !providersOf(type === 'transcription' ? speechChain : cleanupChain).has(id));
    if (!first && left.length) undo.label += ` ${left.map(doerName).join(' and ')} ${left.length > 1 ? 'are' : 'is'} no longer used for ${stepName(type).toLowerCase()}.`;
    undo.label = `${undo.label} ${news()}`.trimEnd();
  }

  const stepName = (type: TaskType) => (type === 'transcription' ? 'Speech' : 'Cleanup');
  function pickedText(type: TaskType, id: string): string {
    const { provider, model } = splitModelId(id)!;
    if (type === 'cleanup' && !phone.on && chosenInput && !cleanupMayBeUsed({ ...chosenInput, cleanupEnabled: true })) {
      return `Cleanup is set to ${modelDisplayLabel(provider, model)}, but it is off in Style, so nothing changes yet.`;
    }
    return `${type === 'cleanup' && !cleanupEnabled ? 'Cleanup is on and uses' : `${stepName(type)} now uses`} ${modelDisplayLabel(provider, model)}${provider === 'local' ? ` on ${THIS_DEVICE}` : ` from ${doerName(provider)}`}.`;
  }

  /** The step goes on as it is until the file is here. A model that is still coming for the other step is used together with it. */
  function fetchPicked(type: TaskType, file: RequiredLocalModel) {
    const waiting = pendingPreset?.id === PICKED ? pendingPreset.target! : null;
    const files = [...(waiting?.requiredLocalModels.filter(model => model.task !== type) ?? []), file];
    const idFor = (task: TaskType) => { const model = files.find(entry => entry.task === task); return model ? `local/${model.id}` : null; };
    undo = null;
    notice = comingNotice = `${modelDisplayLabel('local', file.id)} is downloading. ${stepName(type)} uses it as soon as it is here.`;
    applyPreset({ id: PICKED, kind: 'preset', name: modelDisplayLabel('local', file.id), tagline: '', position: 0, offline: false, target: {
      ...activeConfig, transcriptionDefaultModel: idFor('transcription') ?? transcriptionDefaultModel, cleanupDefaultModel: idFor('cleanup') ?? cleanupDefaultModel, requiredLocalModels: files,
    } });
  }
  /** What a step is waiting for, to show in its row. */
  function nextFor(type: TaskType) {
    const file = pendingPreset?.id === PICKED ? pendingPreset.target!.requiredLocalModels.find(model => model.task === type) : null;
    return file ? { name: modelDisplayLabel('local', file.id), progress: (type === 'transcription' ? localSttStore : localLlmStore).downloadProgress[file.id]?.progress ?? null } : null;
  }

  /** One press can also send the voice somewhere new or make another service a backup. The message names what was not asked for, and returns whether there was any. */
  function sayWhatElse(asked: ProviderId | null, change: () => void): boolean {
    const now = () => ({
      hears: speechChain.length ? speechStarters : [], tidies: cleanupUsed ? cleaners : [], merges: onlyMerges,
      waits: [...away(speechChain).filter(id => !speechStarters.includes(id)), ...away(cleanupUsed ? cleanupChain : []).filter(id => !cleaners.includes(id))],
    });
    const was = now();
    const waited = !!pendingPreset && !offlinePending;
    const known = providersOf([...speechChain, ...(cleanupUsed ? cleanupChain : [])]);
    change();
    const is = now();
    const stays = (ids: ProviderId[]) => ids.length > 0 && ids.every(runsHere);
    const added = (ids: ProviderId[], had: ProviderId[]) => ids.filter(id => !runsHere(id) && id !== asked && !had.includes(id));
    const heard = added(is.hears, was.hears);
    const tidies = added(is.tidies, was.tidies);
    const waits = [...new Set(added(is.waits, was.waits))].filter(id => !is.hears.includes(id) && !is.tidies.includes(id));
    const news = [
      stays(was.hears) && !stays(is.hears) ? 'Your voice now goes online.' : '',
      heard.length ? `${join(heard, 'and')} now ${heard.length > 1 ? 'hear' : 'hears'} your voice${known.has(heard[0]) || is.hears.length > 1 ? ' too' : ''}.` : '',
      is.merges && !was.merges ? `Cleanup is off in Style, but merging what two models heard needs it, so the text goes to ${join(is.tidies, 'or')}.`
        : tidies.length ? `${join(tidies, 'and')} now ${tidies.length > 1 ? 'do' : 'does'} cleanup.`
        : stays(was.tidies) && is.tidies.length && !stays(is.tidies) && !stays(was.hears) ? 'The text now goes online too.' : '',
      waits.length ? `${join(waits, 'and')} ${waits.length > 1 ? 'are now backups' : 'is now a backup'}.` : '',
      waited && !pendingPreset ? 'The download goes on, to use later.' : '',
    ].filter(Boolean);
    if (undo && news.length) undo.label = [undo.label, ...news].join(' ');
    return news.length > 0;
  }

  const starts = (type: TaskType) => (type === 'transcription' ? speechStarters : cleanupUsed ? cleaners : []);
  /** An automatic order is one setting for both steps, so changing one step by hand also settles who starts the other. Call the answer after the change. */
  function orderNews(changed: TaskType | null): () => string {
    if (!automatic) return () => '';
    const others = (['transcription', 'cleanup'] as const).filter(type => type !== changed && starts(type).length > 1);
    return () => automatic ? '' : ['Verenu no longer picks the fastest service.', ...others.filter(type => starts(type).length === 1).map(type => `${stepName(type)} now starts with ${doerName(starts(type)[0])}.`)].join(' ');
  }

  /** The message about the order stays through the next changes to the lists, and its Undo still goes back to before the first one. */
  let orderUndo: typeof undo = null;
  function byHand<Args extends unknown[]>(change: (type: TaskType, ...args: Args) => void) {
    return (type: TaskType, ...args: Args) => {
      const news = orderNews(type);
      if (undo !== orderUndo) orderUndo = null;
      const kept = automatic ? null : orderUndo;
      const worksOffline = offlineReady;
      if (automatic) rememberSelection('');
      change(type, ...args);
      const label = news();
      if (label && undo) { undo.label = label; orderUndo = undo; } else undo = kept;
      // The switch for it is behind the list.
      if (worksOffline && !offlineReady) notice = 'Dictation no longer works offline.';
    };
  }

  /** The row itself only gets or loses a badge, so the message says for which step. */
  function changeBackup(service: Service, on: boolean) {
    const news = orderNews(null);
    rememberSelection('');
    const mine = undo!;
    if (on) addBackup(service);
    else removeBackup(service.id);
    const steps = (['transcription', 'cleanup'] as const).filter(type => taskFallbacks(type).some(id => splitModelId(id)?.provider === service.id));
    mine.label = [on ? `${service.name} is now a backup${steps.length === 1 ? ` for ${stepName(steps[0]).toLowerCase()}` : ''}.` : `${service.name} is no longer a backup.`, news()].filter(Boolean).join(' ');
    undo = mine;
  }

  function compareTwo(on: boolean) {
    if (phone.on) return handleDualTranscription(on);
    const wasAutomatic = automatic;
    rememberSelection(on ? 'Verenu now compares two speech models.' : 'Verenu no longer compares two speech models.');
    sayWhatElse(null, () => handleDualTranscription(on));
    if (wasAutomatic && undo) undo.label += ' It no longer picks the fastest service.';
  }

  function setCleanup(on: boolean) {
    const service = services.find(entry => entry.id === speechProvider);
    const level = service ? levelOf(service.id) : null;
    const compared = dualTranscriptionEnabled;
    rememberSelection('');
    // The model it was set to may never have been something they chose, so one that works goes before one that cannot.
    if (on && !phone.on && !runnable('cleanup', [cleanupDefaultModel, ...cleanupFallbackModels]).length) {
      const here = installedLocal.cleanup.map(id => `local/${id}`).find(id => runnable('cleanup', [id]).length);
      const online = cloudPresets(undefined, () => true, true)[0]?.target?.cleanupDefaultModel;
      cleanupDefaultModel = (speechInCloud ? online ?? here : here ?? online) ?? cleanupDefaultModel;
    }
    cleanupEnabled = on;
    // Quality compares two speech models, and only cleanup can make one text of them. Until it is on again there is nothing to compare for.
    const same = service && level === 'accurate' ? speedPresets(service.id).find(preset => preset.id === 'cloud-accurate') : null;
    if (same) setChoice({ ...presetChoice(atSpeed(service!.id, same), choiceNow()), mode: modelSelectionMode });
    else if (!on) dualTranscriptionEnabled = false;
    persistAll().catch((err) => console.error('switch cleanup failed', err));
    if (!undo) return;
    const doer = splitModelId(cleanupDefaultModel)?.provider ?? 'groq';
    undo.label = [
      !on ? 'Cleanup is off. Your words are typed as you said them.'
        : styleSkips ? 'Cleanup is on here, but it is off in Style, so nothing changes yet.'
        : !cleanupChain.length ? `Cleanup is on, but ${doer === 'local' ? 'its model is not downloaded' : `${doerName(doer)} is not connected`}.`
        : `Cleanup is on. ${cleanupRoute.text}`,
      compared && !dualTranscriptionEnabled ? 'Verenu stops comparing two speech models, because cleanup puts them together.'
        : !compared && dualTranscriptionEnabled ? 'Verenu compares two speech models again.' : '',
    ].filter(Boolean).join(' ');
  }

  function chooseLevel(service: Service, level: Level) {
    if (phone.on) return applyLevel(service, level, automatic);
    const from = levelOf(service.id) ?? 'custom';
    choosingCustom = false;
    memory.level = level;
    memory.landed = null;
    if (from === level) return;
    // Trying a speed must not cost anyone the models they had, or the automatic order Quality has to leave out.
    before.had[from] = choiceNow();
    const wasAutomatic = automatic;
    if (automatic) before.automatic = true;
    changingLevel = true;
    const had = before.had[level];
    const more = sayWhatElse(null, () => {
      if (!had || levelOf(service.id, had) !== level) return applyLevel(service, level, before.automatic);
      rememberSelection(levelMessage(service, level));
      setChoice(had);
      persistAll().catch((err) => console.error('persist previous speed failed', err));
    });
    changingLevel = false;
    if (wasAutomatic && !automatic && undo) undo.label += ' Verenu no longer picks the fastest service.';
    // Between two ready-made speeds the control itself is the way back.
    else if (from !== 'custom' && !more) undo = null;
  }

  function applyLevel(service: Service, level: Level, anyService: boolean) {
    // With one speech service, its level must not hand speech to another one.
    const any = anyService && severalServices(speechChain) && level !== 'accurate';
    if (phone.on && !any) return useService(service, level);
    const preset = (phone.on ? cloudPresets() : speedPresets(service.id)).find(entry => entry.id === `cloud-${level}`);
    if (!preset) return;
    if (!phone.on) rememberSelection(levelMessage(service, level));
    pickFastest = any;
    applyPreset(phone.on ? preset : atSpeed(service.id, preset));
  }

  /** What each speed was when someone left it to try another one on this page. Any other change makes it old. */
  let before: { had: Partial<Record<Level | 'custom', ModelChoice>>; automatic: boolean } = { had: {}, automatic: false };
  let changingLevel = false;
  /** Custom is picked, but no model has been changed yet. */
  let choosingCustom = $state(false);

  function chooseCustom() {
    const { custom } = before.had;
    if (!custom) { choosingCustom = true; return; }
    changingLevel = true;
    setChoice(custom);
    persistAll().catch((err) => console.error('persist custom models failed', err));
    changingLevel = false;
  }

  /** Changes only who goes first. The exact models and backups stay as they are. */
  function setPickFastest(on: boolean) {
    const service = services.find(entry => entry.id === speechProvider);
    // It starts with one service, and comparing needs two.
    const compared = !phone.on && on && dualTranscriptionEnabled;
    const tidier = !phone.on && cleanupUsed ? splitModelId(cleanupDefaultModel)?.provider : null;
    rememberSelection(on ? `Verenu now picks the fastest service${compared ? ' and no longer compares two speech models' : ''}.` : `Verenu now starts with ${service?.name ?? 'the first service'}${tidier && tidier !== speechProvider ? ` for speech and ${doerName(tidier)} for cleanup` : ''}.`);
    if (compared) dualTranscriptionEnabled = false;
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
  const doesAlone = (starters: ProviderId[], id: string) => starters.length === 1 && starters[0] === id;
  const hears = (id: string) => useOf(id).transcription === 'main' || speechStandIn === id;
  const tidies = (id: string) => useOf(id).cleanup === 'main' || cleanupStandIn === id;
  function withoutService(service: Service): string {
    const left = (chain: string[]) => chain.some(id => splitModelId(id)?.provider !== service.id);
    const until = 'until you connect it again or choose something else.';
    if (!hears(service.id)) return `Cleanup uses ${service.name} now, so ${left(cleanupChain) ? 'it moves to your backup' : 'your text is not tidied up'} ${until}`;
    if (!left(speechChain)) return `Dictation uses ${service.name} now, so it stops working ${until}`;
    return `Dictation uses ${service.name} now, so it moves to your backup${tidies(service.id) && !left(cleanupChain) ? ', and your text is not tidied up,' : ''} ${until}`;
  }
  const canReorder = $derived(transcriptionFallbackModels.length > 1 || cleanupFallbackModels.length > 1);
  /** Connected and able to do speech, but not used for anything yet. */
  const spareService = $derived(connectedSpeech.find(service => usageLevel(useOf(service.id)) === 'idle'));
  const offlinePreset = $derived(localPresets.find(preset => preset.id === 'local-fastest') ?? localPresets[0]);
  const offlineReady = $derived(transcriptionFallbackModels.some(id => id.startsWith('local/') && installedLocal.transcription.includes(id.slice('local/'.length))));
  const offlinePending = $derived(pendingPreset?.id.startsWith('fallback-') ?? false);
  /** The models that worked offline until that was turned off, when speech can still use them. */
  const offlineBefore = $derived.by(() => {
    if (phone.on || !memory.offline) return null;
    const here = (type: TaskType, ids: string[]) => runnable(type, ids).filter(id => !isCloudModel(id));
    const models = { speech: here('transcription', memory.offline.speech), cleanup: here('cleanup', memory.offline.cleanup) };
    return models.speech.length ? models : null;
  });
  /** Cleanup goes on without internet too: it runs here anyway, or a model for it is or will be on this device. */
  const offlineTidies = $derived(!isCloudModel(cleanupDefaultModel) || (offlineReady && !offlinePending
    ? cleanupChain.some(id => !isCloudModel(id)) : offlineBefore ? offlineBefore.cleanup.length > 0 : !!offlinePreset?.target?.cleanupEnabled));
  const offlineDownloadMb = $derived(offlineBefore ? 0 : (offlinePreset?.target?.requiredLocalModels ?? [])
    .filter(model => !installedLocal[model.task].includes(model.id)).reduce((sum, model) => sum + model.sizeMb, 0));

  /** The largest size that is here and not in use. Someone who downloaded more than one wanted the better one. */
  const readySize = $derived(phone.on ? null : [...localPresets].reverse().find(preset => preset.id !== activeLocalId && preset.target!.requiredLocalModels.length > 0 && preset.target!.requiredLocalModels.every(isInstalled)) ?? null);

  /** Only this computer comes or goes, so an automatic order stays as it is. */
  function setBoth(speech: string[], cleanup: string[]) {
    setTaskFallbacks('transcription', speech.filter(id => id !== transcriptionDefaultModel));
    setTaskFallbacks('cleanup', cleanup.filter(id => id !== cleanupDefaultModel));
    persistAll().catch((err) => console.error('persist offline backup failed', err));
  }

  function setOffline(on: boolean) {
    if (!on) {
      if (pendingPreset && offlinePending) cancelPresetDownload(pendingPreset);
      if (phone.on) return removeBackup('local');
      if (offlineReady) memory.offline = { speech: [...transcriptionFallbackModels], cleanup: [...cleanupFallbackModels] };
      return setBoth(transcriptionFallbackModels.filter(isCloudModel), cleanupFallbackModels.filter(isCloudModel));
    }
    if (offlineBefore) {
      // Each goes back to its old place, unless the other backups were changed since.
      const back = (now: string[], old: string[], here: string[]) => now.join() === old.filter(isCloudModel).join()
        ? old.filter(id => isCloudModel(id) || here.includes(id)) : [...now, ...here.filter(id => !now.includes(id))];
      return setBoth(back(transcriptionFallbackModels, memory.offline!.speech, offlineBefore.speech), back(cleanupFallbackModels, memory.offline!.cleanup, offlineBefore.cleanup));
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
  /** Who may do each step first, this device included, and where that sends the voice and the text. */
  const speechStarters = $derived.by<ProviderId[]>(() => {
    const first = splitModelId(firstSpeech)?.provider;
    if (!first) return [];
    const also = alsoHeardBy(first, sharedSpeech);
    return !also.length ? [first] : sharedSpeech.how === 'compared' && runsHere(first) ? [first, ...also] : also;
  });
  const comparing = $derived(dualTranscriptionEnabled && speechChain.length > 1);
  /** Another model of the same service that only hears along, so it was never a backup. */
  const comparedOnly = $derived(comparing && splitModelId(speechChain[1])?.provider === speechProvider ? speechChain[1] : null);
  const refusedBy = (main: string, instead: string | null) => {
    const chosen = splitModelId(main)?.provider;
    if (phone.on || !chosen || !turnedDown.includes(chosen)) return null;
    if (instead) return refusedRoute(chosen, instead as ProviderId);
    // Without anything to do cleanup a dictation still works, as long as something else does speech.
    return main === cleanupDefaultModel && (speechStandIn || !turnedDown.includes(speechProvider)) ? refusedRoute(chosen, null) : null;
  };
  const speechRoute = $derived(refusedBy(transcriptionDefaultModel, speechStandIn) ?? stepRoute('voice', speechStarters, { compared: comparing, awayBackups: away(speechChain.slice(1)), forNow: !speechChain.includes(transcriptionDefaultModel) }));
  const cleanupRoute = $derived(refusedBy(cleanupDefaultModel, cleanupStandIn) ?? stepRoute('text', cleaners, { awayBackups: away(cleanupChain.slice(1)), forNow: !cleanupChain.includes(cleanupDefaultModel), merges: onlyMerges }));

  /** The page hears about a new key just before the service it belongs to takes over. Until it does, nothing is wrong yet. */
  let firstKeyComing = $state(false);
  /** Nothing can run and nothing was chosen, so the page asks where dictation should run instead of naming a missing key. */
  const fresh = $derived(!phone.on && !speechChain.length && (firstKeyComing || !connectedSpeech.length)
    && transcriptionDefaultModel === BUILT_IN.speech);

  /** One service for everything is already marked In use in the list. The card is for when the answer is longer than that. */
  const split = $derived.by(() => {
    const first = splitModelId(firstSpeech)?.provider;
    return !!first && (alsoHeardBy(first, sharedSpeech).length > 0 || cleaners.some(id => id !== first));
  });

  let replacingKey = $state(false);
  let removing = $state<Service | null>(null);
  let notice = $state('');
  let pageError = $state('');
  let comingNotice = '';
  $effect(() => {
    if (pendingPreset || !comingNotice) return;
    if (untrack(() => notice) === comingNotice) notice = '';
    comingNotice = '';
  });
  const statusShown = $derived(split || !!undo || !!notice || !!pageError || problems.length > 0);
  let adding = $state<AddServiceDialog | null>(null);
  let speechStep = $state<StepRow | null>(null);

  /** The desktop says what just happened over the page, so nothing on it moves. */
  const said = $derived(phone.on ? null : pageError ? { text: pageError, error: true } : undo || notice ? { text: [undo?.label, notice].filter(Boolean).join(' '), error: false } : null);
  const NOTICE_MS = 8_000;
  $effect(() => {
    if (!said) return;
    const timer = setTimeout(() => { undo = null; notice = ''; pageError = ''; }, NOTICE_MS);
    return () => clearTimeout(timer);
  });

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
    const first = fresh;
    firstKeyComing = use;
    return (message) => {
      const takesOver = use && order > applied;
      afterKeySaved(service, takesOver, message, first);
      firstKeyComing = false;
      if (takesOver) applied = order;
    };
  }

  function afterKeySaved(service: Service, use: boolean, message: string, first: boolean) {
    replacingKey = false;
    notice = message;
    // The button beside it would undo what came before this.
    if (!phone.on) undo = null;
    if (use) useService(service, undefined, first);
    focusRow(service.id);
  }

  /** The first service that can do speech is used right away, like the ones in the list. */
  let addedFirst = false;
  function afterAdded(id: string, message: string) {
    undo = null;
    notice = message;
    openRow = id;
    const service = connectedSpeech.find(entry => entry.id === id);
    if (addedFirst && service) {
      useService(service, undefined, true);
      notice = `${message} ${notice}`;
    }
    focusRow(id);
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
      if (!phone.on) undo = null;
      notice = service.builtin && !phone.on ? `The key for ${service.name} was removed.` : `${service.name} was removed.`;
    } catch (e) {
      pageError = formatIpcError(e, `Could not remove ${service.name}`);
    }
  }
</script>

{#snippet serviceMark(service: Service, small = false)}
  {@const match = service.custom ? presetForUrl(service.custom.base_url, service.custom.protocol) : null}
  <ProviderTile {small} name={service.name} logo={service.custom ? presetLogoHtml(match?.id) : getProviderLogo(service.id)} plate={service.custom ? 'none' : getProviderPlate(service.id)} color={match?.color} />
{/snippet}

{#snippet doerMark(id: ProviderId)}
  {@const service = services.find(entry => entry.id === id)}
  {#if id === 'local'}<Icon name="laptop" size={18} />{:else if service}{@render serviceMark(service, true)}{:else}<ProviderTile small name={doerName(id)} logo={getProviderLogo(id)} plate={getProviderPlate(id)} />{/if}
{/snippet}

<!-- The desktop shows each step as one row. The phone keeps its two model tiles under More options. -->
{#snippet steps()}
  {@const shared = { ready, fresh, advancedModelUi, mark: doerMark, turnedDown, onSelectModel: pickModel, onAddFallback: byHand(addFallbackModel), onRemoveFallback: byHand(removeFallbackModel), onMoveFallback: byHand(moveFallbackModel), onAddCustomModel: (type: TaskType, id: string) => addCustomModelForTask(type, id, pickModel), onOpenApiKeys: openApiKeysSection }}
  <StepRow
    bind:this={speechStep}
    {...shared}
    coming={comingFor('transcription')}
    type="transcription"
    context={pickerContext('transcription')}
    model={transcriptionDefaultModel}
    backups={transcriptionFallbackModels}
    runs={speechChain}
    starters={speechStarters}
    compared={comparing}
    route={speechRoute}
    next={nextFor('transcription')}
    wait={usualWait('transcription', transcriptionDefaultModel)}
    local={localControls('transcription')}
  />
  <StepRow
    {...shared}
    type="cleanup"
    enabled={cleanupEnabled}
    able={cleanupAble}
    idle={!speechChain.length}
    fresh={fresh && cleanupDefaultModel === BUILT_IN.cleanup}
    coming={comingFor('cleanup') && !!pendingPreset?.target?.cleanupEnabled}
    skipped={styleSkips ? (dictationHealth.input?.cleanupIntensity === 'rules' ? 'rules' : 'off') : null}
    context={pickerContext('cleanup')}
    model={cleanupDefaultModel}
    backups={cleanupFallbackModels}
    runs={cleanupChain}
    starters={cleaners}
    route={cleanupRoute}
    next={nextFor('cleanup')}
    wait={usualWait('cleanup', cleanupDefaultModel)}
    local={localControls('cleanup')}
    onSwitch={setCleanup}
  />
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

<!-- Custom is always there and every note has its room, so trying the speeds moves nothing. -->
{#snippet speedRow(service: Service)}
  {@const current = choosingCustom ? null : levelOf(service.id)}
  {@const note = current === null ? (choosingCustom ? 'choose' : 'custom') : !cleanupEnabled && current !== 'fastest' ? speechOnlyNote(service.id, current) : current === 'accurate' && !comparing ? 'single' : current}
  <div class="speed" data-setting-target="models-active">
    <div>
      <div class="label">Speed or quality</div>
      <div class="speed-notes">
        {#each Object.entries(SPEED_NOTE) as [id, text] (id)}
          <p class="desc" class:shown={id === note} aria-hidden={id !== note}>{text}</p>
        {/each}
      </div>
    </div>
    <Segmented value={current ?? 'custom'} options={[...levelsFor(service.id), { value: 'custom', label: 'Custom' }]} label="Speed or quality" onchange={(next) => (next === 'custom' ? chooseCustom() : chooseLevel(service, next))} />
  </div>
{/snippet}

{#snippet offlineRow()}
  <div class="offline" data-setting-target="models-offline">
    <div>
      <div class="label">Keep working offline</div>
      <div class="desc">{offlinePending && pendingPreset ? `Downloading, ${Math.floor(downloadPercent(pendingPreset))}%. Turn this off to stop it.` : comingFor('transcription') ? (comingFor('cleanup') || !cleanupUsed || !isCloudModel(cleanupDefaultModel) ? 'After this download, dictation works offline anyway.' : 'After this download, speech works offline. Cleanup still needs internet.') : `${offlineTidies || !cleanupUsed ? 'This computer takes over when there is no internet.' : 'This computer does speech when there is no internet, without cleanup.'}${offlineReady || !offlineDownloadMb ? '' : pendingPreset ? ' You can turn it on when the download is done.' : ` ${formatModelSize(offlineDownloadMb).replace(' ', '\u00a0')} download.`}`}</div>
    </div>
    <Toggle checked={offlineReady || offlinePending} disabled={pendingPreset !== null && !offlinePending} label="Keep working offline" onchange={setOffline} />
  </div>
{/snippet}

<svelte:window onclickcapture={onePress} onkeydowncapture={keepKey} />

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

<div class="models-body" class:hydrating={!ready} inert={modelConflict || !hydrated}>
<div class="status" data-testid="dictation-status">
  <!-- On the desktop only once it is known what is wrong. A box that comes and goes while the page appears moves everything under it. -->
  {#if phone.on || ready}<DictationProblems bind:connecting={keyInBox} problems={fresh ? [setupProblem({ downloading: !!pendingPreset, here: true })] : problems} onchoose={showChoices} onconnected={() => (notice = 'Key saved. Try a dictation.')} />{/if}
  {#if phone.on}
    {#if !blocked}<p class="ph-say">{voiceSentence(dictationHealth.input, null, automatic ? 'fastest' : 'manual')}</p>{/if}
    {#if undo && !blocked}<button type="button" class="btn-ghost phone-undo" onclick={undoSelection}><Icon name="undo" size={18} />Undo the change</button>{/if}
    <p class="sr-only" role="status">{undo?.label ?? ''}</p>
    {#if notice || (undo && blocked)}
      <p class="after" role="status" transition:unfold>
        <Icon name="check" size={14} />
        <span>{undo && blocked ? undo.label : ''} {notice}</span>
        {#if undo && blocked}<button type="button" class="ui-link" onclick={undoSelection}>Undo</button>{/if}
      </p>
    {/if}
    {#if pageError}<div class="page-error"><Callout severity="error" compact>{pageError}</Callout></div>{/if}
  {:else}
    <h3 class="settings-subhead" class:first={!problems.length} id="models-running">Your dictation</h3>
    <div class="ui-card running" role="group" aria-labelledby="models-running">
      {@render steps()}
      <!-- Another service can have no choice of speeds, and on this computer nothing needs an offline backup. -->
      {#if levelService}<div transition:unfold={{ duration: ready ? undefined : 0 }}>{@render speedRow(levelService)}</div>{/if}
      {#if speechInCloud && offlinePreset && !fresh}<div transition:unfold={{ duration: ready ? undefined : 0 }}>{@render offlineRow()}</div>{/if}
    </div>
  {/if}
</div>

<h3 class="settings-subhead" class:first={phone.on && !statusShown} id="models-choices">{phone.on ? 'Services' : 'This computer and online services'}</h3>
<ul class="ui-card services" aria-labelledby="models-choices" data-setting-target="models-status" bind:this={listEl}>
  {#if localModelsSupported || localPresets.length}
    <ServiceRow
      name={THIS_DEVICE === 'this phone' ? 'This phone' : 'This computer'}
      cost={phone.on ? 'Free' : 'Works offline · Free'}
      voice="Stays here"
      target="model-presets"
      badge={localBadge}
      open={openRow === 'local'}
      ontoggle={() => toggleRow('local')}
      action={localIsMain && localRuns ? null : readySize && !localIsMain ? { label: 'Use', beside: true, onclick: () => applyPreset(readySize) } : { label: 'Set up', onclick: () => toggleRow('local') }}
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
          inUse={localInUse}
          asBackup={localAsBackup}
          onuse={applyPreset}
          oncancel={cancelPresetDownload}
          ondelete={deletePresetModels}
          ontest={testLocalSpeed}
        />
      {:else}
        <p class="body-text">None of the ready-made sizes supports your spoken language here.{phone.on ? ' You can still choose an exact model under More options.' : ''}</p>
      {/if}
      {#if !phone.on}<p class="body-text exact">Want a certain model? <button type="button" class="ui-link" aria-haspopup="dialog" onclick={(event) => speechStep?.pick(event, 'local')}>Pick the exact speech model</button></p>{/if}
    </ServiceRow>
  {/if}

  {#each shownServices as service (service.id)}
    {@const use = useOf(service.id)}
    {@const level = usageLevel(use)}
    {@const facts = service.builtin ? PROVIDER_FACTS[service.builtin.id] : null}
    {@const doesSpeech = service.builtin?.transcription ?? service.custom?.supports_transcription ?? false}
    {@const doesCleanup = service.builtin?.cleanup ?? service.custom?.supports_cleanup ?? false}
    {@const refused = !phone.on && turnedDown.includes(service.id)}
    <ServiceRow
      name={service.name}
      cost={phone.on ? service.cost : service.custom && isLoopback(service.custom.base_url) ? 'Another app on this computer' : `Online · ${service.cost}`}
      voice={service.voice}
      target={`api-key-${service.id}`}
      badge={badgeFor(service)}
      open={openRow === service.id}
      ontoggle={() => toggleRow(service.id)}
      action={!service.connected ? { label: 'Connect', onclick: () => connectRow(service.id) } : level === 'main' || (!doesSpeech && !cleanupEnabled) ? null
        : refused ? { label: 'Replace key', beside: true, onclick: () => replaceKey(service.id) } : { label: 'Use', beside: !phone.on, onclick: () => useService(service) }}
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
          submitLabel={service.connected ? 'Check and save' : takesOver || fresh || level === 'main' ? `Connect and use ${service.name}` : `Connect ${service.name}`}
          oncancel={service.connected ? () => (replacingKey = false) : undefined}
          onconnect={() => connectService(service, takesOver || fresh || (!phone.on && level === 'main' && !!pendingPreset && !offlinePending))}
        />
      {:else}
        {#if phone.on && use.transcription === 'main' && levelsFor(service.id).length > 1}{@render levels(service)}{/if}
        <div class="body-actions">
          {#if !phone.on && level === 'main' && !refused && !automatic && service.connected && doesSpeech && doesCleanup && cleanupUsed && !(doesAlone(speechStarters, service.id) && doesAlone(cleaners, service.id))}
            <button type="button" class="btn-primary btn-compact" onclick={() => useService(service)}>Use {service.name} for both</button>
          {/if}
          {#if level !== 'main' && !refused && service.connected && (doesSpeech || cleanupEnabled)}
            <button type="button" class="btn-primary btn-compact" onclick={() => useService(service)}>{doesSpeech ? `Use ${service.name}` : 'Use for cleanup'}</button>
            {#if level === 'backup'}
              <button type="button" class="btn-ghost btn-compact" onclick={() => changeBackup(service, false)}>Stop using as backup</button>
            {:else if !fresh}
              <button type="button" class="btn-ghost btn-compact" onclick={() => changeBackup(service, true)}>Use as a backup</button>
            {/if}
          {/if}
          {#if service.builtin}
            <button type="button" class="btn-ghost btn-compact" aria-label={`Replace ${service.name} key`} onclick={() => replaceKey(service.id)}>Replace key</button>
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
    {#if hiddenCount || canFold}<button type="button" class="btn-quiet btn-compact" onclick={hiddenCount ? showMore : () => (showAll = false)}>{hiddenCount ? `Show ${hiddenCount} more` : 'Show fewer'}</button>{/if}
    {#if !isAndroid}<button type="button" class="btn-quiet btn-compact" onclick={() => adding?.openPicker()}>Add another service</button>{/if}
  </li>
</ul>

{#if phone.on && speechInCloud && hydrated}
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
      {#if offerFastest || (!phone.on && services.filter(service => service.connected).length > 1)}
        <div class="setting-row" data-setting-target="models-automatic">
          <div>
            <div class="label">Pick the fastest service {#if phone.on}<InfoTip text="Verenu times each dictation and tries the service that has answered fastest lately. Turn it off to always start with the one you chose." label="About Pick the fastest service" />{/if}</div>
            {#if !phone.on}<div class="desc">{offerFastest ? 'Starts with whichever has answered fastest lately.' : modelSelectionMode === 'quality' ? 'Not with Quality, which compares its own models.' : 'Needs a backup from another online service.'}</div>{/if}
          </div>
          <Toggle checked={automatic} disabled={!offerFastest} label="Pick the fastest service" onchange={setPickFastest} />
        </div>
      {/if}
      <div class="setting-row" data-setting-target="models-strategy">
        <div>
          <div class="label">Compare two speech models</div>
          <div class="desc">{phone.on ? 'Slower, and both are billed.' : fresh ? 'Needs two speech models.' : !cleanupEnabled ? (dualTranscriptionEnabled ? 'Does nothing without cleanup, and each dictation counts twice.' : 'Needs cleanup, which puts the two together.') : transcriptionFallbackModels.length ? 'Slower, and each dictation counts twice.' : `Needs a backup for speech${levelService && levelsFor(levelService.id).some(option => option.value === 'accurate') ? ', or Quality' : ''}.`}</div>
        </div>
        <Toggle checked={dualTranscriptionEnabled} disabled={!phone.on && !dualTranscriptionEnabled && !(cleanupEnabled && transcriptionFallbackModels.length)} label="Compare two speech models" onchange={compareTwo} />
      </div>
      <div class="setting-row" data-setting-target="models-memory">
        <div>
          <div class="label">Free up memory</div>
          {#if !phone.on}<div class="desc">Unloads models you are not using.</div>{/if}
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
    const saved = connectService(service, fresh);
    return (message) => { openRow = id; saved(message); };
  }}
  onchange={async () => { addedFirst = fresh; await refreshServices(); if (modelBaseline) await migrateAndLoad(true); }}
  onsaved={afterAdded}
/>

{#if said}
  <!-- It is read once more while it slides away, when there is nothing left to say. -->
  <Notice text={said?.text ?? ''} error={said?.error ?? false} onundo={undo && !said?.error ? undoSelection : undefined} />
{/if}

{#if removing}
  {@const service = removing}
  <ConfirmDialog
    title={service.builtin ? `Remove your ${service.name} key?` : `Remove ${service.name}?`}
    body={hears(service.id) || tidies(service.id)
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

  /* Every row has its name on the left and one control on the right, all of one width, so their edges line up. */
  .running { --step-control: 384px; }
  .running > :global(* + *) { border-top: 1px solid var(--line-soft); }
  .speed { display: grid; grid-template-columns: minmax(0, 1fr) var(--step-control); align-items: center; gap: 8px var(--s-5); min-height: 56px; padding: 10px var(--s-4); }
  .speed > :global(.segmented) { width: 100%; }
  .speed-notes { display: grid; }
  /* The old note goes at once, so two of them are never on top of each other. */
  .speed-notes p { grid-area: 1 / 1; margin: 1px 0 0; opacity: 0; }
  .speed-notes p.shown { opacity: 1; transition: opacity var(--ui-duration-fast) var(--ui-ease-out); }
  .offline { display: flex; align-items: center; justify-content: space-between; gap: var(--s-5); min-height: 56px; padding: 10px var(--s-4); }
  .phone-undo { margin-bottom: 8px; }
  .after { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin: 8px 2px 0; color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.45; }
  .page-error { margin-top: 8px; }

  .services { list-style: none; margin: 0; padding: 0; scroll-margin-top: 48px; }
  /* A ring around the card is enough for a whole list. The fill is meant for one row. */
  .services:global(.settings-search-hit)::after { inset: -1px; border-radius: var(--r-md); background: transparent; }
  .device-mark { display: grid; place-items: center; width: 36px; height: 36px; color: var(--ink-soft); }
  .body-text { margin: 0 0 var(--s-3); color: var(--ink-soft); font-size: var(--fs-small); line-height: 1.5; max-width: 62ch; text-wrap: pretty; }
  .exact { margin: var(--s-3) 0 0; }
  .body-actions { display: flex; flex-wrap: wrap; gap: 6px; }
  .level { display: grid; justify-items: start; gap: 8px; margin-bottom: var(--s-3); }
  .level-note { margin: 0; }
  .more-row { position: relative; display: flex; flex-wrap: wrap; gap: 4px; padding: 8px 5px; border-top: 1px solid var(--line-soft); }

  .fine-rows { margin-top: var(--s-3); }
  @container settings-panel (max-width: 660px) {
    .speed { grid-template-columns: minmax(0, 1fr); }
  }
  .fineprint { margin: 20px 2px 0; color: var(--ink-mute); font-size: var(--fs-caption); line-height: 1.5; }
</style>
