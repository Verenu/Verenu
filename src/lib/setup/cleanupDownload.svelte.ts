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

function read(): string | null {
  try { return localStorage.getItem(FLAG); } catch { return null; }
}

/**
 * The cleanup model setup fetches. It needs an engine next to it, which downloads at the same time, and only the two
 * together count as done. This outlives setup, and the next launch continues what did not finish.
 */
class CleanupDownload {
  /** The model they agreed to, until it is here. */
  planned = $state<string | null>(read());
  private starting = $state(false);
  /** What was missing when this began, so the progress starts at nothing. */
  private engineMb = $state(0);
  private ours = { model: false, engine: false };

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
    if (this.starting) return;
    this.planned = id;
    try { localStorage.setItem(FLAG, id); } catch { /* The download still runs in this session. */ }
    this.starting = true;
    this.engineMb = this.missingEngineMb;
    // Settings may be fetching one of the two already. Stopping this must not stop that.
    this.ours = { model: !this.modelBusy, engine: !localLlmStore.runtime.installed && !localLlmStore.runtime.is_downloading };
    try { await downloadLocalLlmModel(id, { quiet: true }); } finally { this.starting = false; }
  }

  /** Call from an effect: once the model is here, there is nothing left to remember. */
  settle(): void {
    if (this.planned && !this.starting && this.ready(this.planned)) this.forget();
  }

  forget(): void {
    this.planned = null;
    try { localStorage.removeItem(FLAG); } catch { /* nothing to forget */ }
  }

  async cancel(): Promise<void> {
    const id = this.planned;
    const { model, engine } = this.ours;
    const stopModel = !!id && model && this.modelBusy;
    this.forget();
    this.ours = { model: false, engine: false };
    await Promise.all([
      stopModel && cancelLocalLlmModelDownload(id),
      engine && !localLlmStore.runtime.installed && cancelLocalLlmRuntimeDownload(),
    ]);
  }
}

export const cleanupDownload = new CleanupDownload();
droppedByUser.add((id) => { if (id === cleanupDownload.planned) cleanupDownload.forget(); });

export const refreshCleanupModels = () => Promise.all([refreshLocalLlmModels(), refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);

let attempted = false;

/** Call when the app is running, online, and past setup. Tries once per launch. */
export async function resumeCleanupDownload(): Promise<void> {
  const id = cleanupDownload.planned;
  if (!id || attempted) return;
  attempted = true;
  await refreshCleanupModels();
  // Someone who has since picked another cleanup model does not need this one.
  const chosen = await invoke<string | null>('get_setting', { key: 'cleanup_default_model' }).catch(() => undefined);
  if (chosen === undefined) return;
  if (cleanupDownload.ready(id) || chosen !== `local/${id}`) return cleanupDownload.forget();
  if (!cleanupDownload.running) await cleanupDownload.start(id);
}
