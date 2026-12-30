import { invoke } from './tauri';

/**
 * Local time by the system's rules, not the web view's.
 *
 * A web view brings its own list of time zones. It can be older than the system's, and then every
 * time is an hour off after a government changes its clocks. The system tells us how far local time
 * is from UTC and when that changes, and everything on screen goes through here.
 */

/** From this moment on (milliseconds since 1970), local time is this many seconds ahead of UTC. */
export type OffsetStep = [from: number, seconds: number];

let steps = $state.raw<OffsetStep[]>([]);

export function setLocalOffsets(next: OffsetStep[]): void {
  if (JSON.stringify(next) !== JSON.stringify(steps)) steps = next;
}

/** Reads the system's rules again. Someone may have traveled. */
export async function loadLocalOffsets(): Promise<void> {
  try {
    const next = await invoke<OffsetStep[]>('get_local_offsets');
    if (Array.isArray(next) && next.length > 0) setLocalOffsets(next);
  } catch (error) {
    console.error('get_local_offsets failed:', error);
  }
}

/** Reads the rules before the first page appears, but never holds it up for long. */
export function startLocalTime(): Promise<void> {
  addEventListener('focus', () => void loadLocalOffsets());
  document.addEventListener('visibilitychange', () => { if (!document.hidden) void loadLocalOffsets(); });
  return Promise.race([loadLocalOffsets(), new Promise<void>((resolve) => setTimeout(resolve, 250))]);
}

function offsetAt(ms: number): number {
  let low = 0;
  let high = steps.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (steps[middle][0] <= ms) low = middle + 1; else high = middle;
  }
  // Older than what the system told us, or it did not answer. The web view's guess has to do.
  return low > 0 ? steps[low - 1][1] : -new Date(ms).getTimezoneOffset() * 60;
}

/** A date whose UTC fields show the local clock. Only for reading those and for formatting. */
function wallClock(at: Date | number): Date {
  const ms = Number(at);
  return new Date(ms + offsetAt(ms) * 1000);
}

/** Like `toLocaleString`, in the system's local time. Name every part to show. */
export function formatLocal(at: Date | number, options: Intl.DateTimeFormatOptions): string {
  return wallClock(at).toLocaleString([], { ...options, timeZone: 'UTC' });
}

/**
 * The first moment when the local clock shows this, given as if it were UTC. Where the clock
 * skips it, as some countries do with midnight, the moment of the change.
 */
export function fromWallClock(shown: number): number {
  const [before, after] = [-86_400_000, 86_400_000].map((away) => offsetAt(shown + away));
  const early = shown - before * 1000;
  const late = shown - after * 1000;
  return offsetAt(early) !== before && offsetAt(late) === after ? late : early;
}

/** The local calendar day, as in 2026-12-29. */
export function localDay(at: Date | number = Date.now()): string {
  return wallClock(at).toISOString().slice(0, 10);
}
