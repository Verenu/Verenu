import { untrack } from 'svelte';
import { appleIntelligence, appleIntelligenceSupported, refreshAppleIntelligence } from '../../../appleIntelligence.svelte';
import { beginCustomProviderRefresh, customProvider, customProviderStore } from '../../../customProviders.svelte';
import { dictationHealth } from '../../../dictationHealthStore.svelte';
import { formatIpcError } from '../../../errors';
import { localLlmStore, refreshLocalLlmModels, refreshLocalLlmRuntimeInfo, refreshLocalLlmState } from '../../../localLlmStore.svelte';
import { localSttStore, refreshLocalModels, refreshLocalState } from '../../../localSttStore.svelte';
import { hydrateCatalogCache, modelCatalogStore, refreshCatalog, refreshStaleCatalogs, trackedIds } from '../../../modelCatalogStore.svelte';
import { loadSettingsSnapshot, saveSetting, type LocalModelMemoryPolicy, type ProviderId, type SettingsSnapshot } from '../../../settings';
import { appStore, cleanupPromptStore } from '../../../stores.svelte';
import { invoke } from '../../../tauri';
import { refreshTranscriptionModel } from '../../../transcriptionModelStore.svelte';
import { cachedPricing, rememberPricing } from '../../../views/insights/session.svelte';
import type { PricingSnapshot } from '../../../views/insights/pricing';
import { localModelDownloads } from '../localModelDownloads';
import { choiceValues, isCloudModel, MODEL_KEYS, modelSnapshot, readChoice, withModels, type ModelChoice, type ModelMaps } from '../modelChoice';
import { buildPresets, getHardware, supportsLocalLanguage, usableRecommendation, type Hardware, type Preset, type RequiredLocalModel } from '../modelPresets';
import { discoveredRows, localModelOffered, unavailableSelections, unverifiedRows } from '../modelStates';
import { CATALOG, emptyProviderModelMap, modelDisplayLabel, modelId, providerDisplayLabel, splitModelId, type TaskType } from '../models';
import { isDownloading, isInstalled, presetDownload } from '../presetDownload.svelte';
import { PROVIDER_ORDER } from '../providerFacts';
import { loadKeyStatus, removeProviderKey, type KeyStatus } from '../providerKeys';
import { automatic, candidates, hasChoice, isTouched, plan, readPicker, released, STEPS, withBackup, withoutProvider, type Candidate, type PickerSettings, type Priority } from './picker';

/** Everything Undo puts back. */
type Memo = { choice: ModelChoice; maps: ModelMaps; picker: PickerSettings };
export type PageNotice = { text: string; error?: boolean; undo?: Memo; use?: { step: TaskType; id: string } };
/** Why a provider does not answer now. `stops` means a backup takes over, and `url` leads to its status page. */
export type Trouble = { text: string; detail?: string; url?: string; fix?: 'Add key' | 'Replace key'; stops: boolean };
/** A model someone can add from a provider. */
export type Offered = { model: string; label: string; steps: TaskType[] };
/** What a provider does in a dictation. `model` is empty while several of them take turns. */
export type Role = { step: TaskType; model: string };

export const STEP_NAME: Record<TaskType, string> = { transcription: 'Speech', cleanup: 'Cleanup' };
export const COMPARE_COST = 'Dictation is slower now, and both models are billed.';
const NOTICE_MS = 8000;
/** A list of models this young is not asked for again. */
const FRESH_MS = 60_000;
const RELATED_KEYS: readonly string[] = [
  ...MODEL_KEYS, 'model_picker', 'custom_providers', 'local_model_memory_policy', 'transcription_language', 'advanced_model_ui', 'cleanup_prompt_override',
];
/** The model on this computer for each step. */
type LocalPair = Record<TaskType, string | null>;
const pairOf = (required: RequiredLocalModel[]): LocalPair => ({
  transcription: null, cleanup: null, ...Object.fromEntries(required.map(model => [model.task, modelId('local', model.id)])),
});
const isLocalId = (id: string) => id.startsWith('local/');
const localName = (id: string) => id.slice('local/'.length);

/** The state of the desktop Models & providers page. The saved order of models is the truth, and the picker only rewrites it when something it depends on changes. */
export class ModelSettings {
  choice = $state<ModelChoice>({
    mode: 'manual', transcriptionDefaultModel: 'groq/whisper-large-v3-turbo', transcriptionFallbacks: [], dualTranscription: false,
    cleanupDefaultModel: 'groq/qwen/qwen3.8-27b', cleanupFallbacks: [], cleanupEnabled: true,
  });
  maps = $state.raw<ModelMaps>({ transcription: emptyProviderModelMap(), cleanup: emptyProviderModelMap() });
  picker = $state.raw<PickerSettings>(automatic('balanced'));
  keys = $state.raw<Partial<KeyStatus>>({});
  language = $state('en');
  hardware = $state.raw<Hardware>({ totalRamMb: 16384, freeRamMb: 12288, gpus: [], unknown: true });
  localSupported = $state(true);
  memoryPolicy = $state<LocalModelMemoryPolicy>('unload_after_5m');
  advanced = $state(false);
  hydrated = $state(false);
  /** Something else changed the models, so nothing is saved until they were read again. */
  conflict = $state(false);
  notice = $state.raw<PageNotice | null>(null);
  speed = $state.raw<{ running: boolean; text: string }>({ running: false, text: '' });
  #prices = $state.raw<PricingSnapshot | null>(cachedPricing());

  #baseline: Record<string, unknown> | null = null;
  #savedMemo: Memo | null = null;
  #saves: Promise<void> = Promise.resolve();
  #saveVersion = 0;
  #agentVersion = 0;
  #advancedVersion = 0;
  #noticeTimer: ReturnType<typeof setTimeout> | undefined;
  readonly #page = { saved: () => this.#saves };

  // ---- Providers ----

  /** Every provider with a key, and every one that needs none, in the order of the page. */
  readonly connected = $derived<ProviderId[]>([
    ...PROVIDER_ORDER.filter(id => this.keys[id]),
    ...customProviderStore.providers.filter(custom => !custom.requires_key || this.keys[custom.id]).map(custom => custom.id),
  ]);
  /** Those, and the ones that were chosen but cannot be used without a key. */
  readonly providers = $derived<ProviderId[]>([
    ...PROVIDER_ORDER.filter(id => this.keys[id] || STEPS.some(step => this.isPicked(step) && this.isOn(step) && splitModelId(this.chain(step)[0])?.provider === id)),
    ...customProviderStore.providers.map(custom => custom.id),
  ]);

  chain(step: TaskType): string[] {
    return step === 'transcription'
      ? [this.choice.transcriptionDefaultModel, ...this.choice.transcriptionFallbacks]
      : [this.choice.cleanupDefaultModel, ...this.choice.cleanupFallbacks];
  }
  isPicked(step: TaskType): boolean { return this.picker.picked.includes(step); }
  isOn(step: TaskType): boolean { return step === 'transcription' || this.choice.cleanupEnabled; }

  #source(providers: ProviderId[], step: TaskType) {
    return {
      providers, custom: customProviderStore.providers, known: this.maps[step], prices: this.#prices,
      labels: (provider: ProviderId, model: string) => modelCatalogStore.cache[provider]?.metadata?.[model]?.label,
    };
  }
  #usable(step: TaskType): Candidate[] {
    return candidates(step, this.#source(this.connected, step)).filter(model => usableRecommendation(model.id, step, { language: this.language, cache: modelCatalogStore.cache }));
  }
  readonly #lists = $derived({ transcription: this.#usable('transcription'), cleanup: this.#usable('cleanup') });

  /** Every online model a step can be given, with the ones in use even when they are no longer recommended. */
  options(step: TaskType): Candidate[] {
    const chain = this.chain(step);
    const main = splitModelId(chain[0])?.provider;
    const extra = main && isCloudModel(chain[0]) && !this.connected.includes(main) ? [main] : [];
    return candidates(step, this.#source([...extra, ...this.connected], step))
      .filter(model => chain.includes(model.id) || this.#lists[step].some(usable => usable.id === model.id));
  }

  label(id: string): string {
    const parsed = splitModelId(id);
    if (!parsed) return id;
    const known = modelDisplayLabel(parsed.provider, parsed.model);
    return known !== parsed.model ? known : modelCatalogStore.cache[parsed.provider]?.metadata?.[parsed.model]?.label ?? parsed.model;
  }

  /** `local` stands for everything that runs on this computer. */
  trouble(id: ProviderId): Trouble | null {
    if (id !== 'local') {
      if (!this.connected.includes(id)) return { text: 'No key', fix: 'Add key', stops: true };
      if (dictationHealth.refused.includes(id)) return { text: 'Key not accepted', detail: 'The key may be mistyped, deleted or expired. A new one fixes it.', fix: 'Replace key', stops: true };
      // Verenu still tries a server of your own without internet, because it may be in this house.
      if (!appStore.isOnline && !customProvider(id)) return { text: '', stops: true };
    }
    const failure = dictationHealth.failure;
    if (failure && (failure.provider ?? this.#owner(this.chain('transcription')[0])) === id) {
      if (failure.kind === 'quota') return { text: 'Limit reached', detail: 'Wait for the limit to reset, or check your plan.', stops: true };
      // The page already shows a missing key or model where it is missing.
      if (!['missing-key', 'no-backend', 'local-model-missing'].includes(failure.kind)) return { text: 'Last dictation failed', detail: failure.message, stops: false };
    }
    const alert = appStore.providerStatusAlerts.find(entry => entry.providerId === id);
    if (!alert) return null;
    const down = /outage|down|critical/i.test(`${alert.status} ${alert.severity}`) && !/partial/i.test(alert.status);
    return { text: down ? 'Down' : 'Having problems', detail: alert.message, url: alert.detailsUrl, stops: down };
  }
  /** The row a model belongs to. */
  #owner(id: string): ProviderId { return isCloudModel(id) ? splitModelId(id)?.provider ?? 'local' : 'local'; }

  /** Whether a model is set up at all. It can still be down. */
  #exists(step: TaskType, id: string): boolean {
    if (isLocalId(id)) return this.isHere(step, localName(id));
    const provider = splitModelId(id)?.provider;
    return provider === 'apple-intelligence' ? appleIntelligence.status.available : !!provider && this.connected.includes(provider);
  }
  #answers(step: TaskType, id: string): boolean {
    return this.#exists(step, id) && (!isCloudModel(id) || !this.trouble(splitModelId(id)!.provider)?.stops);
  }

  /**
   * The online models of a step. Every mode but the manual one tries these first, also when a model on this computer was
   * chosen. Only Apple Intelligence keeps its place. `prioritize_model_chain` in chains.rs decides this.
   */
  #online(step: TaskType): string[] {
    return this.chain(step)[0]?.startsWith('apple-intelligence/') ? [] : this.chain(step).filter(id => isCloudModel(id) && this.#exists(step, id));
  }
  /** Whether the fastest one lately starts a step. Quality keeps the order of its speech models. */
  #races(step: TaskType): boolean {
    return this.choice.mode !== 'manual' && !(this.choice.mode === 'quality' && step === 'transcription') && this.#online(step).length > 1;
  }
  /** The models that can start a step for that reason now. */
  #racing(step: TaskType): string[] {
    const ready = this.#races(step) ? this.#online(step).filter(id => this.#answers(step, id)) : [];
    return ready.length > 1 ? ready : [];
  }
  /** Any mode but the manual one would move this step from this computer to the internet. */
  #leavesHome(step: TaskType): boolean { return !isCloudModel(this.chain(step)[0]) && this.#online(step).length > 0; }
  readonly #onSteps = $derived(STEPS.filter(step => this.isOn(step)));
  /** Offered where all it decides is which provider starts. */
  readonly canRace = $derived(!STEPS.some(step => this.#leavesHome(step)) && this.#onSteps.some(step => new Set(this.#online(step).map(id => splitModelId(id)!.provider)).size > 1));
  /** Whether the saved order is not the one that is used. An older Verenu could save that for any order. */
  readonly fastest = $derived(this.choice.mode !== 'manual' && this.#onSteps.some(step => this.#races(step) || this.#leavesHome(step)));

  /** The models that do a step now, backups included. More than one when two are compared or the fastest one starts. */
  now(step: TaskType): string[] {
    if (!this.isOn(step)) return [];
    const racing = this.#racing(step);
    if (racing.length) return racing;
    const order = this.choice.mode === 'manual' ? this.chain(step) : [...new Set([...this.#online(step), ...this.chain(step)])];
    return order.filter(id => this.#answers(step, id)).slice(0, step === 'transcription' && this.choice.dualTranscription ? 2 : 1);
  }
  readonly #now = $derived({ transcription: this.now('transcription'), cleanup: this.now('cleanup') });

  /** `provider` is `local` for everything that runs on this computer. */
  roles(provider: ProviderId): Role[] {
    return STEPS.flatMap((step): Role[] => {
      const own = this.#now[step].filter(id => this.#owner(id) === provider);
      if (!own.length) return [];
      return [{ step, model: this.#racing(step).length ? '' : own.map(id => this.label(id)).join(' + ') }];
    });
  }
  backsUp(provider: ProviderId): boolean {
    return STEPS.some(step => this.isOn(step) && this.chain(step).some(id => this.#owner(id) === provider && this.#exists(step, id)));
  }
  /** What steps in when the first model of a step fails, in that order. */
  backups(step: TaskType): string[] { return this.chain(step).slice(1).filter(id => this.#exists(step, id)); }
  /** The model picked by hand for a step is no longer offered. */
  retired(step: TaskType): boolean { return this.isPicked(step) && unavailableSelections(step, [this.chain(step)[0]], this.#context(step)).length > 0; }
  #context(task: TaskType) {
    return { task, apiKeyStatus: this.keys as KeyStatus, cache: modelCatalogStore.cache, localModels: task === 'transcription' ? localSttStore.models : localLlmStore.models, hardware: this.hardware };
  }
  /** Steps that nothing on the page can do. */
  readonly gaps = $derived(STEPS.filter(step => this.isOn(step) && !this.chain(step).some(id => this.#exists(step, id))));

  // ---- Changes ----

  readonly touched = $derived(isTouched(this.picker) || this.fastest);
  /** Null when the priority decides nothing. */
  readonly priority = $derived(this.isPicked('transcription') || this.fastest ? null : this.picker.priority);
  readonly canPrioritize = $derived(this.priority === null || hasChoice(this.#lists.transcription));

  #memo(): Memo { return structuredClone($state.snapshot({ choice: this.choice, maps: this.maps, picker: this.picker })) as Memo; }
  #restore(memo: Memo) { ({ choice: this.choice, maps: this.maps, picker: this.picker } = structuredClone(memo)); }

  #setChain(step: TaskType, [main, ...backups]: string[]) {
    if (step === 'transcription') Object.assign(this.choice, { transcriptionDefaultModel: main, transcriptionFallbacks: backups });
    else Object.assign(this.choice, { cleanupDefaultModel: main, cleanupFallbacks: backups });
  }

  /** Lets the picker put these steps in order from now on, because someone changed something about them. */
  #take(steps: readonly TaskType[]) {
    this.picker = { ...this.picker, saved: { ...this.picker.saved, ...Object.fromEntries(steps.map(step => [step, this.chain(step)])) } };
  }
  #isTaken(step: TaskType): boolean { return this.picker.saved[step].length > 0; }
  /** What is saved with a change: only the steps that the picker has put in order. */
  #kept(): PickerSettings {
    const saved = { transcription: this.#isTaken('transcription') ? this.chain('transcription') : [], cleanup: this.#isTaken('cleanup') ? this.chain('cleanup') : [] };
    return { ...this.picker, saved };
  }

  /** The order for a step, worked out from what is connected now. The old one stays when nothing can do the step. */
  #arrange(step: TaskType, { main = this.isPicked(step) ? this.chain(step)[0] : null, local = this.localModel(step) }: { main?: string | null; local?: string | null } = {}): string[] {
    if (!this.#isTaken(step)) {
      const chain = this.chain(step);
      if (local === this.localModel(step)) return chain;
      const next = [...new Set([...chain.map(id => (isCloudModel(id) ? id : local)), local])].filter(id => id !== null);
      return next.length ? next : chain;
    }
    const next = plan(step, this.#lists[step], this.picker, { main, local, compare: step === 'transcription' && this.choice.dualTranscription });
    return next.length ? next : this.chain(step);
  }
  #rearrange(steps: readonly TaskType[] = STEPS): boolean {
    let changed = false;
    for (const step of steps) {
      const [before, next] = [this.chain(step), this.#arrange(step)];
      if (next.join('\n') === before.join('\n')) continue;
      this.#setChain(step, next);
      changed = true;
    }
    return changed;
  }

  say(notice: PageNotice | null) {
    clearTimeout(this.#noticeTimer);
    this.notice = notice;
    if (notice && !notice.error) this.#noticeTimer = setTimeout(() => { this.notice = null; }, NOTICE_MS);
  }
  /**
   * Runs a change without letting an older mode do more than before. It does not wake up because another model arrived,
   * and it does not take a step online that this computer did. Says so when that turns something off that was in use.
   */
  #keepingMode(work: () => void): string {
    const { mode } = this.choice;
    const raced = this.fastest;
    const home = STEPS.filter(step => !this.#leavesHome(step));
    work();
    const stays = home.find(step => this.#leavesHome(step));
    if (this.choice.mode !== mode || mode === 'manual' || !(stays || (!raced && this.fastest))) return '';
    this.choice.mode = 'manual';
    return raced && stays ? `The fastest provider is no longer used, so ${STEP_NAME[stays].toLowerCase()} stays on this computer.` : '';
  }
  /** Runs a change, saves it, and offers the way back when it says something. */
  #change(work: () => void, text = '', use?: PageNotice['use']) {
    if (this.conflict) return;
    const undo = this.#memo();
    text = this.#keepingMode(work) || text;
    this.say(text ? { text, undo, use } : null);
    void this.#save();
  }
  undo() {
    const memo = this.notice?.undo;
    if (!memo || this.conflict) return;
    this.#restore(memo);
    this.say(null);
    void this.#save();
  }

  setPriority(priority: Priority) {
    const back = this.isPicked('transcription');
    this.#change(() => {
      this.picker = { ...(back ? released('transcription', this.picker) : this.picker), priority };
      this.choice.mode = 'manual';
      this.#take(['transcription']);
      this.#rearrange(['transcription']);
    }, back ? 'Speech is automatic again.' : '');
  }

  /** `null` hands the step back to the picker. */
  pick(step: TaskType, id: string | null, text = '') {
    this.#change(() => {
      if (step === 'cleanup') this.choice.cleanupEnabled = true;
      this.picker = id ? { ...this.picker, picked: [...this.picker.picked.filter(other => other !== step), step] } : released(step, this.picker);
      this.choice.mode = 'manual';
      this.#take([step]);
      this.#setChain(step, this.#arrange(step, { main: id, ...(id && !isCloudModel(id) && { local: id }) }));
    }, text);
  }
  turnCleanupOff() { this.#change(() => { this.choice.cleanupEnabled = false; }); }

  /** A typed model ID, with or without its provider in front. */
  pickTyped(step: TaskType, raw: string) {
    const typed = raw.trim();
    const main = splitModelId(this.chain(step)[0])?.provider;
    const provider = main && isCloudModel(this.chain(step)[0]) ? main : this.connected[0] ?? 'groq';
    // Some providers have a slash in their model names, such as "openai/gpt-oss-120b" at Groq.
    const known = this.options(step).find(model => model.id === typed || splitModelId(model.id)?.model === typed)?.id;
    const parsed = splitModelId(typed);
    const id = known ?? (parsed && (this.connected.includes(parsed.provider) || !this.connected.length) ? typed : typed && modelId(provider, typed));
    if (id) this.pick(step, id);
  }

  isBackup(step: TaskType, id: string): boolean { return this.chain(step).indexOf(id) > 0; }
  setBackup(step: TaskType, id: string, use: boolean) {
    if (this.chain(step)[0] === id) return;
    this.#change(() => {
      if (!isCloudModel(id)) return this.#setChain(step, this.#arrange(step, { local: use ? id : null }));
      this.#know([step], id);
      this.picker = withBackup(step, id, use, this.picker);
      this.#take([step]);
      this.#rearrange([step]);
    });
    if (use && !this.chain(step).includes(id)) this.say({ text: `Add a ${providerDisplayLabel(splitModelId(id)!.provider)} key to use this model.` });
  }

  backToAutomatic() {
    this.#change(() => {
      this.picker = automatic(this.picker.priority);
      this.choice.mode = 'manual';
      this.#take(STEPS);
      this.#rearrange();
    }, 'Everything is automatic again.');
  }

  setCompare(on: boolean) {
    this.#change(() => {
      this.choice.dualTranscription = on;
      this.#rearrange(['transcription']);
    }, on ? COMPARE_COST : '');
  }
  readonly canCompare = $derived(this.choice.dualTranscription || this.chain('transcription').filter(id => this.#exists('transcription', id)).length > 1);

  setFastest(on: boolean) { this.#change(() => { this.choice.mode = on ? 'fastest' : 'manual'; }); }

  /** Models of a provider that the page knows, newest addition last. */
  modelsOf(provider: ProviderId): { id: string; label: string; steps: TaskType[]; added: boolean }[] {
    const rows = new Map<string, { id: string; label: string; steps: TaskType[]; added: boolean }>();
    for (const step of STEPS) {
      for (const model of candidates(step, this.#source([provider], step))) {
        const row = rows.get(model.id);
        if (row) row.steps.push(step);
        else rows.set(model.id, { id: model.id, label: model.label, steps: [step], added: model.added });
      }
    }
    return [...rows.values()];
  }

  /** What a provider says it offers beyond the models that are on its list anyway. */
  offered(provider: ProviderId): Offered[] {
    const rows = new Map<string, Offered>();
    for (const step of STEPS) {
      for (const row of [...discoveredRows(this.#context(step)), ...unverifiedRows(this.#context(step))]) {
        if (row.provider !== provider) continue;
        const known = rows.get(row.id);
        if (known) known.steps.push(step);
        else rows.set(row.id, { model: row.id, label: row.label, steps: [step] });
      }
    }
    return [...rows.values()];
  }

  readonly #tracked = $derived(trackedIds(STEPS.flatMap(step => this.chain(step)).filter(Boolean), CATALOG));
  /** Asks a provider again what it offers, for someone who is looking at its models. */
  refreshModels(provider: ProviderId) {
    if (customProvider(provider) || !this.keys[provider] || Date.now() - (modelCatalogStore.cache[provider]?.lastAttemptAt ?? 0) < FRESH_MS) return;
    void refreshCatalog(provider, this.#tracked).catch(error => console.error('refresh model list failed', error));
  }

  /** Remembers a model for these steps, so menus list it. */
  #know(steps: readonly TaskType[], id: string) {
    this.maps = { ...this.maps, ...Object.fromEntries(steps.map(step => [step, withModels(this.maps[step], [id])])) };
  }
  addModel(provider: ProviderId, model: string, steps: TaskType[], label = model) {
    const id = modelId(provider, model);
    const isNew = steps.filter(step => !candidates(step, this.#source([provider], step)).some(known => known.id === id));
    if (!isNew.length) return this.say({ text: `${label} is already on the list.` });
    if (provider === 'openrouter' && isNew.includes('cleanup')) void this.#loadPrices();
    const step = isNew.find(entry => entry === 'cleanup' && this.isOn('cleanup')) ?? isNew[0];
    this.#change(() => {
      this.#know(isNew, id);
      // Someone who adds a model wants it used. It waits behind the ones the picker trusts.
      for (const entry of isNew) this.picker = withBackup(entry, id, true, this.picker);
      this.#take(isNew);
      this.#rearrange(isNew);
    }, `${label} is added.`, { step, id });
  }
  removeModel(id: string) {
    const { provider, model } = splitModelId(id)!;
    this.#change(() => {
      this.#take(STEPS.filter(step => this.chain(step).includes(id)));
      const drop = (step: TaskType) => ({ ...this.maps[step], [provider]: (this.maps[step][provider] ?? []).filter(other => other !== model) });
      this.maps = { transcription: drop('transcription'), cleanup: drop('cleanup') };
      const without = (ids: string[]) => ids.filter(other => other !== id);
      this.picker = {
        ...this.picker,
        picked: this.picker.picked.filter(step => this.chain(step)[0] !== id),
        on: { transcription: without(this.picker.on.transcription), cleanup: without(this.picker.on.cleanup) },
        off: { transcription: without(this.picker.off.transcription), cleanup: without(this.picker.off.cleanup) },
      };
      this.#rearrange();
    }, `${this.label(id)} is removed.`);
  }
  useModel(step: TaskType, id: string) { this.pick(step, id, `${this.label(id)} does your ${STEP_NAME[step].toLowerCase()} now.`); }

  /** Whatever was connected or changed may now be used. `text` is what there is to say about it, and a new key for a provider that was there already is not a reason to use anything else. */
  providerAdded(id: ProviderId, text = '', isNew = true) {
    if (this.conflict) return;
    const undo = this.#memo();
    const was = this.#now.transcription[0];
    if (isNew) this.#take(STEPS);
    let changed = false;
    this.#keepingMode(() => { changed = this.#rearrange(); });
    const first = this.chain('transcription')[0];
    const name = providerDisplayLabel(id);
    if (was && !isCloudModel(was) && isCloudModel(first) && this.trouble(id) === null) {
      // Undo has to say that this computer was asked for, or the picker would move speech away again.
      const kept = STEPS.filter(step => !isCloudModel(step === 'transcription' ? undo.choice.transcriptionDefaultModel : undo.choice.cleanupDefaultModel) && !undo.picker.picked.includes(step));
      undo.picker = { ...undo.picker, picked: [...undo.picker.picked, ...kept] };
      this.say({ text: `Speech now goes to ${providerDisplayLabel(splitModelId(first)!.provider)}.`, undo });
    } else {
      const own = this.isPicked('transcription') && splitModelId(first)?.provider !== id ? plan('transcription', this.#lists.transcription.filter(model => model.provider === id), automatic(this.picker.priority))[0] : undefined;
      this.say(own ? { text: text || `${name} is added.`, use: { step: 'transcription', id: own } } : text ? { text } : null);
    }
    if (changed || isNew) void this.#save();
  }

  /** After a provider was added or edited. An edit can take away a model that was in use, and the backend then put the next one in its place. */
  async providerChanged() {
    const before = { transcription: this.chain('transcription'), cleanup: this.chain('cleanup') };
    await this.load({ own: true });
    const moved = STEPS.filter(step => this.chain(step).join('\n') !== before[step].join('\n'));
    if (!moved.length) return;
    // Nobody picked the provider that took over.
    const provider = (chain: string[]) => splitModelId(chain[0])?.provider;
    this.picker = { ...this.picker, picked: this.picker.picked.filter(step => provider(this.chain(step)) === provider(before[step])) };
    // The page would otherwise take the new order for one that was chosen somewhere else.
    await this.#save();
  }

  async removeProvider(id: ProviderId) {
    const name = providerDisplayLabel(id);
    const own = !!customProvider(id);
    // Deleting a server also takes it out of the saved order, so where it was used is read first.
    const uses = (model: string) => splitModelId(model)?.provider === id;
    const picked = this.picker.picked.filter(step => !uses(this.chain(step)[0]));
    try {
      await (own ? invoke('delete_custom_provider', { provider: id }) : removeProviderKey(id as (typeof PROVIDER_ORDER)[number]));
      this.#take(STEPS.filter(step => this.chain(step).some(uses)));
      if (own) await this.load({ own });
      this.keys = { ...this.keys, [id]: false };
      this.picker = withoutProvider(id, { ...this.picker, picked });
      this.#rearrange();
      this.say({ text: `${name} is removed.` });
      await this.#save();
    } catch (error) {
      this.say({ text: formatIpcError(error, `Could not remove ${name}`), error: true });
    }
  }

  // ---- This computer ----

  /** Whether a model can run here now. Cleanup models also need their engine. */
  isHere(step: TaskType, id: string): boolean { return isInstalled({ task: step, id, sizeMb: 0 }); }
  /** The model on this computer that a step uses or falls back to. Its files can be missing. */
  localModel(step: TaskType): string | null { return this.chain(step).find(id => !isCloudModel(id)) ?? null; }
  /** Models that can be put on this computer, with the ones that do not know the spoken language left out unless they are used. */
  localOptions(step: TaskType) {
    const used = this.localModel(step);
    const known = step === 'transcription' ? localSttStore.models.filter(model => model.engine_type !== 'ctc_booster') : localLlmStore.models;
    return known
      .filter(model => localModelOffered({ supported: this.localSupported }, step, model.id))
      .filter(model => step === 'cleanup' || model.is_downloaded || used === modelId('local', model.id) || supportsLocalLanguage(model.id, { language: this.language, localModels: localSttStore.models }))
      .map(model => ({
        id: modelId('local', model.id), label: this.label(modelId('local', model.id)), sizeMb: model.size_mb,
        here: model.is_downloaded, busy: isDownloading({ task: step, id: model.id, sizeMb: 0 }), system: 'install_kind' in model && model.install_kind === 'system_managed',
      }));
  }
  readonly appleCleanup = $derived(appleIntelligenceSupported(appleIntelligence.status));

  /** The pair that keeps dictation going without internet: what is used now, else what is here, else the lightest that fits. */
  readonly offline = $derived.by<LocalPair>(() => {
    const options = { language: this.language, localModels: localSttStore.models };
    const presets = buildPresets({ ...this.keys } as KeyStatus, this.hardware, this.localSupported, { ...options, localOnly: true, installedLocal: { transcription: [], cleanup: [] } }).filter(preset => preset.target);
    const target = (presets.find(preset => preset.id === 'local-fastest') ?? presets[0])?.target;
    const pick = (step: TaskType, best: string | null | undefined) => {
      const offered = this.localOptions(step).filter(model => step === 'cleanup' || supportsLocalLanguage(localName(model.id), options));
      const here = offered.filter(model => this.isHere(step, localName(model.id)));
      return this.localModel(step) ?? here.find(model => model.id === best)?.id ?? here[0]?.id
        ?? offered.find(model => model.id === best)?.id ?? (step === 'transcription' ? [...offered].sort((a, b) => a.sizeMb - b.sizeMb)[0]?.id : null) ?? null;
    };
    return { transcription: pick('transcription', target?.transcriptionDefaultModel), cleanup: this.choice.cleanupEnabled ? pick('cleanup', target?.cleanupDefaultModel) : null };
  });
  /** On when a model that is here steps in, or does the work itself. */
  readonly localOn = $derived(STEPS.some(step => { const id = this.localModel(step); return id !== null && this.isOn(step) && this.#exists(step, id); }));
  /** The local model does a step because it was chosen or nothing else can, so it is more than a backup. */
  readonly localLeads = $derived(STEPS.some(step => {
    const first = this.isOn(step) && this.chain(step).find(id => this.#exists(step, id));
    return first && !isCloudModel(first);
  }));

  #required(pair: LocalPair): RequiredLocalModel[] {
    return STEPS.flatMap(task => {
      const id = pair[task];
      if (!id || !isLocalId(id)) return [];
      return [{ task, id: localName(id), sizeMb: this.localOptions(task).find(model => model.id === id)?.sizeMb ?? 0 }];
    });
  }
  #toDownload(pair: LocalPair) { return this.#required(pair).filter(model => !isInstalled(model)); }
  /** What a download would still fetch, in megabytes. */
  readonly downloadMb = $derived.by(() => {
    const missing = this.#toDownload(this.offline);
    const files = missing.filter(model => !this.localOptions(model.task).some(entry => entry.id === modelId('local', model.id) && entry.here));
    const engine = missing.some(model => model.task === 'cleanup') && !localLlmStore.runtime?.installed ? localLlmStore.runtime?.approx_download_mb ?? 0 : 0;
    return files.reduce((sum, model) => sum + model.sizeMb, engine);
  });
  readonly downloading = $derived(presetDownload.pending !== null);

  /** What the order becomes once these models are here, in the form that also works while the page is closed. */
  #offlinePreset(pair: LocalPair): Preset {
    const leads = STEPS.some(step => pair[step] && !isCloudModel(this.chain(step)[0]));
    const [speech, cleanup] = leads
      ? STEPS.map(step => this.#withLocal(step, pair[step] ?? this.localModel(step)))
      : STEPS.map(step => (pair[step] ? [pair[step]] : []));
    return {
      id: leads ? 'local-chosen' : 'fallback-chosen', kind: 'preset', name: '', tagline: '', position: 0, offline: false,
      target: {
        transcriptionDefaultModel: speech[0] ?? '', transcriptionFallbacks: speech.slice(1), dualTranscription: this.choice.dualTranscription,
        cleanupEnabled: this.choice.cleanupEnabled, cleanupDefaultModel: cleanup[0] ?? null, cleanupFallbacks: cleanup.slice(1),
        requiredLocalModels: this.#required(pair),
      },
    };
  }
  /** The order with another model on this computer. When the old one did the work itself, the new one takes that over. */
  #withLocal(step: TaskType, id: string | null): string[] {
    const first = this.chain(step)[0];
    return this.#arrange(step, { local: id, ...(this.isPicked(step) ? { main: id && !isCloudModel(first) ? id : first } : {}) });
  }
  #useLocal(pair: LocalPair) { for (const step of STEPS) if (pair[step]) this.#setChain(step, this.#withLocal(step, pair[step])); }

  /** Downloads what is missing and uses the models as soon as they are here. */
  startOffline(pair: LocalPair = this.offline) {
    if (this.conflict) return;
    const missing = this.#toDownload(pair);
    if (!missing.length) return this.#change(() => this.#useLocal(pair));
    presetDownload.start(this.#offlinePreset(pair), missing, this.choice.cleanupEnabled, this.#chosen());
  }
  stopOffline() {
    const required = presetDownload.preset?.target?.requiredLocalModels ?? [];
    presetDownload.clear();
    for (const model of required) if (isDownloading(model)) void localModelDownloads[model.task].cancel(model.id);
  }
  setOffline(on: boolean) {
    if (on) return this.startOffline();
    this.#change(() => { for (const step of STEPS) this.#setChain(step, this.#arrange(step, { local: null })); });
  }
  /** Chooses the model for one step on this computer, and downloads it first when it is not here. */
  pickLocal(step: TaskType, id: string) {
    if (this.localModel(step) !== id) this.startOffline({ transcription: null, cleanup: null, [step]: id });
  }
  async deleteLocal(step: TaskType, id: string) {
    await localModelDownloads[step].delete(localName(id));
    const gone = !(step === 'transcription' ? localSttStore : localLlmStore).models.some(model => model.id === localName(id) && model.is_downloaded);
    if (!gone || this.conflict || !this.chain(step).includes(id)) return;
    const other = this.localOptions(step).find(model => model.id !== id && this.isHere(step, localName(model.id)))?.id ?? null;
    if (this.chain(step)[0] === id && !other) {
      this.picker = { ...this.picker, picked: this.picker.picked.filter(entry => entry !== step) };
      this.#take([step]);
    }
    this.#setChain(step, this.#withLocal(step, other));
    await this.#save();
  }

  async testSpeed() {
    const speech = this.localModel('transcription');
    if (!speech || this.speed.running) return;
    const cleanup = this.choice.cleanupEnabled ? this.localModel('cleanup') : null;
    this.speed = { running: true, text: '' };
    try {
      const result = await invoke<{ initial_ms: number; warm_ms: number; cleanup_ms: number | null }>('benchmark_local_models', {
        speechModel: localName(speech), cleanupModel: cleanup && isLocalId(cleanup) && this.isHere('cleanup', localName(cleanup)) ? localName(cleanup) : null,
      });
      const seconds = (ms: number) => `${(ms / 1000).toFixed(1)} s`;
      this.speed = { running: false, text: `First run ${seconds(result.initial_ms)}, then ${seconds(result.warm_ms)}${result.cleanup_ms === null ? '' : `. Cleanup ${seconds(result.cleanup_ms)}`}` };
    } catch {
      this.speed = { running: false, text: 'The test could not finish. Try again when no dictation is running.' };
    }
  }

  async setMemoryPolicy(policy: LocalModelMemoryPolicy) {
    const before = this.memoryPolicy;
    this.memoryPolicy = policy;
    try { await saveSetting('local_model_memory_policy', policy); } catch (error) {
      this.memoryPolicy = before;
      this.say({ text: formatIpcError(error, 'Could not save this setting'), error: true });
    }
  }
  async setAdvanced(open: boolean) {
    this.#advancedVersion += 1;
    this.advanced = open;
    try { await saveSetting('advanced_model_ui', open); } catch (error) { console.error('save advanced_model_ui failed', error); }
  }

  // ---- Loading and saving ----

  readonly #chosen = () => ({ speech: this.choice.transcriptionDefaultModel, cleanup: this.choice.cleanupDefaultModel });

  /** `own` is for a change this page made through another command, so the new order does not count as chosen somewhere else. */
  async load({ readOnly = false, own = false } = {}) {
    await presetDownload.saving;
    const [version, cleanupVersion, advancedVersion] = [this.#agentVersion, appStore.cleanupChangeVersion, this.#advancedVersion];
    const applyCustomProviders = beginCustomProviderRefresh();
    void refreshAppleIntelligence();
    const [all, keys] = await Promise.all([loadSettingsSnapshot(), loadKeyStatus(), refreshLocalModels(), refreshLocalLlmModels(), refreshLocalLlmRuntimeInfo()]);
    applyCustomProviders(all.custom_providers ?? []);
    hydrateCatalogCache(all.provider_model_cache);
    this.keys = keys;
    this.language = all.transcription_language ?? 'en';
    this.memoryPolicy = all.local_model_memory_policy ?? this.memoryPolicy;
    cleanupPromptStore.override = typeof all.cleanup_prompt_override === 'string' ? all.cleanup_prompt_override : '';
    if (typeof all.advanced_model_ui === 'boolean' && advancedVersion === this.#advancedVersion) this.advanced = all.advanced_model_ui;
    if (version === this.#agentVersion && cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = all.cleanup_enabled !== false;

    const { choice, maps, changed } = readChoice(all);
    this.choice = choice;
    this.maps = maps;
    this.#baseline = this.#snapshot(all);
    const chains = { transcription: this.chain('transcription'), cleanup: this.chain('cleanup') };
    this.picker = own ? this.#kept() : readPicker(all.model_picker, chains, this.#lists, choice.dualTranscription);
    this.#savedMemo = this.#memo();
    presetDownload.compare(this.#chosen());
    if (this.maps.cleanup.openrouter?.some(model => !CATALOG.some(entry => entry.provider === 'openrouter' && entry.id === model))) void this.#loadPrices();
    // Something better may be connected since the last time. Steps that nobody handed to the picker stay as they are.
    const better = !readOnly && !own && this.#rearrange(STEPS.filter(step => !this.isPicked(step)));
    if (!readOnly && !own && (changed || better)) await this.#save();
    void refreshLocalState();
    void refreshLocalLlmState();
    void refreshTranscriptionModel();
    if (version === this.#agentVersion) this.conflict = false;
  }

  /** After a change made somewhere else, once someone asks for it. */
  async reload() {
    this.say(null);
    await this.#saves.catch(() => {});
    await this.load({ readOnly: true });
  }

  #snapshot(all: SettingsSnapshot) { return { ...modelSnapshot(all), model_picker: all.model_picker ?? null }; }

  #save(): Promise<void> {
    this.picker = this.#kept();
    this.maps = { transcription: withModels(this.maps.transcription, this.chain('transcription')), cleanup: withModels(this.maps.cleanup, this.chain('cleanup')) };
    const waiting = presetDownload.preset?.target?.requiredLocalModels;
    presetDownload.rebase(this.#chosen(), waiting && this.#offlinePreset(pairOf(waiting)));
    const memo = this.#memo();
    const values = { ...choiceValues(memo.choice, memo.maps), model_picker: memo.picker };
    const saveVersion = ++this.#saveVersion;
    const write = async () => {
      if (!this.#baseline || this.conflict) return;
      const [version, cleanupVersion] = [this.#agentVersion, ++appStore.cleanupChangeVersion];
      try {
        await invoke('save_model_settings_if_unchanged', { expected: this.#baseline, values });
        this.#baseline = values;
        this.#savedMemo = memo;
        window.dispatchEvent(new Event('verenu:models-changed'));
        if (version === this.#agentVersion && cleanupVersion === appStore.cleanupChangeVersion) appStore.cleanupEnabled = values.cleanup_enabled;
        void refreshTranscriptionModel();
        window.dispatchEvent(new Event('verenu:setting-saved'));
      } catch (error) {
        console.error('save models failed', error);
        if (String(error).includes('changed while you were editing')) this.conflict = true;
        // A newer choice is still on its way and includes this one.
        else if (saveVersion === this.#saveVersion && this.#savedMemo) {
          this.#restore(this.#savedMemo);
          presetDownload.rebase(this.#chosen());
          this.say({ text: 'Could not save this choice. Try again.', error: true });
        }
      }
    };
    return (this.#saves = this.#saves.then(write, write));
  }

  async #loadPrices() {
    if (this.#prices) return;
    try {
      this.#prices = await invoke<PricingSnapshot>('get_insights_pricing');
      rememberPricing(this.#prices);
    } catch (error) { console.warn('load model prices failed', error); }
  }

  /** Call once while the page is being created. */
  start(): () => void {
    const detach = presetDownload.attach(this.#page);
    const listeners: [string, (event: Event) => void][] = [
      ['verenu:agent-settings-changed', event => {
        const keys = (event as CustomEvent<string[] | null>).detail;
        this.#agentVersion += 1;
        if (!keys || keys.some(key => RELATED_KEYS.includes(key))) this.conflict = true;
        void loadKeyStatus().then(status => { this.keys = status; }).catch(error => console.error('refresh key status failed', error));
      }],
      ['verenu:api-key-saved', event => this.#setKey(event, true)],
      ['verenu:api-key-deleted', event => this.#setKey(event, false)],
    ];
    for (const [name, listener] of listeners) window.addEventListener(name, listener);
    invoke<boolean>('local_models_supported_on_this_platform').then(supported => { this.localSupported = supported !== false; }).catch(error => console.error('check local model support failed', error));
    void getHardware().then(hardware => { this.hardware = hardware; });
    this.load().catch(error => console.error('load models failed', error)).finally(() => { this.hydrated = true; });

    $effect(() => {
      const tracked = this.#tracked;
      const keys = this.keys as KeyStatus;
      if (this.hydrated) untrack(() => refreshStaleCatalogs(keys, tracked).catch(error => console.error('refresh model lists failed', error)));
    });
    $effect(() => {
      const ready = presetDownload.ready;
      if (!ready || !this.hydrated || this.conflict || !presetDownload.belongsTo(this.#page)) return;
      untrack(() => {
        const required = ready.preset.target!.requiredLocalModels;
        presetDownload.clear();
        if (!required.every(isInstalled)) return;
        this.#change(() => this.#useLocal(pairOf(required)));
      });
    });
    return () => {
      clearTimeout(this.#noticeTimer);
      detach();
      for (const [name, listener] of listeners) window.removeEventListener(name, listener);
    };
  }
  #setKey(event: Event, saved: boolean) {
    const provider = (event as CustomEvent<{ provider?: ProviderId } | null>).detail?.provider;
    if (provider) this.#keepingMode(() => { this.keys = { ...this.keys, [provider]: saved }; });
  }
}
