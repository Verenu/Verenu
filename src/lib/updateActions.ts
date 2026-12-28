import { appStore, type UpdateInfo } from './stores';
import { invoke, listen } from './tauri';
import { formatIpcError } from './errors';
import { restartLabel, updateFlow } from './updateFlow.svelte';

export interface UpdateProgress {
  phase: string;
  downloaded: number;
  total: number | null;
}

type InstallOutcome = 'installed' | 'downloadOpened' | 'installerOpened';

export interface ReinstallState {
  busy: boolean;
  message: string;
}

function followProgress(): Promise<() => void> {
  updateFlow.progress = null;
  return listen<UpdateProgress>('verenu:update-progress', ({ payload }) => {
    updateFlow.progress = payload;
    if (!appStore.updateInstalled) appStore.updateProgress = progressLabel(payload);
  });
}

/** Verenu restarts by itself. The restart may already have said what it waits for. */
function markInstalled() {
  appStore.updateInstalled = true;
  appStore.updateProgress = restartLabel(updateFlow.restart);
}

export async function reinstallLatestUpdate(state: ReinstallState): Promise<void> {
  if (state.busy || appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging) return;
  state.busy = true;
  appStore.updateInstalling = true;
  appStore.updateInstallError = '';
  appStore.updateProgress = 'Preparing reinstall…';
  let stop: (() => void) | undefined;
  try {
    stop = await followProgress();
    state.message = 'Preparing reinstall…';
    const result = await invoke<{ version: string; outcome: InstallOutcome }>('reinstall_latest_update');
    if (result.outcome === 'downloadOpened') {
      state.message = `Download opened for v${result.version}.`;
      appStore.updateProgress = '';
    } else if (result.outcome === 'installerOpened') {
      state.message = 'Approve the update in the Android installer.';
      appStore.updateProgress = state.message;
    } else if (result.outcome === 'installed') {
      state.message = `v${result.version} installed. Verenu restarts by itself.`;
      markInstalled();
    } else {
      throw new Error('The updater returned an unexpected result.');
    }
  } catch (error) {
    appStore.updateProgress = '';
    state.message = `Reinstall failed: ${formatIpcError(error, 'Could not install the update')}`;
  } finally {
    stop?.();
    state.busy = false;
    appStore.updateInstalling = false;
  }
}

export function progressLabel(progress: UpdateProgress): string {
  switch (progress.phase) {
    case 'resolving': return 'Checking release…';
    case 'downloading': {
      const downloaded = Math.max(0, progress.downloaded);
      return progress.total && progress.total > 0
        ? `Downloading… ${Math.min(100, Math.floor(downloaded / progress.total * 100))}%`
        : `Downloading… ${(downloaded / 1024 / 1024).toFixed(1)} MB`;
    }
    case 'verifying': return 'Verifying download…';
    case 'backing-up': return 'Backing up data…';
    case 'authorizing': return 'Waiting for your password…';
    case 'installing': return 'Installing…';
    case 'complete': return restartLabel('none');
    default: return 'Updating…';
  }
}

export function updateActionLabel(update: UpdateInfo): string {
  if (update.installMode === 'download') {
    if (update.assetName.toLowerCase().endsWith('.dmg')) return 'Download DMG';
    if (update.assetName.toLowerCase().endsWith('.appimage')) return 'Download AppImage';
    return 'Download Installer';
  }
  return 'Update Verenu';
}

export async function installAvailableUpdate(): Promise<void> {
  const update = appStore.updateInfo;
  if (!update || appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging) return;
  appStore.updateInstalling = true;
  appStore.updateInstallError = '';
  appStore.updateProgress = update.installMode === 'download' ? 'Opening download…' : 'Preparing update…';
  let stop: (() => void) | undefined;
  try {
    stop = await followProgress();
    const outcome = await invoke<InstallOutcome>('install_update', { downloadUrl: update.downloadUrl });
    if (outcome === 'installed') {
      markInstalled();
    } else if (outcome === 'downloadOpened') {
      appStore.updateProgress = '';
    } else if (outcome === 'installerOpened') {
      appStore.updateProgress = 'Approve the update in the Android installer.';
    } else {
      throw new Error('The updater returned an unexpected result. Check for updates and try again.');
    }
  } catch (error) {
    if (!appStore.updateInstalled) {
      appStore.updateProgress = '';
      appStore.updateInstallError = formatIpcError(error, 'Could not install the update');
    }
    throw error;
  } finally {
    stop?.();
    appStore.updateInstalling = false;
  }
}
