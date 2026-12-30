import { DEFAULT_SEND_PHRASE } from './sendPhrase';
import { appBadges } from './appBadges.svelte';
import { invoke } from './tauri';
import { classifyIpcError } from './errors';
import type { Context, ContextSubApp, ContextTarget, ContextWebsiteTarget, PageId } from './stores';
import type { SubAppCapture } from './subApps';
import type { InstalledApp } from './appMappings';
import { cleanAppName, normalizeExe } from './appMappings';
import type { StyleDefaults } from './contextStyle';
import { saveSetting, SETTINGS_SAVE_ERROR_EVENT, type CleanupIntensity, type ToneId } from './settings';

export const EVERYWHERE_ID = 1;

export const contextsStore = $state({
  contexts: [] as Context[],
  targets: [] as ContextTarget[],
  websites: [] as ContextWebsiteTarget[],
  subApps: [] as ContextSubApp[],
  subAppSheet: null as null | { mode: 'capture'; capture: SubAppCapture },
  selectedId: EVERYWHERE_ID,
  selectDir: 1 as 1 | -1,
  loaded: false,
  error: '',
  modalRequest: null as null | { mode: 'create'; from?: PageId } | { mode: 'edit'; id: number },
  /** The Style page's app-wide defaults, which Everywhere uses. */
  defaults: { cleanup: 'medium', tone: 'casual', formatting: true } as StyleDefaults,
  sendPhrase: DEFAULT_SEND_PHRASE,
  installedApps: [] as InstalledApp[],
  installedAppsLoaded: false,
});

export function orderedContexts(list: Context[]): Context[] {
  const pinned = list
    .filter((context) => context.pinned_at)
    .sort((a, b) => (b.pinned_at ?? '').localeCompare(a.pinned_at ?? '') || b.id - a.id);
  const rest = list.filter((context) => !context.pinned_at);
  return [...pinned, ...rest];
}

export function selectContext(id: number): void {
  if (id === contextsStore.selectedId) return;
  const order = orderedContexts(contextsStore.contexts);
  const from = order.findIndex((context) => context.id === contextsStore.selectedId);
  const to = order.findIndex((context) => context.id === id);
  contextsStore.selectDir = from === -1 || to === -1 || to >= from ? 1 : -1;
  contextsStore.selectedId = id;
}

export function isPinned(context: Context): boolean {
  return Boolean(context.pinned_at);
}

export function selectedContext(): Context | null {
  return (
    contextsStore.contexts.find((context) => context.id === contextsStore.selectedId) ??
    contextsStore.contexts[0] ??
    null
  );
}

let inFlight: Promise<void> | null = null;

export function loadContexts(force = false): Promise<void> {
  if (inFlight) return force ? inFlight.then(() => loadContexts(true)) : inFlight;
  if (contextsStore.loaded && !force) return Promise.resolve();
  inFlight = (async () => {
    try {
      const [contexts, targets, websites, subApps] = await Promise.all([
        invoke<Context[]>('get_contexts'),
        invoke<ContextTarget[]>('get_context_targets', { contextId: null }),
        invoke<ContextWebsiteTarget[]>('get_context_websites', { contextId: null }),
        invoke<ContextSubApp[]>('get_sub_apps'),
      ]);
      contextsStore.contexts = contexts ?? [];
      contextsStore.targets = targets ?? [];
      contextsStore.websites = websites ?? [];
      contextsStore.subApps = subApps ?? [];
      contextsStore.error = '';
      contextsStore.loaded = true;
      if (!contextsStore.contexts.some((context) => context.id === contextsStore.selectedId)) {
        contextsStore.selectedId =
          contextsStore.contexts.find((context) => context.is_everywhere)?.id ??
          contextsStore.contexts[0]?.id ??
          EVERYWHERE_ID;
      }
    } catch (error) {
      contextsStore.error = classifyIpcError(error).message;
    } finally {
      inFlight = null;
    }
  })();
  return inFlight;
}

export async function loadStyleDefaults(): Promise<void> {
  const [cleanup, tone, formatting, send, phrase] = await Promise.all([
    invoke<string | null>('get_setting', { key: 'cleanup_intensity' }),
    invoke<string | null>('get_setting', { key: 'default_tone' }),
    invoke<boolean | null>('get_setting', { key: 'contextual_formatting_enabled' }),
    invoke<boolean | null>('get_setting', { key: 'send_phrase_enabled' }),
    invoke<string | null>('get_setting', { key: 'send_phrase' }),
  ]);
  contextsStore.defaults = { cleanup: cleanup ?? 'medium', tone: tone ?? 'casual', formatting: formatting ?? true, send: send ?? false };
  contextsStore.sendPhrase = phrase ?? DEFAULT_SEND_PHRASE;
}

/** Names an app gave itself stay as they are, such as GIMP. Only bare file names are tidied up. */
function displayName(name: string): string {
  const trimmed = name.trim();
  return /\.exe$/i.test(trimmed) || !/\p{Lu}/u.test(trimmed) || /_/.test(trimmed) ? cleanAppName(trimmed) : trimmed;
}

export async function loadInstalledApps(): Promise<void> {
  const apps = await invoke<InstalledApp[]>('get_installed_apps');
  contextsStore.installedApps = (apps ?? []).map((app) => ({
    name: displayName(app.name || app.exe),
    exe: normalizeExe(app.exe),
    developer: app.developer ?? null,
  }));
  contextsStore.installedAppsLoaded = true;
}

export function appLabel(executable: string, savedName?: string | null): string {
  if (executable.startsWith('?::')) return displayName(savedName || executable.slice(3));
  const exe = normalizeExe(executable);
  const installed = contextsStore.installedApps.find((app) => normalizeExe(app.exe) === exe);
  return displayName(installed?.name || savedName || appBadges.names[exe] || executable);
}

/** Saves run one at a time, so a quick second change starts from the result of the first. */
let saving: Promise<unknown> = Promise.resolve();

export type ContextPatch = Partial<Pick<Context,
  'name' | 'icon' | 'color' | 'tone' | 'cleanup_intensity' | 'custom_instructions' | 'contextual_formatting_override' | 'send_phrase_override' | 'paste_in_chunks' | 't3_skill_mentions_disabled'>>;

export function saveContextChanges(id: number, patch: ContextPatch): Promise<void> {
  const run = async () => {
    const original = contextsStore.contexts.find((context) => context.id === id);
    if (!original) throw new Error('This context group no longer exists.');
    try {
      const updated = await invoke<Context>('save_context_if_unchanged', { original: { ...original }, updated: { ...original, ...patch } });
      contextsStore.contexts = contextsStore.contexts.map((context) => (context.id === id ? updated : context));
      window.dispatchEvent(new Event('verenu:context-saved'));
    } catch (error) {
      await loadContexts(true);
      throw error;
    }
  };
  const next = saving.then(run, run);
  saving = next.catch(() => {});
  return next;
}

/** Lets the Style page's setting win again. A failure shows the same message as a setting that did not save. */
async function clearEverywhere(id: number, patch: ContextPatch): Promise<void> {
  try {
    await saveContextChanges(id, patch);
  } catch (error) {
    window.dispatchEvent(new CustomEvent(SETTINGS_SAVE_ERROR_EVENT, { detail: `Could not save this setting. ${classifyIpcError(error).message}` }));
    throw error;
  }
}

/**
 * Everywhere and the Style page are the same thing, so both write the app-wide default. A value an
 * older version saved on Everywhere itself would keep winning over it, so that is cleared as well.
 */
export async function saveEverywhereStyle(change: { cleanup: string } | { tone: string } | { formatting: boolean } | { send: boolean }): Promise<void> {
  const everywhere = contextsStore.contexts.find((context) => context.is_everywhere);
  const apply = () => { contextsStore.defaults = { ...contextsStore.defaults, ...change }; };
  if ('cleanup' in change) {
    await saveSetting('cleanup_intensity', change.cleanup as CleanupIntensity);
    apply();
    if (everywhere?.cleanup_intensity) await clearEverywhere(everywhere.id, { cleanup_intensity: null });
  } else if ('tone' in change) {
    await saveSetting('default_tone', change.tone as ToneId);
    apply();
    if (everywhere?.tone) await clearEverywhere(everywhere.id, { tone: null });
  } else if ('send' in change) {
    await saveSetting('send_phrase_enabled', change.send);
    apply();
    if (typeof everywhere?.send_phrase_override === 'boolean') await clearEverywhere(everywhere.id, { send_phrase_override: null });
  } else {
    await saveSetting('contextual_formatting_enabled', change.formatting);
    apply();
    if (everywhere && (everywhere.contextual_formatting_override !== null || everywhere.contextual_formatting_disabled)) {
      await clearEverywhere(everywhere.id, { contextual_formatting_override: null });
    }
  }
}

/** Each assign returns the group it was taken from, or null. Something can only belong to one group. */
export async function assignApp(contextId: number, app: InstalledApp): Promise<number | null> {
  const exe = normalizeExe(app.exe);
  const from = contextsStore.targets.find((target) => normalizeExe(target.executable) === exe)?.context_id ?? null;
  const target = await invoke<ContextTarget>('assign_context_target', { contextId, executable: app.exe, appName: app.name, developer: app.developer ?? null });
  contextsStore.targets = [...contextsStore.targets.filter((item) => normalizeExe(item.executable) !== exe), target];
  return from === contextId ? null : from;
}

export async function removeApp(target: ContextTarget): Promise<void> {
  await invoke('remove_context_target', { contextId: target.context_id, executable: target.executable });
  contextsStore.targets = contextsStore.targets.filter((item) => item.id !== target.id);
}

export async function assignWebsite(contextId: number, domain: string): Promise<number | null> {
  const from = contextsStore.websites.find((site) => site.domain === domain)?.context_id ?? null;
  const site = await invoke<ContextWebsiteTarget>('assign_context_website', { contextId, domain });
  contextsStore.websites = [...contextsStore.websites.filter((item) => item.domain !== domain), site];
  return from === contextId ? null : from;
}

export async function removeWebsite(site: ContextWebsiteTarget): Promise<void> {
  await invoke('remove_context_website', { contextId: site.context_id, domain: site.domain });
  contextsStore.websites = contextsStore.websites.filter((item) => item.id !== site.id);
}

export async function assignSubApp(subApp: ContextSubApp, contextId: number | null): Promise<number | null> {
  const updated = await invoke<ContextSubApp>('assign_sub_app', { id: subApp.id, contextId });
  contextsStore.subApps = contextsStore.subApps.map((item) => (item.id === updated.id ? updated : item));
  return subApp.context_id === contextId ? null : subApp.context_id;
}

export async function deleteContext(id: number): Promise<void> {
  await invoke('delete_context', { contextId: id });
  contextsStore.contexts = contextsStore.contexts.filter((context) => context.id !== id);
  contextsStore.targets = contextsStore.targets.filter((item) => item.context_id !== id);
  contextsStore.websites = contextsStore.websites.filter((item) => item.context_id !== id);
  contextsStore.subApps = contextsStore.subApps.map((item) => (item.context_id === id ? { ...item, context_id: null } : item));
  if (contextsStore.selectedId === id) contextsStore.selectedId = EVERYWHERE_ID;
  window.dispatchEvent(new Event('verenu:context-saved'));
}
