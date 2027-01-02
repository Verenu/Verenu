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

type Pending = { preset: Preset; cleanupWas: boolean; chosen: Chosen; missing: RequiredLocalModel[]; engineMb: number };
export type Chosen = { speech: string; cleanup: string };
type Page = { saved: () => Promise<void> };

class PresetDownload {
  pending = $state.raw<Pending | null>(null);
  ready = $state.raw<Pending | null>(null);
  failed = $state(false);
  saving: Promise<void> = Promise.resolve();
  #page: Page | null = null;

  get preset(): Preset | null { return (this.pending ?? this.ready)?.preset ?? null; }

  get progress(): number {
    if (!this.pending) return this.ready ? 1 : 0;
    const { missing, engineMb } = this.pending;
    const parts = missing.map(model => {
      const store = model.task === 'transcription' ? localSttStore : localLlmStore;
      const here = store.models.some(entry => entry.id === model.id && entry.is_downloaded);
      const unpacking = (store.downloadStage[model.id] ?? 'downloading') !== 'downloading';
      return [model.sizeMb, here ? 1 : unpacking ? 0.99 : store.downloadProgress[model.id]?.progress ?? 0];
    });
    if (engineMb) parts.push([engineMb, localLlmStore.runtime?.installed ? 1 : localLlmStore.runtimeDownloadProgress?.progress ?? 0]);
    const total = parts.reduce((sum, [size]) => sum + size, 0);
    return total ? parts.reduce((sum, [size, done]) => sum + size * done, 0) / total : 0;
  }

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

  belongsTo(page: Page): boolean { return this.#page === page; }

  clear(): void { this.pending = this.ready = null; this.failed = false; }

  rebase(chosen: Chosen, preset?: Preset): void {
    for (const waiting of [this.pending, this.ready]) if (waiting) Object.assign(waiting, { chosen }, preset && { preset });
  }

  usable(pending: Pending, now: Chosen): boolean {
    return !isOutdated(pending, now) && pending.preset.target!.requiredLocalModels.every(isInstalled);
  }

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
        const now = { speech: migrateSpeechModelId(all.transcription_default_model ?? chosen.speech), cleanup: migrateCleanupModelId(all.cleanup_default_model ?? chosen.cleanup) };
        if (!await onDisk(preset.target!.requiredLocalModels) || !this.usable(left, now)) return;
        const values = presetValues(preset, all, cleanupWas);
        const version = ++appStore.cleanupChangeVersion;
        try {
          await invoke('save_model_settings_if_unchanged', { expected: modelSnapshot(all), values });
        } catch (error) {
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

function isOutdated({ preset, chosen }: Pending, now: Chosen): boolean {
  return !preset.id.startsWith('fallback-') && (now.speech !== chosen.speech || now.cleanup !== chosen.cleanup);
}

export const presetDownload = new PresetDownload();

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
