import type { Context, ContextSubApp, ContextTarget, ContextWebsiteTarget } from './stores';
import { normalizeExe } from './appMappings';

/** What the backend keeps of a pasted address: the host, without scheme, sign-in, port, or path. */
export function normalizeDomainInput(raw: string): string {
  const trimmed = raw.trim().toLowerCase();
  if (!trimmed) return '';
  const withoutScheme = trimmed.split('://').pop() ?? trimmed;
  return withoutScheme.split(/[/?#]/)[0]?.split('@').pop()?.split(':')[0] ?? '';
}

const DOMAIN_PATTERN = /^([\p{L}\p{N}]([\p{L}\p{N}-]{0,61}[\p{L}\p{N}])?\.)+[\p{L}][\p{L}\p{N}-]+$/u;

export function isLikelyValidDomain(domain: string): boolean {
  return DOMAIN_PATTERN.test(domain);
}

/** "A", "A and B", "A, B, and 4 more". */
export function joinNames(names: string[], max = 3): string {
  if (names.length <= 1) return names[0] ?? '';
  const shown = names.length > max ? names.slice(0, max - 1) : names;
  const rest = names.length - shown.length;
  const parts = rest > 0 ? [...shown, `${rest} more`] : shown;
  if (parts.length === 2) return `${parts[0]} and ${parts[1]}`;
  return `${parts.slice(0, -1).join(', ')}, and ${parts[parts.length - 1]}`;
}

export type ContextAssignment = { id: number; name: string; is_everywhere: boolean };

export const nameContexts = (contexts: ContextAssignment[]) =>
  joinNames(contexts.map((context) => context.is_everywhere ? 'Everywhere' : context.name), Infinity);

// Mirrors BROWSER_EXES in src-tauri/src/core/window_context.rs, which decides when a website can match.
const BROWSER = /^(app\.zen_browser\.|com\.(brave|google)\.|io\.gitlab\.|org\.(mozilla|chromium)\.)?(arc|brave|brave[- ]browser|chrome|chromium|chromium-browser|firefox|google[- ]chrome|librewolf|librewolf-community|microsoft[- ]edge|msedge|opera|safari|vivaldi|waterfox|zen)([-_](beta|bin|dev|esr|nightly|snapshot|stable|unstable))?(\.exe|\.app)?$/;

export function isBrowser(executable: string): boolean {
  return BROWSER.test(normalizeExe(executable));
}

export type Overlap = {
  contexts: Pick<Context, 'id' | 'name'>[];
  targets: Pick<ContextTarget, 'context_id' | 'executable'>[];
  websites: Pick<ContextWebsiteTarget, 'context_id' | 'domain'>[];
  subApps: Pick<ContextSubApp, 'context_id' | 'executable' | 'label'>[];
};

/**
 * Plain sentences for the places where this group and another one both fit. The backend picks the
 * most specific match: a sub-app, then a website, then the app.
 */
export function overlapNotes(groupId: number, all: Overlap, appName: (executable: string) => string): string[] {
  const nameOf = (id: number | null) => all.contexts.find((context) => context.id === id)?.name ?? null;
  const same = (a: string, b: string) => normalizeExe(a) === normalizeExe(b);
  const notes: string[] = [];
  const apps = all.targets.filter((target) => target.context_id === groupId);

  for (const app of apps) {
    const taken = new Map<string, string[]>();
    for (const subApp of all.subApps) {
      const owner = subApp.context_id === groupId ? null : nameOf(subApp.context_id);
      if (owner && same(subApp.executable, app.executable)) taken.set(owner, [...(taken.get(owner) ?? []), subApp.label]);
    }
    for (const [owner, labels] of taken) {
      notes.push(`${joinNames(labels)} in ${appName(app.executable)} ${labels.length === 1 ? 'uses' : 'use'} ${owner} instead.`);
    }
  }

  for (const subApp of all.subApps.filter((item) => item.context_id === groupId)) {
    const owner = all.targets.find((target) => target.context_id !== groupId && same(target.executable, subApp.executable));
    const ownerName = owner && nameOf(owner.context_id);
    if (ownerName) notes.push(`${subApp.label} uses this group. The rest of ${appName(subApp.executable)} uses ${ownerName}.`);
  }

  const browsers = apps.filter((app) => isBrowser(app.executable));
  const elsewhere = all.websites.filter((site) => site.context_id !== groupId && nameOf(site.context_id));
  if (browsers.length > 0 && elsewhere.length > 0) {
    const names = joinNames(browsers.map((app) => appName(app.executable)));
    notes.push(elsewhere.length === 1
      ? `In ${names}, ${elsewhere[0].domain} uses ${nameOf(elsewhere[0].context_id)} instead.`
      : `In ${names}, websites that belong to another group use that group instead.`);
  }

  const sites = all.websites.filter((site) => site.context_id === groupId);
  const browser = all.targets.find((target) => target.context_id !== groupId && isBrowser(target.executable) && nameOf(target.context_id));
  if (sites.length > 0 && browser) {
    notes.push(`${joinNames(sites.map((site) => site.domain))} ${sites.length === 1 ? 'uses' : 'use'} this group. The rest of ${appName(browser.executable)} uses ${nameOf(browser.context_id)}.`);
  }
  return notes;
}
