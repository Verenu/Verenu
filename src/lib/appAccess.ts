import { timeAgo } from './components/settings/t3SkillNames';
import { formatLocal } from './localTime.svelte';

export type AccessKind = 'agent' | 'app' | 'browser_app' | 'android_app';

export type AccessGrant = {
  id: string;
  name: string;
  kind: AccessKind;
  scopes: string[];
  persistent: boolean;
  created_at: number | null;
  last_used_at: number | null;
  expires_at: number | null;
  recording: boolean;
};

export type AccessClient = { name: string; kind: AccessKind; scopes: string[] };
export type AccessRequest = { id: string; code: string; persistent: boolean; client?: AccessClient | null };

export type BrowserStatus = { id: string; name: string; detected: boolean; registered: boolean; supported?: boolean };
export type BrowserApps = { apps: string[]; browsers: BrowserStatus[] };

/** Verenu for Browsers: the ID its manifest key gives it everywhere, and what it calls itself when it asks. */
const EXTENSION_ID = 'dljgkicopabbnkkpdlfchhcoaafimjfc';
const EXTENSION_GRANT = 'Mic buttons in your browser';

/** What Verenu knows about its own extension. Access does not record an ID, so its name has to do. */
export function extensionAccess({ apps, browsers }: BrowserApps, grants: readonly AccessGrant[]): { added: boolean; allowed: boolean; lastUsedAt: number | null } {
  const added = apps.includes(EXTENSION_ID) && browsers.some((browser) => browser.registered);
  // Every browser profile has access of its own.
  const own = grants.filter(({ kind, name }) => kind === 'browser_app' && name === EXTENSION_GRANT);
  return { added, allowed: added && own.length > 0, lastUsedAt: Math.max(...own.map((grant) => grant.last_used_at ?? 0), 0) || null };
}

export const ACCESS_PERMISSIONS = [
  { id: 'metadata', label: 'Read settings, Contexts, and library' },
  { id: 'dictation', label: 'Record with your microphone and get the text' },
  { id: 'history_text', label: 'Read dictation text' },
  { id: 'settings_write', label: 'Change settings' },
  { id: 'context_write', label: 'Change Contexts' },
  { id: 'library_write', label: 'Change vocabulary and snippets' },
  { id: 'destructive', label: 'Delete entries and other data' },
  { id: 'diagnostics', label: 'Read diagnostics' },
  { id: 'provider_calls', label: 'Test prompts with providers' },
  { id: 'credentials', label: 'Replace or delete credentials' },
  { id: 'integrations', label: 'Manage sync and integrations' },
];

/** Recording and reading dictations always need their own switch. */
export const NEVER_IN_ALLOW_ALL: readonly string[] = ['dictation', 'history_text'];

export const KIND_LABELS: Record<AccessKind, string> = {
  agent: 'Agent',
  app: 'App',
  browser_app: 'Browser app',
  android_app: 'Android app',
};

/** Unknown permissions keep their id, so the list never hides one. */
export function permissionLabels(scopes: readonly string[]): string[] {
  return scopes.map((scope) => ACCESS_PERMISSIONS.find(({ id }) => id === scope)?.label ?? scope);
}

export function isDictationOnly(scopes: readonly string[]): boolean {
  return scopes.length > 0 && scopes.every((scope) => scope === 'dictation');
}

/** One plain sentence per app. A dictation-only app is the common case. */
export function permissionText(scopes: readonly string[]): string {
  if (!scopes.length) return 'No permissions.';
  if (isDictationOnly(scopes)) return 'Can record with your microphone when you use it, and gets the text. Nothing else.';
  return `${permissionLabels(scopes).join('. ')}.`;
}

export function lastUsedText(lastUsedAt: number | null, now: number): string {
  return lastUsedAt === null ? 'Not used yet' : `Used ${timeAgo(lastUsedAt / 1000, now)}`;
}

export function expiryText(grant: AccessGrant): string {
  if (grant.persistent) return '';
  if (grant.expires_at === null) return 'Temporary';
  const time = formatLocal(grant.expires_at, { hour: 'numeric', minute: '2-digit' });
  return `Temporary, until ${time}`;
}

/** An app picks its own name, so the approval says where the request comes from. */
export function askerText(client: AccessClient | null): string {
  const who = !client ? 'An agent on this computer' : client.kind === 'browser_app' ? 'An app in your browser' : 'Another app on this device';
  return `${who} is asking, not Verenu itself.`;
}

export function durationText(persistent: boolean): string {
  return persistent ? 'Access lasts until you remove it in Settings, Integrations.' : 'Access ends after one hour or when Verenu quits.';
}
