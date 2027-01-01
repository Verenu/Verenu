// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const invoke = vi.fn();
const listeners = new Map<string, () => void>();
const platform = vi.hoisted(() => ({ android: false }));
vi.mock('./tauri', async (original) => ({
  ...(await original<typeof import('./tauri')>()),
  invoke: (...args: unknown[]) => invoke(...args),
  listen: async (event: string, handler: () => void) => { listeners.set(event, handler); return () => listeners.delete(event); },
}));
vi.mock('./platform', async (original) => ({
  ...(await original<typeof import('./platform')>()),
  get isAndroid() { return platform.android; },
}));

import AgentApproval from './components/AgentApproval.svelte';
import AppAccess from './components/settings/AppAccess.svelte';
import BrowserApps from './components/settings/BrowserApps.svelte';
import IntegrationsSection from './components/settings/IntegrationsSection.svelte';
import { AGENT_PROMPT } from './agentPrompt';
import { permissionText, type AccessGrant, type AccessRequest } from './appAccess';

const pairing: AccessRequest = {
  id: 'request-1', code: 'A1B2C3D4E5F6', persistent: true,
  client: { name: 'Web notes', kind: 'browser_app', scopes: ['dictation'] },
};
const grant = (over: Partial<AccessGrant> = {}): AccessGrant => ({
  id: 'grant-1', name: 'Web notes', kind: 'browser_app', scopes: ['dictation'], persistent: true,
  created_at: Date.now() - 86_400_000, last_used_at: Date.now() - 5 * 60_000, expires_at: null, recording: false, ...over,
});

let replies: Record<string, unknown>;
const calls = (command: string) => invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);

beforeEach(() => {
  Element.prototype.animate = function () {
    return { cancel() {}, effect: null as unknown, set onfinish(fn: () => void) { queueMicrotask(fn); } } as unknown as Animation;
  };
  platform.android = false;
  listeners.clear();
  replies = {};
  invoke.mockReset();
  invoke.mockImplementation(async (command: string, args: unknown) => {
    const reply = replies[command];
    if (reply instanceof Error) throw reply;
    return typeof reply === 'function' ? reply(args) : reply ?? null;
  });
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

/** Allow buttons open after one second, so wait like a person would. */
async function allowButton(name: string) {
  const button = await screen.findByRole('button', { name }) as HTMLButtonElement;
  await waitFor(() => expect(button.disabled).toBe(false), { timeout: 2000 });
  return button;
}

describe('approval for an app that only asks for dictation', () => {
  it('names the app, shows the code and limits, and focuses Deny', async () => {
    replies.agent_pending_request = pairing;
    render(AgentApproval);
    const dialog = await screen.findByRole('alertdialog', { name: 'Allow Web notes to use dictation?' });
    expect(dialog.textContent).toContain('An app in your browser is asking, not Verenu itself.');
    expect(dialog.textContent).toContain('It cannot read your history, settings or keys.');
    expect(within(dialog).getByText('A1B2C3D4E5F6')).toBeTruthy();
    expect(within(dialog).queryAllByRole('switch')).toEqual([]);
    expect(within(dialog).getAllByRole('button').map((button) => button.textContent)).toEqual(['Deny', 'Allow']);
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Deny'));
  });

  it('grants only dictation, and Escape denies', async () => {
    replies.agent_pending_request = () => (calls('agent_respond').length ? null : pairing);
    const view = render(AgentApproval);
    await fireEvent.click(await allowButton('Allow'));
    expect(calls('agent_respond')).toEqual([{ id: 'request-1', approve: true, scopes: ['dictation'] }]);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

    view.unmount();
    invoke.mockClear();
    render(AgentApproval);
    await screen.findByRole('alertdialog');
    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(calls('agent_respond')).toEqual([{ id: 'request-1', approve: false, scopes: [] }]);
  });

  it('keeps the request open and says so when the choice is not saved', async () => {
    replies.agent_pending_request = pairing;
    replies.agent_respond = new Error('disk full');
    render(AgentApproval);
    await fireEvent.click(await allowButton('Allow'));
    expect((await screen.findByRole('alert')).textContent).toContain('Your choice was not saved.');
    expect(screen.getByRole('alertdialog')).toBeTruthy();
  });

  it('closes before it shows a different request', async () => {
    replies.agent_pending_request = pairing;
    render(AgentApproval);
    await screen.findByRole('alertdialog');
    (await allowButton('Allow')).focus();
    replies.agent_pending_request = { ...pairing, id: 'request-2', code: 'FFFFFFFFFFFF' };
    window.dispatchEvent(new Event('focus'));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    window.dispatchEvent(new Event('focus'));
    expect((await screen.findByRole('alertdialog')).textContent).toContain('FFFFFFFFFFFF');
    await waitFor(() => expect(document.activeElement?.textContent).toBe('Deny'));
  });
});

describe('protection against a request swapped under a click', () => {
  const allow = () => screen.getByRole('button', { name: 'Allow' }) as HTMLButtonElement;
  const deny = () => screen.getByRole('button', { name: 'Deny' }) as HTMLButtonElement;
  const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);
  async function open() {
    vi.useFakeTimers();
    replies.agent_pending_request = pairing;
    render(AgentApproval);
    await advance(0);
    screen.getByRole('alertdialog');
  }

  it('opens Allow after one second and leaves Deny open', async () => {
    await open();
    expect([allow().disabled, deny().disabled]).toEqual([true, false]);
    await advance(990);
    allow().dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect([allow().disabled, calls('agent_respond')]).toEqual([true, []]);
    await advance(20);
    expect(allow().disabled).toBe(false);
    await fireEvent.click(deny());
    expect(calls('agent_respond')).toEqual([{ id: 'request-1', approve: false, scopes: [] }]);
  });

  it('waits again after the window regains focus', async () => {
    await open();
    await advance(1100);
    window.dispatchEvent(new Event('focus'));
    await advance(0);
    expect([allow().disabled, deny().disabled]).toEqual([true, false]);
    await advance(990);
    expect(allow().disabled).toBe(true);
    await advance(20);
    expect(allow().disabled).toBe(false);
  });

  for (const [what, change] of [
    ['another request', { id: 'request-2', code: 'FFFFFFFFFFFF' }],
    ['a new name', { client: { ...pairing.client!, name: 'Notes' } }],
    ['another duration', { persistent: false }],
    ['more permissions', { client: { ...pairing.client!, scopes: ['dictation', 'metadata'] } }],
  ] as const) {
    it(`never turns an open dialog into ${what}`, async () => {
      await open();
      await advance(1100);
      const dialog = screen.getByRole('alertdialog');
      const before = dialog.textContent;
      const next = { ...pairing, ...change } as AccessRequest;
      replies.agent_pending_request = next;
      for (let step = 0; step < 30; step += 1) {
        await advance(100);
        expect(dialog.textContent).toBe(before);
      }
      expect(dialog.isConnected).toBe(false);
      expect(document.querySelectorAll('[aria-modal="true"]')).toHaveLength(1);
    });
  }

  it('ignores the old buttons while its dialog closes over a newer request', async () => {
    await open();
    await advance(1100);
    const [old, oldDeny] = [allow(), deny()];
    // This fade never ends, so both dialogs stay on the page.
    Element.prototype.animate = () => ({ cancel() {}, effect: null, onfinish: null }) as unknown as Animation;
    replies.agent_pending_request = null;
    window.dispatchEvent(new Event('focus'));
    await advance(0);
    replies.agent_pending_request = { ...pairing, id: 'request-2' };
    window.dispatchEvent(new Event('focus'));
    await advance(1100);
    const buttons = screen.getAllByRole('button', { name: 'Allow' }) as HTMLButtonElement[];
    expect(buttons).toHaveLength(2);
    expect(old.isConnected).toBe(true);
    await fireEvent.click(old);
    await fireEvent.click(oldDeny);
    expect(calls('agent_respond')).toEqual([]);
    await fireEvent.click(buttons.find((button) => button !== old)!);
    expect(calls('agent_respond')).toEqual([{ id: 'request-2', approve: true, scopes: ['dictation'] }]);
  });
});

describe('approval with permission switches', () => {
  it('leaves dictation and dictation text out of the allow-all button', async () => {
    replies.agent_pending_request = { id: 'agent', code: 'A1B2C3D4E5F6', persistent: false, client: null };
    render(AgentApproval);
    const dialog = await screen.findByRole('dialog', { name: 'Allow agent access?' });
    expect(within(dialog).getAllByRole('switch')).toHaveLength(11);
    await fireEvent.click(await allowButton('Allow all except dictation'));
    const [{ scopes }] = calls('agent_respond') as [{ scopes: string[] }];
    expect(scopes).toHaveLength(9);
    expect(scopes).not.toContain('dictation');
    expect(scopes).not.toContain('history_text');
  });

  it('lets an agent have dictation through its own switch', async () => {
    replies.agent_pending_request = { id: 'agent', code: 'A1B2C3D4E5F6', persistent: false };
    render(AgentApproval);
    await fireEvent.click(await screen.findByRole('switch', { name: 'Record with your microphone and get the text' }));
    await fireEvent.click(await allowButton('Allow selected'));
    expect(calls('agent_respond')).toEqual([{ id: 'agent', approve: true, scopes: ['metadata', 'dictation'] }]);
  });

  it('offers a named app only what it asked for, all switched off', async () => {
    replies.agent_pending_request = { ...pairing, client: { name: 'Notes', kind: 'app', scopes: ['dictation', 'metadata'] } };
    render(AgentApproval);
    const dialog = await screen.findByRole('dialog', { name: 'Allow access for Notes?' });
    const switches = within(dialog).getAllByRole('switch');
    expect(switches.map((control) => control.getAttribute('aria-checked'))).toEqual(['false', 'false']);
    expect((within(dialog).getByRole('button', { name: 'Allow selected' }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe('list of apps with access', () => {
  it('explains an empty list in one sentence', async () => {
    replies.access_list = [];
    render(AppAccess);
    expect(await screen.findByText(/^No apps have access\./)).toBeTruthy();
  });

  it('shows name, kind, permissions, last use and every other permission', async () => {
    replies.access_list = [
      grant({ recording: true }),
      grant({ id: 'grant-2', name: 'Agent', kind: 'agent', scopes: ['metadata', 'credentials', 'new_scope'], last_used_at: null, persistent: false, expires_at: Date.now() + 60_000 }),
    ];
    render(AppAccess);
    const [first, second] = await screen.findAllByRole('listitem');
    expect(first.textContent).toContain('Recording now');
    expect(first.textContent).toContain('Browser app · Used 5 min ago');
    expect(first.textContent).toContain('Can record with your microphone when you use it, and gets the text. Nothing else.');
    expect(second.textContent).not.toContain('Recording now');
    expect(second.textContent).toMatch(/Agent · Not used yet · Temporary, until/);
    expect(second.textContent).toContain('Read settings, Contexts, and library. Replace or delete credentials. new_scope.');
  });

  it('removes access only after confirmation', async () => {
    let grants = [grant({ recording: true })];
    replies.access_list = () => grants;
    replies.access_revoke = () => { grants = []; };
    render(AppAccess);
    await fireEvent.click(await screen.findByRole('button', { name: 'Remove access for Web notes' }));
    expect(calls('access_revoke')).toEqual([]);
    const dialog = await screen.findByRole('dialog', { name: 'Remove access for Web notes?' });
    expect(dialog.textContent).toContain('its recording is cancelled now');
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Remove access' }));
    expect(calls('access_revoke')).toEqual([{ id: 'grant-1' }]);
    await screen.findByText(/^No apps have access\./);
  });

  it('says that access remains when removal fails', async () => {
    replies.access_list = [grant()];
    replies.access_revoke = new Error('locked');
    render(AppAccess);
    await fireEvent.click(await screen.findByRole('button', { name: 'Remove access for Web notes' }));
    await fireEvent.click(await screen.findByRole('button', { name: 'Remove access' }));
    expect((await screen.findByRole('alert')).textContent).toContain('gets its access back when Verenu restarts');
    expect(screen.getAllByRole('listitem')).toHaveLength(1);
  });

  it('follows access and recording events, and recovers from a failed load', async () => {
    replies.access_list = new Error('App access unavailable');
    render(AppAccess);
    await screen.findByRole('alert');
    replies.access_list = [grant()];
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findAllByRole('listitem')).toHaveLength(1);
    expect(screen.queryByRole('alert')).toBeNull();
    replies.access_list = [grant({ recording: true })];
    listeners.get('verenu:app-dictation')!();
    await screen.findByText('Recording now');
    replies.access_list = [];
    listeners.get('verenu:access-changed')!();
    await screen.findByText(/^No apps have access\./);
  });

  it('describes a grant without permissions', () => {
    expect(permissionText([])).toBe('No permissions.');
  });
});

describe('browser apps', () => {
  const id = 'abcdefghijklmnopabcdefghijklmnop';
  const chrome = { id: 'chrome', name: 'Google Chrome', detected: true, registered: false, supported: true };
  const none = { apps: [], browsers: [chrome, { ...chrome, id: 'vivaldi', name: 'Vivaldi', detected: false }] };
  const one = { apps: [id], browsers: [{ ...chrome, registered: true }] };

  /** The row stays short until someone wants to add or remove an app. */
  const open = async (name = 'Add a browser app') => fireEvent.click(await screen.findByRole('button', { name }));

  it('adds an app by its ID and removes it', async () => {
    replies.browser_apps_status = none;
    replies.browser_apps_set = (args: { apps: string[] }) => (args.apps.length ? one : none);
    render(BrowserApps);
    await open();
    await screen.findByText(/Google Chrome: found/);
    expect(screen.queryByText(/Vivaldi: /)).toBeNull();
    const add = screen.getByRole('button', { name: 'Add' }) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    const input = screen.getByLabelText('App ID') as HTMLInputElement;
    await fireEvent.input(input, { target: { value: ` ${id} ` } });
    await fireEvent.click(add);
    await screen.findByText(/Google Chrome: set up/);
    expect(input.value).toBe('');
    expect(screen.getByText('1 app added')).toBeTruthy();
    await fireEvent.click(screen.getByRole('button', { name: `Remove ${id}` }));
    await screen.findByText(/Google Chrome: found/);
    expect(calls('browser_apps_set')).toEqual([{ apps: [id] }, { apps: [] }]);
  });

  it('keeps an ID that was refused so it can be corrected', async () => {
    replies.browser_apps_status = none;
    replies.browser_apps_set = new Error('That is not an app ID.');
    render(BrowserApps);
    await open();
    const input = await screen.findByLabelText('App ID') as HTMLInputElement;
    await fireEvent.input(input, { target: { value: 'nope' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    expect((await screen.findByRole('alert')).textContent).toContain('That is not an app ID.');
    expect(input.value).toBe('nope');
  });

  it('explains sandboxed browsers and an empty computer', async () => {
    replies.browser_apps_status = { apps: [id], browsers: [{ id: 'chromium-snap', name: 'Chromium (Snap)', detected: true, registered: false, supported: false }] };
    const view = render(BrowserApps);
    await open('Manage browser apps');
    await screen.findByText(/Chromium \(Snap\): not supported/);
    expect(screen.queryByRole('button', { name: 'Set up again' })).toBeNull();
    view.unmount();
    replies.browser_apps_status = { apps: [], browsers: [] };
    render(BrowserApps);
    await open();
    await screen.findByText(/^No supported browser found\./);
  });

  it('offers a retry when a browser was not set up', async () => {
    replies.browser_apps_status = { apps: [id], browsers: [chrome] };
    replies.browser_apps_set = one;
    render(BrowserApps);
    await screen.findByText('Not set up in Google Chrome.');
    await fireEvent.click(screen.getByRole('button', { name: 'Set up again' }));
    await waitFor(() => expect(screen.queryByText('Not set up in Google Chrome.')).toBeNull());
    await open('Manage browser apps');
    await screen.findByText(/Google Chrome: set up/);
    expect(calls('browser_apps_set')).toEqual([{ apps: [id] }]);
  });

  it('is absent on Android, where the app list stays', async () => {
    platform.android = true;
    replies.access_list = [grant({ kind: 'android_app', name: 'Keyboard' })];
    render(IntegrationsSection);
    await screen.findByText('Keyboard');
    expect(screen.queryByText('Browser apps')).toBeNull();
    expect(screen.queryByText('Verenu for Browsers')).toBeNull();
    expect(screen.queryByText('Set up with your agent')).toBeNull();
    expect(calls('browser_apps_status')).toEqual([]);
  });
});

describe('Verenu for Browsers', () => {
  const extension = 'dljgkicopabbnkkpdlfchhcoaafimjfc';
  const access = (over: Partial<AccessGrant> = {}) => grant({ name: 'Mic buttons in your browser', ...over });
  const browser = (registered: boolean) => ({ id: 'chrome', name: 'Google Chrome', detected: true, registered, supported: true });
  const row = () => within(screen.getByRole('region', { name: 'Verenu for Browsers' }));

  it.each([
    ['nothing is set up', [], false, [], 'Not connected'],
    ['its ID is missing', ['a'.repeat(32)], true, [access()], 'Has access, but is not set up in a browser'],
    ['no browser is set up', [extension], false, [access()], 'Has access, but is not set up in a browser'],
    ['only another browser app has access', [extension], true, [grant()], 'Added, not connected yet'],
    ['a program took its name', [extension], true, [access({ kind: 'app' })], 'Added, not connected yet'],
    ['it has access', [extension], true, [access({ id: 'new', last_used_at: null }), access()], 'Has access'],
  ])('says so when %s', async (_, apps, registered, grants, text) => {
    replies.browser_apps_status = { apps, browsers: [browser(registered)] };
    replies.access_list = grants;
    render(IntegrationsSection);
    await waitFor(() => expect(row().getByText(text)).toBeTruthy());
    expect(!!row().queryByText(/^Used /)).toBe(text.startsWith('Has access'));
  });

  it('follows the rows below it, and claims nothing when access is unknown', async () => {
    replies.browser_apps_status = { apps: [], browsers: [browser(false)] };
    replies.browser_apps_set = { apps: [extension], browsers: [browser(true)] };
    replies.access_list = [];
    render(IntegrationsSection);
    await waitFor(() => expect(row().getByText('Not connected')).toBeTruthy());
    await fireEvent.click(screen.getByRole('button', { name: 'Add a browser app' }));
    await fireEvent.input(await screen.findByLabelText('App ID'), { target: { value: extension } });
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(row().getByText('Added, not connected yet')).toBeTruthy());
    replies.access_list = [access()];
    listeners.get('verenu:access-changed')?.();
    await waitFor(() => expect(row().getByText('Has access')).toBeTruthy());
    replies.access_list = new Error('database is locked');
    listeners.get('verenu:access-changed')?.();
    await waitFor(() => expect(row().queryByText('Has access')).toBeNull());
  });
});

describe('Set up with your agent', () => {
  const row = () => within(screen.getByRole('region', { name: 'Set up with your agent' }));
  const clipboard = (writeText: (text: string) => Promise<void>) => vi.spyOn(navigator, 'clipboard', 'get').mockReturnValue({ writeText } as unknown as Clipboard);
  afterEach(() => vi.restoreAllMocks());

  it('copies the one prompt, which is also the one it shows', async () => {
    const writeText = vi.fn(async () => {});
    clipboard(writeText);
    render(IntegrationsSection);
    expect(screen.queryByText(/SHA256SUMS/)).toBeNull();
    await fireEvent.click(row().getByRole('button', { name: 'Copy prompt' }));
    await row().findByRole('button', { name: 'Copied' });
    expect(writeText).toHaveBeenCalledWith(AGENT_PROMPT);
    await fireEvent.click(row().getByRole('button', { name: 'Read the prompt' }));
    expect((await row().findByText(/SHA256SUMS/)).textContent).toBe(AGENT_PROMPT);
  });

  it('shows the text to select when the clipboard refuses', async () => {
    clipboard(async () => { throw new Error('denied'); });
    render(IntegrationsSection);
    await fireEvent.click(row().getByRole('button', { name: 'Copy prompt' }));
    await row().findByText(/Could not copy/);
    await row().findByText(/SHA256SUMS/);
  });
});
