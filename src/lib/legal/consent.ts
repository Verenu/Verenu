import { invoke } from '../tauri';

/**
 * Typed adapter over the legal consent commands described in
 * docs/legal-consent-api.md. Everything in the UI goes through these five
 * functions, so a contract change touches only this file.
 *
 * These versions are a fallback for when the backend cannot answer. The backend reports the
 * current ones, which can be newer than this build.
 */
export const TERMS_VERSION = '2026-11-03';
export const PRIVACY_VERSION = '2026-11-03.1';
export const TERMS_URL = `https://verenu.com/legal/terms/${TERMS_VERSION}`;
export const PRIVACY_URL = `https://verenu.com/legal/privacy/${PRIVACY_VERSION}`;

export type ConsentStatus =
  | 'unanswered'
  | 'skipped'
  | 'accepted'
  | 'update_required'
  | 'deletion_pending';

export interface ConsentState {
  status: ConsentStatus;
  termsVersion: string;
  privacyVersion: string;
  /** Unix milliseconds. */
  acceptedAt: number | null;
  syncPending: boolean;
}

/** Sent when the backend finds newer terms, so the review screen appears without a restart. */
export const CONSENT_CHANGED_EVENT = 'verenu:consent-changed';

export const getConsentState = () => invoke<ConsentState>('get_consent_state');
/**
 * Sends the versions the user was shown, so the service can refuse a stale screen
 * instead of recording acceptance of text the user never saw.
 */
export const accept = (shown: { termsVersion: string; privacyVersion: string }) =>
  invoke<ConsentState>('accept_legal', { termsVersion: shown.termsVersion, privacyVersion: shown.privacyVersion });
export const skip = () => invoke<ConsentState>('skip_legal');
/** Refused with `GITHUB_LOGIN_LEFT`, before anything is deleted, unless `leaveGithubLogin` is set. */
export const deleteMyData = (leaveGithubLogin = false) =>
  leaveGithubLogin ? invoke<ConsentState>('delete_my_data', { leaveGithubLogin }) : invoke<ConsentState>('delete_my_data');
/** GitHub did not confirm that the login of this device is canceled. */
export const GITHUB_LOGIN_LEFT = 'github_login_not_canceled';
export const getInstallId = () => invoke<string>('get_install_id');

/** Analytics and Verenu service requests run only after the current terms are accepted. */
export function isConsentGranted(state: ConsentState | null): boolean {
  return state?.status === 'accepted';
}

/** True when the user must answer before the app is usable. */
export function needsConsentPrompt(state: ConsentState | null): boolean {
  return state?.status === 'unanswered' || state?.status === 'update_required';
}

export const CONSENT_STATUS_LABEL: Record<ConsentStatus, string> = {
  unanswered: 'Not answered',
  skipped: 'Skipped',
  accepted: 'Accepted',
  update_required: 'New terms to review',
  deletion_pending: 'Deletion pending',
};

/**
 * True when analytics and Verenu service requests must stay off. Nothing else needs the terms. An unknown state (backend not
 * answering) is not treated as blocked, so the UI never hides features the
 * backend would allow. The backend still enforces it on every call.
 */
export function isConsentBlocked(state: ConsentState | null): boolean {
  return state !== null && state.status !== 'accepted';
}

/** The backend's `consent_required` error, including its current plain-text message. */
export function isConsentRequiredError(err: unknown): boolean {
  const text = typeof err === 'string' ? err
    : err instanceof Error ? err.message
    : typeof err === 'object' && err !== null ? JSON.stringify(err) : '';
  return /consent_required|accept the (current )?terms and privacy policy/i.test(text);
}

/** Public address of a legal document at a specific version. */
export const termsUrl = (version: string) => `https://verenu.com/legal/terms/${version}`;
export const privacyUrl = (version: string) => `https://verenu.com/legal/privacy/${version}`;

/** The service rejected the acceptance because the shown versions are obsolete (HTTP 409). */
export function isVersionConflictError(err: unknown): boolean {
  const text = typeof err === 'string' ? err
    : err instanceof Error ? err.message
    : typeof err === 'object' && err !== null ? JSON.stringify(err) : '';
  return /consent_version_conflict|\b409\b|obsolete (terms|privacy|version)/i.test(text);
}

export const VERSION_CONFLICT_NOTICE =
  'The Terms or Privacy Policy changed while this was open. Nothing was accepted. Review the latest versions below and accept again.';
export const NOT_ACCEPTED_NOTICE =
  'Your acceptance was not recorded, so analytics and Verenu service checks stay off. Review the latest versions and try again.';
