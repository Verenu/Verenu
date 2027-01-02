import { isAndroid, isLinux, isMac, isWindows } from './platform';

const FEEDBACK_FORM_URL: string =
  'https://posthogsurveys.com/external_surveys/01a2adfe-7f35-0000-f839-0049272b99d3';

function osName(): string | null {
  if (isAndroid) return 'Android';
  if (isMac) return 'macOS';
  if (isWindows) return 'Windows';
  if (isLinux) return 'Linux';
  return null;
}

export function feedbackUrl(
  appVersion: string,
  formUrl: string = FEEDBACK_FORM_URL,
  os: string | null = osName(),
): string | null {
  if (!formUrl) return null;
  const url = new URL(formUrl);
  if (appVersion) url.searchParams.set('app_version', appVersion);
  if (os) url.searchParams.set('os', os);
  return url.toString();
}

export const feedbackAvailable = FEEDBACK_FORM_URL !== '';
