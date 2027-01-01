import { untrack } from 'svelte';
import { invoke, type LocalLlmModelInfo } from '../tauri';
import {
  cancelPending, cancelLocalLlmModelDownload, cancelLocalLlmRuntimeDownload, downloadLocalLlmModel, droppedByUser, localLlmStore,
  refreshLocalLlmModels, refreshLocalLlmRuntimeInfo, refreshLocalLlmState,
} from '../localLlmStore.svelte';
import { appStore } from '../stores';
import { fitsHardware, type Hardware } from '../components/settings/modelPresets';

/** Best first. The smallest one is for computers that cannot hold the others next to a speech model. */
const MODELS = ['qwen2.5-3b-instruct', 'qwen2.5-1.5b-instruct', 'qwen2.5-0.5b-instruct'];
const ANDROID_MODELS = ['qwen2.5-0.5b-instruct'];

/** The on-device cleanup model for this machine, or null when none fits. One that is here already wins. */
export function cleanupModelFor({ hardware, models, speechMb }: { hardware: Hardware; models: LocalLlmModelInfo[]; speechMb: number }): LocalLlmModelInfo | null {
  const fitting = (hardware.isAndroid ? ANDROID_MODELS : MODELS)
    .map((id) => models.find((model) => model.id === id))
    .filter((model): model is LocalLlmModelInfo => !!model && fitsHardware(hardware, [speechMb, model.size_mb]));
  return fitting.find((model) => model.is_downloaded) ?? fitting[0] ?? null;
}

/** False once a model they agreed to no longer fits, because the speech model next to it has changed. */
export const cleanupModelFits = (id: string, { hardware, models, speechMb }: { hardware: Hardware; models: LocalLlmModelInfo[]; speechMb: number }): boolean => {
  const model = models.find((known) => known.id === id);
  return !model || fitsHardware(hardware, [speechMb, model.size_mb]);
};

/** The model someone agreed to download. Per device, like the models, and dropped as soon as it is here. */
const FLAG = 'verenu-cleanup-download';
/** The level they want with it. Settings only learn it once dictation works, which can take longer than the app stays open. */
const LEVEL_FLAG = 'verenu-cleanup-level';
/** The cleanup model that was saved last, to see after a restart whether someone chose another one since. */
const BEFORE_FLAG = 'verenu-cleanup-before';
/** They had no clean-up at all before this download. Cancelling goes back to that, so setup clears it and not `forget`. */
const OFF_FLAG = 'verenu-cleanup-was-off';

function read(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}

function remove(key: string): void {
  try { localStorage.removeItem(key); } catch { /* nothing to forget */ }
}

function write(key: string, value: string): void {
  try { localStorage.setItem(key, value); } catch { /* It still holds for this session. */ }
}

/**
 * The cleanup model setup fetches. It needs an engine next to it, which downloads at the same time, and only the two
 * together count as done. This outlives setup, and the next launch continues what did not finish.
 */
class CleanupDownload {
  /** The model they agreed to, until it is here. */
  planned = $state<string | null>(read(FLAG));
  private starts = $state(0);
  private readonly starting = $derived(this.starts > 0);
  private stopping = false;
  /** The connection came back while this was still failing from its loss, so the failure is worth one more try. */
  private retry = false;
  /** What was missing when this began, so the progress starts at nothing. */
  private engineMb = $state(0);
  private ours = { model: false, engine: false };
  /** Starting and stopping wait for each other: the backend can only stop what it knows about. */
  private turn: Promise<unknown> = Promise.resolve();

  /** The level to come back to after a restart. It outlives the download: speech can take longer, and only then is it saved. */
  get level(): string | null { return read(LEVEL_FLAG); }
  rememberLevel(level: string | null): void { if (level) write(LEVEL_FLAG, level); else remove(LEVEL_FLAG); }

  get wasOff(): boolean { return read(OFF_FLAG) !== null; }
  rememberOff(off: boolean): void { if (off) write(OFF_FLAG, '1'); else remove(OFF_FLAG); }

  rememberSaved(model: string): void { if (this.planned) write(BEFORE_FLAG, model); }
  /** Settings hold another choice than the one this download was for, or that was there before it. */
  overruled(saved: string): boolean {
    const before = read(BEFORE_FLAG);
    return before !== null && saved !== before && saved !== `local/${this.planned}`;
  }

  ready(id: string): boolean {
    return localLlmStore.runtime.installed && localLlmStore.models.some((model) => model.id === id && model.is_downloaded);
  }

  /** Everything that still has to come down for this model, the engine included. */
  missingMb(model: LocalLlmModelInfo): number {
    return (model.is_downloaded ? 0 : model.size_mb) + this.missingEngineMb;
  }

  private get missingEngineMb() { return localLlmStore.runtime.installed ? 0 : localLlmStore.runtime.approx_download_mb; }

  private get modelBusy() {
    return this.planned !== null && (localLlmStore.state.downloading_model_id === this.planned || localLlmStore.models.some((model) => model.id === this.planned && model.is_downloading));
  }

  /** Why one of the two stopped, even while the other still runs: trying again joins that one. Null when nothing is wrong. */
  readonly error = $derived.by(() => {
    if (this.planned === null || this.starting || this.ready(this.planned)) return null;
    const { installed, is_downloading: engineBusy } = localLlmStore.runtime;
    return (this.modelBusy ? null : localLlmStore.downloadError[this.planned])
      ?? (installed || engineBusy ? null : localLlmStore.runtimeError ?? null);
  });
  readonly running = $derived(this.planned !== null && !this.error && !this.ready(this.planned)
    && (this.starting || this.modelBusy || localLlmStore.runtime.is_downloading));

  /** 0 to 1, each part counted by its size. Checking and unpacking come after the last byte. */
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

  /** Remembered before anything starts, so quitting right away loses nothing. */
  async start(id: string): Promise<void> {
    if (this.starting && this.planned === id) return;
    this.planned = id;
    write(FLAG, id);
    this.starts++;
    const turn = this.turn.then(() => this.fetch(id)).finally(() => { this.starts--; });
    this.turn = turn.catch(() => {});
    await turn;
  }

  private async fetch(id: string): Promise<void> {
    if (this.planned !== id) return;
    this.engineMb = this.missingEngineMb;
    // Settings may be fetching one of the two already. Stopping this must not stop that.
    this.ours = {
      model: this.ours.model || !this.modelBusy,
      engine: !localLlmStore.runtime.installed && (this.ours.engine || !localLlmStore.runtime.is_downloading),
    };
    await downloadLocalLlmModel(id, { quiet: true });
  }

  /**
   * The connection is back, so what failed gets one more try. That waits for a part that still runs: it may not have
   * noticed the loss yet. `settle` does it then.
   */
  async reconnected(): Promise<void> {
    if (!this.planned) return;
    this.retry = this.starting || this.modelBusy || localLlmStore.runtime.is_downloading;
    if (!this.retry && this.error) await this.start(this.planned);
  }

  /** Call from an effect: once the model is here, there is nothing left to fetch. */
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
    this.turn = this.turn.then(() => this.stop(id)).catch(() => {});
    await this.turn;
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
    // The backend cleans up after it says yes. Starting before that would join the download that is ending.
    for (let idle = 0; idle < 3 && cancelPending(id);) {
      for (let i = 0; i < 10 && cancelPending(id); i++) await new Promise((resolve) => setTimeout(resolve, 100));
      if (!cancelPending(id)) return;
      await Promise.all([refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);
      // It can have ended just before it was told to stop, and then nothing reports that.
      idle = localLlmStore.state.downloading_model_id === id || localLlmStore.runtime.is_downloading ? 0 : idle + 1;
    }
  }

  /** Someone stopped or removed one part elsewhere, such as in Settings. Null is the engine. The other part is no use alone. */
  dropped(id: string | null): void {
    if (!this.stopping && this.planned && (id === null || id === this.planned)) void this.cancel();
  }
}

export const cleanupDownload = new CleanupDownload();
droppedByUser.add((id) => cleanupDownload.dropped(id));

export const refreshCleanupModels = () => Promise.all([refreshLocalLlmModels(), refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);

let resuming = false;

/** Call when the app is running and past setup, each time it comes online. What failed otherwise waits for the person. */
export async function resumeCleanupDownload(reconnected: boolean): Promise<void> {
  const id = cleanupDownload.planned;
  if (!id || resuming) return;
  resuming = true;
  try {
    await refreshCleanupModels();
    // Someone who has since picked another cleanup model does not need this one.
    const chosen = await invoke<string | null>('get_setting', { key: 'cleanup_default_model' }).catch(() => undefined);
    if (chosen === undefined || cleanupDownload.planned !== id) return;
    if (cleanupDownload.ready(id) || chosen !== `local/${id}`) return cleanupDownload.forget();
    if (reconnected && (cleanupDownload.error || cleanupDownload.running)) await cleanupDownload.reconnected();
    else if (!cleanupDownload.error && !cleanupDownload.running) await cleanupDownload.start(id);
  } finally {
    resuming = false;
  }
}
