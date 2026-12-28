import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const ipc = vi.hoisted(() => ({ invoke: vi.fn() }));
const platform = vi.hoisted(() => ({ isAndroid: true }));
vi.mock('../../tauri', async (original) => ({ ...(await original<typeof import('../../tauri')>()), invoke: ipc.invoke, listen: async () => () => {} }));
vi.mock('../../platform', async (original) => ({ ...(await original<typeof import('../../platform')>()), get isAndroid() { return platform.isAndroid; } }));

import AboutSection from './AboutSection.svelte';
import { appStore } from '../../stores';

let stable: boolean | Error;
let preference: boolean | null;
beforeEach(() => {
  Element.prototype.animate = () => ({ cancel() {}, finished: Promise.resolve() }) as unknown as Animation;
  platform.isAndroid = true;
  stable = false;
  preference = null;
  Object.assign(appStore, { betaUpdatesEnabled: false, updateInfo: null, updateInstalling: false, updateInstalled: false, updateChannelChanging: false });
  ipc.invoke.mockReset().mockImplementation(async (command: string) => {
    if (command === 'stable_updates_available') { if (stable instanceof Error) throw stable; return stable; }
    if (command === 'get_setting') return preference;
    return null;
  });
});
afterEach(cleanup);

const open = () => render(AboutSection, { appVersion: '0.21.0-nightly.20261228' });
const toggle = () => screen.getByRole('switch', { name: 'Beta updates' });
const called = (command: string) => ipc.invoke.mock.calls.some(([name]) => name === command);

it('keeps Android on beta and says why while there is no stable build', async () => {
  preference = false;
  open();
  await waitFor(() => expect(called('stable_updates_available')).toBe(true));
  await waitFor(() => expect(appStore.betaUpdatesEnabled).toBe(false));
  expect(toggle()).toHaveProperty('disabled', true);
  expect(toggle().getAttribute('aria-checked')).toBe('true');
  screen.getByText(/only has beta builds for now/);
});

it('stays on beta when the stable lookup fails', async () => {
  stable = new Error('offline');
  open();
  await waitFor(() => expect(called('stable_updates_available')).toBe(true));
  expect(toggle()).toHaveProperty('disabled', true);
});

it('lets Android move to stable once a stable build exists', async () => {
  stable = true;
  open();
  await waitFor(() => expect(toggle()).toHaveProperty('disabled', false));
  await waitFor(() => expect(toggle().getAttribute('aria-checked')).toBe('true'));
  expect(screen.queryByText(/only has beta builds/)).toBeNull();
  await fireEvent.click(toggle());
  await waitFor(() => expect(called('check_for_update')).toBe(true));
  expect(ipc.invoke.mock.calls).toContainEqual(expect.arrayContaining([expect.stringMatching(/save_setting|set_setting/), expect.objectContaining({ key: 'beta_updates_enabled', value: false })]));
});

it('leaves the desktop toggle as it was', async () => {
  platform.isAndroid = false;
  open();
  expect(toggle()).toHaveProperty('disabled', false);
  expect(called('stable_updates_available')).toBe(false);
  expect(screen.queryByText(/only has beta builds/)).toBeNull();
});
