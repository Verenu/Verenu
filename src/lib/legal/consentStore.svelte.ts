import { formatIpcError } from '../errors';
import { listen } from '../tauri';
import * as api from './consent';
import { CONSENT_CHANGED_EVENT, GITHUB_LOGIN_LEFT, isConsentBlocked, isConsentRequiredError, isVersionConflictError, NOT_ACCEPTED_NOTICE, PRIVACY_VERSION, TERMS_VERSION, VERSION_CONFLICT_NOTICE } from './consent';
import type { ConsentState } from './consent';

export const consentStore = $state<{
  state: ConsentState | null;
  loaded: boolean;
  busy: boolean;
  error: string;
  notice: string;
  deletionConfirmed: boolean;
  /** Nothing was deleted yet, because GitHub may still accept the login of this device. */
  githubLoginLeft: boolean;
}>({ state: null, loaded: false, busy: false, error: '', notice: '', deletionConfirmed: false, githubLoginLeft: false });

export function currentVersions(): { termsVersion: string; privacyVersion: string } {
  return {
    termsVersion: consentStore.state?.termsVersion ?? TERMS_VERSION,
    privacyVersion: consentStore.state?.privacyVersion ?? PRIVACY_VERSION,
  };
}

const PENDING_FLAG = 'verenu.deletion-was-pending';

function noteDeletionProgress(status: ConsentState['status']): void {
  try {
    if (status === 'deletion_pending') {
      localStorage.setItem(PENDING_FLAG, '1');
    } else if (localStorage.getItem(PENDING_FLAG)) {
      localStorage.removeItem(PENDING_FLAG);
      consentStore.deletionConfirmed = true;
    }
  } catch { }
}

let latestRequest = 0;

export async function loadConsent(): Promise<void> {
  const request = ++latestRequest;
  try {
    const next = await api.getConsentState();
    if (request !== latestRequest) return;
    noteDeletionProgress(next.status);
    consentStore.state = next;
    consentStore.error = '';
  } catch (err) {
    if (request !== latestRequest) return;
    consentStore.error = formatIpcError(err);
  } finally {
    if (request === latestRequest) consentStore.loaded = true;
  }
}

export async function startConsentListener(): Promise<() => void> {
  const stop = await listen(CONSENT_CHANGED_EVENT, () => { void loadConsent(); });
  void loadConsent();
  return stop;
}

async function run(action: () => Promise<ConsentState>, expect?: ConsentState['status']): Promise<boolean> {
  if (consentStore.busy) return false;
  consentStore.busy = true;
  consentStore.error = '';
  consentStore.notice = '';
  consentStore.githubLoginLeft = false;
  try {
    const next = await action();
    latestRequest++;
    consentStore.loaded = true;
    consentStore.state = next;
    if (expect && next.status !== expect) {
      consentStore.notice = next.status === 'update_required' ? VERSION_CONFLICT_NOTICE : NOT_ACCEPTED_NOTICE;
      return false;
    }
    return true;
  } catch (err) {
    if (isVersionConflictError(err)) {
      consentStore.notice = VERSION_CONFLICT_NOTICE;
      await loadConsent();
    } else if (String(err).includes(GITHUB_LOGIN_LEFT)) {
      consentStore.githubLoginLeft = true;
    } else {
      consentStore.error = formatIpcError(err);
    }
    return false;
  } finally {
    consentStore.busy = false;
  }
}

export const acceptConsent = () => run(() => api.accept(currentVersions()), 'accepted');
export const skipConsent = () => run(api.skip);
export const requestDataDeletion = (leaveGithubLogin = false) => run(() => api.deleteMyData(leaveGithubLogin));

export const consentFlow = $state<{ open: boolean; pending: (() => void | Promise<void>) | null }>({
  open: false,
  pending: null,
});

export function consentBlocked(): boolean {
  return consentStore.loaded && isConsentBlocked(consentStore.state);
}

export function requireConsent(thenEnable: () => void | Promise<void>): boolean {
  if (!consentBlocked()) {
    void thenEnable();
    return true;
  }
  consentStore.error = '';
  consentStore.notice = '';
  consentFlow.pending = thenEnable;
  consentFlow.open = true;
  return false;
}

export function handleConsentError(err: unknown, retry?: () => void | Promise<void>): boolean {
  if (!isConsentRequiredError(err)) return false;
  void loadConsent();
  consentStore.error = '';
  consentFlow.pending = retry ?? null;
  consentFlow.open = true;
  return true;
}

export async function acceptFromFlow(): Promise<void> {
  if (!(await acceptConsent())) return;
  const pending = consentFlow.pending;
  consentFlow.open = false;
  consentFlow.pending = null;
  await pending?.();
}

export function dismissConsentFlow() {
  consentFlow.open = false;
  consentFlow.pending = null;
  consentStore.error = '';
  consentStore.notice = '';
  consentStore.deletionConfirmed = false;
}

export function resetConsentStoreForTests() {
  consentStore.githubLoginLeft = false;
  consentFlow.open = false;
  consentFlow.pending = null;
  consentStore.state = null;
  consentStore.loaded = false;
  consentStore.busy = false;
  consentStore.error = '';
  consentStore.notice = '';
  consentStore.deletionConfirmed = false;
}
