import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { UpdateSnapshot } from './lib/updateStatus';

const native = vi.hoisted(() => ({ status: null as unknown, calls: [] as string[], error: '' }));
vi.mock('./lib/tauri', () => ({
  invoke: async (command: string) => {
    if (command === 'update_status') return structuredClone(native.status);
    native.calls.push(command);
    if (native.error) throw native.error;
    return null;
  },
}));
import UpdateApp from './UpdateApp.svelte';

const base: UpdateSnapshot = { stage: 'working', progress: null, interrupted: false, failure: null, version: '0.22.0', canOpenPrevious: false };

beforeEach(() => {
  Element.prototype.animate = function () { return { cancel() {}, effect: null } as unknown as Animation; };
  native.calls = [];
  native.error = '';
});
afterEach(cleanup);

it('asks to be shown once it has something to show, and follows the work', async () => {
  native.status = { ...base, progress: { phase: 'copying', done: 1, total: 2 } };
  render(UpdateApp);
  await screen.findByText('Getting your data ready');
  await waitFor(() => expect(native.calls).toEqual(['update_status_ready']));
  expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('50');
  native.status = { ...base, progress: { phase: 'search', done: 0, total: 0 } };
  await waitFor(() => expect(document.querySelector('[aria-current="step"]')?.textContent).toContain('Get search ready'));
  // The database visits an earlier step again; the page does not go back.
  native.status = { ...base, progress: { phase: 'updating', done: 9, total: 10 } };
  await new Promise((resolve) => setTimeout(resolve, 300));
  expect(document.querySelector('[aria-current="step"]')?.textContent).toContain('Get search ready');
  native.status = { ...base, stage: 'done' };
  await screen.findByText('All set. Opening Verenu…');
});

it('offers retry, restore and a report after a failure', async () => {
  native.status = { ...base, stage: 'failed', failure: { kind: 'other', detail: 'no such column', missingBytes: null, canRestore: true, copyIsIntact: true } };
  render(UpdateApp);
  await screen.findByText('Your data could not be updated');
  await fireEvent.click(screen.getByRole('button', { name: 'Restore my data' }));
  await waitFor(() => expect(native.calls).toContain('update_status_restore'));
  native.error = 'The copy is gone.';
  await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  await screen.findByText('The copy is gone.');
  await fireEvent.click(screen.getByRole('button', { name: 'Details for a report' }));
  expect(screen.getByText(/no such column/)).toBeTruthy();
});

it('never offers a restore for data from a newer version', async () => {
  native.status = { ...base, stage: 'failed', failure: { kind: 'newer', detail: 'v50', missingBytes: null, canRestore: true, copyIsIntact: true } };
  render(UpdateApp);
  await screen.findByRole('button', { name: 'Get the newest version' });
  expect(screen.queryByRole('button', { name: 'Restore my data' })).toBeNull();
});

it('offers an empty start when the copy is as damaged as the data', async () => {
  native.status = { ...base, stage: 'failed', failure: { kind: 'damaged', detail: 'malformed', missingBytes: null, canRestore: true, copyIsIntact: false } };
  render(UpdateApp);
  await screen.findByText('Part of your saved data cannot be read');
  expect(screen.queryByRole('button', { name: 'Restore my data' })).toBeNull();
  expect(screen.queryByText(/dictations are safe/)).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Start empty' }));
  expect(native.calls).toContain('update_status_start_empty');
});

it('leads with the good copy when only the data is damaged', async () => {
  native.status = { ...base, stage: 'failed', failure: { kind: 'damaged', detail: 'malformed', missingBytes: null, canRestore: true, copyIsIntact: true } };
  render(UpdateApp);
  const restore = await screen.findByRole('button', { name: 'Restore my data' });
  expect(restore.className).toBe('btn-primary');
  await fireEvent.click(screen.getByRole('button', { name: 'Start empty' }));
  expect(native.calls).toContain('update_status_start_empty');
});
