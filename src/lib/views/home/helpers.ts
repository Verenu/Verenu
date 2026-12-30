import type { UpdateInfo } from '../../stores';
import { updateActionLabel } from '../../updateActions';
import { formatLocal, fromWallClock, localDay } from '../../localTime.svelte';
import { normalizeExe, type InstalledApp } from '../../appMappings';
import { appBadges } from '../../appBadges.svelte';

export interface Entry {
  id: number;
  clean_text: string;
  words: number;
  created_at: string;
  app_name?: string | null;
  website_domain?: string | null;
  duration_ms?: number | null;
}
export interface Stats { total_words: number; words_today?: number; avg_wpm: number; day_streak: number; }

/** `label` is the day an item belongs to, so the sticky heading can name the day in view. */
export type RenderItem =
  | { type: 'header'; key: string; label: string }
  | { type: 'row'; key: string; label: string; entry: Entry };

export const HISTORY_PAGE_SIZE = 100;

/** What an app is called here, or on the device it was used on. */
export function knownAppName(value: string, installedApps: InstalledApp[] = []): string | null {
  const identity = normalizeExe(value);
  const installed = installedApps.find((app) => normalizeExe(app.exe) === identity);
  if (installed?.name.trim()) return installed.name.trim();

  if (/^[a-z0-9_-]+(?:\.[a-z0-9_-]+){2,}$/i.test(identity)) {
    const shortIdentity = identity.slice(identity.lastIndexOf('.') + 1);
    const matches = installedApps.filter((app) => normalizeExe(app.exe) === shortIdentity);
    if (matches.length === 1 && matches[0].name.trim()) return matches[0].name.trim();
  }
  return appBadges.names[identity] ?? null;
}

export function formatAppLabel(value: string, installedApps: InstalledApp[] = []): string {
  return knownAppName(value, installedApps) ?? value
    .replace(/\.exe$/i, '')
    .replace(/[-_]+/g, ' ')
    .replace(/\b\w/g, (letter) => letter.toUpperCase());
}

function parseTimestamp(value: string): Date {
  if (value.includes('T')) {
    return new Date(value.endsWith('Z') ? value : `${value}Z`);
  }
  return new Date(value.replace(' ', 'T') + 'Z');
}

export function localDayKey(iso: string): string {
  const d = parseTimestamp(iso);
  return Number.isNaN(d.getTime()) ? iso.slice(0, 10) : localDay(d);
}

export function fmtTime(iso: string) {
  try {
    return formatLocal(parseTimestamp(iso), { hour: 'numeric', minute: '2-digit' });
  } catch { return iso; }
}

export function fmtDate(iso: string) {
  try {
    const d = parseTimestamp(iso);
    const daysAgo = Math.round((Date.parse(localDay()) - Date.parse(localDay(d))) / 86_400_000);
    if (daysAgo === 0) return 'Today';
    if (daysAgo === 1) return 'Yesterday';
    return formatLocal(d, { weekday: 'short', month: 'short', day: 'numeric' });
  } catch { return iso.slice(0, 10); }
}

export function installActionLabel(update: UpdateInfo): string {
  return updateActionLabel(update);
}

/** Where an item belongs in the whole history, newest first. A heading comes before anything that can be said on its day. */
export function itemOrder(item: RenderItem): [time: number, id: number] {
  if (item.type === 'row') return [parseTimestamp(item.entry.created_at).getTime() || 0, item.entry.id];
  const [, year, month, day] = item.key.split('-').map(Number);
  return [(fromWallClock(Date.UTC(year, month - 1, day + 1)) || 0) - 0.5, 0];
}

/** Rows with a heading before each new day. The first day has none, because the sticky heading shows it. */
export function historyItems(entries: readonly Entry[]): RenderItem[] {
  const items: RenderItem[] = [];
  let day = '';
  let label = '';
  for (const entry of entries) {
    const key = localDayKey(entry.created_at);
    if (key !== day) {
      day = key;
      label = fmtDate(entry.created_at);
      if (items.length > 0) items.push({ type: 'header', key: `day-${key}-${entry.id}`, label });
    }
    items.push({ type: 'row', key: `row-${entry.id}`, label, entry });
  }
  return items;
}
