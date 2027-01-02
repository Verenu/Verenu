import { invoke } from '../tauri';

export const TERMS_VERSION = '2026-11-03';
export const PRIVACY_VERSION = '2026-11-03.1';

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
  acceptedAt: number | null;
  syncPending: boolean;
}

export const CONSENT_CHANGED_EVENT = 'verenu:consent-changed';

export const getConsentState = () => invoke<ConsentState>('get_consent_state');
export const accept = (shown: { termsVersion: string; privacyVersion: string }) =>
  invoke<ConsentState>('accept_legal', { termsVersion: shown.termsVersion, privacyVersion: shown.privacyVersion });
export const skip = () => invoke<ConsentState>('skip_legal');
/** Refused with `GITHUB_LOGIN_LEFT`, before anything is deleted, unless `leaveGithubLogin` is set. */
export const deleteMyData = (leaveGithubLogin = false) =>
  leaveGithubLogin ? invoke<ConsentState>('delete_my_data', { leaveGithubLogin }) : invoke<ConsentState>('delete_my_data');
/** GitHub did not confirm that the login of this device is canceled. */
export const GITHUB_LOGIN_LEFT = 'github_login_not_canceled';
export const getInstallId = () => invoke<string>('get_install_id');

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

export function isConsentBlocked(state: ConsentState | null): boolean {
  return state !== null && state.status !== 'accepted';
}

export function isConsentRequiredError(err: unknown): boolean {
  const text = typeof err === 'string' ? err
    : err instanceof Error ? err.message
    : typeof err === 'object' && err !== null ? JSON.stringify(err) : '';
  return /consent_required|accept the (current )?terms and privacy policy/i.test(text);
}

export const termsUrl = (version: string) => `https://verenu.com/legal/terms/${version}`;
export const privacyUrl = (version: string) => `https://verenu.com/legal/privacy/${version}`;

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
