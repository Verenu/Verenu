import { appStore } from './stores';
import { invoke, listen } from './tauri';
import type { UpdateProgress } from './updateActions';

export type RestartPhase = 'none' | 'dictation' | 'download' | 'unsaved' | 'restarting';
type RestartStatus = { phase: RestartPhase; version: string };

/** What the update card shows on top of the update fields in `appStore`. */
export const updateFlow = $state({
  progress: null as UpdateProgress | null,
  restart: 'none' as RestartPhase,
  version: '',
});

/** The Home banner makes room for the card, so an update is described once. */
export function updateCardOpen(): boolean {
  return appStore.updateInstalled || appStore.updateInstallError !== ''
    || (appStore.updateInstalling && appStore.updateInfo?.installMode !== 'download');
}

export function restartLabel(phase: RestartPhase): string {
  switch (phase) {
    case 'dictation': return 'Update installed. Verenu restarts as soon as your dictation is finished.';
    case 'download': return 'Update installed. Verenu restarts when the model has finished downloading.';
    case 'unsaved': return 'Update installed. Verenu restarts once you save or close what you are editing.';
    default: return 'Update installed. Restarting Verenu…';
  }
}

function apply(status: RestartStatus | null | undefined) {
  if (!status || status.phase === 'none') return;
  updateFlow.restart = status.phase;
  updateFlow.version = status.version;
  appStore.updateInstalled = true;
  appStore.updateProgress = restartLabel(status.phase);
}

export async function listenForRestart(): Promise<() => void> {
  const stop = await listen<RestartStatus>('verenu:update-restart', ({ payload }) => apply(payload));
  // The page may have been reloaded while the restart was already waiting.
  await invoke<RestartStatus>('get_update_restart').then(apply).catch(() => {});
  return stop;
}

function core(version: string): number[] {
  return (version.replace(/^v/i, '').split(/[-+]/)[0] ?? '').split('.').map((part) => Number(part) || 0);
}

function isOlder(version: string, than: string): boolean {
  const [left, right] = [core(version), core(than)];
  for (let index = 0; index < 3; index++) {
    const difference = (left[index] ?? 0) - (right[index] ?? 0);
    if (difference !== 0) return difference < 0;
  }
  return false;
}

/**
 * Whether to say "you're on version X". A new install and a step back to an
 * older version are not updates. Versions before this one saved nothing, so a
 * set-up app without a saved version was updated.
 */
export function wasUpdated(lastSeen: string | null, current: string, setupComplete: boolean): boolean {
  if (lastSeen === null) return setupComplete;
  return lastSeen !== current && !isOlder(current, lastSeen);
}
