import { invoke } from '../tauri';
import { downloadLocalModel, localSttStore, refreshLocalModels, refreshLocalState } from '../localSttStore.svelte';

/**
 * Setup lets people start on a small speech model while the better one downloads.
 * If they quit before it arrives, the next launch continues it. The flag is per
 * device, like the models, and is dropped as soon as the model is here.
 */
const FLAG = 'verenu-speech-upgrade';

function read(): string | null {
  try { return localStorage.getItem(FLAG); } catch { return null; }
}

export function planSpeechUpgrade(modelId: string): void {
  try { localStorage.setItem(FLAG, modelId); } catch { /* The download still runs in this session. */ }
}

export function cancelSpeechUpgrade(): void {
  try { localStorage.removeItem(FLAG); } catch { /* nothing to cancel */ }
}

export function speechUpgradePlanned(): boolean {
  return read() !== null;
}

let attempted = false;

/** Call when the app is running, online, and past setup. Tries once per launch. */
export async function resumeSpeechUpgrade(): Promise<void> {
  const id = read();
  if (!id || attempted) return;
  attempted = true;
  await Promise.all([refreshLocalModels(), refreshLocalState()]);
  const model = localSttStore.models.find((candidate) => candidate.id === id);
  if (!model || model.is_downloaded) return cancelSpeechUpgrade();
  // Someone who has since picked another speech model does not need this one.
  const chosen = await invoke<string | null>('get_setting', { key: 'transcription_default_model' }).catch(() => null);
  if (chosen !== `local/${id}`) return cancelSpeechUpgrade();
  if (localSttStore.state.is_downloading) {
    // The starter is still arriving. Try again when it is done.
    attempted = localSttStore.state.downloading_model_id === id;
    return;
  }
  await downloadLocalModel(id, { quiet: true });
}
