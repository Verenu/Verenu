import { contextsStore } from './contextsStore.svelte';
import { catchUpWithDictations, dictationHealth } from './dictationHealthStore.svelte';
import { isAndroid } from './platform';
import { cleanupDownload } from './setup/cleanupDownload.svelte';
import { speechUpgradePlanned } from './setup/speechUpgrade.svelte';
import { appStore, type UpdateInfo, type GlobalMessage, type ProviderStatusAlert } from './stores.svelte';
import { serviceChecks } from './serviceStatus';
import { invoke, isTauriRuntime, listenersReady } from './tauri';
import { updateChecks } from './updates';

const active = () => isTauriRuntime() && !isAndroid;

type Missed = { failure: string | null; transcribed: boolean; storageFull: boolean };
type Updates = { at: number; info: UpdateInfo | null };
type Services = { at: number; alerts: ProviderStatusAlert[]; message: GlobalMessage | null };
type Memory = { updates?: Updates; services?: Services; place?: Place; health?: Pick<typeof dictationHealth, 'failure' | 'refused'>; storageFull?: boolean };
type Place = ReturnType<typeof currentPlace>;

function currentPlace() {
  return {
    page: appStore.currentPage,
    settingsOpen: appStore.settingsOpen,
    settingsSection: appStore.settingsSection,
    group: contextsStore.selectedId,
    devMode: appStore.devModeEnabled,
    legacy: appStore.legacyFeaturesEnabled,
  };
}

export async function restorePage(): Promise<void> {
  if (!active()) return;
  const memory = await invoke<Memory | null>('page_memory').catch(() => null);
  const place = memory?.place;
  if (place) {
    appStore.devModeEnabled = place.devMode;
    appStore.legacyFeaturesEnabled = place.legacy;
    appStore.settingsSection = place.settingsSection;
    appStore.settingsOpen = place.settingsOpen;
    appStore.currentPage = place.page;
    contextsStore.selectedId = place.group;
  }
  if (memory?.health) Object.assign(dictationHealth, memory.health);
  if (memory?.updates) {
    Object.assign(updateChecks, { at: memory.updates.at, restored: true });
    appStore.updateInfo = memory.updates.info;
  }
  if (memory?.services) {
    Object.assign(serviceChecks, { at: memory.services.at, restored: true });
    appStore.providerStatusAlerts = memory.services.alerts;
    appStore.globalMessage = memory.services.message;
  }
  if (memory?.storageFull) appStore.recoveryStorageWarning = true;
}

export function keepPage(): void {
  if (!active()) return;
  const keep = (key: keyof Memory, value: unknown) => void invoke('keep_page_memory', { key, value }).catch(() => {});
  $effect(() => keep('place', currentPlace()));
  const keepChecks = () => {
    if (updateChecks.at) keep('updates', { at: updateChecks.at, info: $state.snapshot(appStore.updateInfo) } satisfies Updates);
    if (serviceChecks.at && !appStore.providerStatusSimulation && !appStore.globalMessageSimulation) {
      keep('services', { at: serviceChecks.at, alerts: $state.snapshot(appStore.providerStatusAlerts), message: $state.snapshot(appStore.globalMessage) } satisfies Services);
    }
  };
  $effect(keepChecks);
  $effect(() => {
    updateChecks.noted = serviceChecks.noted = keepChecks;
    return () => { updateChecks.noted = serviceChecks.noted = () => {}; };
  });
  $effect(() => keep('health', { failure: $state.snapshot(dictationHealth.failure), refused: $state.snapshot(dictationHealth.refused) }));
  $effect(() => keep('storageFull', appStore.recoveryStorageWarning || null));
  $effect(() => {
    const busy = appStore.setupComplete === false || appStore.updateInstalling || (!appStore.isOnline && (speechUpgradePlanned() || cleanupDownload.planned !== null));
    void invoke('set_page_busy', { busy }).catch(() => {});
  });
}

export async function hearWhatWaited(): Promise<void> {
  if (!active()) return;
  await listenersReady();
  const missed = await invoke<Missed | null>('page_listening').catch(() => null);
  if (!missed) return;
  catchUpWithDictations(missed);
  if (missed.storageFull) appStore.recoveryStorageWarning = true;
}
