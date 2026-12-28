import { localLlmStore, refreshLocalLlmModels, refreshLocalLlmRuntimeInfo } from '../../localLlmStore.svelte';
import { localSttStore, refreshLocalModels } from '../../localSttStore.svelte';
import { loadSettingsSnapshot, SETTINGS_SAVE_ERROR_EVENT } from '../../settings';
import { appStore } from '../../stores.svelte';
import { invoke } from '../../tauri';
import { refreshTranscriptionModel } from '../../transcriptionModelStore.svelte';
import { localModelDownloads } from './localModelDownloads';
import { modelSnapshot, PICKED, presetValues } from './modelChoice';
import type { Preset, RequiredLocalModel } from './modelPresets';
import { migrateCleanupModelId, migrateSpeechModelId } from './models';

/** `chosen` is what was in use when the download started, to notice a newer choice made elsewhere. */
type Pending = { preset: Preset; missing: RequiredLocalModel[]; cleanupWas: boolean; chosen: Chosen };
export type Chosen = { speech: string; cleanup: string };
/** `saved` ends when everything the page has asked to save so far is done. */
type Page = { saved: () => Promise<void> };

/**
 * An on-device preset that is used as soon as its files are here. It lives outside the Models & providers page, so
 * leaving that page does not lose the choice. The page takes over when it is open, because it may hold newer edits.
 */
class PresetDownload {
  /** Downloading now. */
  pending = $state.raw<Pending | null>(null);
  /** Downloaded, and waiting for the open page to use it. */
  ready = $state.raw<Pending | null>(null);
  /** Saves that outlive a page that closed. Whoever saves next waits for them, so two never save at once. */
  saving: Promise<void> = Promise.resolve();
  #page: Page | null = null;

  get preset(): Preset | null { return (this.pending ?? this.ready)?.preset ?? null; }

  /** The open page calls this and picks up `ready` itself. The returned function gives the work back. */
  attach(page: Page): () => void {
    if (this.#page) this.#after(this.#page.saved);
    this.#page = page;
    return () => {
      if (this.#page !== page) return;
      this.#page = null;
      this.#after(page.saved);
      const left = this.ready;
      this.ready = null;
      if (left) this.#after(() => this.#save(left));
    };
  }

  #after(work: () => Promise<void>): void {
    this.saving = this.saving.then(work).catch(() => {});
  }

  /** False for a page that is still animating out after a newer one opened. */
  belongsTo(page: Page): boolean { return this.#page === page; }

  clear(): void { this.pending = this.ready = null; }

  /** The page changed these itself, for example because a model was deleted. That does not count as a newer choice. */
  rebase(chosen: Chosen): void {
    if (this.pending) this.pending.chosen = chosen;
    if (this.ready) this.ready.chosen = chosen;
  }

  /** Whether a finished download may still be used: nothing newer was chosen, and none of its models were deleted since. */
  usable(pending: Pending, now: Chosen): boolean {
    return !isOutdated(pending, now) && pending.preset.target!.requiredLocalModels.every(isInstalled);
  }

  /** The page read the saved models again. A difference it did not make itself is a newer choice. */
  compare(now: Chosen): void {
    const waiting = this.pending ?? this.ready;
    if (waiting && isOutdated(waiting, now)) this.clear();
  }

  start(preset: Preset, missing: RequiredLocalModel[], cleanupWas: boolean, chosen: Chosen): void {
    const pending = { preset, missing, cleanupWas, chosen };
    this.ready = null;
    this.pending = pending;
    const stopped = () => this.pending !== pending;
    /** Someone can also cancel one of the two in the sidebar. The other is of no use without it, so it stops too. After a fault it goes on, to use later. */
    const lost = (model: RequiredLocalModel) => {
      if (stopped()) return false;
      this.pending = null;
      if (model.task === 'transcription' && localSttStore.downloadError[model.id]) return false;
      for (const other of missing) if (other !== model && isDownloading(other)) void localModelDownloads[other.task].cancel(other.id);
      return false;
    };
    void Promise.all((['transcription', 'cleanup'] as const).map(async (task) => {
      for (const model of missing.filter(entry => entry.task === task)) {
        if (stopped()) return false;
        if (!isDownloading(model) && !await localModelDownloads[task].download(model.id)) return lost(model);
        while (!isInstalled(model)) {
          if (stopped()) return false;
          if (!isDownloading(model)) {
            if (task === 'transcription') await refreshLocalModels();
            else await Promise.all([refreshLocalLlmModels(), refreshLocalLlmRuntimeInfo()]);
            if (!isInstalled(model)) return lost(model);
            break;
          }
          await new Promise(resolve => setTimeout(resolve, 200));
        }
      }
      return true;
    })).then(async (done) => {
      return [done.every(Boolean) && await onDisk(preset.target!.requiredLocalModels)];
    }).catch(() => [false]).then((done) => {
      if (stopped()) return;
      this.pending = null;
      if (!done.every(Boolean)) return;
      if (this.#page) this.ready = pending;
      else this.#after(() => this.#save(pending));
    });
  }

  async #save(left: Pending): Promise<void> {
    const { preset, cleanupWas, chosen } = left;
    try {
      for (let attempt = 0; ; attempt += 1) {
        const all = await loadSettingsSnapshot();
        // The page resolves older names of a model the same way.
        const now = { speech: migrateSpeechModelId(all.transcription_default_model ?? chosen.speech), cleanup: migrateCleanupModelId(all.cleanup_default_model ?? chosen.cleanup) };
        if (!await onDisk(preset.target!.requiredLocalModels) || !this.usable(left, now)) return;
        const values = presetValues(preset, all, cleanupWas);
        const version = ++appStore.cleanupChangeVersion;
        try {
          await invoke('save_model_settings_if_unchanged', { expected: modelSnapshot(all), values });
        } catch (error) {
          // Something else was saved between reading and writing. Its result is the new starting point.
          if (attempt < 2 && String(error).includes('changed while you were editing')) continue;
          throw error;
        }
        if (version === appStore.cleanupChangeVersion) appStore.cleanupEnabled = values.cleanup_enabled;
        break;
      }
      void refreshTranscriptionModel();
      window.dispatchEvent(new Event('verenu:models-changed'));
      window.dispatchEvent(new Event('verenu:setting-saved'));
    } catch (error) {
      console.error('use downloaded models failed', error);
      window.dispatchEvent(new CustomEvent(SETTINGS_SAVE_ERROR_EVENT, { detail: 'The models are downloaded, but Verenu could not switch to them. Open Models & providers and try again.' }));
    }
  }
}

/** The offline backup goes with any choice, and a model picked for one step with any choice for the other. */
function isOutdated({ preset, chosen }: Pending, now: Chosen): boolean {
  if (preset.id.startsWith('fallback-')) return false;
  const matters = (task: RequiredLocalModel['task']) => preset.id !== PICKED || preset.target!.requiredLocalModels.some(model => model.task === task);
  return (matters('transcription') && now.speech !== chosen.speech) || (matters('cleanup') && now.cleanup !== chosen.cleanup);
}

export const presetDownload = new PresetDownload();

/** Files can also be removed outside Verenu, so this asks the backend. No answer counts as missing. */
async function onDisk(required: RequiredLocalModel[]): Promise<boolean> {
  const needs = (task: RequiredLocalModel['task']) => required.some(model => model.task === task);
  try {
    if (needs('transcription')) localSttStore.models = await invoke<typeof localSttStore.models>('list_local_stt_models');
    if (needs('cleanup')) {
      localLlmStore.models = await invoke<typeof localLlmStore.models>('list_local_llm_models');
      localLlmStore.runtime = await invoke<typeof localLlmStore.runtime>('get_local_llm_runtime_info');
    }
    return required.every(isInstalled);
  } catch (error) {
    console.error('check downloaded models failed', error);
    return false;
  }
}

export function isInstalled(model: RequiredLocalModel): boolean {
  return model.task === 'transcription'
    ? localSttStore.models.some(entry => entry.id === model.id && entry.is_downloaded)
    : localLlmStore.models.some(entry => entry.id === model.id && entry.is_downloaded) && localLlmStore.runtime?.installed === true;
}

function underWay(preset: Preset): RequiredLocalModel[] {
  const waiting = presetDownload.pending;
  return waiting && (waiting.preset.id === preset.id || waiting.preset.id === `fallback-${preset.id}`)
    ? waiting.missing : (preset.target?.requiredLocalModels ?? []).filter(isDownloading);
}
/** The size of the whole download, which stays the same while one file after the other arrives. */
export const downloadMb = (preset: Preset): number => underWay(preset).reduce((sum, model) => sum + model.sizeMb, 0);

/** How far the files are that this preset still needed when its download started, weighted by how large each one is. */
export function downloadPercent(preset: Preset): number {
  const models = underWay(preset);
  const total = models.reduce((sum, model) => sum + model.sizeMb, 0);
  const done = models.reduce((sum, model) => {
    const store = model.task === 'transcription' ? localSttStore : localLlmStore;
    const here = store.models.some(entry => entry.id === model.id && entry.is_downloaded);
    return sum + model.sizeMb * (here ? 1 : store.downloadProgress[model.id]?.progress ?? 0);
  }, 0);
  return total ? (done / total) * 100 : 0;
}

export function isDownloading(model: RequiredLocalModel): boolean {
  if (model.task === 'cleanup' && localLlmStore.runtime?.is_downloading) return true;
  const store = model.task === 'transcription' ? localSttStore : localLlmStore;
  return store.state.downloading_model_id === model.id || store.models.some(entry => entry.id === model.id && entry.is_downloading);
}
