import { deviceIcon } from '../components/settings/sync/deviceState';
import { formatSyncError } from '../errors';
import { isAndroid } from '../platform';
import { announceSyncPage, refreshSyncStatus, syncStore, type DiscoveredDevice } from '../syncStore.svelte';
import { invoke } from '../tauri';

/** start: why. look: waiting for a device. found: pick one. get: it has no Verenu. show and type: the two sides of the code. */
export type AddView = 'start' | 'look' | 'found' | 'get' | 'tailscale' | 'show' | 'type' | 'paired';

/** How long looking stays hopeful before it says that nothing is there. */
export const SLOW_MS = 10_000;

/** Adding another device, step by step. Setup and Home show the same steps around it. */
export class AddDevice {
  private step = $state<'start' | 'look' | 'get' | 'tailscale'>('look');
  /** What was nearby when someone said theirs is not among them. */
  private ignored = $state.raw<string[]>([]);
  slow = $state(false);
  code = $state('');
  busy = $state(false);
  starting = $state('');
  error = $state('');
  private closed = false;

  constructor(first: 'start' | 'look' = 'look') { this.step = first; }

  private readonly pairing = $derived(syncStore.status?.pairing ?? null);
  readonly nearby = $derived((syncStore.status?.discovered ?? []).filter((device) => !device.paired));
  readonly paired = $derived(syncStore.paired);
  readonly peer = $derived(this.pairing && this.pairing.phase !== 'failed' ? this.pairing : null);
  readonly peerName = $derived(this.peer?.peer_name || 'the other device');
  readonly pairedName = $derived(syncStore.status?.peers.find((peer) => peer.uuid === this.paired?.uuid)?.name || this.paired?.name || '');
  /** Why the last try did not work. Gone with the next one. */
  readonly failure = $derived(this.error || (this.pairing?.phase === 'failed'
    ? /declined/i.test(this.pairing.error ?? '') ? `${this.pairing.peer_name} said no.` : `Could not pair with ${this.pairing.peer_name}. ${formatSyncError(this.pairing.error)}` : ''));
  readonly codeError = $derived(this.error || (this.peer?.error ? formatSyncError(this.peer.error, 'Could not complete pairing') : ''));

  readonly view = $derived.by((): AddView => {
    if (this.paired) return 'paired';
    if (this.peer) return this.peer.kind === 'incoming' ? 'type' : 'show';
    const appeared = this.nearby.some((device) => !this.ignored.includes(device.uuid));
    if (this.step === 'tailscale') return 'tailscale';
    if (this.step === 'get' && !appeared) return 'get';
    if (this.step === 'start' && !this.failure) return 'start';
    return this.nearby.length ? 'found' : 'look';
  });

  /** What the other device looks like in the picture. */
  readonly other = $derived.by((): 'phone' | 'laptop' | 'monitor' => {
    const name = this.view === 'paired' ? this.pairedName : this.view === 'found' ? this.nearby[0]?.name : '';
    const icon = deviceIcon(name ?? '');
    return icon === 'phone' || icon === 'laptop' || icon === 'monitor' ? icon : isAndroid ? 'monitor' : 'phone';
  });

  readonly heading = $derived.by(() => {
    switch (this.view) {
      case 'start': return 'Talk on one. The others go quiet.';
      case 'look': return this.slow ? 'Nothing nearby yet.' : 'Looking nearby.';
      case 'found': return this.nearby.length > 1 ? 'Which one?' : deviceIcon(this.nearby[0].name) === 'phone' ? 'Found your phone.' : 'Found another device.';
      case 'get': return `Get it on your ${isAndroid ? 'computer' : 'other device'}.`;
      case 'tailscale': return 'On another network.';
      case 'show': return `Type this on ${this.peerName}.`;
      case 'type': return `Type the code from ${this.peerName}.`;
      case 'paired': return `Paired with ${this.pairedName}.`;
    }
  });

  /** False where there is nothing to go back to, so whoever shows this decides. */
  readonly canGoBack = $derived(this.view === 'get' || this.view === 'tailscale');

  /** From when the steps are on screen until they are gone, others can find this device. */
  open(): () => void {
    syncStore.adding = true;
    void refreshSyncStatus();
    const hide = announceSyncPage();
    return () => {
      this.closed = true;
      hide();
      if (this.pairing) void this.cancel();
      syncStore.paired = null;
      syncStore.adding = false;
    };
  }

  /** Looks as long as nobody is there, and says so after a while. */
  watch(): (() => void) | void {
    this.slow = false;
    if (this.view !== 'look') return;
    const timer = setTimeout(() => { this.slow = true; }, SLOW_MS);
    return () => clearTimeout(timer);
  }

  /** The cells start empty for whoever asks next. Call from an effect. */
  clearCode() {
    void this.peer?.peer_uuid;
    this.code = '';
  }

  look = () => { this.error = ''; this.ignored = []; this.step = 'look'; syncStore.paired = null; };
  get = () => { this.error = ''; this.ignored = this.nearby.map((device) => device.uuid); this.step = 'get'; };
  tailscale = () => { this.error = ''; this.step = 'tailscale'; };

  async pair(device: DiscoveredDevice) {
    if (this.starting) return;
    this.starting = device.uuid;
    this.error = '';
    this.step = 'look';
    try {
      await invoke<string>('sync_start_pairing', { deviceUuid: device.uuid });
      await this.started();
    } catch (err) {
      this.error = formatSyncError(err, `Could not start pairing with ${device.name}`);
      await refreshSyncStatus();
    }
    this.starting = '';
  }

  /** Someone can leave before the other device was even asked. Then nobody is there to go on. */
  started = () => this.closed ? this.cancel() : refreshSyncStatus();

  async cancel() {
    await invoke('sync_cancel_pairing').catch(() => {});
    await refreshSyncStatus();
  }

  type(code: string) { this.code = code; this.error = ''; }

  async answer(approve: boolean) {
    if (this.busy || (approve && this.code.length !== 6)) return;
    this.busy = true;
    this.error = '';
    this.step = 'look';
    try {
      await invoke('sync_respond_to_pairing', { code: approve ? this.code : '', approve });
    } catch (err) {
      if (approve) this.error = formatSyncError(err, 'Could not complete pairing');
    }
    await refreshSyncStatus();
    this.code = '';
    this.busy = false;
  }
}
