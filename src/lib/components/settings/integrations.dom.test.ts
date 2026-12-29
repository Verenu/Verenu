import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const ipc = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('../../tauri', async (original) => ({ ...(await original<typeof import('../../tauri')>()), invoke: ipc.invoke, listen: async () => () => {} }));

import AgentPairDialog from '../AgentPairDialog.svelte';
import IntegrationsSection from './IntegrationsSection.svelte';
import { githubState } from '../../githubStore.svelte';
import { t3State, type T3Connection } from '../../t3Store.svelte';

const seconds = Math.floor(Date.now() / 1000);
const connection = (over: Partial<T3Connection> = {}): T3Connection => ({
  id: 'c', label: 'Studio PC', version: '0.46.2', expiresAt: seconds + 86_400, fetchedAt: seconds - 180, selectedCatalog: null,
  catalogs: [], error: null, excludedSkills: ['release-notes'], scopes: ['settings:write'],
  dictionary: { syncedTerms: ['Verenu'], syncedAt: seconds, attemptedAt: seconds, skipped: 0, error: null }, ...over,
});
let t3: T3Connection | null;
let username: string;

beforeEach(() => {
  // happy-dom's Web Animations reject when Svelte cancels a transition; finish them at once instead.
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation;
  };
  t3 = null;
  username = '';
  Object.assign(t3State, { status: null, error: '', notice: '', loading: false });
  Object.assign(githubState, { username: '', snapshot: null, loading: false, ready: false, error: '' });
  ipc.invoke.mockReset().mockImplementation(async (command: string) => {
    if (command === 'get_t3_skills' || command === 'pull_t3_skills') return { minimumVersion: '0.46', connection: t3, skills: t3 ? [{ name: 'release-notes' }, { name: 'postplan' }] : [] };
    if (command === 'get_setting') return username;
    return null;
  });
});
afterEach(cleanup);

const row = (name: string) => within(screen.getByRole('region', { name }));

describe('Integrations', () => {
  it('starts with one action for each tool and no open form', async () => {
    render(IntegrationsSection);
    await screen.findByRole('button', { name: 'Set up T3 Code' });
    await screen.findByRole('button', { name: 'Set up GitHub' });
    expect(screen.queryByRole('textbox')).toBeNull();
  });

  it('says what T3 Code is connected to and how many skills it uses', async () => {
    t3 = connection();
    render(IntegrationsSection);
    await screen.findByText('Connected to Studio PC');
    expect(row('T3 Code integration').getByText('1 of 2 skills')).toBeTruthy();
    expect(row('T3 Code integration').queryByRole('status')).toBeNull();
  });

  it.each([
    ['an expired pairing', { expiresAt: seconds - 60 }, 'Pairing expired', 'Pair again'],
    ['a failed update', { error: 'Could not reach T3 Code.' }, 'Could not update', 'Try again'],
    ['a pairing that cannot share the dictionary', { scopes: [] }, 'Dictionary not shared', 'Pair again'],
  ])('names %s and gives one step', async (_, over, short, step) => {
    t3 = connection(over);
    render(IntegrationsSection);
    await screen.findByText(short);
    expect(row('T3 Code integration').getByRole('button', { name: step })).toBeTruthy();
  });

  describe('pairing with T3 Code', () => {
    const base = async (command: string) => (command === 'get_t3_skills' || command === 'pull_t3_skills')
      ? { minimumVersion: '0.46', connection: t3, skills: t3 ? [{ name: 'release-notes' }] : [] } : command === 'get_setting' ? '' : null;
    const submitLink = async () => {
      await fireEvent.input(screen.getByLabelText<HTMLInputElement>(/pairing link/i), { target: { value: 'https://t3.test/pair#one-time' } });
      await fireEvent.click(screen.getByRole('button', { name: 'Connect T3 Code' }));
    };

    it('keeps the link in view while it waits, and Cancel stops the wait', async () => {
      let fail: (reason: string) => void = () => {};
      ipc.invoke.mockImplementation((command: string) => {
        if (command === 'connect_t3') return new Promise((_, reject) => { fail = reject; });
        if (command === 'cancel_t3_connect') fail('Pairing was cancelled.');
        return base(command);
      });
      render(IntegrationsSection);
      await fireEvent.click(await screen.findByRole('button', { name: 'Set up T3 Code' }));
      await submitLink();
      await screen.findByText('Connecting to T3 Code…');
      expect(screen.getByLabelText<HTMLInputElement>('T3 Code pairing link').value).toBe('https://t3.test/pair#one-time');
      await fireEvent.click(row('T3 Code integration').getByRole('button', { name: 'Cancel' }));
      expect(ipc.invoke).toHaveBeenCalledWith('cancel_t3_connect');
      await screen.findByRole('button', { name: 'Set up T3 Code' });
      expect(t3State.error).toBe('');
    });

    it('explains a link that did not work and leaves the form open for a new one', async () => {
      ipc.invoke.mockImplementation((command: string) => command === 'connect_t3' ? Promise.reject('This pairing link was already used.') : base(command));
      render(IntegrationsSection);
      await fireEvent.click(await screen.findByRole('button', { name: 'Set up T3 Code' }));
      await submitLink();
      expect((await screen.findByRole('alert')).textContent).toContain('already used');
      expect(screen.getByLabelText<HTMLInputElement>('T3 Code pairing link').disabled).toBe(false);
    });

    it('does not call an expired pairing connected while the form is open', async () => {
      t3 = connection({ expiresAt: seconds - 60 });
      render(IntegrationsSection);
      await screen.findByText('Pairing expired');
      await fireEvent.click(row('T3 Code integration').getByRole('button', { name: 'Pair again' }));
      await screen.findByLabelText('New pairing link');
      expect(row('T3 Code integration').queryByText(/^Connected to/)).toBeNull();
      expect(row('T3 Code integration').queryByText(/keeps working until/)).toBeNull();
    });
  });

  it('refuses a username GitHub cannot have, without saving it', async () => {
    render(IntegrationsSection);
    await fireEvent.click(await screen.findByRole('button', { name: 'Set up GitHub' }));
    await fireEvent.input(screen.getByRole('textbox', { name: 'GitHub username' }), { target: { value: 'a repo:private' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Connect GitHub' }));
    expect((await screen.findByRole('alert')).textContent).toContain('not a GitHub username');
    expect(ipc.invoke.mock.calls.some(([command]) => command === 'save_setting')).toBe(false);
  });
});

describe('Agent approval', () => {
  const show = (persistent = false) => {
    const spies = { ondeny: vi.fn(), onapprove: vi.fn() };
    render(AgentPairDialog, { allowReady: true, busy: false, code: 'A1B2C3D4E5F6', persistent, ...spies });
    return spies;
  };

  it('focuses Deny, and Escape denies', async () => {
    const { ondeny, onapprove } = show();
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Deny'));
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(ondeny).toHaveBeenCalledOnce();
    expect(onapprove).not.toHaveBeenCalled();
  });

  it('shows the code, who asks, how long it lasts, and every permission at once', () => {
    show(true);
    const dialog = screen.getByRole('dialog', { name: 'Allow agent access?' });
    expect(within(dialog).getByText('A1B2C3D4E5F6')).toBeTruthy();
    expect(dialog.textContent).toContain('not Verenu itself');
    expect(dialog.textContent).toContain('until you remove it in Settings, Integrations');
    expect(within(dialog).getAllByRole('switch')).toHaveLength(11);
    expect(dialog.querySelector('[aria-expanded]')).toBeNull();
    expect(dialog.querySelector('.btn-primary')).toBeNull();
  });

  it('grants only what is switched on', async () => {
    const { onapprove } = show();
    await fireEvent.click(screen.getByRole('switch', { name: 'Change settings' }));
    await fireEvent.click(screen.getByRole('button', { name: 'Allow selected' }));
    expect(onapprove).toHaveBeenCalledExactlyOnceWith(['metadata', 'settings_write']);
  });
});
