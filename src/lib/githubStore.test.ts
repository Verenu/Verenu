import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { githubState, loadGithubSignIn, refreshGithub, setGithubUsername, startGithubRefresh } from './githubStore.svelte';

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), save: vi.fn() }));
vi.mock('./tauri', () => ({ invoke: mocks.invoke, listen: async () => () => {} }));
vi.mock('./settings', () => ({ saveSetting: mocks.save }));

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((done, fail) => { resolve = done; reject = fail; });
  return { promise, resolve, reject };
}

describe('GitHub background refresh', () => {
  let username: string;
  const snapshot = { username: 'fixture-user', fetched_at: 1, daily: [], warning: null };
  beforeEach(() => {
    username = '';
    mocks.invoke.mockReset();
    mocks.save.mockImplementation(async (_key, value) => { username = value; });
    mocks.invoke.mockImplementation(async command => command === 'get_setting' ? username : snapshot);
    Object.assign(githubState, { username: '', snapshot: null, loading: false, ready: false, error: '' });
  });
  afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

  it('does not fetch commits before the user connects', async () => {
    await refreshGithub();
    expect(mocks.invoke).not.toHaveBeenCalledWith('get_github_commits', expect.anything());
    expect(githubState.snapshot).toBeNull();
  });

  it('saving the same account preserves its native cache', async () => {
    username = 'fixture-user';
    await refreshGithub();
    await setGithubUsername('fixture-user');
    expect(mocks.save).not.toHaveBeenCalled();
    expect(githubState.snapshot).toEqual(snapshot);
  });

  it('retries a failed same-account connection without resaving or clearing cache', async () => {
    username = 'fixture-user';
    mocks.invoke.mockImplementation(async command => {
      if (command === 'get_setting') return username;
      throw new Error('GitHub is unavailable');
    });
    await refreshGithub();
    expect(githubState.error).not.toBe('');

    mocks.invoke.mockImplementation(async command => command === 'get_setting' ? username : snapshot);
    const requestsBeforeRetry = mocks.invoke.mock.calls.filter(([command]) => command === 'get_github_commits').length;
    await setGithubUsername('FIXTURE-USER');

    const requests = mocks.invoke.mock.calls.filter(([command]) => command === 'get_github_commits');
    expect(mocks.save).not.toHaveBeenCalled();
    expect(requests).toHaveLength(requestsBeforeRetry + 1);
    expect(requests[requests.length - 1]?.[1]).toEqual({ refresh: true });
    expect(githubState.snapshot).toEqual(snapshot);
    expect(githubState.error).toBe('');
  });

  it('refreshes automatically across views and on returning to the app', async () => {
    vi.useFakeTimers();
    const doc = Object.assign(new EventTarget(), { hidden: false });
    vi.stubGlobal('document', doc);
    username = 'fixture-user';
    const stop = startGithubRefresh();
    await vi.advanceTimersByTimeAsync(0);
    expect(githubState.snapshot).toEqual(snapshot);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(mocks.invoke.mock.calls.filter(([command]) => command === 'get_github_commits')).toHaveLength(2);
    doc.hidden = true;
    doc.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(15 * 60_000);
    expect(mocks.invoke.mock.calls.filter(([command]) => command === 'get_github_commits')).toHaveLength(3);
    doc.hidden = false;
    doc.dispatchEvent(new Event('visibilitychange'));
    await vi.advanceTimersByTimeAsync(0);
    expect(mocks.invoke.mock.calls.filter(([command]) => command === 'get_github_commits')).toHaveLength(4);
    stop();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('disconnect does not restore a late response from the old account', async () => {
    username = 'fixture-user';
    let resolve!: (value: unknown) => void;
    const pending = new Promise(done => { resolve = done; });
    mocks.invoke.mockImplementation(async command => command === 'get_setting' ? username : pending);
    const refresh = refreshGithub();
    await Promise.resolve();
    const disconnect = setGithubUsername('');
    await Promise.resolve();
    resolve(snapshot);
    await Promise.all([refresh, disconnect]);
    expect(githubState.username).toBe('');
    expect(githubState.snapshot).toBeNull();
  });

  it('disconnect and account switch do not wait for or join an obsolete request', async () => {
    username = 'fixture-user';
    const oldResponse = deferred<unknown>();
    const newSnapshot = { ...snapshot, username: 'new-account', fetched_at: 2 };
    const newResponse = deferred<unknown>();
    const fetchedOwners: string[] = [];
    mocks.invoke.mockImplementation(async command => {
      if (command === 'get_setting') return username;
      fetchedOwners.push(username);
      return username === 'fixture-user' ? oldResponse.promise : newResponse.promise;
    });

    const oldRefresh = refreshGithub();
    await vi.waitFor(() => expect(fetchedOwners).toEqual(['fixture-user']));

    let disconnectFinished = false;
    const disconnect = setGithubUsername('').then(() => { disconnectFinished = true; });
    const completedBeforeOldResponse = await Promise.race([
      disconnect.then(() => true),
      new Promise<boolean>(resolve => setTimeout(() => resolve(false), 1_000)),
    ]);
    if (!completedBeforeOldResponse) {
      oldResponse.resolve(snapshot);
      await Promise.all([disconnect, oldRefresh]);
    }
    expect(completedBeforeOldResponse).toBe(true);

    const connect = setGithubUsername('new-account');
    await vi.waitFor(() => expect(fetchedOwners).toEqual(['fixture-user', 'new-account']));

    oldResponse.resolve(snapshot);
    await oldRefresh;
    expect(githubState.username).toBe('new-account');
    expect(githubState.snapshot).toBeNull();

    const coalescedRefresh = refreshGithub();
    expect(fetchedOwners).toEqual(['fixture-user', 'new-account']);
    newResponse.resolve(newSnapshot);
    await Promise.all([disconnect, connect, coalescedRefresh]);

    expect(githubState.username).toBe('new-account');
    expect(githubState.snapshot).toEqual(newSnapshot);
  });

  it('coalesces polls until a username save is acknowledged, then fetches once', async () => {
    username = 'fixture-user';
    githubState.username = 'fixture-user';
    const saveAcknowledgement = deferred<void>();
    const newSnapshot = { ...snapshot, username: 'new-account', fetched_at: 2 };
    const fetchedOwners: string[] = [];
    mocks.save.mockImplementation(async (_key, value) => {
      username = value;
      await saveAcknowledgement.promise;
    });
    mocks.invoke.mockImplementation(async command => {
      if (command === 'get_setting') return username;
      fetchedOwners.push(username);
      return newSnapshot;
    });

    const saving = setGithubUsername('new-account');
    await vi.waitFor(() => expect(username).toBe('new-account'));
    await refreshGithub();
    expect(fetchedOwners).toEqual([]);

    saveAcknowledgement.resolve(undefined);
    await saving;
    expect(fetchedOwners).toEqual(['new-account']);
    expect(githubState.snapshot).toEqual(newSnapshot);
    expect(githubState.error).toBe('');
    expect(githubState.loading).toBe(false);
  });

  it('releases the poll guard and reconciles after a username save fails', async () => {
    username = 'fixture-user';
    githubState.username = 'fixture-user';
    const saveAcknowledgement = deferred<void>();
    const fetchedOwners: string[] = [];
    mocks.save.mockImplementation(async () => {
      await saveAcknowledgement.promise;
      throw new Error('Could not save username');
    });
    mocks.invoke.mockImplementation(async command => {
      if (command === 'get_setting') return username;
      fetchedOwners.push(username);
      return snapshot;
    });

    const saving = setGithubUsername('new-account');
    const rejected = expect(saving).rejects.toThrow('Could not save username');
    await refreshGithub();
    expect(fetchedOwners).toEqual([]);

    saveAcknowledgement.resolve(undefined);
    await rejected;
    await vi.waitFor(() => expect(fetchedOwners).toEqual(['fixture-user']));
    expect(githubState.username).toBe('fixture-user');
    expect(githubState.snapshot).toEqual(snapshot);
    expect(githubState.loading).toBe(false);
  });

  it('goes on reading after somebody signed in while a username was being saved', async () => {
    const saved = deferred<void>();
    mocks.save.mockImplementation(async (_key, value) => { username = value; await saved.promise; });
    const signIn = { available: true, signedIn: true, login: 'fixture-user', code: null, notice: null, manageUrl: null };
    mocks.invoke.mockImplementation(async command => command === 'get_setting' ? username : command === 'github_sign_in_state' ? signIn : snapshot);
    const saving = setGithubUsername('');
    await loadGithubSignIn();
    username = 'fixture-user';
    saved.resolve(undefined);
    await saving;
    expect(githubState.username).toBe('fixture-user');
    expect(githubState.snapshot).toEqual(snapshot);
    await refreshGithub(true);
    expect(mocks.invoke).toHaveBeenCalledWith('get_github_commits', { refresh: true });
  });

  it('drops the counts of before when somebody signs in or out', async () => {
    username = 'fixture-user';
    const signIn = { available: true, signedIn: false, login: null as string | null, code: null, notice: null, manageUrl: null };
    const open = { ...snapshot, source: 'contributions' };
    const own = { ...snapshot, source: 'signed_in' };
    mocks.invoke.mockImplementation(async command => command === 'get_setting' ? username : command === 'github_sign_in_state' ? { ...signIn } : signIn.signedIn ? own : open);
    await loadGithubSignIn();
    await refreshGithub();
    expect(githubState.snapshot).toEqual(open);
    for (const [signedIn, expected] of [[true, own], [false, open]] as const) {
      Object.assign(signIn, { signedIn, login: signedIn ? 'fixture-user' : null });
      await loadGithubSignIn();
      expect(githubState.snapshot).toBeNull();
      await vi.waitFor(() => expect(githubState.snapshot).toEqual(expected));
    }
  });
});
