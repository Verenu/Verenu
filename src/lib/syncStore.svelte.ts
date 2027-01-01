import { invoke, listen } from './tauri';
import { fetchSnippets, fetchDictionary } from './stores.svelte';
import { loadContexts } from './contextsStore.svelte';
import { startPolling } from './polling';

export interface SyncDeviceInfo {
  uuid: string;
  name: string;
  port?: number;
  tailscale_ips?: string[];
  /** How the other devices show this one, if another has the same name. */
  shown_as?: string | null;
}

export interface DiscoveredDevice {
  uuid: string;
  name: string;
  addresses: string[];
  port: number;
  paired: boolean;
  last_seen_ms: number;
}

/** Why a sync did not happen. Decided in Rust, see `src-tauri/src/sync/failure.rs`. */
export type SyncReason = 'offline' | 'not_open' | 'no_answer' | 'blocked' | 'local_network' | 'interrupted' | 'not_recognized' | 'key_changed'
  | 'key_unreadable' | 'key_missing' | 'update_here' | 'update_there' | 'update_both' | 'storage_full' | 'other';

export interface PairedDevice {
  uuid: string;
  name: string;
  added_at: string | null;
  last_sync_at: string | null;
  state: string;
  error: string | null;
  reason?: SyncReason | null;
  online: boolean;
  connection_address?: string | null;
  /** The kind of network in use right now. */
  route?: 'lan' | 'tailscale' | null;
  /** The device that introduced the two, until they have met directly. */
  introduced_by?: string | null;
  /** It did not let this device silence it the last time. */
  refuses_mute?: boolean;
  /** Only while a sync is much bigger than normal, and for a moment after it. */
  catch_up?: CatchUp | null;
}

export interface CatchUp {
  /** From 0 to 99 while something is left. `null` if the other device does not say how much there is. */
  percent: number | null;
  /** Changes left, or changes that have arrived so far without a percent. */
  records: number;
  done: boolean;
}

/**
 * A device that a paired device knows. `asks` waits for an answer here, `asked` for the other
 * person, `answered` for the device in the middle. The last five ended, and say why.
 */
export interface Introduction {
  uuid: string;
  name: string;
  /** The paired device that knows both. */
  via: string;
  state: 'known' | 'asks' | 'asked' | 'answered' | 'declined' | 'expired' | 'gone' | 'full' | 'unmet';
  /** Only offered where one looks for a device to add. */
  quiet: boolean;
}

export interface PairingState {
  kind: 'incoming' | 'outgoing';
  phase: 'connecting' | 'waiting_for_code' | 'awaiting_code' | 'verifying' | 'failed';
  peer_uuid: string;
  peer_name: string;
  code: string | null;
  error: string | null;
}

export interface SyncStatus {
  this_device: SyncDeviceInfo;
  listener_active: boolean;
  pairing: PairingState | null;
  discovered: DiscoveredDevice[];
  peers: PairedDevice[];
  introductions?: Introduction[];
  /** Why sync is not running on this device. */
  problem?: SyncReason | null;
  last_error_hint: string | null;
}

/** A device that was just paired for the first time. */
export interface NewPair {
  uuid: string;
  name: string;
  /** Both muting settings were turned on along with it. */
  muting: boolean;
}

export const syncStore = $state({
  /** Until someone has seen the message about it. */
  paired: null as NewPair | null,
  loaded: false,
  status: null as SyncStatus | null,
  /** The steps for adding a device are on screen. They show the code and the result themselves. */
  adding: false,
});

export async function refreshSyncStatus(): Promise<void> {
  try {
    const status = await invoke<SyncStatus>('sync_get_status');
    syncStore.status = status;
    syncStore.loaded = true;
  } catch (error) {
    console.error('Failed to load sync status:', error);
    syncStore.loaded = true;
  }
}

/** Well within the 30 seconds that Rust waits before it takes the page for closed. */
const PAGE_RENEWAL_MS = 10_000;

let saying: Promise<unknown> | null = null;

/**
 * Keeps this device visible for pairing while the Sync page is on screen. Rust forgets it soon
 * after the page falls silent, so a crash or a reload cannot leave it on.
 */
export function announceSyncPage(): () => void {
  let open = false;
  const say = (next: boolean) => {
    if (!next && !open) return;
    open = next;
    // One after the other: a late "open" must not undo a "closed".
    const tell = () => invoke('sync_page_open', { open: next }).catch(() => { /* Then the device is not visible. */ });
    const said: Promise<unknown> = saying ? saying.then(tell) : tell();
    saying = said;
    void said.then(() => { if (saying === said) saying = null; });
  };
  const look = () => say(document.visibilityState !== 'hidden');
  const leave = () => say(false);
  look();
  const timer = setInterval(look, PAGE_RENEWAL_MS);
  document.addEventListener('visibilitychange', look);
  window.addEventListener('pagehide', leave);
  return () => {
    clearInterval(timer);
    document.removeEventListener('visibilitychange', look);
    window.removeEventListener('pagehide', leave);
    leave();
  };
}

export function thisDeviceName(): string {
  return syncStore.status?.this_device.name ?? '';
}

/** Calls `refresh` when a sync ends, and for changes that arrive over a link that stays open. */
export async function listenForSyncCompletion(refresh: () => void): Promise<() => void> {
  const stops = await Promise.all([
    listen<{ state: string }>('verenu:sync-status', (event) => {
      if (event.payload.state === 'synced') refresh();
    }),
    listen('verenu:sync-data-changed', () => refresh()),
  ]);
  return () => { for (const stop of stops) stop(); };
}

export function startSyncListeners(): () => void {
  const poll = startPolling(refreshSyncStatus,
    () => syncStore.status?.pairing ? 1000 : 30_000,
    { hiddenIntervalMs: 30_000, immediate: false });

  const unlisteners: Array<Promise<() => void>> = [
    listen('verenu:sync-devices-changed', () => {
      poll.request();
    }),
    listen('verenu:sync-status', () => {
      poll.request();
    }),
    listen<{ uuid: string; catch_up: CatchUp | null }>('verenu:sync-catch-up', ({ payload }) => {
      const peer = syncStore.status?.peers.find((device) => device.uuid === payload.uuid);
      if (peer) peer.catch_up = payload.catch_up;
    }),
    listen<{ uuid: string; name: string }>('verenu:sync-pair-request', () => {
      poll.request();
    }),
    listen<{ uuid: string; ok: boolean; message: string; name?: string; new?: boolean; muting?: boolean }>('verenu:sync-pair-result', ({ payload }) => {
      if (payload.ok && payload.new) syncStore.paired = { uuid: payload.uuid, name: payload.name ?? 'your device', muting: !!payload.muting };
      poll.request();
    }),
    listen<{ tables: string[] }>('verenu:sync-data-changed', (event) => {
      const tables = event.payload.tables ?? [];
      if (tables.includes('dictionary') || tables.includes('dictionary_corrections')) void fetchDictionary();
      if (tables.includes('snippets')) void fetchSnippets();
      if (tables.includes('contexts')) void loadContexts(true);
      poll.request();
    }),
  ];
  void Promise.allSettled(unlisteners).then(() => poll.request());

  return () => {
    poll.stop();
    for (const promise of unlisteners) {
      void promise.then((unlisten) => unlisten()).catch(() => {});
    }
  };
}
