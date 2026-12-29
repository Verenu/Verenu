import { beforeEach, expect, it, vi } from 'vitest';

const { invoke, listenersReady } = vi.hoisted(() => ({ invoke: vi.fn(), listenersReady: vi.fn(async () => {}) }));
vi.mock('./tauri', () => ({ invoke, listenersReady, isTauriRuntime: () => true, listen: vi.fn(async () => () => {}) }));

import { contextsStore } from './contextsStore.svelte';
import { dictationHealth } from './dictationHealthStore.svelte';
import { hearWhatWaited, restorePage } from './pageMemory.svelte';
import { appStore } from './stores.svelte';
import { updateChecks } from './updates';

beforeEach(() => {
  invoke.mockReset();
  Object.assign(appStore, { currentPage: 'home', settingsOpen: false, settingsSection: 'general', devModeEnabled: false, recoveryStorageWarning: false, updateInfo: null });
  Object.assign(dictationHealth, { failure: null, refused: [] });
});

it('starts at Home when nothing was kept', async () => {
  invoke.mockResolvedValue({});
  await restorePage();
  expect(appStore.currentPage).toBe('home');
  expect(appStore.settingsOpen).toBe(false);
});

it('goes back to the page, group and settings section the window was closed on', async () => {
  invoke.mockResolvedValue({
    place: { page: 'contexts', settingsOpen: true, settingsSection: 'developer', group: 7, devMode: true, legacy: false },
    updates: { at: 1234, info: null },
  });
  await restorePage();
  expect(appStore).toMatchObject({ currentPage: 'contexts', settingsOpen: true, settingsSection: 'developer', devModeEnabled: true });
  expect(contextsStore.selectedId).toBe(7);
  expect(updateChecks).toMatchObject({ at: 1234, restored: true });
});

it('hears about a failed dictation and a full drive only after its listeners are ready', async () => {
  const order: string[] = [];
  listenersReady.mockImplementation(async () => { order.push('ready'); });
  invoke.mockImplementation(async (command: string) => {
    order.push(command);
    return { failure: 'provider=groq HTTP 401 invalid api key', transcribed: false, storageFull: true };
  });
  await hearWhatWaited();
  expect(order).toEqual(['ready', 'page_listening']);
  expect(dictationHealth.failure).not.toBeNull();
  expect(appStore.recoveryStorageWarning).toBe(true);
});

it('drops an old failure when a later dictation worked', async () => {
  Object.assign(dictationHealth, { failure: { kind: 'network' } });
  invoke.mockResolvedValue({ failure: null, transcribed: true, storageFull: false });
  await hearWhatWaited();
  expect(dictationHealth.failure).toBeNull();
});
