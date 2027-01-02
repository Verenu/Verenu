import { invoke } from './tauri';

/**
 * Local time by the system's rules, not the web view's.
 *
 * A web view brings its own list of time zones. It can be older than the system's, and then every
 * time is an hour off after a government changes its clocks. The system tells us how far local time
 * is from UTC and when that changes, and everything on screen goes through here.
 */

export type OffsetStep = [from: number, seconds: number];

let steps = $state.raw<OffsetStep[]>([]);

export function setLocalOffsets(next: OffsetStep[]): void {
  if (JSON.stringify(next) !== JSON.stringify(steps)) steps = next;
}

export async function loadLocalOffsets(): Promise<void> {
  try {
    const next = await invoke<OffsetStep[]>('get_local_offsets');
    if (Array.isArray(next) && next.length > 0) setLocalOffsets(next);
  } catch (error) {
    console.error('get_local_offsets failed:', error);
  }
}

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
  return low > 0 ? steps[low - 1][1] : -new Date(ms).getTimezoneOffset() * 60;
}

function wallClock(at: Date | number): Date {
  const ms = Number(at);
  return new Date(ms + offsetAt(ms) * 1000);
}

export function formatLocal(at: Date | number, options: Intl.DateTimeFormatOptions): string {
  return wallClock(at).toLocaleString([], { ...options, timeZone: 'UTC' });
}

export function fromWallClock(shown: number): number {
  const [before, after] = [-86_400_000, 86_400_000].map((away) => offsetAt(shown + away));
  const early = shown - before * 1000;
  const late = shown - after * 1000;
  return offsetAt(early) !== before && offsetAt(late) === after ? late : early;
}

export function localDay(at: Date | number = Date.now()): string {
  return wallClock(at).toISOString().slice(0, 10);
}
