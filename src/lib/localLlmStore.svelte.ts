import {
  invoke,
  listen,
  emit,
  type LocalLlmDownloadProgressPayload,
  type LocalLlmModelEventPayload,
  type LocalLlmModelInfo,
  type LocalLlmRuntimeDownloadProgressPayload,
  type LocalLlmRuntimeEventPayload,
  type LocalLlmRuntimeInfo,
  type LocalLlmState,
  type LocalLlmVerificationProgressPayload,
} from './tauri';
import { ensureNotificationPermission } from './notifications';
import { formatIpcError } from './errors';

export const localLlmStore = $state({
  models: [] as LocalLlmModelInfo[],
  state: {
    current_model_id: null,
    is_loaded: false,
    is_loading: false,
    is_downloading: false,
    downloading_model_id: null,
    endpoint: null,
  } as LocalLlmState,
  downloadProgress: {} as Record<string, LocalLlmDownloadProgressPayload | undefined>,
  downloadStage: {} as Record<string, 'downloading' | 'verifying' | undefined>,
  runtime: {
    installed: false,
    is_downloading: false,
    backend: 'vulkan',
    approx_download_mb: 0,
  } as LocalLlmRuntimeInfo,
  runtimeDownloadProgress: undefined as LocalLlmRuntimeDownloadProgressPayload | undefined,
  /** Why the last download of a model stopped. Cleared by a retry, a cancel, or success. */
  downloadError: {} as Record<string, string | undefined>,
  /** The same for the engine. */
  runtimeError: undefined as string | undefined,
});

// The backend reports a cancelled download through the same failure event.
const cancelledDownloads = new Set<string>();
let runtimeCancelled = false;
/** Told when someone stops a download or removes a model, so nothing fetches it again behind their back. Null is the engine. */
export const droppedByUser = new Set<(modelId: string | null) => void>();
/** A cancelled download of this model, or of the engine, has not reported its end yet. */
export const cancelPending = (modelId: string | null) => runtimeCancelled || (modelId !== null && cancelledDownloads.has(modelId));
const STOPPED = 'The download stopped before it finished.';

function setDownloadError(modelId: string, error: string | undefined) {
  localLlmStore.downloadError = { ...localLlmStore.downloadError, [modelId]: error };
}

export async function refreshLocalLlmModels() {
  try {
    localLlmStore.models = await invoke<LocalLlmModelInfo[]>('list_local_llm_models');
  } catch (err) {
    console.error('load local cleanup models failed', err);
  }
}

export async function refreshLocalLlmState() {
  try {
    localLlmStore.state = await invoke<LocalLlmState>('get_local_llm_state');
  } catch (err) {
    console.error('load local cleanup state failed', err);
  }
}

export async function refreshLocalLlmRuntimeInfo() {
  try {
    localLlmStore.runtime = await invoke<LocalLlmRuntimeInfo>('get_local_llm_runtime_info');
  } catch (err) {
    console.error('load local cleanup runtime info failed', err);
  }
}

export async function downloadLocalLlmRuntime() {
  runtimeCancelled = false;
  localLlmStore.runtimeError = undefined;
  try {
    await invoke('download_local_llm_runtime');
    await refreshLocalLlmRuntimeInfo();
  } catch (err) {
    console.error('download local cleanup runtime failed', err);
    emit('verenu:error', formatIpcError(err, 'Could not download the local cleanup engine'));
  }
}

export async function cancelLocalLlmRuntimeDownload() {
  runtimeCancelled = true;
  droppedByUser.forEach((tell) => tell(null));
  try {
    await invoke('cancel_local_llm_runtime_download');
    await refreshLocalLlmRuntimeInfo();
    localLlmStore.runtimeDownloadProgress = undefined;
  } catch (err) {
    runtimeCancelled = false;
    console.error('cancel local cleanup runtime download failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not cancel the cleanup engine download'));
  }
}

export async function deleteLocalLlmRuntime() {
  droppedByUser.forEach((tell) => tell(null));
  try {
    await invoke('delete_local_llm_runtime');
    await refreshLocalLlmRuntimeInfo();
    localLlmStore.runtimeDownloadProgress = undefined;
  } catch (err) {
    console.error('delete local cleanup runtime failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not delete the local cleanup engine'));
  }
}

/** Fetches the engine too when it is missing. `quiet` is for downloads the app starts and shows itself, as setup does. */
export async function downloadLocalLlmModel(modelIdValue: string, { quiet = false } = {}): Promise<boolean> {
  cancelledDownloads.delete(modelIdValue);
  runtimeCancelled = false;
  setDownloadError(modelIdValue, undefined);
  localLlmStore.runtimeError = undefined;
  try {
    if (!quiet) ensureNotificationPermission().catch(() => {});
    await invoke('download_local_llm_model', { modelId: modelIdValue });
    await Promise.all([refreshLocalLlmModels(), refreshLocalLlmState(), refreshLocalLlmRuntimeInfo()]);
    return true;
  } catch (err) {
    console.error('download local cleanup model failed', err);
    const message = formatIpcError(err, 'Could not start the cleanup model download');
    setDownloadError(modelIdValue, message);
    if (!quiet) emit('verenu:error', message);
    return false;
  }
}

export async function cancelLocalLlmModelDownload(modelIdValue: string) {
  cancelledDownloads.add(modelIdValue);
  droppedByUser.forEach((tell) => tell(modelIdValue));
  try {
    await invoke('cancel_local_llm_model_download', { modelId: modelIdValue });
    await Promise.all([refreshLocalLlmModels(), refreshLocalLlmState()]);
    delete localLlmStore.downloadProgress[modelIdValue];
    localLlmStore.downloadProgress = { ...localLlmStore.downloadProgress };
    delete localLlmStore.downloadStage[modelIdValue];
    localLlmStore.downloadStage = { ...localLlmStore.downloadStage };
  } catch (err) {
    cancelledDownloads.delete(modelIdValue);
    console.error('cancel local cleanup model download failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not cancel the cleanup model download'));
  }
}

export async function deleteLocalLlmModel(modelIdValue: string) {
  droppedByUser.forEach((tell) => tell(modelIdValue));
  try {
    await invoke('delete_local_llm_model', { modelId: modelIdValue });
    await Promise.all([refreshLocalLlmModels(), refreshLocalLlmState()]);
    delete localLlmStore.downloadProgress[modelIdValue];
    localLlmStore.downloadProgress = { ...localLlmStore.downloadProgress };
    delete localLlmStore.downloadStage[modelIdValue];
    localLlmStore.downloadStage = { ...localLlmStore.downloadStage };
  } catch (err) {
    console.error('delete local cleanup model failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not delete the cleanup model'));
  }
}

let listenersStarted = false;
let currentSession = 0;

export function startLocalLlmListeners(): () => void {
  if (listenersStarted) {
    return () => {};
  }
  listenersStarted = true;
  const session = ++currentSession;
  const unlisteners: Array<() => void> = [];

  function registerUnlisten(unlisten: () => void) {
    if (session !== currentSession) {
      unlisten();
    } else {
      unlisteners.push(unlisten);
    }
  }

  (async () => {
    registerUnlisten(
      await listen<LocalLlmDownloadProgressPayload>('local-llm-model-download-progress', (event) => {
        if (!event.payload?.model_id) return;
        localLlmStore.downloadProgress = {
          ...localLlmStore.downloadProgress,
          [event.payload.model_id]: event.payload,
        };
        localLlmStore.downloadStage = {
          ...localLlmStore.downloadStage,
          [event.payload.model_id]: 'downloading',
        };
      }),
    );
    registerUnlisten(
      await listen<LocalLlmModelEventPayload>('local-llm-model-verification-started', (event) => {
        if (!event.payload?.model_id) return;
        localLlmStore.downloadStage = {
          ...localLlmStore.downloadStage,
          [event.payload.model_id]: 'verifying',
        };
      }),
    );
    registerUnlisten(
      await listen<LocalLlmVerificationProgressPayload>('local-llm-model-verification-progress', (event) => {
        if (!event.payload?.model_id) return;
        localLlmStore.downloadProgress = {
          ...localLlmStore.downloadProgress,
          [event.payload.model_id]: {
            model_id: event.payload.model_id,
            downloaded_bytes: 0,
            total_bytes: 1,
            progress: event.payload.progress,
          },
        };
        localLlmStore.downloadStage = {
          ...localLlmStore.downloadStage,
          [event.payload.model_id]: 'verifying',
        };
      }),
    );
    for (const eventName of [
      'local-llm-model-download-complete',
      'local-llm-model-download-failed',
      'local-llm-model-deleted',
    ]) {
      registerUnlisten(
        await listen<LocalLlmModelEventPayload>(eventName, async (event) => {
          const id = event.payload?.model_id;
          if (id) {
            const failed = eventName === 'local-llm-model-download-failed' && !cancelledDownloads.delete(id);
            setDownloadError(id, failed ? formatIpcError(event.payload.error ?? STOPPED) : undefined);
          }
          await Promise.all([refreshLocalLlmModels(), refreshLocalLlmState()]);
          if (event.payload?.model_id) {
            delete localLlmStore.downloadProgress[event.payload.model_id];
            localLlmStore.downloadProgress = { ...localLlmStore.downloadProgress };
            delete localLlmStore.downloadStage[event.payload.model_id];
            localLlmStore.downloadStage = { ...localLlmStore.downloadStage };
          }
        }),
      );
    }
    registerUnlisten(
      await listen<Record<string, unknown>>('local-llm-model-state', async () => {
        await refreshLocalLlmState();
      }),
    );
    registerUnlisten(
      await listen<LocalLlmRuntimeDownloadProgressPayload>('local-llm-runtime-download-progress', (event) => {
        localLlmStore.runtimeDownloadProgress = event.payload;
      }),
    );
    for (const eventName of [
      'local-llm-runtime-download-complete',
      'local-llm-runtime-download-failed',
      'local-llm-runtime-deleted',
    ]) {
      registerUnlisten(
        await listen<LocalLlmRuntimeEventPayload>(eventName, async (event) => {
          const failed = eventName === 'local-llm-runtime-download-failed' && !runtimeCancelled;
          runtimeCancelled = false;
          localLlmStore.runtimeError = failed ? formatIpcError(event.payload?.error ?? STOPPED) : undefined;
          await refreshLocalLlmRuntimeInfo();
          localLlmStore.runtimeDownloadProgress = undefined;
        }),
      );
    }
  })().catch((err) => {
    console.error('local cleanup listeners failed', err);
    if (session === currentSession) {
      listenersStarted = false;
    }
    for (const unlisten of unlisteners) unlisten();
    unlisteners.length = 0;
  });

  return () => {
    if (session === currentSession) {
      listenersStarted = false;
    }
    currentSession += 1;
    for (const unlisten of unlisteners) unlisten();
    unlisteners.length = 0;
  };
}
