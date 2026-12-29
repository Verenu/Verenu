import type { GlobalMessage, ProviderStatusAlert } from './stores';
import { appStore } from './stores';
import { isAndroid } from './platform';
import { invoke, isTauriRuntime, listen } from './tauri';
import { ensureNotificationPermission, isNotificationPermissionGranted } from './notifications';

const CHECK_INTERVAL_MS = 30 * 60 * 1000;
// Spreads installs out so they do not all call the server at the same moment.
const CHECK_JITTER_MS = 5 * 60 * 1000;
const SERVICE_CHECKS_SETTING = 'verenu_service_checks_enabled';

/** Kept with the page memory, so reopening the window does not ask again. */
export const serviceChecks = { at: 0, restored: false, noted: () => {} };

let serviceChecksEnabled = true;
let serviceChecksPreference: Promise<boolean> | null = null;
let serviceChecksPreferenceVersion = 0;
let lastStatusNotificationKey: string | null = null;
let lastStatusPermissionDeniedKey: string | null = null;
let inFlightStatusNotificationKey: string | null = null;

async function getServiceChecksEnabled(): Promise<boolean> {
  if (!serviceChecksPreference) {
    const requestVersion = serviceChecksPreferenceVersion;
    serviceChecksPreference = invoke<boolean | null>('get_setting', { key: SERVICE_CHECKS_SETTING })
      .then((value) => {
        if (requestVersion === serviceChecksPreferenceVersion) {
          serviceChecksEnabled = value ?? true;
        }
        return serviceChecksEnabled;
      })
      .catch(() => {
        if (requestVersion === serviceChecksPreferenceVersion) {
          serviceChecksEnabled = true;
        }
        return serviceChecksEnabled;
      });
  }
  return serviceChecksPreference;
}

export function setServiceChecksEnabled(enabled: boolean): void {
  serviceChecksPreferenceVersion += 1;

  if (serviceChecksEnabled === enabled) {
    serviceChecksPreference = Promise.resolve(enabled);
    return;
  }

  serviceChecksEnabled = enabled;
  serviceChecksPreference = Promise.resolve(enabled);

  if (!enabled) {
    appStore.providerStatusAlerts = [];
    appStore.globalMessage = null;
    appStore.apiHealthy = null;
    lastStatusNotificationKey = null;
    lastStatusPermissionDeniedKey = null;
    inFlightStatusNotificationKey = null;
    return;
  }

  void checkStatus();
}

export async function checkStatus(): Promise<void> {
  if (!(await getServiceChecksEnabled())) return;

  const [alertsResult, messageResult] = await Promise.allSettled([
    invoke<ProviderStatusAlert[] | null>('check_provider_status'),
    invoke<GlobalMessage | null>('check_global_message'),
  ]);

  if (!serviceChecksEnabled) return;

  if (alertsResult.status === 'fulfilled') {
    if (!appStore.providerStatusSimulation) {
      appStore.providerStatusAlerts = alertsResult.value ?? [];
    }
  } else {
    console.warn('Provider status check failed:', alertsResult.reason);
  }

  if (messageResult.status === 'fulfilled') {
    const message = messageResult.value;
    if (!appStore.globalMessageSimulation) {
      appStore.globalMessage = message && message.showToUsers
        ? { ...message, showToUsers: true }
        : null;
    }
  } else {
    console.warn('Global message check failed:', messageResult.reason);
  }

  serviceChecks.noted();
  if (alertsResult.status !== 'fulfilled' || messageResult.status !== 'fulfilled') {
    return;
  }

  const globalMessage = appStore.globalMessage;
  const providerAlerts = appStore.providerStatusAlerts;
  if (providerAlerts.length === 0 && !globalMessage) {
    // Verenu remembers the last notice for the next page, so it hears that this one is over.
    if (!isAndroid) void invoke('notify_provider_and_global_message', { providerSummary: '', globalMessage: '' }).catch(() => {});
    lastStatusNotificationKey = null;
    lastStatusPermissionDeniedKey = null;
    inFlightStatusNotificationKey = null;
    return;
  }

  const notificationKey = JSON.stringify({
    providers: providerAlerts
      .map((alert) => ({
        id: alert.providerId,
        status: alert.status,
        message: alert.message,
      }))
      .sort((left, right) => left.id.localeCompare(right.id)),
    message: globalMessage?.message ?? null,
    visibleUntil: globalMessage?.visibleUntil ?? null,
  });
  if (notificationKey === lastStatusNotificationKey || notificationKey === inFlightStatusNotificationKey) {
    return;
  }

  inFlightStatusNotificationKey = notificationKey;
  const notificationPreferenceVersion = serviceChecksPreferenceVersion;
  const providerSummary = providerAlerts
    .map((alert) => `${alert.providerName}: ${alert.message || alert.status}`)
    .join('\n');
  try {
    if (notificationKey === lastStatusPermissionDeniedKey
      && !(await isNotificationPermissionGranted())) {
      return;
    }
    if (!serviceChecksEnabled || serviceChecksPreferenceVersion !== notificationPreferenceVersion) {
      return;
    }
    if (!(await ensureNotificationPermission())) {
      if (serviceChecksEnabled && serviceChecksPreferenceVersion === notificationPreferenceVersion) {
        lastStatusPermissionDeniedKey = notificationKey;
      }
      return;
    }
    if (!serviceChecksEnabled || serviceChecksPreferenceVersion !== notificationPreferenceVersion) {
      return;
    }
    await invoke('notify_provider_and_global_message', {
      providerSummary,
      globalMessage: globalMessage?.message ?? '',
    });
    lastStatusNotificationKey = notificationKey;
    lastStatusPermissionDeniedKey = null;
  } catch (error) {
    console.warn('Service status notification failed:', error);
  } finally {
    if (inFlightStatusNotificationKey === notificationKey) {
      inFlightStatusNotificationKey = null;
    }
  }
}

async function isMainWindowVisible(): Promise<boolean> {
  if (!isTauriRuntime()) return !document.hidden;
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    return await getCurrentWindow().isVisible();
  } catch {
    return true;
  }
}

export function startProviderStatusChecks(): () => void {
  let disposed = false;
  let timer: number | undefined;
  let dictatedSinceCheck = false;
  const unlisteners: Array<() => void> = [];

  const check = () => {
    serviceChecks.at = Date.now();
    dictatedSinceCheck = false;
    void checkStatus();
  };
  const schedule = () => {
    timer = window.setTimeout(async () => {
      // Idle in the tray: nobody is looking and nobody has dictated.
      const wanted = dictatedSinceCheck || await isMainWindowVisible();
      if (disposed) return;
      if (wanted) check();
      schedule();
    }, CHECK_INTERVAL_MS + Math.random() * CHECK_JITTER_MS);
  };
  // Catch up when someone opens the window after skipped checks.
  const checkIfStale = () => {
    if (Date.now() - serviceChecks.at >= CHECK_INTERVAL_MS) check();
  };
  const on = (event: string, handler: () => void) => {
    listen(event, handler)
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlisteners.push(unlisten);
      })
      .catch(() => {});
  };

  if (serviceChecks.restored) checkIfStale();
  else check();
  serviceChecks.restored = false;
  schedule();
  window.addEventListener('focus', checkIfStale);
  on('verenu:recheck-provider-status', check);
  on('verenu:transcribed', () => { dictatedSinceCheck = true; });

  return () => {
    disposed = true;
    window.clearTimeout(timer);
    window.removeEventListener('focus', checkIfStale);
    unlisteners.forEach((unlisten) => unlisten());
  };
}
