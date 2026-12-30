import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const native = vi.hoisted(() => ({
  answers: {} as Record<string, unknown>,
  calls: [] as [string, unknown][],
  handlers: {} as Record<string, (event: { payload: unknown }) => void>,
}));
vi.mock('../tauri', () => ({
  isTauriRuntime: () => true,
  getVersion: async () => '0.22.0',
  emit: async () => {},
  listen: async (event: string, handler: never) => { native.handlers[event] = handler; return () => {}; },
  invoke: async (command: string, args: unknown) => {
    native.calls.push([command, args]);
    const answer = native.answers[command];
    if (answer instanceof Error) throw answer.message;
    return typeof answer === 'function' ? answer(args) : answer ?? null;
  },
}));

import { appStore } from '../stores';
import { installAvailableUpdate } from '../updateActions';
import { updateFlow } from '../updateFlow.svelte';
import UpdateNotices from './UpdateNotices.svelte';

const called = (command: string) => native.calls.filter(([name]) => name === command);
const restart = (phase: string) => native.handlers['verenu:update-restart']!({ payload: { phase, version: '0.22.0' } });

beforeEach(() => {
  Element.prototype.animate = function () { return { cancel() {}, effect: null } as unknown as Animation; };
  native.answers = { get_setting: '0.22.0' };
  native.calls = [];
  Object.assign(appStore, { setupComplete: true, updateInstalling: false, updateInstalled: false, updateInstallError: '', updateProgress: '', updateInfo: { version: '0.22.0', assetName: 'verenu.pkg.tar.zst', downloadUrl: 'https://example.invalid', installMode: 'install', installHint: null } });
  Object.assign(updateFlow, { progress: null, restart: 'none', version: '' });
});
afterEach(cleanup);

describe('update card', () => {
  it('follows one press from download to restart', async () => {
    let finish!: (outcome: string) => void;
    native.answers.install_update = () => new Promise((resolve) => { finish = resolve; });
    render(UpdateNotices);
    const install = installAvailableUpdate();
    await screen.findByText('Updating to Verenu 0.22.0');
    native.handlers['verenu:update-progress']!({ payload: { phase: 'downloading', downloaded: 40, total: 100 } });
    await waitFor(() => expect(screen.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('40'));
    native.handlers['verenu:update-progress']!({ payload: { phase: 'authorizing', downloaded: 0, total: null } });
    await waitFor(() => expect(screen.getByRole('progressbar').hasAttribute('aria-valuenow')).toBe(false));
    finish('installed');
    await install;
    restart('dictation');
    await screen.findByText(/as soon as your dictation is finished/);
    expect(screen.queryByRole('button')).toBeNull();
    restart('restarting');
    await screen.findByText('Restarting into Verenu 0.22.0');
  });

  it('lets the user decide about unsaved text', async () => {
    render(UpdateNotices);
    await waitFor(() => expect(called('get_update_restart')).toHaveLength(1));
    restart('unsaved');
    await fireEvent.click(await screen.findByRole('button', { name: 'Restart without saving' }));
    expect(called('restart_for_update')).toHaveLength(1);
  });

  it('keeps the reason of a cancelled install and offers another try', async () => {
    native.answers.install_update = new Error('The update was cancelled at the password prompt. Nothing changed, and you can try again.');
    render(UpdateNotices);
    await installAvailableUpdate().catch(() => {});
    await screen.findByText('Verenu was not updated');
    expect(screen.getByText(/^The update was cancelled at the password prompt/)).toBeTruthy();
    native.answers.install_update = 'installed';
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await screen.findByText(/Restarting into/);
  });

  it('greets an updated app once', async () => {
    native.answers.get_setting = '0.21.0';
    native.answers.get_release_highlights = { items: ['Updates restart by themselves'], url: 'https://example.invalid/notes' };
    render(UpdateNotices);
    await screen.findByText("You're on Verenu 0.22.0");
    expect(screen.getByText('Updates restart by themselves')).toBeTruthy();
    await waitFor(() => expect(called('save_setting')).toEqual([['save_setting', { key: 'last_seen_version', value: '0.22.0' }]]));
  });

  it('says when an update did not install', async () => {
    native.answers.get_failed_update = '0.22.0';
    render(UpdateNotices);
    await screen.findByText('Verenu 0.22.0 did not install');
    // Closing it is told to Verenu, or the next page would show it again.
    await fireEvent.click(screen.getByRole('button', { name: /dismiss/i }));
    expect(called('dismiss_failed_update')).toHaveLength(1);
  });
});
