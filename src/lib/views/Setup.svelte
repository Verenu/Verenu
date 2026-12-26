<script lang="ts">
  import { formatIpcError } from '../errors';
  import { invoke } from '../tauri';
  import { consentBlocked, requireConsent } from '../legal/consentStore.svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { appStore } from '../stores';
  import { loadSettingsSnapshot, saveSetting, type CleanupIntensity, type ProviderId, type ProviderModelMap, type ToneId } from '../settings';
  import { refreshTranscriptionModel } from '../transcriptionModelStore.svelte';
  import { getTranscriptionLanguageLabel, transcriptionLanguages, type TranscriptionLanguageCode } from '../transcriptionLanguages';
  import { isMac, isAndroid } from '../platform';
  import { motionMs, pageSwap } from '../motion';
  import { loadHotkey } from '../hotkey.svelte';
  import { downloadLocalModel, localSttStore, refreshLocalModels, refreshLocalState } from '../localSttStore.svelte';
  import { localLlmStore, refreshLocalLlmModels, refreshLocalLlmState, refreshLocalLlmRuntimeInfo } from '../localLlmStore.svelte';
  import {
    providers,
    cleanupCards,
    toneCards,
    SETUP_APPEARANCE_MODE,
    type WizardProviderId,
  } from '../setup/setupData';
  import { buildPresets, getHardware, type Preset } from '../components/settings/modelPresets';
  import { customProviderStore } from '../customProviders.svelte';
  import { desktopShortcut } from '../shortcutStatus.svelte';
  import { tryItReadiness, understandsLanguage } from '../setup/tryItReadiness';
  import { setupBlockDelayMs, setupBlockReason, type CorePermission } from '../setup/setupBlock';
  import { splitModelId } from '../components/settings/models';
  import { parseSetupProgress, resumeStep } from '../setup/setupProgress';
  import { credentialStatusWithin } from '../setup/credentialStatus';
  import { setupCleanupEnabled, setupDefaultModels, setupModelReadiness } from '../setup/setupModelReadiness';
  import { appleIntelligence, refreshAppleIntelligence } from '../appleIntelligence.svelte';
  import { appleCleanupReadiness, applyAppleCleanup, applyAppleCleanupDefaults } from '../setup/appleCleanup';
  import SetupShell from '../setup/SetupShell.svelte';
  import IntroStep from '../setup/steps/IntroStep.svelte';
  import AnalyticsStep from '../setup/steps/AnalyticsStep.svelte';
  import ProviderStep from '../setup/steps/ProviderStep.svelte';
  import ApiKeyStep from '../setup/steps/ApiKeyStep.svelte';
  import PermissionsStep from '../setup/steps/PermissionsStep.svelte';
  import AndroidPermissionsStep from '../setup/steps/AndroidPermissionsStep.svelte';
  import ModelsStep from '../setup/steps/ModelsStep.svelte';
  import WritingStyleStep from '../setup/steps/WritingStyleStep.svelte';
  import LanguageStep from '../setup/steps/LanguageStep.svelte';
  import AudioEnvironmentStep from '../setup/steps/AudioEnvironmentStep.svelte';
  import TryItStep from '../setup/steps/TryItStep.svelte';
  import DoneStep from '../setup/steps/DoneStep.svelte';

  const hasOsPermissionStep = isMac || isAndroid;
  const onboardingTotalSteps = isAndroid ? 7 : hasOsPermissionStep ? 9 : 8;
  const analyticsStep = 1;
  const providerStep = 2;
  const apiKeyStep = 3;
  const permissionStep = hasOsPermissionStep ? 4 : -1;
  const modelsStep = isAndroid ? -1 : hasOsPermissionStep ? 5 : 4;
  const writingStyleStep = isAndroid ? 5 : hasOsPermissionStep ? 6 : 5;
  const languageStep = isAndroid ? 6 : hasOsPermissionStep ? 7 : 6;
  const audioEnvStep = isAndroid ? -1 : hasOsPermissionStep ? 8 : 7;
  const tryItStep = isAndroid ? 7 : hasOsPermissionStep ? 9 : 8;
  const doneStep = onboardingTotalSteps + 1;
  const setupKeys = [
    'cleanup_intensity', 'default_tone', 'cleanup_enabled', 'transcription_provider',
    'transcription_model', 'transcription_default_model', 'transcription_models_by_provider',
    'transcription_fallback_models', 'dual_transcription_enabled', 'transcription_language',
    'cleanup_provider', 'cleanup_model', 'cleanup_default_model', 'cleanup_models_by_provider',
    'cleanup_fallback_models', 'appearance_mode', 'mute_audio', 'pause_media_during_dictation',
    'noise_reduction', 'contextual_formatting_enabled', 'contextual_caps_enabled',
    'auto_spacing_enabled', 'caps_lock_uppercase_enabled', 'auto_learn_enabled',
  ] as const;
  let setupBaseline = $state<Record<string, unknown> | null>(null);
  let setupConflict = $state(false);
  let preserveModels = $state(false);
  let preserveProvider = $state(false);
  let preserveDisabledIntensity = $state(false);
  const modelKeys = [
    'transcription_provider', 'transcription_model', 'transcription_default_model',
    'transcription_models_by_provider', 'transcription_fallback_models', 'dual_transcription_enabled',
    'cleanup_provider', 'cleanup_model', 'cleanup_default_model', 'cleanup_models_by_provider',
    'cleanup_fallback_models',
  ] as const;

  let step = $state(0);
  let progressLoaded = false;
  let direction = $state<'forward' | 'back'>('forward');
  let animating = $state(false);
  let queuedJump: number | null = null;
  let stepWrapEl = $state<HTMLDivElement | null>(null);

  let provider = $state<WizardProviderId>('groq');
  let localAiSupported = $state(!isAndroid);
  let localAiUnsupportedReason = $state('');
  let apiKeyDraft = $state('');
  let apiKeyMode = $state<'fork' | 'tutorial' | 'paste'>('fork');
  let keySaved = $state(false);
  let providerKeyStatus = $state<Record<ProviderId, boolean>>({
    'apple-intelligence': false,
    groq: false,
    openai: false,
    google: false,
    assemblyai: false,
    openrouter: false,
    xai: false,
    local: true,
  });
  let previousProvider = $state<ProviderId | null>(null);
  let keySaving = $state(false);
  let keyError = $state('');
  let showKey = $state(false);
  let keyValidation = $state<{ status: 'idle' | 'checking' | 'valid' | 'invalid' | 'unknown'; message: string }>({ status: 'idle', message: '' });

  let allCoreGranted = $state(false);
  let missingPermission = $state<CorePermission | null>(null);
  let modelPreset = $state<Preset | null>(null);
  let providerExplicitlySelected = $state(false);
  let holdSavedProgress = $state(false);
  let keyStatusRevision = 0;
  let latestKeyStatus: Partial<Record<ProviderId, boolean>> | null = null;
  let presetKeyStatus = $derived.by(() => {
    if (!providerExplicitlySelected) return providerKeyStatus;
    return Object.fromEntries(Object.entries(providerKeyStatus).map(([id, present]) =>
      [id, id === provider && present])) as Record<ProviderId, boolean>;
  });
  let appleCleanupChoice = $state(false);

  let cleanupIntensity = $state<CleanupIntensity>('medium');
  const aiCleanupSelected = $derived(cleanupIntensity !== 'none' && cleanupIntensity !== 'rules');
  const useAppleCleanup = $derived(appleCleanupChoice && aiCleanupSelected);
  let tone = $state<ToneId>('casual');
  let language = $state<TranscriptionLanguageCode>('en');
  let usesHeadphones = $state(true);
  let saveError = $state('');
  let finishing = $state(false);
  let analyticsEnabled = $state(true);
  let analyticsError = $state(false);
  const setupStepEnteredAt = new Map<number, number>();

  const providerName = (id: string) => providers.find((p) => p.id === id)?.name ?? id;
  let cleanupName = $derived(cleanupIntensity === 'rules' ? 'Basic' : cleanupCards.find((c) => c.id === cleanupIntensity)?.name ?? '');
  let defaultModels = $derived(applyAppleCleanupDefaults(setupDefaultModels(provider), useAppleCleanup));
  let effectiveTarget = $derived(applyAppleCleanup(modelPreset?.target, useAppleCleanup));
  let effectiveCleanupEnabled = $derived(setupCleanupEnabled(cleanupIntensity, preserveModels ? null : effectiveTarget));
  let effectiveCleanupName = $derived(effectiveCleanupEnabled ? cleanupName : 'Off');
  function savedModel(current: unknown, legacy: unknown, fallback: string): string {
    for (const value of [current, legacy]) {
      if (typeof value === 'string' && splitModelId(value)) return value;
    }
    return fallback;
  }
  let retainedModels = $derived({
    transcriptionDefaultModel: savedModel(setupBaseline?.transcription_default_model, setupBaseline?.transcription_model, 'groq/whisper-large-v3-turbo'),
    cleanupDefaultModel: savedModel(setupBaseline?.cleanup_default_model, setupBaseline?.cleanup_model, 'groq/qwen/qwen3.8-27b'),
  });
  const activeAppleCleanup = $derived(preserveModels ? retainedModels.cleanupDefaultModel === 'apple-intelligence/system' : appleCleanupChoice);
  const appleReadiness = $derived(appleCleanupReadiness(activeAppleCleanup, aiCleanupSelected, appleIntelligence.status));
  let doneProvider = $derived(
    (preserveModels
      ? splitModelId(retainedModels.transcriptionDefaultModel)?.provider
      : splitModelId(modelPreset?.target?.transcriptionDefaultModel ?? '')?.provider) ?? provider
  );
  let keyProvider = $derived(doneProvider);
  let doneHasKey = $derived(doneProvider === 'local' || !!providerKeyStatus[doneProvider]);
  let doneModelReadiness = $derived(setupModelReadiness(preserveModels ? null : effectiveTarget, {
    speechModels: localSttStore.models,
    cleanupModels: localLlmStore.models,
    transcriptionState: localSttStore.state,
    cleanupState: localLlmStore.state,
    cleanupRuntime: localLlmStore.runtime,
  }, effectiveCleanupEnabled && cleanupIntensity !== 'rules', preserveModels ? retainedModels : defaultModels));
  let toneName = $derived(toneCards.find((t) => t.id === tone)?.name ?? '');
  let languageLabel = $derived(getTranscriptionLanguageLabel(language));

  // The speech-only setup offered to anyone who has no API key. Null where
  // on-device models cannot run.
  let onDevicePreset = $state<Preset | null>(null);
  const onDeviceModel = $derived(localAiSupported ? onDevicePreset?.target?.requiredLocalModels[0] ?? null : null);
  let keySkipWarning = $state(false);
  let speechModelsLoaded = $state(false);
  let trySucceeded = $state(false);
  let tryItSave = $state<'idle' | 'saving' | 'saved' | 'failed'>('idle');
  let tryItSaveError = $state('');
  let pendingSave: Promise<unknown> = Promise.resolve();
  let latestSave = 0;
  let latestKeyCheck = 0;

  const transcriptionModel = $derived(preserveModels
    ? retainedModels.transcriptionDefaultModel
    : effectiveTarget?.transcriptionDefaultModel ?? defaultModels.transcriptionDefaultModel);
  const transcriptionFallbacks = $derived(preserveModels
    ? (setupBaseline?.transcription_fallback_models as string[] | null) ?? []
    : effectiveTarget?.transcriptionFallbacks ?? []);
  const localSpeechModelId = $derived(transcriptionModel.startsWith('local/') ? transcriptionModel.slice(6) : 'parakeet-v3');
  const engineReadiness = $derived(tryItReadiness({
    transcriptionModel,
    transcriptionFallbacks,
    language,
    keys: providerKeyStatus,
    rejectedKeyProvider: keyValidation.status === 'invalid' ? keyProvider : null,
    speechModels: localSttStore.models,
    speechModelsLoaded,
    transcriptionState: localSttStore.state,
    downloadErrors: localSttStore.downloadError,
    customProviders: customProviderStore.providers,
  }));
  // The recorder reads saved settings, so a test means nothing until they are written.
  const tryReadiness = $derived(engineReadiness.kind === 'ready' && tryItSave !== 'saved' ? { kind: 'checking' as const } : engineReadiness);

  const languageProblem = $derived(engineReadiness.kind === 'unsupported-language'
    ? `${localSttStore.models.find((model) => model.id === localSpeechModelId)?.name ?? 'Your speech model'} cannot understand ${languageLabel}.`
    : '');

  let setupMounted = true;
  onDestroy(() => { setupMounted = false; });

  onMount(async () => {
    sendSetupEvent('setup_started');
    preserveModels = localStorage.getItem('verenu-setup-reconcile') === '1';
    void loadHotkey();
    void Promise.allSettled([
      refreshLocalModels().finally(() => { speechModelsLoaded = true; }), refreshLocalState(),
      refreshLocalLlmModels(), refreshLocalLlmState(), refreshLocalLlmRuntimeInfo(),
    ]);
    void loadOnDevicePreset();
    if (isAndroid && typeof window !== 'undefined' && !('__TAURI_INTERNALS__' in window)) {
      localAiSupported = true;
    } else if (isAndroid) {
      void invoke<{ localAiSupported?: boolean; localAiUnsupportedReason?: string }>('android_get_platform_info')
        .then((info) => {
          localAiSupported = info.localAiSupported !== false;
          localAiUnsupportedReason = info.localAiUnsupportedReason ?? '';
          if (!localAiSupported && provider === 'local') provider = 'groq';
        })
        .catch(() => {
          localAiSupported = false;
        });
    }
    try {
      const initialStatusRevision = keyStatusRevision;
      const statusRequest = invoke<Record<ProviderId, boolean> | null>('get_api_key_status');
      void statusRequest.then(status => {
        if (setupMounted && status && initialStatusRevision === keyStatusRevision) {
          latestKeyStatus = status;
          providerKeyStatus = { ...providerKeyStatus, ...status, local: true };
        }
      }).catch(() => {});
      const [
        snapshot, keyStatus, savedAnalytics, savedProgress,
      ] = await Promise.all([
        loadSettingsSnapshot(),
        credentialStatusWithin(statusRequest, 2000),
        invoke<boolean | null>('get_setting', { key: 'analytics_enabled' }),
        invoke<unknown>('get_setting', { key: 'setup_progress' }),
      ]);
      setupBaseline = Object.fromEntries(setupKeys.map(key => [key, snapshot[key] ?? null]));
      const progress = parseSetupProgress(savedProgress, providers.map((p) => p.id));
      preserveProvider = snapshot.transcription_provider != null;
      if (modelKeys.some(key => key !== 'transcription_provider' && snapshot[key] != null)) {
        preserveModels = true;
      }
      // A provider outside the wizard cannot be represented by its presets.
      // Keep its model fields unset until the user makes an explicit choice.
      if (snapshot.transcription_provider && !providers.some(p => p.id === snapshot.transcription_provider)) {
        preserveModels = true;
      }
      const { transcription_language: savedLanguage, transcription_provider: savedProvider,
        cleanup_intensity: savedIntensity, cleanup_enabled: savedCleanupEnabled,
        default_tone: savedTone, mute_audio: savedMute } = snapshot;
      if (savedLanguage && transcriptionLanguages.some((o) => o.code === savedLanguage)) language = savedLanguage;
      const retainedProvider = splitModelId(savedModel(snapshot.transcription_default_model, snapshot.transcription_model, 'groq/whisper-large-v3-turbo'))?.provider;
      const initialProvider = preserveModels ? retainedProvider : savedProvider;
      if (initialProvider && providers.some((p) => p.id === initialProvider) && (initialProvider !== 'local' || localAiSupported)) provider = initialProvider as WizardProviderId;
      if (savedIntensity && (savedIntensity === 'rules' || cleanupCards.some((c) => c.id === savedIntensity))) cleanupIntensity = savedIntensity;
      if (savedCleanupEnabled === false) cleanupIntensity = 'none';
      preserveDisabledIntensity = savedCleanupEnabled === false;
      if (savedTone && toneCards.some((t) => t.id === savedTone)) tone = savedTone;
      const currentKeyStatus = initialStatusRevision === keyStatusRevision ? keyStatus : latestKeyStatus;
      if (currentKeyStatus) {
        providerKeyStatus = { ...providerKeyStatus, ...currentKeyStatus, local: true };
      }
      if (savedMute === true) usesHeadphones = false;
      analyticsEnabled = savedAnalytics ?? true;
      await resumeSavedProgress(progress, currentKeyStatus);
    } catch {}
    progressLoaded = true;
  });

  onMount(() => {
    let mounted = true;
    const refreshKeys = () => {
      const revision = ++keyStatusRevision;
      latestKeyStatus = null;
      void invoke<Record<ProviderId, boolean>>('get_api_key_status').then(status => {
        if (mounted && revision === keyStatusRevision) {
          latestKeyStatus = status;
          providerKeyStatus = { ...providerKeyStatus, ...status, local: true };
        }
      }).catch(() => {});
    };
    window.addEventListener('verenu:api-key-saved', refreshKeys);
    window.addEventListener('verenu:api-key-deleted', refreshKeys);
    return () => {
      mounted = false;
      window.removeEventListener('verenu:api-key-saved', refreshKeys);
      window.removeEventListener('verenu:api-key-deleted', refreshKeys);
    };
  });

  async function loadOnDevicePreset() {
    try {
      const supported = await invoke<boolean>('local_models_supported_on_this_platform');
      if (supported !== true) return;
      const presets = buildPresets(providerKeyStatus, await getHardware(), true, { localOnly: true, includeTranscriptionOnly: true });
      onDevicePreset = presets.find((candidate) => candidate.id === 'local-transcription-only') ?? null;
    } catch {}
  }

  /** Switch to on-device speech and start its download, so no key is needed. */
  function useOnDeviceModel() {
    if (!onDevicePreset || !onDeviceModel) return;
    preserveModels = false;
    preserveProvider = false;
    providerExplicitlySelected = true;
    provider = 'local';
    modelPreset = onDevicePreset;
    keySkipWarning = false;
    const { id } = onDeviceModel;
    if (!localSttStore.models.some((model) => model.id === id && model.is_downloaded)) void downloadLocalModel(id);
  }

  async function resumeSavedProgress(saved: ReturnType<typeof parseSetupProgress>, keyStatus: Partial<Record<ProviderId, boolean>> | null) {
    if (!saved) return;
    if (!preserveModels && !preserveProvider && saved.provider && providers.some((p) => p.id === saved.provider) && (saved.provider !== 'local' || localAiSupported)) {
      provider = saved.provider as WizardProviderId;
    }
    let keys: Partial<Record<ProviderId, boolean>> = { ...(keyStatus ?? {}) };
    let statusUnknown = keyStatus?.[keyProvider] === undefined;
    if (isAndroid && '__TAURI_INTERNALS__' in window) {
      const revision = keyStatusRevision;
      const durable = await credentialStatusWithin(invoke<Partial<Record<ProviderId, boolean>>>('plugin:verenu-security|getCredentialStatus'), 2000);
      if (revision !== keyStatusRevision) {
        keys = { ...(latestKeyStatus ?? {}) };
        statusUnknown = keys[keyProvider] === undefined;
      } else if (durable) {
        keys = { ...keys, ...Object.fromEntries(Object.entries(durable).filter(([, present]) => present)) };
        if (keys[keyProvider]) statusUnknown = false;
        providerKeyStatus = { ...providerKeyStatus, ...keys, local: true };
      } else {
        statusUnknown = !keys[keyProvider];
      }
    }
    holdSavedProgress = statusUnknown && keyProvider !== 'local' && saved.step > apiKeyStep;
    step = resumeStep(saved.step, {
      apiKeyStep,
      doneStep,
      keyReady: keyProvider === 'local' || !!keys[keyProvider],
    });
  }

  $effect(() => {
    const progress = { step, provider };
    if (progressLoaded && !holdSavedProgress) void saveSetting('setup_progress', progress).catch(() => {});
  });

  $effect(() => {
    const currentStep = setupStepName(step);
    if (currentStep) {
      sendSetupEvent('setup_step_viewed', currentStep);
      setupStepEnteredAt.set(step, performance.now());
    }
  });

  $effect(() => {
    if (previousProvider !== null && previousProvider !== keyProvider) {
      apiKeyDraft = '';
      keyError = '';
      keyValidation = { status: 'idle', message: '' };
      apiKeyMode = 'fork';
      latestKeyCheck++;
    }
    if (previousProvider !== keyProvider) keySkipWarning = false;
    previousProvider = keyProvider;
    keySaved = keyProvider === 'local' ? true : !!providerKeyStatus[keyProvider];
    if (keyProvider === 'local') {
      keyError = '';
      keyValidation = { status: 'idle', message: '' };
    }
  });

  const onboardingTryItStep = tryItStep;
  const onboardingDoneStep = doneStep;

  function setupStepName(value: number): string | null {
    if (value === 0) return 'intro';
    if (value === analyticsStep) return 'analytics';
    if (value === providerStep) return 'provider';
    if (value === apiKeyStep) return 'api_key';
    if (value === permissionStep) return 'permissions';
    if (value === modelsStep) return 'models';
    if (value === writingStyleStep) return 'writing_style';
    if (value === languageStep) return 'language';
    if (value === audioEnvStep) return 'audio_environment';
    if (value === onboardingTryItStep) return 'try_it';
    if (value === onboardingDoneStep) return 'done';
    return null;
  }

  type StepResult = 'completed' | 'skipped' | 'jumped';

  function sendSetupEvent(event: string, setupStep?: string | null, durationMs?: number, result?: StepResult) {
    void invoke('analytics_setup_event', {
      event,
      step: setupStep ?? null,
      durationMs: durationMs ?? null,
      result: result ?? null,
    }).catch(() => {});
  }

  const blockReason = $derived(setupBlockReason({
    step: setupStepName(step),
    // An unavailable cleanup model also sets `saveError`, but nothing failed to save.
    saveFailed: !!tryItSaveError || (!!saveError && appleReadiness.ready),
    keySaveFailed: !!keyError,
    keySkipWarned: keySkipWarning,
    missingPermission,
    shortcutUnavailable: !isAndroid && desktopShortcut('dictation')?.active === null,
    readiness: engineReadiness,
  }));
  $effect(() => {
    const setupStep = setupStepName(step);
    const reason = blockReason;
    if (!reason) return;
    const timer = setTimeout(() => {
      void invoke('analytics_setup_event', { event: 'setup_blocked', step: setupStep, reason }).catch(() => {});
    }, setupBlockDelayMs(setupStep));
    return () => clearTimeout(timer);
  });

  function delay(ms: number) { return new Promise((r) => setTimeout(r, ms)); }

  const STEP_SHIFT = 26;
  const stepInParams = $derived({
    axis: 'x' as const,
    distance: direction === 'forward' ? STEP_SHIFT : -STEP_SHIFT,
    duration: 300,
  });
  const stepOutParams = $derived({
    axis: 'x' as const,
    distance: direction === 'forward' ? -STEP_SHIFT : STEP_SHIFT,
    duration: 190,
  });

  async function animateTo(target: number, dir: 'forward' | 'back', result: StepResult = 'completed') {
    if (animating) return;
    holdSavedProgress = false;
    const currentStep = setupStepName(step);
    const enteredAt = setupStepEnteredAt.get(step);
    if (currentStep && enteredAt !== undefined) {
      sendSetupEvent('setup_step_duration', currentStep, Math.max(0, Math.round(performance.now() - enteredAt)));
    }
    if (dir === 'forward') {
      sendSetupEvent('setup_step_completed', currentStep, undefined, result);
      if (step === providerStep) void invoke('analytics_setup_event', { event: 'setup_provider_selected', provider: keyProvider }).catch(() => {});
    }
    direction = dir;
    animating = true;
    step = target;
    await delay(motionMs(300));
    animating = false;
    const queued = queuedJump;
    queuedJump = null;
    if (queued !== null) jumpToStep(queued);
  }

  const skip = () => animateTo(step + 1, 'forward', 'skipped');
  function goNext() {
    // Nothing works without a key, so say so once before letting them go.
    if (step === apiKeyStep && !keySaved) { keySkipWarning = true; return; }
    // Leaving the test without a working dictation is a skip.
    if (step === onboardingTryItStep && !trySucceeded) { void skip(); return; }
    void animateTo(step + 1, 'forward');
  }

  function goBack() {
    if (step > 0) void animateTo(step - 1, 'back');
  }

  async function handleAnalytics(value: boolean) {
    const previous = analyticsEnabled;
    analyticsEnabled = value;
    try {
      await saveSetting('analytics_enabled', value);
    } catch {
      analyticsEnabled = previous;
      analyticsError = true;
    }
  }

  function jumpToStep(target: number) {
    if (finishing) return;
    if (animating) {
      queuedJump = target;
      return;
    }
    if (target === step) return;
    void animateTo(target, target < step ? 'back' : 'forward', 'jumped');
  }

  function chooseCloudProviderFromModels(localSupport: 'unsupported' | 'unknown') {
    preserveModels = false;
    preserveProvider = false;
    modelPreset = null;
    provider = 'groq';
    localAiSupported = false;
    if (localSupport === 'unsupported') {
      localAiUnsupportedReason = 'On-device models are not available on Intel Macs yet. They have not been tested on Intel hardware. Choose a cloud provider such as Groq, OpenAI, or Google.';
    } else {
      localAiUnsupportedReason = 'Could not confirm whether on-device models are available. Choose a cloud provider to continue.';
    }
    jumpToStep(providerStep);
  }

  async function saveKey() {
    if (keyProvider === 'local') return;
    const trimmed = apiKeyDraft.trim();
    if (!trimmed) return;
    keySaving = true;
    keyError = '';
    keyValidation = { status: 'idle', message: '' };
    try {
      if (isAndroid) {
        try {
          await invoke('plugin:verenu-security|saveCredential', { provider: keyProvider, key: trimmed });
        } catch (error) {
          console.warn('direct Android credential save unavailable; using bridge rotation', error);
        }
      }
      try {
        await invoke('save_api_key', { provider: keyProvider, key: trimmed });
      } catch (error) {
        if (!isAndroid) throw error;
        console.warn('Android in-memory credential cache unavailable; continuing with rotation', error);
      }
      if (isAndroid) await invoke('android_keystore_save', { provider: keyProvider, key: trimmed });
      keyStatusRevision += 1;
      latestKeyStatus = { ...(latestKeyStatus ?? {}), [keyProvider]: true };
      providerKeyStatus = { ...providerKeyStatus, [keyProvider]: true };
      keySaved = true;
      apiKeyDraft = '';
    } catch (err) {
      keyError = formatIpcError(err, 'Could not save your API key on this device');
      keySaving = false;
      return;
    }
    keySaving = false;
    void validateKey(trimmed);
  }

  async function validateKey(key: string) {
    if (keyProvider === 'local') {
      keyValidation = { status: 'idle', message: '' };
      return;
    }
    const check = ++latestKeyCheck;
    keyValidation = { status: 'checking', message: '' };
    try {
      const result = await invoke<{ ok: boolean; status: 'valid' | 'invalid' | 'unknown'; message: string }>('validate_api_key', { provider: keyProvider, key });
      if (check !== latestKeyCheck) return;
      keyValidation = { status: result.status, message: result.message };
    } catch (err) {
      if (check !== latestKeyCheck) return;
      keyValidation = { status: 'unknown', message: formatIpcError(err, 'Could not verify this API key') };
    }
  }

  function modelsByProvider(...selected: string[]): ProviderModelMap {
    const map: ProviderModelMap = {
      groq: ['whisper-large-v3-turbo', 'whisper-large-v3'],
      openai: ['gpt-4o-mini-transcribe', 'gpt-4o-transcribe'],
      google: ['gemini-3.5-flash-lite', 'gemini-3.5-transcribe'],
      assemblyai: [],
      openrouter: [],
      xai: [],
      local: ['parakeet-v3'],
      'apple-intelligence': [],
    };
    for (const id of selected) {
      const parsed = splitModelId(id);
      if (!parsed) continue;
      const providerModels = map[parsed.provider];
      if (!providerModels) continue;
      if (!providerModels.includes(parsed.model)) providerModels.push(parsed.model);
    }
    return map;
  }

  function cleanupModelsByProvider(...selected: string[]): ProviderModelMap {
    const map: ProviderModelMap = {
      groq: ['qwen/qwen3.8-27b'],
      openai: ['gpt-6-luna', 'gpt-6.1-terra'],
      google: ['gemini-3.5-flash-lite', 'gemini-helium'],
      assemblyai: [],
      openrouter: [],
      xai: [],
      local: ['qwen2.5-3b-instruct'],
      'apple-intelligence': [],
    };
    for (const id of selected) {
      const parsed = splitModelId(id);
      if (!parsed) continue;
      const providerModels = map[parsed.provider];
      if (!providerModels) continue;
      if (!providerModels.includes(parsed.model)) providerModels.push(parsed.model);
    }
    return map;
  }

  function setupValues(baseline: Record<string, unknown>): Record<string, unknown> {
    const target = effectiveTarget;
    const transcriptionDefaultModel = target?.transcriptionDefaultModel ?? defaultModels.transcriptionDefaultModel;
    const cleanupDefaultModel = target?.cleanupDefaultModel ?? defaultModels.cleanupDefaultModel;
    const cleanupEnabled = effectiveCleanupEnabled;
    const silenceOtherAudio = !usesHeadphones;
    const values: Record<string, unknown> = {
      cleanup_intensity: cleanupIntensity, default_tone: tone, cleanup_enabled: cleanupEnabled,
      transcription_provider: splitModelId(transcriptionDefaultModel)?.provider ?? provider,
      transcription_model: transcriptionDefaultModel,
      transcription_default_model: transcriptionDefaultModel,
      transcription_models_by_provider: modelsByProvider(transcriptionDefaultModel, ...(target?.transcriptionFallbacks ?? [])),
      transcription_fallback_models: target?.transcriptionFallbacks ?? [],
      dual_transcription_enabled: target?.dualTranscription ?? false, transcription_language: language,
      cleanup_provider: splitModelId(cleanupDefaultModel)?.provider ?? provider,
      cleanup_model: cleanupDefaultModel, cleanup_default_model: cleanupDefaultModel,
      cleanup_models_by_provider: cleanupModelsByProvider(cleanupDefaultModel, ...(target?.cleanupFallbacks ?? [])),
      cleanup_fallback_models: cleanupEnabled ? (target?.cleanupFallbacks ?? []) : [],
      appearance_mode: baseline.appearance_mode ?? SETUP_APPEARANCE_MODE, mute_audio: silenceOtherAudio,
      pause_media_during_dictation: silenceOtherAudio,
      noise_reduction: baseline.noise_reduction ?? true,
      contextual_formatting_enabled: baseline.contextual_formatting_enabled ?? true,
      contextual_caps_enabled: baseline.contextual_caps_enabled ?? true,
      auto_spacing_enabled: baseline.auto_spacing_enabled ?? true,
      caps_lock_uppercase_enabled: baseline.caps_lock_uppercase_enabled ?? true,
      auto_learn_enabled: baseline.auto_learn_enabled ?? true,
    };
    if (preserveModels) {
      for (const key of modelKeys) values[key] = baseline[key];
    } else if (preserveProvider) {
      values.transcription_provider = baseline.transcription_provider;
    }
    if (preserveDisabledIntensity) values.cleanup_intensity = baseline.cleanup_intensity;
    return values;
  }

  async function saveChoices(baseline: Record<string, unknown>) {
    const values = setupValues(baseline);
    ++appStore.cleanupChangeVersion;
    await invoke('save_model_settings_if_unchanged', { expected: baseline, values });
    setupBaseline = values;
    window.dispatchEvent(new Event('verenu:setting-saved'));
    void refreshTranscriptionModel().catch((error) => console.error('Failed to refresh transcription model:', error));
    const version = ++appStore.cleanupChangeVersion;
    const saved = await invoke<boolean | null>('get_setting', { key: 'cleanup_enabled' });
    if (version === appStore.cleanupChangeVersion) appStore.cleanupEnabled = saved ?? true;
  }

  function saveFailureMessage(err: unknown): string {
    setupConflict = String(err).includes('changed while you were editing');
    if (setupConflict) localStorage.setItem('verenu-setup-reconcile', '1');
    return setupConflict
      ? 'Settings changed outside setup. Reload setup to review them; your current choices will be discarded.'
      : formatIpcError(err, 'Could not save your setup choices');
  }

  /** The test dictation runs on saved settings, so save the choices before it. */
  function saveForTryIt() {
    const save = ++latestSave;
    tryItSave = 'saving';
    tryItSaveError = '';
    pendingSave = pendingSave.then(async () => {
      if (!setupBaseline || setupConflict) return;
      try {
        await saveChoices(setupBaseline);
        if (save === latestSave) tryItSave = 'saved';
      } catch (err) {
        console.error('Failed to save setup choices before the test:', err);
        if (save !== latestSave) return;
        tryItSave = 'failed';
        tryItSaveError = saveFailureMessage(err);
      }
    });
  }

  const settingsLoaded = $derived(setupBaseline !== null);
  $effect(() => {
    if (step !== onboardingTryItStep || !settingsLoaded) return;
    // Switching engine from this step needs another save.
    void transcriptionModel;
    untrack(() => saveForTryIt());
  });

  async function finish() {
    if (finishing) return;
    if (setupConflict) return;
    finishing = true;
    saveError = '';
    await pendingSave;
    if (setupConflict) { finishing = false; return; }
    if (!setupBaseline) {
      saveError = 'Could not load your settings. Reload setup and try again.';
      finishing = false;
      return;
    }
    const readiness = activeAppleCleanup && aiCleanupSelected
      ? appleCleanupReadiness(activeAppleCleanup, aiCleanupSelected, await refreshAppleIntelligence())
      : appleReadiness;
    if (!readiness.ready) {
      saveError = readiness.message;
      finishing = false;
      return;
    }

    try {
      await saveChoices(setupBaseline);
      if (!isAndroid) await invoke('initialize_autostart');
    } catch (err) {
      console.error('Failed to save setup settings:', err);
      saveError = saveFailureMessage(err);
      finishing = false;
      return;
    }

    try {
      await saveSetting('setup_complete', true);
      void saveSetting('setup_progress', null).catch(() => {});
      localStorage.removeItem('verenu-setup-reconcile');
      sendSetupEvent('setup_completed');
    } catch (err) {
      console.error('Failed to mark setup complete:', err);
      saveError = 'Your choices were saved, but setup could not be marked complete. Try again.';
      finishing = false;
      return;
    }

    window.dispatchEvent(new Event('verenu:refresh-agent-appearance'));
    appStore.setupComplete = true;
    finishing = false;
  }

  type HeaderInfo = { title: string; subtitle: string; name: string } | null;
  function headerFor(s: number): HeaderInfo {
    if (s === providerStep) return { name: 'Provider', title: 'Choose your AI provider', subtitle: 'It turns your speech into text. You can switch anytime in Settings.' };
    if (s === analyticsStep) return { name: 'Analytics', title: 'Choose whether to share product analytics', subtitle: 'This helps us find reliability problems and improve Verenu. You can change it anytime in Settings.' };
    if (s === apiKeyStep) {
      const keyProviderName = providers.find((p) => p.id === keyProvider)?.name ?? keyProvider;
      if (keyProvider === 'local') {
        return { name: 'Local', title: 'Download the speech model', subtitle: 'It runs on this device, so your voice never leaves it.' };
      }
      if (apiKeyMode === 'tutorial') {
        return { name: 'API Key', title: `Creating a ${keyProviderName} API key`, subtitle: 'Follow along in your browser, then come back and paste the key.' };
      }
      if (apiKeyMode === 'paste') {
        return { name: 'API Key', title: `Paste your ${keyProviderName} API key`, subtitle: `Kept in your system's password store, and only sent to ${keyProviderName}.` };
      }
      return { name: 'API Key', title: `Connect ${keyProviderName}`, subtitle: `${keyProviderName} turns your speech into text. A key lets Verenu use your account.` };
    }
    if (isMac && s === permissionStep) return { name: 'Permissions', title: 'Check your macOS permissions', subtitle: 'Verenu needs these to hear your voice and type for you.' };
    if (isAndroid && s === permissionStep) return { name: 'Permissions', title: 'Grant a few permissions', subtitle: 'Verenu needs these to hear you, show the pill above your keyboard, and keep recordings alive.' };
    if (s === modelsStep && provider !== 'local' && !preserveModels && !Object.entries(presetKeyStatus).some(([id, present]) => id !== 'local' && present)) {
      return { name: 'Models', title: 'Models come with your key', subtitle: 'Add a key to choose between speed and accuracy, or continue and do it later.' };
    }
    if (s === modelsStep) return { name: 'Models', title: 'Speed or accuracy?', subtitle: provider === 'local' ? 'Choose speech recognition only, or add optional cleanup models.' : 'Pick the balance you want. Each option sets transcription and optional cleanup models for you.' };
    if (s === writingStyleStep) return { name: 'Writing Style', title: 'How should your dictation sound?', subtitle: 'Cleanup applies to every dictation; tone applies only to AI cleanup.' };
    if (s === languageStep) return { name: 'Language', title: 'What language will you dictate in?', subtitle: 'Verenu listens for this language.' };
    if (s === audioEnvStep) return { name: 'Audio', title: 'Headphones or speakers?', subtitle: 'This decides whether Verenu needs to silence your other audio while you dictate.' };
    if (s === onboardingTryItStep) return { name: 'Try It', title: 'Give it a try', subtitle: engineReadiness.kind === 'ready' ? 'Say something and watch it turn into text.' : engineReadiness.kind === 'downloading' ? 'Your speech model is still on its way.' : 'One thing is missing before you can dictate.' };
    return null;
  }

  type ActionBarConfig = {
    leftLabel: string | null;
    leftDisabled: boolean;
    onLeft: () => void;
    rightLabel: string;
    rightDisabled: boolean;
    rightLg: boolean;
    rightGlow: boolean;
    rightQuiet: boolean;
    onRight: () => void;
  };

  function bar(partial: Partial<ActionBarConfig> & { rightLabel: string; onRight: () => void }): ActionBarConfig {
    return {
      leftLabel: null,
      leftDisabled: false,
      onLeft: skip,
      rightDisabled: false,
      rightLg: false,
      rightGlow: false,
      rightQuiet: false,
      ...partial,
    };
  }

  let actionBar = $derived.by((): ActionBarConfig => {
    if (step === 0) return bar({ rightLabel: 'Get Started', rightLg: true, onRight: goNext });
    if (step === onboardingDoneStep) return bar({ rightLabel: finishing ? 'Saving…' : 'Finish setup', rightLg: true, rightDisabled: finishing, onRight: finish });
    if (step === analyticsStep) return bar({ rightLabel: 'Next', onRight: goNext });
    if (step === providerStep) return bar({ rightLabel: 'Next', onRight: goNext });
    if (step === apiKeyStep) {
      if (keyProvider === 'local') return bar({ rightLabel: 'Continue', onRight: goNext });
      if (keySaving) return bar({ rightLabel: 'Saving…', rightDisabled: true, onRight: () => {} });
      if (apiKeyDraft.trim()) return bar({ leftLabel: keySaved ? null : 'Skip for now', onLeft: goNext, rightLabel: 'Save Key', onRight: saveKey });
      if (keySaved) return bar({ rightLabel: 'Continue', onRight: goNext });
      if (keySkipWarning) {
        return onDeviceModel
          ? bar({ leftLabel: 'Skip anyway', rightLabel: 'Use on-device model', onRight: useOnDeviceModel })
          : bar({ leftLabel: 'Skip anyway', rightLabel: 'Add API key', onRight: () => { keySkipWarning = false; apiKeyMode = 'paste'; } });
      }
      if (apiKeyMode === 'fork') return bar({ rightLabel: "I'll add it later", rightQuiet: true, onRight: goNext });
      if (apiKeyMode === 'tutorial') return bar({ leftLabel: 'Skip for now', onLeft: goNext, rightLabel: 'I have my key', onRight: () => { apiKeyMode = 'paste'; } });
      return bar({ leftLabel: 'Skip for now', onLeft: goNext, rightLabel: 'Save Key', rightDisabled: true, onRight: saveKey });
    }
    if (isMac && step === permissionStep) {
      return bar({
        rightLabel: allCoreGranted ? 'Next' : 'Grant permissions to continue',
        rightDisabled: !allCoreGranted,
        rightGlow: allCoreGranted,
        onRight: goNext,
      });
    }
    if (isAndroid && step === permissionStep) {
      return bar({
        rightLabel: allCoreGranted ? 'Next' : 'Grant permissions to continue',
        rightDisabled: !allCoreGranted,
        rightGlow: allCoreGranted,
        onRight: goNext,
      });
    }
    if (step === modelsStep) {
      const localNeedsChoice = provider === 'local' && modelPreset === null && !preserveModels;
      return bar({
        rightLabel: localNeedsChoice ? 'Choose a setup' : 'Next',
        rightDisabled: localNeedsChoice,
        onRight: goNext,
      });
    }
    if (step === onboardingTryItStep) return bar({ rightLabel: 'Next', rightQuiet: !trySucceeded, onRight: goNext });
    return bar({ rightLabel: 'Next', onRight: goNext });
  });

  const canGoBack = $derived(step > 0 && !finishing);

  $effect(() => {
    step;
    if (typeof document === 'undefined') return;
    requestAnimationFrame(() => {
      const content = stepWrapEl;
      if (!content?.isConnected) return;
      if (content.contains(document.activeElement)) return;
      const heading = content.querySelector<HTMLElement>('.settings-h, .settings-subhead, h1, h2');
      const target = heading ?? firstFocusableInStep(content);
      if (heading && !heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1');
      if (target instanceof HTMLElement && content.contains(target)) {
        target.focus({ preventScroll: true });
      }
    });
  });

  function firstFocusableInStep(container: HTMLElement): HTMLElement | null {
    const selector = [
      'button:not([disabled])',
      'input:not([disabled])',
      'select:not([disabled])',
      'textarea:not([disabled])',
      'a[href]',
      '[tabindex]:not([tabindex="-1"])',
    ].join(',');
    return Array.from(container.querySelectorAll<HTMLElement>(selector))
      .find((el) => !el.hasAttribute('inert') && el.offsetParent !== null) ?? null;
  }
</script>

<SetupShell
  {step}
  totalSteps={onboardingTotalSteps}
  header={headerFor(step)}
  onDotClick={jumpToStep}
>
  {#snippet left()}
    {#if canGoBack}
      <button class="btn-back ui-focus-ring" onclick={goBack} disabled={animating}>
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="15 18 9 12 15 6"/></svg>
        Back
      </button>
    {/if}
    {#if actionBar.leftLabel}
      <button class="btn-skip ui-focus-ring" onclick={actionBar.onLeft} disabled={actionBar.leftDisabled || animating}>{actionBar.leftLabel}</button>
    {/if}
  {/snippet}

  {#snippet right()}
    {#if saveError}
      <span class="setup-save-error" role="alert">{saveError}</span>
    {/if}
    {#if setupConflict}
      <button class="btn-primary ui-focus-ring" onclick={() => { localStorage.setItem('verenu-setup-reconcile', '1'); window.location.reload(); }}>Reload setup</button>
    {:else}
      <button
        class="ui-focus-ring"
        class:btn-primary={!actionBar.rightQuiet}
        class:btn-ghost={actionBar.rightQuiet}
        class:btn-lg={actionBar.rightLg}
        class:btn-primary--glow={actionBar.rightGlow}
        onclick={actionBar.onRight}
        disabled={actionBar.rightDisabled || animating}
      >{actionBar.rightLabel}</button>
    {/if}
  {/snippet}

  {#key step}
  <div class="step-wrap" bind:this={stepWrapEl} in:pageSwap={stepInParams} out:pageSwap={stepOutParams}>
    {#if step === 0}
      <IntroStep onDeviceSizeMb={onDeviceModel?.sizeMb ?? null} />
    {:else if step === analyticsStep}
      <AnalyticsStep enabled={analyticsEnabled && !consentBlocked()} onchange={(v) => (v ? requireConsent(() => handleAnalytics(true)) : handleAnalytics(false))} bind:error={analyticsError} />
    {:else if step === providerStep}
      <ProviderStep
        bind:provider
        onSelect={() => { preserveModels = false; preserveProvider = false; modelPreset = null; providerExplicitlySelected = true; }}
        localSupported={localAiSupported}
        localUnsupportedReason={localAiUnsupportedReason}
      />
    {:else if step === apiKeyStep}
      <ApiKeyStep
        provider={keyProvider}
        providerName={providers.find((p) => p.id === keyProvider)?.name ?? keyProvider}
        bind:apiKeyDraft
        bind:showKey
        bind:mode={apiKeyMode}
        {keySaved}
        {keySaving}
        {keyError}
        {keyValidation}
        skipWarning={keySkipWarning}
        onDeviceSizeMb={onDeviceModel?.sizeMb ?? null}
        localModelId={localSpeechModelId}
      />
    {:else if isMac && step === permissionStep}
      <PermissionsStep {provider} bind:allCoreGranted bind:missingPermission />
    {:else if isAndroid && step === permissionStep}
      <AndroidPermissionsStep bind:allCoreGranted bind:missingPermission />
    {:else if step === modelsStep}
      <ModelsStep
        {provider}
        apiKeyStatus={presetKeyStatus}
        bind:preset={modelPreset}
        onSelect={() => { preserveModels = false; preserveProvider = false; }}
        bind:appleCleanup={appleCleanupChoice}
        cleanupRequested={aiCleanupSelected}
        basicCleanup={cleanupIntensity === 'rules'}
        onOpenApiKeys={() => jumpToStep(apiKeyStep)}
        onChooseCloudProvider={chooseCloudProviderFromModels}
      />
    {:else if step === writingStyleStep}
      <WritingStyleStep bind:intensity={cleanupIntensity} bind:tone onIntensitySelect={() => { preserveDisabledIntensity = false; }} cleanupModelMissing={modelsStep >= 0 && effectiveTarget?.cleanupEnabled === false} onReviewModels={() => jumpToStep(modelsStep)} />
    {:else if step === languageStep}
      <LanguageStep bind:language />
    {:else if step === audioEnvStep}
      <AudioEnvironmentStep bind:usesHeadphones />
    {:else if step === onboardingTryItStep}
      <TryItStep
        readiness={tryReadiness}
        providerName={providerName(keyProvider)}
        bind:succeeded={trySucceeded}
        {languageProblem}
        saveError={engineReadiness.kind === 'ready' ? tryItSaveError : ''}
        onRetrySave={() => saveForTryIt()}
        onAddKey={() => { apiKeyMode = 'paste'; jumpToStep(apiKeyStep); }}
        onUseOnDevice={onDeviceModel && understandsLanguage(`local/${onDeviceModel.id}`, language) ? useOnDeviceModel : undefined}
        onChooseProvider={() => jumpToStep(providerStep)}
        onChangeLanguage={() => jumpToStep(languageStep)}
        onReviewModels={() => jumpToStep(modelsStep >= 0 ? modelsStep : providerStep)}
      />
    {:else if step === onboardingDoneStep}
      <DoneStep
        providerName={providers.find((p) => p.id === doneProvider)?.name ?? doneProvider}
        cleanupName={effectiveCleanupName}
        toneName={cleanupIntensity === 'rules' ? 'No AI tone' : toneName}
        {languageLabel}
        {usesHeadphones}
        hasKey={doneHasKey}
        keyRejected={engineReadiness.kind === 'key-rejected'}
        modelsReady={doneModelReadiness.ready && appleReadiness.ready && !languageProblem}
        modelReadinessMessage={languageProblem || (appleReadiness.ready ? doneModelReadiness.message : appleReadiness.message)}
        presetName={preserveModels ? 'Saved model settings' : modelPreset?.name ?? ''}
        onReviewModels={() => jumpToStep(modelsStep >= 0 ? modelsStep : providerStep)}
        modelRecoveryDisabled={animating || finishing}
      />
    {/if}
  </div>
  {/key}
</SetupShell>

<style>
  .step-wrap {
    width: 100%;
    display: flex;
    justify-content: center;
  }

  .setup-save-error {
    font-size: 12px;
    color: var(--danger);
    max-width: 320px;
    line-height: 1.4;
    text-align: right;
  }

</style>
