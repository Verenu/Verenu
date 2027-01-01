// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invoke = vi.fn();
vi.mock('../../tauri', async (original) => ({
  ...(await original<typeof import('../../tauri')>()),
  invoke: (...args: unknown[]) => invoke(...args),
  listen: async () => () => {},
  isTauriRuntime: () => true,
}));

import SyncSection from './SyncSection.svelte';

const peer = (uuid: string, name: string) => ({ uuid, name, added_at: null, last_sync_at: '2027-01-01T00:00:00Z', state: 'synced', reason: null, error: null, online: true });
const status = { this_device: { uuid: 'me', name: 'This PC', port: 1, tailscale_ips: [] }, listener_active: true, pairing: null, discovered: [], peers: [peer('one', 'Laptop'), peer('two', 'Tablet')], last_error_hint: null };

beforeEach(() => {
  localStorage.setItem('verenu-sync-explained', '1');
  Element.prototype.animate = function () { return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation; };
});
afterEach(() => { cleanup(); invoke.mockReset(); });

// Both links are back by the time the page looks, so no row says that anything went wrong.
it('says which devices failed when all of them sync', async () => {
  invoke.mockImplementation(async (command: string) => {
    if (command === 'sync_get_status') return status;
    if (command === 'sync_now') throw 'the connection ended';
    return null;
  });
  render(SyncSection);
  await fireEvent.click(await screen.findByRole('button', { name: /^sync (all|now)$/i }));
  await waitFor(() => expect(document.body.textContent).toContain('Could not sync with Tablet'));
  expect(document.body.textContent).toContain('Could not sync with Laptop. the connection ended. Could');
});
