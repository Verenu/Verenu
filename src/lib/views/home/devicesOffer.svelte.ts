import { syncStore } from '../../syncStore.svelte';

const KEY = 'verenu-home-devices';
type Memory = 'open' | 'gone' | null;

function read(): Memory {
  try {
    const saved = localStorage.getItem(KEY);
    return saved === 'open' || saved === 'gone' ? saved : null;
  } catch { return null; }
}

/** The card on Home that offers to add a device. Closing it or pairing a device ends it for good. */
class DevicesOffer {
  private memory = $state<Memory>(read());

  /** Remembered, so Home paints the right one of the two at once instead of swapping them a moment later. */
  readonly open = $derived.by(() => {
    if (this.memory === 'gone') return false;
    // While a device is being added, the card waits behind the dialog.
    if (syncStore.adding) return this.memory === 'open';
    const status = syncStore.status;
    if (!status) return this.memory === 'open';
    return status.listener_active && status.peers.length === 0;
  });

  /** Keeps up with what is known. Call from an effect. */
  follow() {
    const status = syncStore.status;
    if (this.memory === 'gone' || !status || syncStore.adding) return;
    if (status.peers.length) this.save('gone');
    else if (status.listener_active) this.save('open');
  }

  /** Reads the memory again, as a new start of the app does. */
  recall() { this.memory = read(); }

  dismiss = () => this.save('gone');

  private save(next: 'open' | 'gone') {
    if (this.memory === next) return;
    this.memory = next;
    try { localStorage.setItem(KEY, next); } catch { /* It comes back after a restart. */ }
  }
}

export const devicesOffer = new DevicesOffer();
