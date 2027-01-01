import { invoke, type LocalLlmModelInfo } from '../tauri';
import {
  cancelLocalLlmModelDownload, cancelLocalLlmRuntimeDownload, downloadLocalLlmModel, droppedByUser, localLlmStore,
  refreshLocalLlmModels, refreshLocalLlmRuntimeInfo, refreshLocalLlmState,
} from '../localLlmStore.svelte';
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

/** The model someone agreed to download. Per device, like the models, and dropped as soon as it is here. */
const FLAG = 'verenu-cleanup-download';
/** The level they want with it. Settings only learn it once dictation works, which can take longer than the app stays open. */
const LEVEL_FLAG = 'verenu-cleanup-level';

function read(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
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
  /** What was missing when this began, so the progress starts at nothing. */
  private engineMb = $state(0);
  private ours = { model: false, engine: false };
  /** Starting and stopping wait for each other: the backend can only stop what it knows about. */
  private turn: Promise<unknown> = Promise.resolve();

  /** The level to come back to after a restart. */
  get level(): string | null { return this.planned ? read(LEVEL_FLAG) : null; }
  rememberLevel(level: string): void { if (this.planned) write(LEVEL_FLAG, level); }

  ready(id: string): boolean {
    return localLlmStore.runtime.installed && localLlmStore.models.some((model) => model.id === id && model.is_downloaded);
  }

  /** Everything that still has to come down for this model, the engine included. */
  missingMb(model: LocalLlmModelInfo): number {
    return (model.is_downloaded ? 0 : model.size_mb) + this.missingEngineMb;
  }

  private get missingEngineMb() { return localLlmStore.runtime.installed ? 0 : localLlmStore.runtime.approx_download_mb; }

  private get modelBusy() {
    return localLlmStore.state.downloading_model_id === this.planned || localLlmStore.models.some((model) => model.id === this.planned && model.is_downloading);
  }

  /** Why it stopped. Null while it runs, waits, or nobody asked for it. */
  readonly error = $derived.by(() => {
    if (this.planned === null || this.starting || this.modelBusy || this.ready(this.planned)) return null;
    return localLlmStore.downloadError[this.planned] ?? (localLlmStore.runtime.is_downloading ? null : localLlmStore.runtimeError ?? null);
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

  /** Call from an effect: once the model is here, there is nothing left to remember. */
  settle(): void {
    if (!this.planned || this.starting || !this.ready(this.planned)) return;
    this.forget();
    this.ours = { model: false, engine: false };
  }

  forget(): void {
    this.planned = null;
    try { localStorage.removeItem(FLAG); localStorage.removeItem(LEVEL_FLAG); } catch { /* nothing to forget */ }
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
    this.stopping = true;
    await Promise.all([
      id && model && !localLlmStore.models.some((known) => known.id === id && known.is_downloaded) && cancelLocalLlmModelDownload(id),
      engine && !localLlmStore.runtime.installed && cancelLocalLlmRuntimeDownload(),
    ]).finally(() => { this.stopping = false; });
  }

  /** Someone stopped or removed it elsewhere, such as in Settings. Null is the engine. */
  dropped(id: string | null): void {
    if (!this.stopping && (id === null || id === this.planned)) this.forget();
  }
}

export const cleanupDownload = new CleanupDownload();
droppedByUser.add((id) => cleanupDownload.dropped(id));

export const refreshCleanupModels = () => Promise.all([refreshLocalLlmModels(), refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);

let resuming = false;

/** Call when the app is running and past setup, each time it comes online. */
export async function resumeCleanupDownload(): Promise<void> {
  const id = cleanupDownload.planned;
  if (!id || resuming) return;
  resuming = true;
  try {
    await refreshCleanupModels();
    // Someone who has since picked another cleanup model does not need this one.
    const chosen = await invoke<string | null>('get_setting', { key: 'cleanup_default_model' }).catch(() => undefined);
    if (chosen === undefined || cleanupDownload.planned !== id) return;
    if (cleanupDownload.ready(id) || chosen !== `local/${id}`) return cleanupDownload.forget();
    if (!cleanupDownload.running) await cleanupDownload.start(id);
  } finally {
    resuming = false;
  }
}
