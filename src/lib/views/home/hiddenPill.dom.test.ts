// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const { invoke, emit } = vi.hoisted(() => ({ invoke: vi.fn(), emit: vi.fn() }));
vi.mock('../../tauri', () => ({ invoke, emit }));
import HiddenPillBanner from './HiddenPillBanner.svelte';

let hiddenMs = 0;
const settle = () => vi.advanceTimersByTimeAsync(0);

describe('HiddenPillBanner', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    hiddenMs = 0;
    invoke.mockReset().mockImplementation(async (command: string) => command === 'android_pill_hidden_ms' ? hiddenMs : 0);
    emit.mockReset();
  });
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it('says nothing while the pill is showing', async () => {
    render(HiddenPillBanner);
    await settle();
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('brings the pill back with one tap', async () => {
    hiddenMs = 600_000;
    render(HiddenPillBanner);
    await settle();
    await fireEvent.click(screen.getByRole('button', { name: 'Show pill' }));
    await settle();
    expect(invoke).toHaveBeenCalledWith('android_show_pill');
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('leaves when the pill comes back on its own', async () => {
    hiddenMs = 5_000;
    render(HiddenPillBanner);
    await settle();
    expect(screen.getByRole('status').textContent).toContain('The dictation pill is hidden');
    await vi.advanceTimersByTimeAsync(5_000);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('notices a pill that was hidden while the app was away', async () => {
    render(HiddenPillBanner);
    await settle();
    hiddenMs = 600_000;
    document.dispatchEvent(new Event('visibilitychange'));
    await settle();
    expect(screen.getByRole('button', { name: 'Show pill' })).toBeTruthy();
  });

  it('stays and says so when the pill cannot be shown', async () => {
    hiddenMs = 600_000;
    render(HiddenPillBanner);
    await settle();
    invoke.mockRejectedValueOnce(new Error('no'));
    await fireEvent.click(screen.getByRole('button', { name: 'Show pill' }));
    await settle();
    expect(emit).toHaveBeenCalledWith('verenu:error', expect.any(String));
    expect(screen.getByRole('button', { name: 'Show pill' })).toBeTruthy();
  });
});
