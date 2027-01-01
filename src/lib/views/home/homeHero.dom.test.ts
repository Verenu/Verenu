// @vitest-environment happy-dom
import { tick } from 'svelte';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

vi.mock('../../tauri', () => ({ invoke: vi.fn(async () => undefined), emit: async () => {}, listen: vi.fn(async () => () => {}), isTauriRuntime: () => false }));

import { syncStore } from '../../syncStore.svelte';
import { devicesOffer } from './devicesOffer.svelte';
import HomeHero from './HomeHero.svelte';

const status = (over = {}) => ({ this_device: { uuid: 'me', name: 'Studio PC' }, listener_active: true, pairing: null, discovered: [], peers: [], last_error_hint: null, ...over });
const peer = { uuid: 'p', name: 'Pixel Fold', added_at: null, last_sync_at: null, state: 'synced', error: null, online: true };
/** A fresh start of the app, with what it remembered. */
async function home(next: object | null, offerable = true) {
  cleanup();
  devicesOffer.recall();
  Object.assign(syncStore, { status: next, adding: false });
  render(HomeHero, { keyLabels: ['Ctrl', 'Super'], offerable, onadd: () => {} });
  await tick();
}
const card = () => screen.queryByText('Use Verenu on your phone too');
const keys = () => document.querySelector('.dictate-banner');

beforeEach(() => {
  localStorage.clear();
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation;
  };
});
afterEach(cleanup);

it('takes the place of the shortcut until it is closed, for good', async () => {
  await home(status());
  expect(card()).not.toBeNull();
  expect(keys()).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
  await waitFor(() => expect(card()).toBeNull());
  expect(keys()).not.toBeNull();
  await home(status());
  expect(card()).toBeNull();
  expect(keys()).not.toBeNull();
});

it('stays away once a device was paired, even after it is removed', async () => {
  await home(status({ peers: [peer] }));
  expect(card()).toBeNull();
  await home(status());
  expect(card()).toBeNull();
});

it('shows the shortcut where there is nothing to offer', async () => {
  await home(status({ listener_active: false }));
  expect(card()).toBeNull();
  await home(status(), false);
  expect(card()).toBeNull();
  expect(keys()).not.toBeNull();
});

it('waits behind the dialog while a device is being added', async () => {
  await home(status());
  syncStore.adding = true;
  syncStore.status = status({ peers: [peer] }) as never;
  await tick();
  expect(card()).not.toBeNull();
  syncStore.adding = false;
  await waitFor(() => expect(card()).toBeNull());
  expect(keys()).not.toBeNull();
});
