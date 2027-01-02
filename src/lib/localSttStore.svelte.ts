import {
  invoke,
  listen,
  emit,
  type LocalSttDownloadProgressPayload,
  type LocalSttModelEventPayload,
  type LocalSttModelInfo,
  type LocalSttVerificationProgressPayload,
  type LocalTranscriptionState,
} from './tauri';
import { ensureNotificationPermission } from './notifications';
import { formatIpcError } from './errors';
import { createListenerStarter } from './listenerScope';

export const localSttStore = $state({
  models: [] as LocalSttModelInfo[],
  state: {
    current_model_id: null,
    is_loaded: false,
    is_loading: false,
    is_downloading: false,
    downloading_model_id: null,
  } as LocalTranscriptionState,
  downloadProgress: {} as Record<string, LocalSttDownloadProgressPayload | undefined>,
  downloadStage: {} as Record<string, 'downloading' | 'verifying' | 'extracting' | undefined>,
  /** Why the last download of a model stopped. Cleared by a retry, a cancel, or success. */
  downloadError: {} as Record<string, string | undefined>,
});

// The backend reports a cancelled download through the same failure event.
const cancelledDownloads = new Set<string>();

function setDownloadError(modelId: string, error: string | undefined) {
  localSttStore.downloadError = { ...localSttStore.downloadError, [modelId]: error };
}

function setStage(modelId: string, stage: 'downloading' | 'verifying' | 'extracting') {
  localSttStore.downloadStage = { ...localSttStore.downloadStage, [modelId]: stage };
}

function setProgress(progress: LocalSttDownloadProgressPayload, stage: 'downloading' | 'verifying' | 'extracting') {
  localSttStore.downloadProgress = { ...localSttStore.downloadProgress, [progress.model_id]: progress };
  setStage(progress.model_id, stage);
}

function forgetDownload(modelId: string) {
  delete localSttStore.downloadProgress[modelId];
  localSttStore.downloadProgress = { ...localSttStore.downloadProgress };
  delete localSttStore.downloadStage[modelId];
  localSttStore.downloadStage = { ...localSttStore.downloadStage };
}

export async function refreshLocalModels() {
  try {
    localSttStore.models = await invoke<LocalSttModelInfo[]>('list_local_stt_models');
  } catch (err) {
    console.error('load local models failed', err);
  }
}

export async function refreshLocalState() {
  try {
    localSttStore.state = await invoke<LocalTranscriptionState>('get_local_transcription_state');
  } catch (err) {
    console.error('load local transcription state failed', err);
  }
}

/** `quiet` is for downloads the app starts and shows itself, as setup does: no notification prompt, no error toast. */
export async function downloadLocalModel(modelIdValue: string, { quiet = false } = {}): Promise<boolean> {
  try {
    cancelledDownloads.delete(modelIdValue);
    setDownloadError(modelIdValue, undefined);
    if (!quiet) ensureNotificationPermission().catch(() => {});
    await invoke('download_local_stt_model', { modelId: modelIdValue });
    await refreshLocalModels();
    await refreshLocalState();
    return true;
  } catch (err) {
    console.error('download local model failed', err);
    const message = formatIpcError(err, 'Could not start the transcription model download');
    setDownloadError(modelIdValue, message);
    if (!quiet) emit('verenu:error', message);
    return false;
  }
}

export async function cancelLocalModelDownload(modelIdValue: string) {
  cancelledDownloads.add(modelIdValue);
  try {
    await invoke('cancel_local_stt_model_download', { modelId: modelIdValue });
    await refreshLocalModels();
    await refreshLocalState();
    forgetDownload(modelIdValue);
  } catch (err) {
    cancelledDownloads.delete(modelIdValue);
    console.error('cancel local model download failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not cancel the transcription model download'));
  }
}

export async function deleteLocalModel(modelIdValue: string) {
  try {
    await invoke('delete_local_stt_model', { modelId: modelIdValue });
    await refreshLocalModels();
    await refreshLocalState();
    forgetDownload(modelIdValue);
  } catch (err) {
    console.error('delete local model failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not delete the transcription model'));
  }
}

export async function openLocalModelsFolder() {
  try {
    await invoke('open_local_stt_models_folder');
  } catch (err) {
    console.error('open local models folder failed', err);
    void emit('verenu:error', formatIpcError(err, 'Could not open the models folder'));
  }
}

export const startLocalSttListeners = createListenerStarter('local STT listeners failed', async (track) => {
  await track(
    listen<LocalSttDownloadProgressPayload>('local-stt-model-download-progress', (event) => {
      if (event.payload?.model_id) setProgress(event.payload, 'downloading');
    }),
  );
  for (const [eventName, stage] of [
    ['local-stt-model-verification-started', 'verifying'],
    ['local-stt-model-extraction-started', 'extracting'],
  ] as const) {
    await track(
      listen<LocalSttModelEventPayload>(eventName, (event) => {
        if (event.payload?.model_id) setStage(event.payload.model_id, stage);
      }),
    );
  }
  for (const [eventName, stage] of [
    ['local-stt-model-verification-progress', 'verifying'],
    ['local-stt-model-extraction-progress', 'extracting'],
  ] as const) {
    await track(
      listen<LocalSttVerificationProgressPayload>(eventName, (event) => {
        if (!event.payload?.model_id) return;
        const { model_id, progress } = event.payload;
        setProgress({ model_id, downloaded_bytes: 0, total_bytes: 1, progress }, stage);
      }),
    );
  }
  for (const eventName of [
    'local-stt-model-download-complete',
    'local-stt-model-download-failed',
    'local-stt-model-deleted',
  ]) {
    await track(
      listen<LocalSttModelEventPayload>(eventName, async (event) => {
        const id = event.payload?.model_id;
        if (id) {
          const failed = eventName === 'local-stt-model-download-failed' && !cancelledDownloads.delete(id);
          setDownloadError(id, failed
            ? formatIpcError(event.payload.error ?? 'The download stopped before it finished.')
            : undefined);
        }
        await Promise.all([refreshLocalModels(), refreshLocalState()]);
        if (id) forgetDownload(id);
      }),
    );
  }
  await track(
    listen<Record<string, unknown>>('local-stt-model-state', async () => {
      await refreshLocalState();
    }),
  );
});
