import { normalizeExe } from './appMappings';
import { isBrowser, joinNames } from './contextTargets';
import { CONTEXT_TEMPLATES, freeContextName, type ContextTemplate } from './contextTemplates';
import { assignApp, assignWebsite, contextsStore, deleteContext, loadContexts } from './contextsStore.svelte';
import type { ToneId } from './settings';
import type { Context } from './stores';
import { invoke } from './tauri';

/** One app or website that dictations went to. A page in a browser has both. */
export type DictatedPlace = { app_name: string | null; website_domain: string | null; dictations: number };
export type GroupSuggestionUsage = { had_groups: boolean; dictating: boolean; places: DictatedPlace[] };

export type SuggestedPlace =
  | { kind: 'app'; key: string; label: string; exe: string }
  | { kind: 'website'; key: string; label: string; domain: string };
export type SuggestedGroup = { template: ContextTemplate; places: SuggestedPlace[] };

/** Enough dictations to know someone a little, and enough of one kind to call it a habit. */
const MIN_DICTATIONS = 5;
const MIN_OF_A_KIND = 3;
/** An offer nobody answers ends by itself. */
const OFFER_MS = 7 * 24 * 60 * 60 * 1000;

/** Websites that are clearly for one of the templates, by what people call them. */
const SITES = new Map(Object.entries({
  'mail.google.com': { template: 'email', label: 'Gmail' },
  'outlook.office.com': { template: 'email', label: 'Outlook' },
  'outlook.office365.com': { template: 'email', label: 'Outlook' },
  'outlook.live.com': { template: 'email', label: 'Outlook' },
  'outlook.cloud.microsoft': { template: 'email', label: 'Outlook' },
  'mail.proton.me': { template: 'email', label: 'Proton Mail' },
  'mail.yahoo.com': { template: 'email', label: 'Yahoo Mail' },
  'app.fastmail.com': { template: 'email', label: 'Fastmail' },
  'github.com': { template: 'code', label: 'GitHub' },
  'gitlab.com': { template: 'code', label: 'GitLab' },
  'vscode.dev': { template: 'code', label: 'VS Code for the Web' },
  'app.slack.com': { template: 'chat', label: 'Slack' },
  'discord.com': { template: 'chat', label: 'Discord' },
  'web.whatsapp.com': { template: 'chat', label: 'WhatsApp' },
  'web.telegram.org': { template: 'chat', label: 'Telegram' },
  'teams.microsoft.com': { template: 'chat', label: 'Teams' },
  'teams.cloud.microsoft': { template: 'chat', label: 'Teams' },
  'messages.google.com': { template: 'chat', label: 'Google Messages' },
  'www.notion.so': { template: 'notes', label: 'Notion' },
  'keep.google.com': { template: 'notes', label: 'Google Keep' },
}));

const NOUNS: Record<string, string> = { email: 'email', code: 'code', chat: 'chat', notes: 'notes' };

/** The same words as the app writes them now, in the tone it uses now, and as the group would. */
const EXAMPLES: Record<string, { now: Record<ToneId, string>; then: string }> = {
  email: {
    now: {
      very_casual: "hi sam, i can't make tuesday, could we do wednesday? thanks, alex",
      casual: "Hi Sam, I can't make Tuesday. Could we do Wednesday? Thanks, Alex",
      formal: 'Hi Sam, I cannot make Tuesday. Could we do Wednesday? Thanks, Alex',
    },
    then: 'Hi Sam,\nI cannot make Tuesday. Could we do Wednesday?\nThanks,\nAlex',
  },
  code: {
    now: {
      very_casual: 'rename get user to fetch user in use auth dot ts',
      casual: 'Rename get user to fetch user in use auth dot ts.',
      formal: 'Rename get user to fetch user in use auth dot ts.',
    },
    then: 'Rename getUser to fetchUser in useAuth.ts.',
  },
  chat: {
    now: {
      very_casual: "i'm running like ten minutes late, start without me, i'll catch up",
      casual: "I'm running like ten minutes late. Start without me, I'll catch up.",
      formal: 'I am running about ten minutes late. Start without me, and I will catch up.',
    },
    then: "i'm running like ten minutes late, start without me, i'll catch up",
  },
  notes: {
    now: {
      very_casual: 'book the venue, email the caterer, and check the projector',
      casual: 'Book the venue, email the caterer, and check the projector.',
      formal: 'Book the venue, email the caterer, and check the projector.',
    },
    then: '- Book the venue\n- Email the caterer\n- Check the projector',
  },
};

export function groupExample(template: ContextTemplate, tone: string): { now: string; then: string } {
  const example = EXAMPLES[template.id];
  return { now: example.now[tone as ToneId] ?? example.now.casual, then: example.then };
}

function placeOf(place: DictatedPlace, appName: (exe: string) => string): { template: string; target: SuggestedPlace } | null {
  if (place.website_domain) {
    const domain = place.website_domain.toLowerCase();
    const site = SITES.get(domain);
    // Never the browser itself: a group for it would take every other page along.
    return site ? { template: site.template, target: { kind: 'website', key: `site:${domain}`, label: site.label, domain } } : null;
  }
  if (!place.app_name || isBrowser(place.app_name)) return null;
  const exe = normalizeExe(place.app_name);
  const label = appName(exe);
  const template = CONTEXT_TEMPLATES.find((item) => item.apps.test(label) || item.apps.test(exe));
  return template ? { template: template.id, target: { kind: 'app', key: `app:${exe}`, label, exe } } : null;
}

/** Groups that fit where someone really dictates, most used first. Empty when it is too early to say. */
export function suggestGroups(places: DictatedPlace[], tone: string, appName: (exe: string) => string): SuggestedGroup[] {
  if (places.reduce((sum, place) => sum + place.dictations, 0) < MIN_DICTATIONS) return [];
  const found = new Map<string, { count: number; places: Map<string, SuggestedPlace> }>();
  for (const place of places) {
    const match = placeOf(place, appName);
    if (!match) continue;
    const entry = found.get(match.template) ?? { count: 0, places: new Map() };
    entry.count += place.dictations;
    if (!entry.places.has(match.target.key)) entry.places.set(match.target.key, match.target);
    found.set(match.template, entry);
  }
  return [...found]
    .filter(([, entry]) => entry.count >= MIN_OF_A_KIND)
    .sort(([, a], [, b]) => b.count - a.count)
    .map(([id, entry]) => ({ template: CONTEXT_TEMPLATES.find((item) => item.id === id)!, places: [...entry.places.values()] }))
    // Someone who writes very casually everywhere would see no difference.
    .filter(({ template }) => template.id !== 'chat' || tone !== 'very_casual');
}

export function offerExpired(shownAt: string | null | undefined, now = Date.now()): boolean {
  const since = shownAt ? Date.parse(shownAt) : NaN;
  return Number.isFinite(since) && now - since >= OFFER_MS;
}

export function offerTitle(groups: SuggestedGroup[]): string {
  const one = groups.length === 1 && groups[0].template.id !== 'notes';
  return `You dictate ${joinNames(groups.map(({ template }) => NOUNS[template.id]), groups.length)}. Write ${one ? 'it' : 'them'} differently?`;
}

export function addLabel(groups: SuggestedGroup[]): string {
  if (groups.length === 1) return `Add ${groups[0].template.name}`;
  return groups.length === 2 ? 'Add both' : `Add all ${groups.length}`;
}

export const groupNames = (groups: SuggestedGroup[]): string => joinNames(groups.map(({ template }) => template.name), groups.length);

export function startsIn(groups: SuggestedGroup[]): string {
  const labels = [...new Set(groups.flatMap(({ places }) => places.map(({ label }) => label)))];
  const where = labels.length > 3 ? 'one of those places' : labels.length === 3 ? `${labels[0]}, ${labels[1]}, or ${labels[2]}` : labels.join(' or ');
  return `${groups.length === 1 ? 'It starts' : 'They start'} with your next dictation in ${where}.`;
}

export const hasOwnGroups = (): boolean => contextsStore.contexts.some((context) => !context.is_everywhere);

/** Makes all of them or none. Null when a group of their own appeared meanwhile, such as through sync. */
export async function createSuggestedGroups(groups: SuggestedGroup[]): Promise<number[] | null> {
  await loadContexts(true);
  if (contextsStore.error) throw new Error(contextsStore.error);
  if (hasOwnGroups()) return null;
  const made: number[] = [];
  try {
    for (const { template, places } of groups) {
      const created = await invoke<Context>('create_context', {
        name: freeContextName(template.name, contextsStore.contexts.map((context) => context.name), 30),
        icon: template.icon,
        tone: template.tone,
        cleanupIntensity: template.cleanup,
        customInstructions: template.instructions,
        contextualFormattingOverride: null,
      });
      made.push(created.id);
      for (const place of places) {
        if (place.kind === 'app') await assignApp(created.id, { name: place.label, exe: place.exe });
        else await assignWebsite(created.id, place.domain);
      }
    }
  } catch (error) {
    await removeSuggestedGroups(made).catch(() => {});
    throw error;
  }
  await loadContexts(true);
  window.dispatchEvent(new Event('verenu:context-saved'));
  return made;
}

/** Takes each id out of `ids` once its group is gone, so a second try only does what is left. */
export async function removeSuggestedGroups(ids: number[]): Promise<void> {
  while (ids.length > 0) {
    await deleteContext(ids[ids.length - 1]);
    ids.pop();
  }
}
