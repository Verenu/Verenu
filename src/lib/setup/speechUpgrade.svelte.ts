import { invoke } from '../tauri';
import { downloadLocalModel, localSttStore, refreshLocalModels, refreshLocalState } from '../localSttStore.svelte';

const FLAG = 'verenu-speech-upgrade';

function read(): string | null {
  try { return localStorage.getItem(FLAG); } catch { return null; }
}

export function planSpeechUpgrade(modelId: string): void {
  try { localStorage.setItem(FLAG, modelId); } catch { }
}

export function cancelSpeechUpgrade(): void {
  try { localStorage.removeItem(FLAG); } catch { }
}

export function speechUpgradePlanned(): boolean {
  return read() !== null;
}

let attempted = false;

export async function resumeSpeechUpgrade(): Promise<void> {
  const id = read();
  if (!id || attempted) return;
  attempted = true;
  await Promise.all([refreshLocalModels(), refreshLocalState()]);
  const model = localSttStore.models.find((candidate) => candidate.id === id);
  if (!model || model.is_downloaded) return cancelSpeechUpgrade();
  const chosen = await invoke<string | null>('get_setting', { key: 'transcription_default_model' }).catch(() => null);
  if (chosen !== `local/${id}`) return cancelSpeechUpgrade();
  if (localSttStore.state.is_downloading) {
    attempted = localSttStore.state.downloading_model_id === id;
    return;
  }
  await downloadLocalModel(id, { quiet: true });
}
