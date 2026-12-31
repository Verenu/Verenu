import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn(async (_command: string, _args?: Record<string, unknown>) => undefined));
vi.mock('./tauri', () => ({ invoke, listen: vi.fn(async () => () => {}) }));
const { announceSyncPage } = await import('./syncStore.svelte');
const { formatSyncError } = await import('./errors');

let visible: DocumentVisibilityState = 'visible';
const said = () => invoke.mock.calls.filter(([command]) => command === 'sync_page_open').map(([, args]) => args?.open);
const change = (next: DocumentVisibilityState) => { visible = next; document.dispatchEvent(new Event('visibilitychange')); };

beforeEach(() => {
  vi.useFakeTimers();
  invoke.mockClear();
  visible = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visible);
});
afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

it('keeps saying that the page is open, and says once that it is gone', async () => {
  const stop = announceSyncPage();
  expect(said()).toEqual([true]);
  await vi.advanceTimersByTimeAsync(29_000);
  expect(said()).toEqual([true, true, true]);
  stop();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(said()).toEqual([true, true, true, false]);
});

it('is closed while the window is hidden or the app is in the background', async () => {
  const stop = announceSyncPage();
  change('hidden');
  await vi.advanceTimersByTimeAsync(60_000);
  expect(said()).toEqual([true, false]);
  change('visible');
  await vi.advanceTimersByTimeAsync(0);
  expect(said()).toEqual([true, false, true]);
  window.dispatchEvent(new Event('pagehide'));
  await vi.advanceTimersByTimeAsync(0);
  expect(said()).toEqual([true, false, true, false]);
  stop();
});

it('never lets a slow "open" overtake the "closed" after it', async () => {
  let arrive = () => {};
  invoke.mockImplementationOnce(() => new Promise((done) => { arrive = () => done(undefined); }));
  const stop = announceSyncPage();
  stop();
  await vi.advanceTimersByTimeAsync(5_000);
  expect(said()).toEqual([true]);
  arrive();
  await vi.advanceTimersByTimeAsync(0);
  expect(said()).toEqual([true, false]);
});

it('shows what to do when the other device refuses', () => {
  // PAGE_CLOSED in src-tauri/src/sync/nearby.rs. Older versions put a word in front of it.
  const text = 'The other device is not open for pairing. Open Settings > Sync on it, then try again.';
  expect(formatSyncError(text)).toContain('Open Settings > Sync on it');
  expect(formatSyncError(`rejected: ${text}`)).toContain('Open Settings > Sync on it');
  // From src-tauri/src/sync/limits.rs.
  for (const reason of ['Too many tries. Wait a minute, then pair again.', 'Too many wrong codes. Wait five minutes, then pair again.']) {
    expect(formatSyncError(reason)).toContain(reason);
  }
});
