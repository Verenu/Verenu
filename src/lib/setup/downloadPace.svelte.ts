import { localSttStore } from '../localSttStore.svelte';

/** Progress and a steady guess at the time left for one speech model download. */
export class DownloadPace {
  secondsLeft = $state<number | null>(null);
  private from: { id: string; at: number; bytes: number } | null = null;

  constructor(private modelId: () => string | null) {
    $effect(() => {
      const id = this.modelId();
      const event = id ? localSttStore.downloadProgress[id] : undefined;
      if (!id || !event || !event.total_bytes) { this.secondsLeft = null; return; }
      const now = performance.now();
      if (this.from?.id !== id || event.downloaded_bytes < this.from.bytes) {
        // A resumed download starts part way, so only what arrives from here on says how fast it goes.
        this.from = { id, at: now, bytes: event.downloaded_bytes };
        this.secondsLeft = null;
        return;
      }
      const seconds = (now - this.from.at) / 1000;
      const fetched = event.downloaded_bytes - this.from.bytes;
      if (seconds < 1.5 || fetched <= 0) return;
      this.secondsLeft = (event.total_bytes - event.downloaded_bytes) / (fetched / seconds);
    });
  }

  /** 0 to 1. Checking and unpacking come after the last byte, so the bar keeps a little back for them. */
  readonly progress = $derived.by(() => {
    const id = this.modelId();
    if (!id) return 0;
    if (localSttStore.downloadStage[id] === 'verifying' || localSttStore.downloadStage[id] === 'extracting') return 0.97;
    return Math.min(1, Math.max(0, localSttStore.downloadProgress[id]?.progress ?? 0)) * 0.95;
  });

  readonly label = $derived.by(() => {
    const id = this.modelId();
    const stage = id ? localSttStore.downloadStage[id] : undefined;
    if (stage === 'verifying' || stage === 'extracting') return 'Almost there';
    return timeLeft(this.secondsLeft);
  });
}

export function timeLeft(seconds: number | null): string {
  if (seconds === null || !Number.isFinite(seconds)) return 'Downloading';
  if (seconds < 8) return 'A few seconds left';
  if (seconds < 55) return `About ${Math.ceil(seconds / 10) * 10} seconds left`;
  const minutes = Math.round(seconds / 60);
  if (minutes > 90) return 'More than an hour left';
  return minutes <= 1 ? 'About a minute left' : `About ${minutes} minutes left`;
}
