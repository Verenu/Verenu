import { invoke, listen } from './tauri';
import { saveSetting } from './settings';
import { formatIpcError } from './errors';
import { startPolling } from './polling';
import type { GithubSnapshot } from './views/insights/github';

/** All the page knows about the sign-in. The login itself never gets here. */
export interface GithubSignIn {
  /** Whether this version of Verenu offers it at all. */
  available: boolean;
  signedIn: boolean;
  login: string | null;
  /** To be entered at GitHub, only while somebody signs in. */
  code: string | null;
  notice: { text: string; problem: boolean; manage: boolean } | null;
  /** GitHub's page for removing Verenu. */
  manageUrl: string | null;
}
/** The one page where a code may be entered. Verenu stops if GitHub names another. */
export const GITHUB_DEVICE_PAGE = 'https://github.com/login/device';
const NO_SIGN_IN: GithubSignIn = { available: false, signedIn: false, login: null, code: null, notice: null, manageUrl: null };

export const githubState = $state({
  username: '', snapshot: null as GithubSnapshot | null, loading: false, ready: false, error: '', signIn: NO_SIGN_IN,
});
let generation = 0;
let inFlight: { generation: number; promise: Promise<void> } | null = null;
let pendingSaveGeneration: number | null = null;

export function refreshGithub(refresh = false): Promise<void> {
  if (pendingSaveGeneration !== null) return Promise.resolve();
  const token = generation;
  if (inFlight?.generation === token) return inFlight.promise;
  const request = { generation: token, promise: Promise.resolve() };
  request.promise = (async () => {
    try {
      const username = await invoke<string | null>('get_setting', { key: 'github_username' }) ?? '';
      if (token !== generation) return;
      if (username !== githubState.username) githubState.snapshot = null;
      githubState.username = username;
      githubState.ready = true;
      if (!username) { githubState.snapshot = null; githubState.error = ''; return; }
      githubState.loading = true;
      const snapshot = await invoke<GithubSnapshot | null>('get_github_commits', { refresh });
      const current = await invoke<string | null>('get_setting', { key: 'github_username' }) ?? '';
      if (token !== generation || current !== username) return;
      githubState.snapshot = snapshot;
      githubState.error = '';
    } catch (error) {
      if (token === generation) githubState.error = formatIpcError(error, 'Could not refresh GitHub activity.');
    } finally {
      if (token === generation) { githubState.loading = false; githubState.ready = true; }
    }
  })().finally(() => { if (inFlight === request) inFlight = null; });
  inFlight = request;
  return request.promise;
}

export async function setGithubUsername(username: string): Promise<void> {
  const isSameAccount = username && username.toLowerCase() === githubState.username.toLowerCase();
  if (pendingSaveGeneration === null && isSameAccount) {
    if (githubState.error) await refreshGithub(true);
    return;
  }

  const saveGeneration = ++generation;
  pendingSaveGeneration = saveGeneration;
  githubState.loading = false;
  try {
    await saveSetting('github_username', username);
  } catch (error) {
    if (pendingSaveGeneration === saveGeneration) {
      pendingSaveGeneration = null;
      generation++;
      githubState.loading = false;
      void refreshGithub();
    }
    throw error;
  }
  if (pendingSaveGeneration !== saveGeneration) return;

  // Somebody signed in or out meanwhile, which can come with another username.
  const overtaken = generation !== saveGeneration;
  pendingSaveGeneration = null;
  generation++;
  githubState.username = username;
  githubState.snapshot = null;
  githubState.error = '';
  githubState.loading = false;
  if (username || overtaken) await refreshGithub();
}

/** Takes over who is signed in. Counts of anybody else are dropped and read again. */
function takeSignIn(next: GithubSignIn | null): void {
  const before = githubState.signIn;
  githubState.signIn = next ?? NO_SIGN_IN;
  if (before.signedIn === githubState.signIn.signedIn && before.login === githubState.signIn.login) return;
  generation++;
  githubState.snapshot = null;
  githubState.error = '';
  githubState.loading = false;
  void refreshGithub();
}

export async function loadGithubSignIn(): Promise<void> {
  // Without an answer nobody is offered to sign in, and the username works as always.
  try { takeSignIn(await invoke<GithubSignIn>('github_sign_in_state')); } catch { /* keep what is known */ }
}

/** Asks GitHub for a code. It shows up in `githubState.signIn.code`. */
export async function startGithubSignIn(): Promise<void> { takeSignIn(await invoke<GithubSignIn>('github_sign_in_start')); }

/** Stops waiting for a code, and puts the last message away. */
export async function closeGithubSignIn(): Promise<void> {
  githubState.signIn = { ...githubState.signIn, code: null, notice: null };
  await invoke('github_sign_in_close');
  await loadGithubSignIn();
}

export async function signOutOfGithub(): Promise<void> {
  try { takeSignIn(await invoke<GithubSignIn>('github_sign_out')); }
  finally { await loadGithubSignIn(); }
}

/** Follows the sign-in while it changes in the background. */
export function watchGithubSignIn(): () => void {
  let stopped = false;
  let stop: (() => void) | null = null;
  void listen('verenu:github-sign-in', () => void loadGithubSignIn()).then((unlisten) => { if (stopped) unlisten(); else stop = unlisten; }).catch(() => {});
  void loadGithubSignIn();
  return () => { stopped = true; stop?.(); };
}

export function startGithubRefresh(): () => void {
  const poll = startPolling(() => refreshGithub(), 60_000, { hiddenIntervalMs: 15 * 60_000 });
  const stopWatching = watchGithubSignIn();
  return () => { poll.stop(); stopWatching(); };
}
