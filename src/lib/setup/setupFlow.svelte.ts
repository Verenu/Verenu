import { untrack } from 'svelte';
import { formatIpcError } from '../errors';
import { invoke } from '../tauri';
import { appStore } from '../stores';
import { loadSettingsSnapshot, saveSetting, type AppearanceMode, type CleanupIntensity, type ProviderId, type ProviderModelMap, type ToneId } from '../settings';
import { refreshTranscriptionModel } from '../transcriptionModelStore.svelte';
import { needsConsentPrompt } from '../legal/consent';
import { acceptConsent, consentStore, skipConsent } from '../legal/consentStore.svelte';
import { getTranscriptionLanguageLabel, transcriptionLanguages, type TranscriptionLanguageCode } from '../transcriptionLanguages';
import { isAndroid, isMac } from '../platform';
import { loadHotkey } from '../hotkey.svelte';
import { downloadLocalModel, localSttStore, refreshLocalModels, refreshLocalState } from '../localSttStore.svelte';
import { localLlmStore } from '../localLlmStore.svelte';
import { cleanupDownload, cleanupModelFits, cleanupModelFor, refreshCleanupModels } from './cleanupDownload.svelte';
import { setAppearanceMode } from '../appearanceActions';
import { migrateSpeechPicks, splitModelId } from '../components/settings/models';
import { getHardware, type Hardware } from '../components/settings/modelPresets';
import { BUILTIN_PROVIDERS, type BuiltinProviderId } from '../components/settings/builtinProviders';
import { customProviderStore } from '../customProviders.svelte';
import { appleIntelligence, refreshAppleIntelligence } from '../appleIntelligence.svelte';
import { APPLE_CLEANUP_MODEL, appleCleanupReadiness } from './appleCleanup';
import { credentialStatusWithin } from './credentialStatus';
import { parseSetupProgress, resumeScene, SCENES, SETUP_PROGRESS_VERSION, type Scene, type SetupProgress } from './setupProgress';
import { SETUP_APPEARANCE_MODE, setupDefaultModels, setupProvider } from './setupData';
import { nextDownload, speechPlan, systemLanguage, type SpeechPlan } from './speechPlan';
import { planSpeechUpgrade } from './speechUpgrade.svelte';
import { tryItReadiness } from './tryItReadiness';
import type { SetupBlockReason } from './setupBlock';

/** Where speech becomes text: a model on this device, the person's own key, or whatever is already saved. */
export type Engine = 'device' | 'key' | 'saved';
export type KeyProvider = BuiltinProviderId;
type KeyCheck = { status: 'idle' | 'checking' | 'valid' | 'invalid' | 'unknown'; message: string };

const RECONCILE_FLAG = 'verenu-setup-reconcile';

/** Everything setup writes. The snapshot of these decides whether a save would overwrite someone else's change. */
const SETUP_KEYS = [
  'cleanup_intensity', 'default_tone', 'cleanup_enabled', 'transcription_provider',
  'transcription_model', 'transcription_default_model', 'transcription_models_by_provider',
  'transcription_fallback_models', 'dual_transcription_enabled', 'transcription_language',
  'cleanup_provider', 'cleanup_model', 'cleanup_default_model', 'cleanup_models_by_provider',
  'cleanup_fallback_models', 'appearance_mode', 'mute_audio', 'pause_media_during_dictation',
  'noise_reduction', 'contextual_formatting_enabled', 'contextual_caps_enabled',
  'auto_spacing_enabled', 'caps_lock_uppercase_enabled', 'auto_learn_enabled',
] as const;
const MODEL_KEYS = [
  'transcription_provider', 'transcription_model', 'transcription_default_model',
  'transcription_models_by_provider', 'transcription_fallback_models', 'dual_transcription_enabled',
  'cleanup_provider', 'cleanup_model', 'cleanup_default_model', 'cleanup_models_by_provider',
  'cleanup_fallback_models',
] as const;

const SPEECH_MODELS: ProviderModelMap = {
  groq: ['whisper-large-v3-turbo', 'whisper-large-v3'],
  openai: ['gpt-transcribe'],
  google: ['gemini-3.5-flash-lite', 'gemini-3.5-transcribe'],
  assemblyai: [], openrouter: [], xai: [],
  local: ['parakeet-v3'], 'apple-intelligence': [],
};
const CLEANUP_MODELS: ProviderModelMap = {
  groq: ['qwen/qwen3.8-27b'],
  openai: ['gpt-6-luna', 'gpt-6.1-terra'],
  google: ['gemini-3.5-flash-lite', 'gemini-helium'],
  assemblyai: [], openrouter: [], xai: [],
  local: ['qwen2.5-3b-instruct'], 'apple-intelligence': [],
};

function withModels(base: ProviderModelMap, ids: string[]): ProviderModelMap {
  const map = Object.fromEntries(Object.entries(base).map(([id, list]) => [id, [...list]])) as ProviderModelMap;
  for (const id of ids) {
    const parsed = splitModelId(id);
    const list = parsed && map[parsed.provider];
    if (list && !list.includes(parsed.model)) list.push(parsed.model);
  }
  return map;
}

const isLevel = (value: unknown): value is CleanupIntensity => ['none', 'rules', 'light', 'medium', 'high'].includes(value as string);

const firstModel = (values: unknown[], fallback: string) =>
  values.find((value): value is string => typeof value === 'string' && splitModelId(value) !== null) ?? fallback;

export function sendSetupEvent(event: string, step?: string | null, durationMs?: number, result?: 'completed' | 'skipped' | 'jumped') {
  void invoke('analytics_setup_event', {
    event, step: step ?? null, durationMs: durationMs ?? null, result: result ?? null,
  }).catch(() => {});
}

export function sendSetupBlocked(step: string, reason: SetupBlockReason) {
  void invoke('analytics_setup_event', { event: 'setup_blocked', step, reason }).catch(() => {});
}

/** The state and actions behind first-run setup. Holds no layout, so every screen shares one source of truth. */
export class SetupFlow {
  scene = $state<Scene>('welcome');
  /** False until saved progress has been read, so nobody sees the first screen flash before a resume. */
  loaded = $state(false);

  engine = $state<Engine | null>(null);
  keyProvider = $state<KeyProvider>('groq');
  language = $state<TranscriptionLanguageCode>('en');
  cleanup = $state<CleanupIntensity | null>(null);
  tone = $state<ToneId>('casual');
  usesHeadphones = $state(true);
  appleCleanup = $state(false);
  /** The on-device cleanup model they agreed to. It is used from here on, and the built-in rules stand in until it arrives. */
  private pickedCleanup = $state<string | null>(cleanupDownload.planned);

  keys = $state<Partial<Record<ProviderId, boolean>>>({ local: true });
  keySaving = $state(false);
  keyError = $state('');
  /** What each service said about the last key pasted for it, whichever service is in view. A refused one is not stored. */
  private keyAnswers = $state<Partial<Record<KeyProvider, KeyCheck>>>({});
  readonly keyCheck = $derived<KeyCheck>(this.keyAnswers[this.keyProvider] ?? { status: 'idle', message: '' });
  private keyChecks: Partial<Record<KeyProvider, number>> = {};
  private keyRevision = 0;
  /** What was chosen before they opened the services. It stays chosen until they go on with one of those. */
  private beforeKey = $state<{ engine: Engine | null; keyProvider: KeyProvider; cleanup: CleanupIntensity | null } | null>(null);

  /** The on-device models the person agreed to download. Nothing else is ever fetched. */
  private approved = $state<string[]>([]);
  modelsLoaded = $state(false);
  private cleanupModelsLoaded = $state(false);
  localSupported = $state<boolean | null>(null);
  localUnsupportedReason = $state('');
  private fetching = $state(false);
  private hardware = $state<Hardware | null>(null);

  /** The first test that produced text, kept so it can be shown again. */
  firstWords = $state('');
  save = $state<'idle' | 'saving' | 'saved' | 'failed'>('idle');
  saveError = $state('');
  /** The last attempt to finish setup could not store something. */
  finishFailed = $state(false);
  conflict = $state(false);
  finishing = $state(false);

  private baseline = $state<Record<string, unknown> | null>(null);
  private keepDisabledIntensity = false;
  private pendingSave: Promise<unknown> = Promise.resolve();
  private saves = 0;
  private sceneEnteredAt = performance.now();
  private alive = true;
  /** Setup resumed early because a check did not answer in time, so the further step stays saved until they move on. */
  private keepSavedProgress = $state(false);

  /** Which on-device models to use here. Undefined while unknown, null when none can run. */
  readonly plan = $derived.by((): SpeechPlan | null | undefined => {
    if (this.localSupported === null || !this.hardware || !this.modelsLoaded) return undefined;
    return speechPlan({ language: this.language, hardware: this.hardware, models: localSttStore.models, localSupported: this.localSupported });
  });

  /** The person agreed to fetch what is still missing. Another language can need a model they have not seen yet. */
  readonly downloading = $derived.by(() => {
    if (this.plan === undefined) return this.approved.length > 0;
    const next = this.plan && nextDownload(this.plan, localSttStore.models);
    return !!this.plan && (!next || this.approved.includes(next.id));
  });

  /** The chosen language, when it alone rules out on-device speech here. Empty otherwise. */
  readonly unsupportedLanguage = $derived.by(() => {
    if (this.plan !== null || !this.hardware || this.localSupported === null) return '';
    const english = speechPlan({ language: 'en', hardware: this.hardware, models: localSttStore.models, localSupported: this.localSupported });
    return english ? getTranscriptionLanguageLabel(this.language) : '';
  });
  /** On-device speech was chosen, but no model here can do it. Only the person may pick a cloud service instead. */
  readonly deviceBlocked = $derived(this.engine === 'device' && this.plan === null);

  private readonly savedSpeech = $derived(migrateSpeechPicks(
    firstModel([this.baseline?.transcription_default_model, this.baseline?.transcription_model], 'groq/whisper-large-v3-turbo'),
    (this.baseline?.transcription_fallback_models as string[] | null | undefined) ?? [], false,
  ));
  private readonly savedModels = $derived({
    speech: this.savedSpeech.main,
    cleanup: firstModel([this.baseline?.cleanup_default_model, this.baseline?.cleanup_model], 'groq/qwen/qwen3.8-27b'),
    fallbacks: this.savedSpeech.fallbacks,
  });

  /** The speech model setup would save, or null before the person has chosen one. */
  readonly speechModel = $derived.by((): string | null => {
    if (this.engine === 'saved') return this.savedModels.speech;
    if (this.engine === 'key') return setupDefaultModels(this.keyProvider).transcriptionDefaultModel;
    return this.engine === 'device' && this.plan ? `local/${this.plan.main.id}` : null;
  });
  private readonly speechFallbacks = $derived(
    this.engine === 'saved' ? this.savedModels.fallbacks
      : this.engine === 'device' && this.plan?.starter ? [`local/${this.plan.starter.id}`] : [],
  );
  readonly speechProvider = $derived((this.speechModel && splitModelId(this.speechModel)?.provider) || null);
  /** The speech on its own rewrites nothing: it runs here, or at a service that only hears. */
  readonly wantsLocalCleanup = $derived.by(() => {
    if (this.appleCleanup) return false;
    if (this.engine === 'saved') return splitModelId(this.savedModels.cleanup)?.provider === 'local';
    return this.engine === 'device' || (this.engine === 'key' && !setupProvider(this.keyProvider).cleans);
  });
  /** What the speech model takes, so the cleanup model has to fit next to it. */
  private readonly speechMb = $derived.by(() => {
    const speech = this.speechModel ? splitModelId(this.speechModel) : null;
    return (this.engine === null ? this.plan?.main.sizeMb
      : speech?.provider === 'local' ? localSttStore.models.find((model) => model.id === speech.model)?.size_mb : 0) ?? 0;
  });
  /** The AI cleanup this machine can run. Undefined while unknown, null when it cannot run any. */
  readonly cleanupOffer = $derived.by(() => {
    if (this.localSupported === null || !this.hardware || !this.cleanupModelsLoaded) return undefined;
    if (!this.localSupported) return null;
    return cleanupModelFor({ hardware: this.hardware, models: localLlmStore.models, speechMb: this.speechMb });
  });
  private readonly cleanupModel = $derived.by(() => {
    if (this.wantsLocalCleanup && this.pickedCleanup) return `local/${this.pickedCleanup}`;
    if (this.engine === 'saved') return this.savedModels.cleanup;
    if (this.appleCleanup) return APPLE_CLEANUP_MODEL;
    if (this.wantsLocalCleanup && this.cleanupOffer) return `local/${this.cleanupOffer.id}`;
    return setupDefaultModels(this.engine === 'key' ? this.keyProvider : 'local').cleanupDefaultModel;
  });
  /** The chosen on-device cleanup model and its engine are both here. Setup never picks one that does not fit, even if it is. */
  readonly localCleanupReady = $derived.by(() => {
    const model = splitModelId(this.cleanupModel);
    return model?.provider === 'local' && (this.engine === 'saved' || !!this.cleanupOffer) && cleanupDownload.ready(model.model);
  });
  /** Without AI cleanup, it starts with the built-in rules. */
  readonly cleanupLevel = $derived<CleanupIntensity>(
    this.cleanup ?? (this.wantsLocalCleanup && !this.pickedCleanup && !this.localCleanupReady ? 'rules' : 'medium'),
  );

  readonly hasKey = $derived(this.keys[this.keyProvider] === true);

  readonly readiness = $derived.by(() => {
    if (!this.speechModel) return { kind: this.engine === 'device' && this.plan === undefined ? 'checking' as const : 'needs-engine' as const };
    return tryItReadiness({
      transcriptionModel: this.speechModel,
      transcriptionFallbacks: this.speechFallbacks,
      language: this.language,
      keys: this.keys as Record<string, boolean>,
      rejectedKeyProvider: this.keyCheck.status === 'invalid' && !this.hasKey ? this.keyProvider : null,
      speechModels: localSttStore.models,
      speechModelsLoaded: this.modelsLoaded,
      transcriptionState: localSttStore.state,
      downloadErrors: localSttStore.downloadError,
      customProviders: customProviderStore.providers,
    });
  });
  /** Dictation can produce text once the choices below are saved. */
  readonly engineReady = $derived(this.readiness.kind === 'ready');
  /** The chosen language needs a model they have not agreed to download. */
  readonly needsDownloadApproval = $derived(this.engine === 'device' && !!this.plan && !this.engineReady && !this.downloading);
  /** A recording made right now becomes text. */
  readonly canDictate = $derived(this.engineReady && this.save === 'saved');

  constructor() {
    $effect(() => {
      // Keep fetching: the starter first, then the main model behind it.
      if (!this.loaded || !this.downloading || this.engine !== 'device' || !this.plan) return;
      if (this.fetching || localSttStore.state.is_downloading) return;
      const next = nextDownload(this.plan, localSttStore.models);
      if (!next || localSttStore.downloadError[next.id]) return;
      untrack(() => void this.fetchModel(next.id));
    });

    $effect(() => {
      // A download that failed while offline picks itself up again.
      if (!appStore.isOnline || !this.downloading) return;
      untrack(() => { if (this.failedDownload) this.retryDownload(); });
    });

    $effect(() => {
      // They agreed to the cleanup model, here or before a restart. What failed waits for them or the connection.
      if (!this.loaded || !this.wantsLocalCleanup || !appStore.isOnline || !this.cleanupModelsLoaded) return;
      const id = cleanupDownload.planned;
      if (!id || cleanupDownload.running || cleanupDownload.error || cleanupDownload.ready(id)) return;
      untrack(() => void cleanupDownload.start(id));
    });

    $effect(() => {
      if (!appStore.isOnline) return;
      untrack(() => {
        cleanupDownload.reconnected();
        if (cleanupDownload.error && this.wantsLocalCleanup) this.downloadCleanup();
      });
    });

    $effect(() => {
      // Stopped or removed in Settings, which can open on top of setup. The same as cancelling it here.
      if (!this.loaded || !this.pickedCleanup || !this.cleanupModelsLoaded || cleanupDownload.planned || cleanupDownload.ready(this.pickedCleanup)) return;
      untrack(() => this.cancelCleanup());
    });

    $effect(() => {
      // They went on with a service that does the writing too. While they are still looking at services, the download goes on.
      if (!this.loaded || !this.pickedCleanup || this.engine !== 'key' || this.wantsLocalCleanup || !this.hasKey) return;
      if (this.scene !== 'engine' && this.scene !== 'key') untrack(() => this.cancelCleanup());
    });

    $effect(() => {
      // Another language can bring a larger speech model. Then the row offers what fits next to that one.
      if (!this.loaded || !this.pickedCleanup || !this.wantsLocalCleanup || this.cleanupOffer === undefined || !this.hardware) return;
      if (!cleanupModelFits(this.pickedCleanup, { hardware: this.hardware, models: localLlmStore.models, speechMb: this.speechMb })) untrack(() => this.cancelCleanup());
    });

    $effect(() => {
      // The services reset the level, and nobody has chosen one of those yet.
      if (this.loaded && this.pickedCleanup && this.scene !== 'key') cleanupDownload.rememberLevel(this.cleanupLevel);
    });

    $effect(() => {
      if (this.loaded && this.pickedCleanup) cleanupDownload.rememberSaved(String(this.baseline?.cleanup_default_model ?? ''));
    });

    $effect(() => {
      // Recording reads saved settings, so any change to them needs a save before the next test.
      // Looking at a service does not choose it yet.
      if (!this.loaded || !this.baseline || this.scene === 'welcome' || this.scene === 'key') return;
      void [this.speechModel, this.speechFallbacks, this.language, this.cleanupLevel, this.tone, this.usesHeadphones, this.cleanupModel];
      if (this.engineReady) untrack(() => this.saveChoices());
    });

    $effect(() => {
      // Once their words have appeared, coming back should not ask for the same test again.
      const tested = this.scene === 'try' && this.firstWords !== '';
      const reached: Scene = tested ? 'choices' : this.scene;
      const progress: SetupProgress = { version: SETUP_PROGRESS_VERSION, step: SCENES.indexOf(reached) };
      const { engine, keyProvider } = this.scene === 'key' && this.beforeKey ? this.beforeKey : this;
      if (engine) progress.provider = engine === 'key' ? keyProvider : 'local';
      if (engine === 'device' && this.approved.length) progress.downloading = [...this.approved];
      if (this.loaded && !this.keepSavedProgress) void saveSetting('setup_progress', progress).catch(() => {});
    });

    $effect(() => {
      const refresh = (event: Event) => {
        // Settings saved or removed a key.
        const { provider } = (event as CustomEvent<{ provider?: KeyProvider } | null>).detail ?? {};
        if (provider) this.forgetAnswer(provider);
        if (provider === this.keyProvider) this.keyError = '';
        void this.refreshKeys();
      };
      window.addEventListener('verenu:api-key-saved', refresh);
      window.addEventListener('verenu:api-key-deleted', refresh);
      return () => {
        this.alive = false;
        window.removeEventListener('verenu:api-key-saved', refresh);
        window.removeEventListener('verenu:api-key-deleted', refresh);
      };
    });
  }

  async load() {
    sendSetupEvent('setup_started');
    void loadHotkey();
    void refreshAppleIntelligence();
    const local = Promise.all([
      refreshLocalModels().finally(() => { this.modelsLoaded = true; }),
      refreshLocalState(),
      getHardware().then((hardware) => { this.hardware = hardware; }),
      this.loadLocalSupport(),
      refreshCleanupModels().finally(() => { this.cleanupModelsLoaded = true; }),
    ]);
    try {
      const keyRequest = this.refreshKeys();
      const [snapshot, keysKnown, progress, localKnown] = await Promise.all([
        loadSettingsSnapshot(),
        credentialStatusWithin(keyRequest, 2000),
        invoke<unknown>('get_setting', { key: 'setup_progress' }),
        credentialStatusWithin(local, 4000),
      ]);
      this.applySnapshot(snapshot as Record<string, unknown>);
      if (this.pickedCleanup && cleanupDownload.overruled(String(this.baseline?.cleanup_default_model ?? ''))) {
        this.pickedCleanup = null;
        cleanupDownload.forget();
      }
      if (isLevel(cleanupDownload.level)) this.cleanup = cleanupDownload.level;
      const saved = parseSetupProgress(progress, [...BUILTIN_PROVIDERS.map((provider) => provider.id), 'local']);
      if (saved?.provider && this.engine !== 'saved') {
        this.engine = saved.provider === 'local' ? 'device' : 'key';
        if (this.engine === 'key') this.keyProvider = saved.provider as KeyProvider;
      }
      this.approved = this.engine === 'device' ? saved?.downloading ?? [] : [];
      this.scene = resumeScene(saved?.step ?? 0, { asksPermission: this.asksPermission, engineReady: this.engineReady, downloading: this.downloading });
      if (this.scene === 'key') {
        this.beforeKey = this.choice();
        this.engine ??= 'key'; // the one in view is what a key pasted now is for
      }
      this.keepSavedProgress = (!keysKnown || localKnown === null) && SCENES.indexOf(this.scene) < (saved?.step ?? 0);
    } catch (err) {
      console.error('Failed to load setup:', err);
      this.saveError = 'Could not load your settings. Reload setup and try again.';
    } finally {
      this.loaded = true;
      this.enter();
    }
  }

  /** macOS and Android ask for permissions that have to be granted before a test can work. */
  readonly asksPermission = isMac || isAndroid;

  private applySnapshot(snapshot: Record<string, unknown>) {
    this.baseline = Object.fromEntries(SETUP_KEYS.map((key) => [key, snapshot[key] ?? null]));
    const reconcile = localStorage.getItem(RECONCILE_FLAG) === '1';
    if (reconcile || MODEL_KEYS.some((key) => key !== 'transcription_provider' && snapshot[key] != null)) this.engine = 'saved';
    const { transcription_language: language, cleanup_intensity: intensity, default_tone: tone } = snapshot;
    this.language = transcriptionLanguages.find((known) => known.code === language)?.code ?? systemLanguage();
    if (isLevel(intensity)) this.cleanup = intensity;
    if (snapshot.cleanup_enabled === false) {
      this.cleanup = 'none';
      this.keepDisabledIntensity = true;
    }
    if (['casual', 'formal', 'very_casual'].includes(tone as string)) this.tone = tone as ToneId;
    this.usesHeadphones = snapshot.mute_audio !== true;
  }

  private async loadLocalSupport() {
    try {
      this.localSupported = await invoke<boolean>('local_models_supported_on_this_platform') === true;
      if (isAndroid && '__TAURI_INTERNALS__' in window) {
        const info = await invoke<{ localAiSupported?: boolean; localAiUnsupportedReason?: string }>('android_get_platform_info');
        this.localSupported = info.localAiSupported !== false;
        this.localUnsupportedReason = info.localAiUnsupportedReason ?? '';
      }
    } catch {
      this.localSupported ??= false;
    }
  }

  /** Resolves to false when the keys could not be read, which is not the same as having none. */
  async refreshKeys(): Promise<boolean> {
    const revision = ++this.keyRevision;
    let status: Partial<Record<ProviderId, boolean>> = {};
    let known = true;
    try {
      status = await invoke<Record<ProviderId, boolean> | null>('get_api_key_status') ?? {};
    } catch { known = false; /* The credential store may be locked. Treated as no key, which asks for one. */ }
    if (isAndroid && '__TAURI_INTERNALS__' in window) {
      const durable = await credentialStatusWithin(invoke<Partial<Record<ProviderId, boolean>>>('plugin:verenu-security|getCredentialStatus'), 2000);
      for (const [id, present] of Object.entries(durable ?? {})) if (present) status[id as ProviderId] = true;
    }
    if (this.alive && revision === this.keyRevision) this.keys = { ...this.keys, ...status, local: true };
    return known;
  }

  chooseDevice() {
    this.engine = 'device';
    this.cleanup = this.cleanup === 'none' ? 'none' : null;
    this.approveDownload();
  }

  /** Agrees to the models the chosen language needs, and to no others. */
  approveDownload() {
    if (!this.plan) return;
    const { main, starter } = this.plan;
    this.approved = [...new Set([...this.approved, ...(starter ? [starter.id] : []), main.id])];
    if (this.failedDownload) this.retryDownload();
  }

  /** Agrees to the cleanup model, or tries it again. It asks for AI, so a level without it makes way. */
  downloadCleanup() {
    const id = this.pickedCleanup ?? this.cleanupOffer?.id;
    if (!id) return;
    if (!this.pickedCleanup) cleanupDownload.rememberOff(this.cleanup === 'none');
    if (!this.pickedCleanup && (this.cleanupLevel === 'none' || this.cleanupLevel === 'rules')) this.cleanup = 'medium';
    this.pickedCleanup = id;
    void cleanupDownload.start(id);
  }

  cancelCleanup() {
    this.pickedCleanup = null;
    if (this.cleanup !== 'none') this.cleanup = cleanupDownload.wasOff ? 'none' : null;
    cleanupDownload.rememberOff(false);
    void cleanupDownload.cancel();
  }

  setAppleCleanup(on: boolean) {
    this.appleCleanup = on;
    if (this.cleanup !== 'none') this.cleanup = null;
    if (on && this.pickedCleanup) this.cancelCleanup();
  }

  private choice() { return { engine: this.engine, keyProvider: this.keyProvider, cleanup: this.cleanup }; }

  /** They left the services without going on with one. */
  private unchooseKey(before: NonNullable<typeof this.beforeKey>) {
    this.engine = before.engine;
    this.cleanup = before.cleanup;
    if (before.engine === 'key') this.keyProvider = before.keyProvider;
    this.keyError = '';
  }

  chooseKey(provider: KeyProvider) {
    if (this.scene !== 'key') this.beforeKey = this.choice();
    if (provider !== this.keyProvider || this.engine !== 'key') this.keyError = '';
    this.keyProvider = provider;
    this.engine = 'key';
    this.cleanup = this.cleanup === 'none' ? 'none' : null;
  }

  readonly failedDownload = $derived.by(() => {
    if (!this.plan) return null;
    const id = [this.plan.starter?.id, this.plan.main.id].find((model) => model && localSttStore.downloadError[model]);
    return id ? { id, message: localSttStore.downloadError[id]! } : null;
  });

  retryDownload() {
    const failed = this.failedDownload;
    if (failed) void this.fetchModel(failed.id);
  }

  /** One request at a time: starting a download changes state that would otherwise start it again. */
  private async fetchModel(id: string) {
    if (this.fetching) return;
    this.fetching = true;
    try {
      await downloadLocalModel(id, { quiet: true });
    } finally {
      this.fetching = false;
    }
  }

  /** The key changes, so an answer about the last one, or one still on its way, no longer counts. */
  private forgetAnswer(provider: KeyProvider): number {
    delete this.keyAnswers[provider];
    return this.keyChecks[provider] = (this.keyChecks[provider] ?? 0) + 1;
  }

  /** Checked first, like in Settings: a refused key is never stored, and never replaces one that works. */
  async saveKey(raw: string): Promise<boolean> {
    const key = raw.trim();
    const provider = this.keyProvider;
    if (!key || this.keySaving || this.keyCheck.status === 'checking') return false;
    this.keyError = '';
    const check = this.forgetAnswer(provider);
    this.keyAnswers[provider] = { status: 'checking', message: '' };
    let result: KeyCheck;
    try {
      const answer = await invoke<KeyCheck>('validate_api_key', { provider, key });
      result = { status: answer.status, message: answer.message };
    } catch (err) {
      result = { status: 'unknown', message: formatIpcError(err, 'Could not check this key') };
    }
    if (check !== this.keyChecks[provider]) return false;
    if (result.status === 'invalid') {
      this.keyAnswers[provider] = result;
      return false;
    }
    this.keySaving = true;
    try {
      if (isAndroid) {
        await invoke('plugin:verenu-security|saveCredential', { provider, key })
          .catch((error) => console.warn('direct Android credential save unavailable; using bridge rotation', error));
        await invoke('save_api_key', { provider, key })
          .catch((error) => console.warn('Android in-memory credential cache unavailable; continuing with rotation', error));
        await invoke('android_keystore_save', { provider, key });
      } else {
        await invoke('save_api_key', { provider, key });
      }
      this.keyRevision++;
      this.keys = { ...this.keys, [provider]: true };
      this.keyAnswers[provider] = result;
    } catch (err) {
      this.forgetAnswer(provider);
      if (provider === this.keyProvider) this.keyError = formatIpcError(err, 'Could not save your key on this device');
      return false;
    } finally {
      this.keySaving = false;
    }
    return provider === this.keyProvider;
  }

  private values(baseline: Record<string, unknown>): Record<string, unknown> {
    const speech = this.speechModel ?? '';
    const cleanup = this.cleanupModel;
    const quiet = !this.usesHeadphones;
    const values: Record<string, unknown> = {
      cleanup_intensity: this.cleanupLevel, default_tone: this.tone, cleanup_enabled: this.cleanupLevel !== 'none',
      transcription_provider: splitModelId(speech)?.provider,
      transcription_model: speech, transcription_default_model: speech,
      transcription_models_by_provider: withModels(SPEECH_MODELS, [speech, ...this.speechFallbacks]),
      transcription_fallback_models: this.speechFallbacks,
      dual_transcription_enabled: false, transcription_language: this.language,
      cleanup_provider: splitModelId(cleanup)?.provider,
      cleanup_model: cleanup, cleanup_default_model: cleanup,
      cleanup_models_by_provider: withModels(CLEANUP_MODELS, [cleanup]),
      cleanup_fallback_models: [],
      appearance_mode: baseline.appearance_mode ?? SETUP_APPEARANCE_MODE,
      mute_audio: quiet, pause_media_during_dictation: quiet,
    };
    for (const key of ['noise_reduction', 'contextual_formatting_enabled', 'contextual_caps_enabled',
      'auto_spacing_enabled', 'caps_lock_uppercase_enabled', 'auto_learn_enabled']) values[key] = baseline[key] ?? true;
    // Without a speech model of their own choice, whatever was saved stays. Setup never picks a service for them.
    if (this.engine === 'saved' || !speech) for (const key of MODEL_KEYS) values[key] = baseline[key];
    if (this.engine === 'saved' && this.wantsLocalCleanup && this.pickedCleanup) {
      // The one thing about the saved models they changed here.
      Object.assign(values, {
        cleanup_provider: 'local', cleanup_model: cleanup, cleanup_default_model: cleanup,
        cleanup_models_by_provider: withModels((baseline.cleanup_models_by_provider as ProviderModelMap | null) ?? CLEANUP_MODELS, [cleanup]),
      });
    }
    if (this.keepDisabledIntensity && this.cleanupLevel === 'none') values.cleanup_intensity = baseline.cleanup_intensity;
    return values;
  }

  private async write() {
    const baseline = this.baseline;
    if (!baseline) return;
    const values = this.values(baseline);
    const level = this.cleanupLevel;
    const saved = () => { if (level === this.cleanupLevel) cleanupDownload.rememberLevel(null); };
    if (JSON.stringify(values) === JSON.stringify(baseline)) return saved();
    ++appStore.cleanupChangeVersion;
    await invoke('save_model_settings_if_unchanged', { expected: baseline, values });
    this.baseline = values;
    saved();
    // Kept from here on: after a restart these models count as already chosen, and nothing else would fetch the main one.
    if (this.engine === 'device' && this.plan && this.approved.includes(this.plan.main.id)) planSpeechUpgrade(this.plan.main.id);
    window.dispatchEvent(new Event('verenu:setting-saved'));
    void refreshTranscriptionModel().catch((error) => console.error('Failed to refresh transcription model:', error));
    const version = ++appStore.cleanupChangeVersion;
    const enabled = await invoke<boolean | null>('get_setting', { key: 'cleanup_enabled' });
    if (version === appStore.cleanupChangeVersion) appStore.cleanupEnabled = enabled ?? true;
  }

  /** Rewriting needs a language model. One that is still downloading can be planned for already. */
  readonly canRewrite = $derived.by(() => {
    if (this.appleCleanup) return true;
    if (this.wantsLocalCleanup) return !!this.pickedCleanup || this.localCleanupReady;
    const provider = splitModelId(this.cleanupModel)?.provider;
    return !!provider && (this.keys[provider as ProviderId] === true || provider === 'apple-intelligence' || provider.startsWith('custom'));
  });

  /** Changes the look right away, in line with the other saves so neither mistakes the other for an outside change. */
  setLook(mode: AppearanceMode) {
    this.pendingSave = this.pendingSave.then(async () => {
      if (await setAppearanceMode(mode) && this.baseline) this.baseline.appearance_mode = mode;
    });
  }

  /** Takes over what changed outside: in Settings, which can open on top of setup, or on a paired device. In line with the saves, so none of them works from what was there before. */
  adoptSettings() { return this.pendingSave = this.pendingSave.then(() => this.adopt()); }

  private async adopt() {
    const before = this.baseline;
    if (!this.loaded || !before) return;
    void refreshLocalModels();
    void refreshCleanupModels();
    try {
      const snapshot = await loadSettingsSnapshot() as Record<string, unknown>;
      const changed = (key: string) => JSON.stringify(snapshot[key] ?? null) !== JSON.stringify(before[key] ?? null);
      if (!SETUP_KEYS.some(changed)) return;
      const engine = this.engine;
      // Another cleanup model was chosen there, so this one has no use any more.
      if (this.pickedCleanup && changed('cleanup_default_model') && snapshot.cleanup_default_model !== `local/${this.pickedCleanup}`) {
        this.pickedCleanup = null;
        void cleanupDownload.cancel();
      }
      this.applySnapshot(snapshot);
      this.engine = MODEL_KEYS.some(changed) ? 'saved' : engine;
      // What they chose there also counts when they then leave the services.
      if (this.beforeKey && this.engine === 'saved') this.beforeKey = this.choice();
      else if (this.beforeKey && ['cleanup_intensity', 'cleanup_enabled'].some(changed)) this.beforeKey.cleanup = this.cleanup;
    } catch (err) {
      console.error('Failed to read changed settings:', err);
    }
  }

  private explain(err: unknown): string {
    this.conflict = String(err).includes('changed while you were editing');
    if (this.conflict) localStorage.setItem(RECONCILE_FLAG, '1');
    return this.conflict
      ? 'Settings changed outside setup. Reload setup to review them; your current choices will be discarded.'
      : formatIpcError(err, 'Could not save your setup choices');
  }

  saveChoices() {
    // Nothing can be saved until setup reloads, so keep the message that says so.
    if (this.conflict) return;
    const save = ++this.saves;
    this.save = 'saving';
    this.saveError = '';
    this.pendingSave = this.pendingSave.then(async () => {
      if (save !== this.saves || this.conflict) return;
      try {
        await this.write();
        if (save === this.saves) this.save = 'saved';
      } catch (err) {
        console.error('Failed to save setup choices:', err);
        if (save !== this.saves) return;
        this.save = 'failed';
        this.saveError = this.explain(err);
      }
    });
  }

  /** The terms wait for an answer. They come right after the first screen, or first thing after a restart. */
  readonly needsTerms = $derived(consentStore.loaded && needsConsentPrompt(consentStore.state));
  /** Applies only when accepting. Skipping keeps analytics off whatever this says. */
  shareAnalytics = $state(true);
  termsError = $state('');
  /** Set from the first press, before the consent store itself is busy. */
  answering = $state(false);

  async answerTerms(accept: boolean): Promise<boolean> {
    if (consentStore.busy || this.answering) return false;
    this.answering = true;
    try {
      return await this.sendAnswer(accept, this.shareAnalytics);
    } finally {
      this.answering = false;
    }
  }

  private async sendAnswer(accept: boolean, shareAnalytics: boolean): Promise<boolean> {
    this.termsError = '';
    if (accept) {
      try {
        // Saved first, so nothing can be sent between accepting and opting out.
        const saved = await invoke<boolean | null>('get_setting', { key: 'analytics_enabled' });
        if ((saved ?? true) !== shareAnalytics) await saveSetting('analytics_enabled', shareAnalytics);
      } catch (err) {
        this.termsError = formatIpcError(err, 'Could not save your analytics choice');
        return false;
      }
    }
    if (!await (accept ? acceptConsent() : skipConsent())) return false;
    // Events are dropped until the terms are accepted, so the screens before this one report now.
    for (const step of ['intro', 'analytics']) {
      sendSetupEvent('setup_step_viewed', step);
      sendSetupEvent('setup_step_completed', step, undefined, step === 'intro' || accept ? 'completed' : 'skipped');
    }
    this.enter();
    return true;
  }

  /** The step names analytics already knows. Typing is the second half of `permissions`, so it sends none of its own. Neither does `devices`, which has no name there. */
  readonly analyticsName: Record<Scene, string | null> = {
    welcome: 'intro', engine: 'provider', key: 'api_key', microphone: 'permissions', try: 'try_it', choices: 'writing_style', typing: null, devices: null, done: 'done',
  };

  enter() {
    this.sceneEnteredAt = performance.now();
    const name = this.analyticsName[this.scene];
    if (!this.needsTerms && name) sendSetupEvent('setup_step_viewed', name);
  }

  go(target: Scene, result: 'completed' | 'skipped' | 'jumped' = 'completed') {
    if (target === this.scene || this.finishing) return;
    this.keepSavedProgress = false;
    if (this.scene === 'key') {
      const before = this.beforeKey;
      this.beforeKey = null;
      const back = SCENES.indexOf(target) < SCENES.indexOf('key');
      // Someone who finishes later and had nothing before keeps the service they were on, so the last screen can ask for its key.
      if (before && this.engine === 'key' && (back || (before.engine && result !== 'completed'))) this.unchooseKey(before);
    } else if (target === 'key') this.beforeKey ??= this.choice();
    if (this.needsTerms) {
      this.scene = target;
      return;
    }
    const from = this.analyticsName[this.scene];
    // They went on without a key, so its absence now counts.
    if (this.scene === 'key' && result === 'skipped' && this.readiness.kind === 'needs-key') sendSetupBlocked('api_key', 'no_key');
    if (from) sendSetupEvent('setup_step_duration', from, Math.max(0, Math.round(performance.now() - this.sceneEnteredAt)));
    if (SCENES.indexOf(target) > SCENES.indexOf(this.scene)) {
      if (from) sendSetupEvent('setup_step_completed', from, undefined, result);
      if (this.scene === 'engine' || this.scene === 'key') {
        const provider = this.speechProvider;
        if (provider) void invoke('analytics_setup_event', { event: 'setup_provider_selected', provider }).catch(() => {});
      }
    }
    this.scene = target;
    this.enter();
  }

  async finish(): Promise<boolean> {
    if (this.finishing || this.conflict) return false;
    this.finishing = true;
    this.saveError = '';
    this.finishFailed = false;
    try {
      await this.pendingSave;
      if (this.conflict) return false;
      if (!this.baseline) {
        this.saveError = 'Could not load your settings. Reload setup and try again.';
        return false;
      }
      if (this.deviceBlocked) {
        this.saveError = this.unsupportedLanguage
          ? `No speech model on this device understands ${this.unsupportedLanguage}. Pick another language, or use a cloud service.`
          : 'This device cannot run a speech model. Use a cloud service instead.';
        return false;
      }
      if (this.appleCleanup) {
        const ready = appleCleanupReadiness(true, this.cleanupLevel !== 'none' && this.cleanupLevel !== 'rules', await refreshAppleIntelligence());
        if (!ready.ready) { this.saveError = ready.message; return false; }
      }
      try {
        if (this.engine) await this.write();
        if (!isAndroid) await invoke('initialize_autostart');
      } catch (err) {
        console.error('Failed to save setup settings:', err);
        this.saveError = this.explain(err);
        this.finishFailed = true;
        return false;
      }
      try {
        await saveSetting('setup_complete', true);
      } catch (err) {
        console.error('Failed to mark setup complete:', err);
        this.saveError = 'Your choices were saved, but setup could not be marked complete. Try again.';
        this.finishFailed = true;
        return false;
      }
      void saveSetting('setup_progress', null).catch(() => {});
      localStorage.removeItem(RECONCILE_FLAG);
      sendSetupEvent('setup_completed');
      window.dispatchEvent(new Event('verenu:refresh-agent-appearance'));
      appStore.setupComplete = true;
      return true;
    } finally {
      this.finishing = false;
    }
  }

  readonly appleStatus = $derived(appleIntelligence.status);
}
