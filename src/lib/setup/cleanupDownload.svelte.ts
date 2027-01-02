import { untrack } from 'svelte';
import { invoke, type LocalLlmModelInfo } from '../tauri';
import {
  cancelPending, cancelLocalLlmModelDownload, cancelLocalLlmRuntimeDownload, downloadLocalLlmModel, droppedByUser, localLlmStore,
  refreshLocalLlmModels, refreshLocalLlmRuntimeInfo, refreshLocalLlmState,
} from '../localLlmStore.svelte';
import { appStore } from '../stores';
import { fitsHardware, type Hardware } from '../components/settings/modelPresets';

const MODELS = ['qwen2.5-3b-instruct', 'qwen2.5-1.5b-instruct', 'qwen2.5-0.5b-instruct'];
const ANDROID_MODELS = ['qwen2.5-0.5b-instruct'];

export function cleanupModelFor({ hardware, models, speechMb }: { hardware: Hardware; models: LocalLlmModelInfo[]; speechMb: number }): LocalLlmModelInfo | null {
  const fitting = (hardware.isAndroid ? ANDROID_MODELS : MODELS)
    .map((id) => models.find((model) => model.id === id))
    .filter((model): model is LocalLlmModelInfo => !!model && fitsHardware(hardware, [speechMb, model.size_mb]));
  return fitting.find((model) => model.is_downloaded) ?? fitting[0] ?? null;
}

export const cleanupModelFits = (id: string, { hardware, models, speechMb }: { hardware: Hardware; models: LocalLlmModelInfo[]; speechMb: number }): boolean => {
  const model = models.find((known) => known.id === id);
  return !model || fitsHardware(hardware, [speechMb, model.size_mb]);
};

const FLAG = 'verenu-cleanup-download';
const LEVEL_FLAG = 'verenu-cleanup-level';
const BEFORE_FLAG = 'verenu-cleanup-before';
const OFF_FLAG = 'verenu-cleanup-was-off';

function read(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}

function remove(key: string): void {
  try { localStorage.removeItem(key); } catch { }
}

function write(key: string, value: string): void {
  try { localStorage.setItem(key, value); } catch { }
}

class CleanupDownload {
  planned = $state<string | null>(read(FLAG));
  private starts = $state(0);
  private readonly starting = $derived(this.starts > 0);
  private stopping = false;
  private retry = false;
  private engineMb = $state(0);
  private ours = { model: false, engine: false };
  private startStopQueue: Promise<unknown> = Promise.resolve();

  get level(): string | null { return read(LEVEL_FLAG); }
  rememberLevel(level: string | null): void { if (level) write(LEVEL_FLAG, level); else remove(LEVEL_FLAG); }

  get wasOff(): boolean { return read(OFF_FLAG) !== null; }
  rememberOff(off: boolean): void { if (off) write(OFF_FLAG, '1'); else remove(OFF_FLAG); }

  rememberSaved(model: string): void { if (this.planned) write(BEFORE_FLAG, model); }
  overruled(saved: string): boolean {
    const before = read(BEFORE_FLAG);
    return before !== null && saved !== before && saved !== `local/${this.planned}`;
  }

  ready(id: string): boolean {
    return localLlmStore.runtime.installed && localLlmStore.models.some((model) => model.id === id && model.is_downloaded);
  }

  missingMb(model: LocalLlmModelInfo): number {
    return (model.is_downloaded ? 0 : model.size_mb) + this.missingEngineMb;
  }

  private get missingEngineMb() { return localLlmStore.runtime.installed ? 0 : localLlmStore.runtime.approx_download_mb; }

  private get modelBusy() {
    return this.planned !== null && (localLlmStore.state.downloading_model_id === this.planned || localLlmStore.models.some((model) => model.id === this.planned && model.is_downloading));
  }

  readonly error = $derived.by(() => {
    if (this.planned === null || this.starting || this.ready(this.planned)) return null;
    const { installed, is_downloading: engineBusy } = localLlmStore.runtime;
    return (this.modelBusy ? null : localLlmStore.downloadError[this.planned])
      ?? (installed || engineBusy ? null : localLlmStore.runtimeError ?? null);
  });
  readonly running = $derived(this.planned !== null && !this.error && !this.ready(this.planned)
    && (this.starting || this.modelBusy || localLlmStore.runtime.is_downloading));

  readonly progress = $derived.by(() => {
    const model = localLlmStore.models.find((known) => known.id === this.planned);
    if (!model) return 0;
    const checking = localLlmStore.downloadStage[model.id] === 'verifying';
    const engine = localLlmStore.runtimeDownloadProgress;
    const parts = [
      [model.size_mb, model.is_downloaded ? 1 : checking ? 0.99 : localLlmStore.downloadProgress[model.id]?.progress ?? 0],
      [this.engineMb, localLlmStore.runtime.installed ? 1 : engine?.stage === 'extracting' ? 0.99 : engine?.progress ?? 0],
    ];
    return parts.reduce((sum, [size, done]) => sum + size * done, 0) / parts.reduce((sum, [size]) => sum + size, 0);
  });

  async start(id: string): Promise<void> {
    if (this.starting && this.planned === id) return;
    this.planned = id;
    write(FLAG, id);
    this.starts++;
    const turn = this.startStopQueue.then(() => this.fetch(id)).finally(() => { this.starts--; });
    this.startStopQueue = turn.catch(() => {});
    await turn;
  }

  private async fetch(id: string): Promise<void> {
    if (this.planned !== id) return;
    this.engineMb = this.missingEngineMb;
    this.ours = {
      model: this.ours.model || !this.modelBusy,
      engine: !localLlmStore.runtime.installed && (this.ours.engine || !localLlmStore.runtime.is_downloading),
    };
    await downloadLocalLlmModel(id, { quiet: true });
  }

  async reconnected(): Promise<void> {
    if (!this.planned) return;
    this.retry = this.starting || this.modelBusy || localLlmStore.runtime.is_downloading;
    if (!this.retry && this.error) await this.start(this.planned);
  }

  settle(): void {
    const id = this.planned;
    if (id && this.error && !this.modelBusy && !localLlmStore.runtime.is_downloading && appStore.isOnline && this.retry) {
      this.retry = false;
      untrack(() => void this.start(id));
      return;
    }
    if (!id || this.starting || !this.ready(id)) return;
    this.planned = null;
    this.retry = false;
    remove(FLAG);
    remove(BEFORE_FLAG);
    remove(OFF_FLAG);
    this.ours = { model: false, engine: false };
  }

  forget(): void {
    this.planned = null;
    this.retry = false;
    remove(FLAG);
    remove(BEFORE_FLAG);
    remove(LEVEL_FLAG);
  }

  async cancel(): Promise<void> {
    const id = this.planned;
    this.forget();
    this.startStopQueue = this.startStopQueue.then(() => this.stop(id)).catch(() => {});
    await this.startStopQueue;
  }

  private async stop(id: string | null): Promise<void> {
    const { model, engine } = this.ours;
    this.ours = { model: false, engine: false };
    await Promise.all([refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);
    this.stopping = true;
    await Promise.all([
      id && model && localLlmStore.state.downloading_model_id === id && cancelLocalLlmModelDownload(id),
      engine && localLlmStore.runtime.is_downloading && cancelLocalLlmRuntimeDownload(),
    ]).finally(() => { this.stopping = false; });
    for (let idle = 0; idle < 3 && cancelPending(id);) {
      for (let i = 0; i < 10 && cancelPending(id); i++) await new Promise((resolve) => setTimeout(resolve, 100));
      if (!cancelPending(id)) return;
      await Promise.all([refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);
      idle = localLlmStore.state.downloading_model_id === id || localLlmStore.runtime.is_downloading ? 0 : idle + 1;
    }
  }

  dropped(id: string | null): void {
    if (!this.stopping && this.planned && (id === null || id === this.planned)) void this.cancel();
  }
}

export const cleanupDownload = new CleanupDownload();
droppedByUser.add((id) => cleanupDownload.dropped(id));

export const refreshCleanupModels = () => Promise.all([refreshLocalLlmModels(), refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);

let resuming = false;

export async function resumeCleanupDownload(reconnected: boolean): Promise<void> {
  const id = cleanupDownload.planned;
  if (!id || resuming) return;
  resuming = true;
  try {
    await refreshCleanupModels();
    const chosen = await invoke<string | null>('get_setting', { key: 'cleanup_default_model' }).catch(() => undefined);
    if (chosen === undefined || cleanupDownload.planned !== id) return;
    if (cleanupDownload.ready(id) || chosen !== `local/${id}`) return cleanupDownload.forget();
    if (reconnected && (cleanupDownload.error || cleanupDownload.running)) await cleanupDownload.reconnected();
    else if (!cleanupDownload.error && !cleanupDownload.running) await cleanupDownload.start(id);
  } finally {
    resuming = false;
  }
}
