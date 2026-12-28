import { localLlmStore, refreshLocalLlmModels, refreshLocalLlmRuntimeInfo } from '../../localLlmStore.svelte';
import { localSttStore, refreshLocalModels } from '../../localSttStore.svelte';
import { loadSettingsSnapshot, SETTINGS_SAVE_ERROR_EVENT } from '../../settings';
import { appStore } from '../../stores.svelte';
import { invoke } from '../../tauri';
import { refreshTranscriptionModel } from '../../transcriptionModelStore.svelte';
import { localModelDownloads } from './localModelDownloads';
import { modelSnapshot, presetValues } from './modelChoice';
import type { Preset, RequiredLocalModel } from './modelPresets';
import { migrateCleanupModelId, migrateSpeechModelId } from './models';

/**
 * `chosen` is what was in use when the download started, to notice a newer choice made elsewhere. `missing` and
 * `engineMb` are what still had to be downloaded then.
 */
type Pending = { preset: Preset; cleanupWas: boolean; chosen: Chosen; missing: RequiredLocalModel[]; engineMb: number };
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
  /** The last download stopped before its files were here, and nobody stopped it. */
  failed = $state(false);
  /** Saves that outlive a page that closed. Whoever saves next waits for them, so two never save at once. */
  saving: Promise<void> = Promise.resolve();
  #page: Page | null = null;

  get preset(): Preset | null { return (this.pending ?? this.ready)?.preset ?? null; }

  /** How far the download is, from 0 to 1, weighted by how large each file is. */
  get progress(): number {
    if (!this.pending) return this.ready ? 1 : 0;
    const { missing, engineMb } = this.pending;
    const parts = missing.map(model => {
      const store = model.task === 'transcription' ? localSttStore : localLlmStore;
      const here = store.models.some(entry => entry.id === model.id && entry.is_downloaded);
      // Checking and unpacking start counting again from nothing.
      const unpacking = (store.downloadStage[model.id] ?? 'downloading') !== 'downloading';
      return [model.sizeMb, here ? 1 : unpacking ? 0.99 : store.downloadProgress[model.id]?.progress ?? 0];
    });
    if (engineMb) parts.push([engineMb, localLlmStore.runtime?.installed ? 1 : localLlmStore.runtimeDownloadProgress?.progress ?? 0]);
    const total = parts.reduce((sum, [size]) => sum + size, 0);
    return total ? parts.reduce((sum, [size, done]) => sum + size * done, 0) / total : 0;
  }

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

  clear(): void { this.pending = this.ready = null; this.failed = false; }

  /**
   * The page changed these itself, for example because a model was deleted. That does not count as a newer choice.
   * `preset` is what to use in the end, when that changed with it.
   */
  rebase(chosen: Chosen, preset?: Preset): void {
    for (const waiting of [this.pending, this.ready]) if (waiting) Object.assign(waiting, { chosen }, preset && { preset });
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
    const engineMb = missing.some(model => model.task === 'cleanup') && !localLlmStore.runtime?.installed ? localLlmStore.runtime?.approx_download_mb ?? 0 : 0;
    const pending: Pending = { preset, cleanupWas, chosen, missing, engineMb };
    this.ready = null;
    this.failed = false;
    this.pending = pending;
    const stopped = () => this.pending !== pending;
    void Promise.all((['transcription', 'cleanup'] as const).map(async (task) => {
      for (const model of missing.filter(entry => entry.task === task)) {
        if (stopped()) return false;
        if (!isDownloading(model) && !await localModelDownloads[task].download(model.id)) return false;
        while (!isInstalled(model)) {
          if (stopped()) return false;
          if (!isDownloading(model)) {
            if (task === 'transcription') await refreshLocalModels();
            else await Promise.all([refreshLocalLlmModels(), refreshLocalLlmRuntimeInfo()]);
            if (!isInstalled(model)) return false;
            break;
          }
          await new Promise(resolve => setTimeout(resolve, 200));
        }
      }
      return true;
    })).then(async (done) => {
      return [done.every(Boolean) && await onDisk(pending.preset.target!.requiredLocalModels)];
    }).catch(() => [false]).then((done) => {
      if (stopped()) return;
      this.pending = null;
      this.failed = !done.every(Boolean);
      if (this.failed) return;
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

/** The offline backup goes with any choice. */
function isOutdated({ preset, chosen }: Pending, now: Chosen): boolean {
  return !preset.id.startsWith('fallback-') && (now.speech !== chosen.speech || now.cleanup !== chosen.cleanup);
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

export function isDownloading(model: RequiredLocalModel): boolean {
  if (model.task === 'cleanup' && localLlmStore.runtime?.is_downloading) return true;
  const store = model.task === 'transcription' ? localSttStore : localLlmStore;
  return store.state.downloading_model_id === model.id || store.models.some(entry => entry.id === model.id && entry.is_downloading);
}
