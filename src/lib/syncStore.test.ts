import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const ipc = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
const stores = vi.hoisted(() => ({ fetchSnippets: vi.fn(), fetchDictionary: vi.fn() }));
vi.mock('./tauri', () => ipc);
vi.mock('./stores.svelte', () => stores);
vi.mock('./contextsStore.svelte', () => ({ loadContexts: vi.fn() }));
import { listenForSyncCompletion, startSyncListeners, syncStore } from './syncStore.svelte';

type SyncEventHandler = (event?: { payload?: { tables?: string[]; state?: string } }) => void;
let handlers: Map<string, SyncEventHandler>;
let doc: EventTarget & { hidden: boolean };
let stop: (() => void) | undefined;
beforeEach(() => {
  vi.useFakeTimers();
  doc = Object.assign(new EventTarget(), { hidden: false });
  vi.stubGlobal('document', doc);
  handlers = new Map();
  ipc.invoke.mockReset().mockResolvedValue({ pairing: null });
  ipc.listen.mockReset().mockImplementation(async (event, handler) => {
    handlers.set(event, handler);
    return () => handlers.delete(event);
  });
  syncStore.status = null;
  syncStore.loaded = false;
});
afterEach(() => {
  stop?.();
  stop = undefined;
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('reconstructs initial state after listeners register and uses two idle polls per minute', async () => {
  stop = startSyncListeners();
  await vi.advanceTimersByTimeAsync(0);
  expect(handlers.size).toBe(6);
  expect(ipc.invoke).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(ipc.invoke).toHaveBeenCalledTimes(3);
});

it('refreshes the legacy dictionary store when a mapping-only sync lands', async () => {
  stop = startSyncListeners();
  await vi.advanceTimersByTimeAsync(0);
  stores.fetchDictionary.mockClear();

  handlers.get('verenu:sync-data-changed')!({ payload: { tables: ['dictionary_corrections'] } });
  expect(stores.fetchDictionary).toHaveBeenCalledTimes(1);
});

it('refreshes history consumers only after a sync commits, including counter-only sessions', async () => {
  const refresh = vi.fn();
  const cleanup = await listenForSyncCompletion(refresh);
  const handler = handlers.get('verenu:sync-status')!;
  for (const state of ['connecting', 'syncing', 'error', 'offline']) handler({ payload: { state } });
  expect(refresh).not.toHaveBeenCalled();
  handler({ payload: { state: 'synced' } });
  expect(refresh).toHaveBeenCalledTimes(1);
  // A link that stays open reports what arrives without another state.
  handlers.get('verenu:sync-data-changed')!({ payload: { tables: ['history'] } });
  expect(refresh).toHaveBeenCalledTimes(2);
  cleanup();
  expect(handlers.has('verenu:sync-status') || handlers.has('verenu:sync-data-changed')).toBe(false);
});

it('reacts to hidden incoming pairing events and retains the missed-event fallback', async () => {
  doc.hidden = true;
  stop = startSyncListeners();
  await vi.advanceTimersByTimeAsync(0);
  expect(ipc.invoke).toHaveBeenCalledTimes(1);
  ipc.invoke.mockResolvedValue({ pairing: { kind: 'incoming', phase: 'awaiting_code' } });
  handlers.get('verenu:sync-pair-request')!();
  await vi.advanceTimersByTimeAsync(0);
  expect(syncStore.status?.pairing?.kind).toBe('incoming');
  expect(ipc.invoke).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(30_000);
  expect(ipc.invoke).toHaveBeenCalledTimes(3);
  doc.hidden = false;
  doc.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(3000);
  expect(ipc.invoke).toHaveBeenCalledTimes(7);
});

it('cleans up late listener registrations without starting requests after disposal', async () => {
  let register!: (unlisten: () => void) => void;
  const unlisten = vi.fn();
  ipc.listen.mockImplementationOnce(() => new Promise(resolve => { register = resolve; }));
  stop = startSyncListeners();
  stop();
  register(unlisten);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(unlisten).toHaveBeenCalledTimes(1);
  expect(ipc.invoke).not.toHaveBeenCalled();
  expect(handlers.size).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
  stop = undefined;
});

it('announces a new pair once, and not a device that was paired again or failed', async () => {
  syncStore.paired = null;
  stop = startSyncListeners();
  await vi.advanceTimersByTimeAsync(0);
  const result = (payload: object) => (handlers.get('verenu:sync-pair-result') as unknown as (event: { payload: object }) => void)({ payload });
  result({ uuid: 'a', ok: false, message: 'declined' });
  result({ uuid: 'a', ok: true, name: 'Laptop', new: false, muting: false });
  expect(syncStore.paired).toBeNull();
  result({ uuid: 'a', ok: true, name: 'Laptop', new: true, muting: true });
  // The device that typed the code reports the same pair a second time, without details.
  result({ uuid: 'a', ok: true, message: 'Paired with Laptop' });
  expect(syncStore.paired).toEqual({ uuid: 'a', name: 'Laptop', muting: true });
  syncStore.paired = null;
});

it('shows how far a big sync is without asking for the whole status again', async () => {
  const peer = { uuid: 'a', name: 'Laptop', state: 'syncing' };
  ipc.invoke.mockResolvedValue({ pairing: null, peers: [peer, { ...peer, uuid: 'b' }] });
  stop = startSyncListeners();
  await vi.advanceTimersByTimeAsync(0);
  ipc.invoke.mockClear();
  const tell = (payload: object) => (handlers.get('verenu:sync-catch-up') as unknown as (event: { payload: object }) => void)({ payload });
  tell({ uuid: 'b', catch_up: { percent: 7, records: 9000, done: false } });
  tell({ uuid: 'gone', catch_up: { percent: 9, records: 1, done: false } });
  expect(syncStore.status?.peers.map((device) => device.catch_up?.percent)).toEqual([undefined, 7]);
  tell({ uuid: 'b', catch_up: null });
  expect(syncStore.status?.peers[1].catch_up).toBeNull();
  expect(ipc.invoke).not.toHaveBeenCalled();
});
