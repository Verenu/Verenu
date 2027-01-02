import { syncStore } from '../../syncStore.svelte';

const KEY = 'verenu-home-devices';
type Memory = 'open' | 'gone' | null;

function read(): Memory {
  try {
    const saved = localStorage.getItem(KEY);
    return saved === 'open' || saved === 'gone' ? saved : null;
  } catch { return null; }
}

class DevicesOffer {
  private memory = $state<Memory>(read());

  readonly open = $derived.by(() => {
    if (this.memory === 'gone') return false;
    if (syncStore.adding) return this.memory === 'open';
    const status = syncStore.status;
    if (!status) return this.memory === 'open';
    return status.listener_active && status.peers.length === 0;
  });

  follow() {
    const status = syncStore.status;
    if (this.memory === 'gone' || !status || syncStore.adding) return;
    if (status.peers.length) this.save('gone');
    else if (status.listener_active) this.save('open');
  }

  recall() { this.memory = read(); }

  dismiss = () => this.save('gone');

  private save(next: 'open' | 'gone') {
    if (this.memory === next) return;
    this.memory = next;
    try { localStorage.setItem(KEY, next); } catch { }
  }
}

export const devicesOffer = new DevicesOffer();
