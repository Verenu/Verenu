// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../tauri', async (original) => ({ ...(await original<typeof import('../../tauri')>()), invoke: async () => null }));

import HistoryList from './HistoryList.svelte';
import type { Entry } from './helpers';

const entry = (id: number): Entry => ({
  id, clean_text: `Synthetic dictation ${id}`, raw_text: '', app_name: 'editor',
  created_at: new Date(2026, 0, 2, 9, id).toISOString(), duration_ms: 4000, words: 3,
} as unknown as Entry);

function show(props: Record<string, unknown> = {}) {
  const spies = { onCopy: vi.fn(), onViewLogs: vi.fn(), onDelete: vi.fn() };
  render(HistoryList, {
    recents: [entry(2), entry(1)], failedEntry: null, cancelledEntry: null, loading: false,
    hasMoreHistory: false, loadingMore: false, retrying: false, resumingCancelled: false, copiedId: null,
    onRetry: vi.fn(), onContinueCancelled: vi.fn(), onDismissCancelled: vi.fn(), onLoadOlder: vi.fn(),
    ...spies, ...props,
  });
  return spies;
}

const openMenu = () => fireEvent.click(screen.getAllByRole('button', { name: 'More actions' })[1]);
const item = (name: string) => screen.getByRole('menuitem', { name });

describe('HistoryList row menu', () => {
  afterEach(cleanup);

  it.each([['Copy', 'onCopy'], ['View logs', 'onViewLogs']] as const)('%s acts on the row that opened the menu', async (name, spy) => {
    const spies = show();
    await openMenu();
    await fireEvent.click(item(name));
    expect(spies[spy]).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 1 }));
    expect(screen.queryByRole('menu')).toBeNull();
  });

  it('deletes only after a second click', async () => {
    const { onDelete } = show();
    await openMenu();
    await fireEvent.click(item('Delete'));
    expect(onDelete).not.toHaveBeenCalled();
    await fireEvent.click(item('Confirm delete'));
    expect(onDelete).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ id: 1 }));
  });

  it('forgets a half-confirmed delete when the menu closes', async () => {
    const { onDelete } = show();
    await openMenu();
    await fireEvent.click(item('Delete'));
    await fireEvent.keyDown(item('Confirm delete'), { key: 'Escape' });
    await openMenu();
    expect(item('Delete')).toBeTruthy();
    expect(onDelete).not.toHaveBeenCalled();
  });
});
