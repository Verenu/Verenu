import { localLlmStore, refreshLocalLlmModels, refreshLocalLlmRuntimeInfo } from '../../localLlmStore.svelte';
import { localSttStore, refreshLocalModels } from '../../localSttStore.svelte';
import { loadSettingsSnapshot, SETTINGS_SAVE_ERROR_EVENT } from '../../settings';
import { appStore } from '../../stores.svelte';
import { invoke } from '../../tauri';
import { refreshTranscriptionModel } from '../../transcriptionModelStore.svelte';
import { localModelDownloads } from './localModelDownloads';
import { modelSnapshot, presetValues } from './modelChoice';
import type { Preset, RequiredLocalModel } from './modelPresets';

type Pending = { preset: Preset; cleanupWas: boolean };
type Page = { reload: () => void };

/**
 * An on-device preset that is used as soon as its files are here. It lives outside the Models & providers page, so
 * leaving that page does not lose the choice. The page takes over when it is open, because it may hold newer edits.
 */
class PresetDownload {
  /** Downloading now. */
  pending = $state.raw<Pending | null>(null);
  /** Downloaded, and waiting for the open page to use it. */
  ready = $state.raw<Pending | null>(null);
  #page: Page | null = null;

  get preset(): Preset | null { return (this.pending ?? this.ready)?.preset ?? null; }

  /** The open page calls this and picks up `ready` itself. The returned function gives the work back. */
  attach(page: Page): () => void {
    this.#page = page;
    return () => {
      if (this.#page !== page) return;
      this.#page = null;
      const left = this.ready;
      this.ready = null;
      if (left) void this.#save(left);
    };
  }

  /** False for a page that is still animating out after a newer one opened. */
  belongsTo(page: Page): boolean { return this.#page === page; }

  clear(): void { this.pending = this.ready = null; }

  start(preset: Preset, missing: RequiredLocalModel[], cleanupWas: boolean): void {
    const pending = { preset, cleanupWas };
    this.ready = null;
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
    })).catch(() => [false]).then((done) => {
      if (stopped()) return;
      this.pending = null;
      if (!done.every(Boolean)) return;
      if (this.#page) this.ready = pending;
      else void this.#save(pending);
    });
  }

  async #save({ preset, cleanupWas }: Pending): Promise<void> {
    try {
      for (let attempt = 0; ; attempt += 1) {
        const all = await loadSettingsSnapshot();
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
      this.#page?.reload();
    } catch (error) {
      console.error('use downloaded models failed', error);
      window.dispatchEvent(new CustomEvent(SETTINGS_SAVE_ERROR_EVENT, { detail: 'The models are downloaded, but Verenu could not switch to them. Open Models & providers and try again.' }));
    }
  }
}

export const presetDownload = new PresetDownload();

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
