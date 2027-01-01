import type { UpdateInfo } from './stores';
import { appStore } from './stores';
import { saveSetting } from './settings';
import { invoke } from './tauri';
import { ensureNotificationPermission } from './notifications';

/** Verenu itself decides whether GitHub is asked, at most every 6 hours. */
const UPDATE_CHECK_INTERVAL_MS = 30 * 60 * 1000;
let automaticCheckInFlight = false;
/** Kept with the page memory, so reopening the window does not ask again. */
export const updateChecks = { at: 0, restored: false, noted: () => {} };

async function checkForAutomaticUpdates(active: () => boolean): Promise<void> {
  if (automaticCheckInFlight || appStore.updateInstalling || appStore.updateInstalled || appStore.updateChannelChanging) return;
  automaticCheckInFlight = true;
  const channel = appStore.betaUpdatesEnabled;
  const channelRevision = appStore.updateChannelRevision;
  try {
  let update: UpdateInfo | null = null;

  try {
    update = await invoke<UpdateInfo | null>('check_for_update', { automatic: true });
    updateChecks.at = Date.now();
    updateChecks.noted();
  } catch (error) {
    console.warn('Automatic update check failed:', error);
    return;
  }

  if (!active() || channel !== appStore.betaUpdatesEnabled || channelRevision !== appStore.updateChannelRevision || appStore.updateChannelChanging || appStore.updateInstalling || appStore.updateInstalled || !update) return;

  let dismissedVersion: string | null = null;
  let notifiedVersion: string | null = null;
  try {
    [dismissedVersion, notifiedVersion] = await Promise.all([
      invoke<string | null>('get_setting', { key: 'update_dismissed_version' }).catch((error) => {
        console.warn('Failed to look up dismissed update version:', error);
        return null;
      }),
      invoke<string | null>('get_setting', { key: 'update_notified_version' }).catch((error) => {
        console.warn('Failed to look up notified update version:', error);
        return null;
      }),
    ]);
  } catch (error) {
    console.warn('Update state lookup failed:', error);
  }
  if (
    !active()
    || channel !== appStore.betaUpdatesEnabled
    || channelRevision !== appStore.updateChannelRevision
    || appStore.updateChannelChanging
    || appStore.updateInstalling
    || appStore.updateInstalled
  ) return;

  if (dismissedVersion === update.version) return;

  appStore.updateInfo = update;

  if (notifiedVersion === update.version) return;
  if (!(await ensureNotificationPermission())) return;

  try {
    await invoke('notify_update_available', { version: update.version });
  } catch (error) {
    console.warn('Update notification failed:', error);
    return;
  }

  try {
    await saveSetting('update_notified_version', update.version);
  } catch (error) {
    console.warn('Failed to persist notified update version:', error);
  }
  } finally {
    automaticCheckInFlight = false;
  }
}

export function startAutomaticUpdateChecks(): () => void {
  let active = true;
  const check = () => { void checkForAutomaticUpdates(() => active); };
  let timer: number | undefined;
  const age = updateChecks.restored ? Date.now() - updateChecks.at : -1;
  updateChecks.restored = false;
  if (age >= 0 && age < UPDATE_CHECK_INTERVAL_MS) {
    timer = window.setTimeout(() => { check(); timer = window.setInterval(check, UPDATE_CHECK_INTERVAL_MS); }, UPDATE_CHECK_INTERVAL_MS - age);
  } else {
    check();
    timer = window.setInterval(check, UPDATE_CHECK_INTERVAL_MS);
  }
  window.addEventListener('online', check);
  // Sent by MainActivity.kt when the user taps the update notification of the daily background check.
  const show = () => {
    appStore.settingsOpen = false;
    appStore.currentPage = 'home';
    check();
  };
  window.addEventListener('verenu-show-update', show);

  return () => {
    active = false;
    window.removeEventListener('online', check);
    window.removeEventListener('verenu-show-update', show);
    window.clearInterval(timer);
  };
}
