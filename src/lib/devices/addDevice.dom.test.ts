// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('../tauri', () => ({ invoke, emit: async () => {}, listen: vi.fn(async () => () => {}), isTauriRuntime: () => false }));

import { refreshSyncStatus, syncStore, type PairingState, type SyncStatus } from '../syncStore.svelte';
import AddDeviceDialog from './AddDeviceDialog.svelte';

let status: SyncStatus;
const near = (uuid: string, name: string) => ({ uuid, name, addresses: [], port: 1, paired: false, last_seen_ms: 0 });
const pairing = (over: Partial<PairingState>): PairingState => ({ kind: 'outgoing', phase: 'waiting_for_code', peer_uuid: 'p', peer_name: 'Pixel Fold', code: '481920', error: null, ...over });
const now = async (next: Partial<SyncStatus>) => { status = { ...status, ...next }; await refreshSyncStatus(); };
const heading = (name: string | RegExp) => screen.findByRole('heading', { name });
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);

beforeEach(() => {
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation;
  };
  status = { this_device: { uuid: 'me', name: 'Studio PC' }, listener_active: true, pairing: null, discovered: [], peers: [], last_error_hint: null };
  invoke.mockReset().mockImplementation(async (command: string) => command === 'sync_get_status' ? structuredClone(status) : undefined);
  Object.assign(syncStore, { status: null, paired: null, adding: false });
});
afterEach(cleanup);

it('is visible to others while it is open, and cleans up after itself', async () => {
  const view = render(AddDeviceDialog, { onclose: () => {} });
  await heading('Looking nearby.');
  expect(calls('sync_page_open')).toEqual([{ open: true }]);
  expect(syncStore.adding).toBe(true);
  await now({ pairing: pairing({}) });
  await heading('Type this on Pixel Fold.');
  view.unmount();
  await waitFor(() => expect(calls('sync_page_open')).toEqual([{ open: true }, { open: false }]));
  expect(calls('sync_cancel_pairing')).toHaveLength(1);
  expect(syncStore.adding).toBe(false);
});

it('finds a device that gets Verenu meanwhile, but not one that was there before', async () => {
  render(AddDeviceDialog, { onclose: () => {} });
  await now({ discovered: [near('tv', 'Living room PC')] });
  await heading('Found another device.');
  await fireEvent.click(screen.getByRole('button', { name: 'It has no Verenu yet' }));
  await heading('Get it on your other device.');
  await now({ discovered: [near('tv', 'Living room PC'), near('p', 'Pixel Fold')] });
  await heading('Which one?');
});

it('says why pairing failed and lets someone try again', async () => {
  render(AddDeviceDialog, { onclose: () => {} });
  await now({ discovered: [near('p', 'Pixel Fold')], pairing: pairing({ phase: 'failed', error: 'rejected: declined' }) });
  await heading('Found your phone.');
  expect(screen.getByRole('alert').textContent).toBe('Pixel Fold said no.');
  await fireEvent.click(screen.getByRole('button', { name: 'Pair' }));
  expect(calls('sync_start_pairing')).toEqual([{ deviceUuid: 'p' }]);
});

it('takes back a request that was still on its way when it was closed', async () => {
  let asked!: () => void;
  invoke.mockImplementation(async (command: string) => command === 'sync_get_status' ? structuredClone(status)
    : command === 'sync_start_pairing' ? new Promise<void>((done) => { asked = done; }) : undefined);
  const view = render(AddDeviceDialog, { onclose: () => {} });
  await now({ discovered: [near('p', 'Pixel Fold')] });
  await heading('Found your phone.');
  await fireEvent.click(screen.getByRole('button', { name: 'Pair' }));
  view.unmount();
  expect(calls('sync_cancel_pairing')).toHaveLength(0);
  asked();
  await waitFor(() => expect(calls('sync_cancel_pairing')).toHaveLength(1));
});

it('leaves a pairing alone that someone else began', async () => {
  let refused!: (why: Error) => void;
  invoke.mockImplementation(async (command: string) => command === 'sync_get_status' ? structuredClone(status)
    : command === 'sync_start_pairing' ? new Promise<void>((_, reject) => { refused = reject; }) : undefined);
  const view = render(AddDeviceDialog, { onclose: () => {} });
  await now({ discovered: [near('p', 'Pixel Fold')] });
  await heading('Found your phone.');
  await fireEvent.click(screen.getByRole('button', { name: 'Pair' }));
  view.unmount();
  refused(new Error('a pairing is already in progress'));
  await new Promise((done) => setTimeout(done, 20));
  expect(calls('sync_cancel_pairing')).toHaveLength(0);
});

it('offers Tailscale when only other devices are nearby', async () => {
  render(AddDeviceDialog, { onclose: () => {} });
  await now({ discovered: [near('tv', 'Living room PC')] });
  await heading('Found another device.');
  await fireEvent.click(screen.getByRole('button', { name: 'use Tailscale' }));
  await heading('On another network.');
});

it('takes the code of the other device', async () => {
  render(AddDeviceDialog, { onclose: () => {} });
  await now({ pairing: pairing({ kind: 'incoming', phase: 'awaiting_code', code: null }) });
  await heading('Type the code from Pixel Fold.');
  const pair = screen.getByRole<HTMLButtonElement>('button', { name: 'Pair' });
  expect(pair.disabled).toBe(true);
  await fireEvent.input(screen.getByLabelText('Code shown on Pixel Fold'), { target: { value: '481 920' } });
  await fireEvent.click(pair);
  expect(calls('sync_respond_to_pairing')).toEqual([{ code: '481920', approve: true }]);
});

it('starts with empty cells when another device asks', async () => {
  render(AddDeviceDialog, { onclose: () => {} });
  await now({ pairing: pairing({ kind: 'incoming', phase: 'awaiting_code', code: null }) });
  await fireEvent.input(await screen.findByLabelText('Code shown on Pixel Fold'), { target: { value: '48' } });
  await now({ pairing: null });
  await now({ pairing: pairing({ kind: 'incoming', phase: 'awaiting_code', code: null, peer_uuid: 'q', peer_name: 'Laptop' }) });
  expect((await screen.findByLabelText<HTMLInputElement>('Code shown on Laptop')).value).toBe('');
});
