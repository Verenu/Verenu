import { listenForSyncCompletion } from '../../syncStore.svelte';
import { listen } from '../../tauri';
import type { PricingSnapshot } from './pricing';
import type { ChartMetric, InsightsTab } from './story';
import type { InsightsPayload, InsightsRange } from './types';

/**
 * What Insights remembers while the app runs. The page is unmounted when someone leaves it, so
 * the last results live here: coming back shows them at once and refreshes behind them.
 * Results hold words people dictated, so they stay in memory and are never written anywhere.
 */
export const insightsSession = $state({
  range: 30 as InsightsRange,
  contextId: null as number | null,
  /** The open detail screen, or null for the overview. */
  tab: null as InsightsTab | null,
  metric: 'words' as ChartMetric,
  /** Someone came for the streak: the page opens at that row and lights it once. */
  showStreak: false,
  /** A figure on Home led here. That button is gone, so the page takes the focus. */
  fromHome: false,
});

const MAX_ENTRIES = 6;
const results = new Map<string, InsightsPayload>();
let pricing: PricingSnapshot | null = null;

const keyOf = (range: InsightsRange, contextId: number | null) => `${range}:${contextId ?? 'all'}`;

/** Local calendar day, so a result from yesterday is never shown as today. */
function today(): string {
  return new Date().toDateString();
}
let day = today();

export function cachedInsights(range: InsightsRange, contextId: number | null): InsightsPayload | null {
  if (day !== today()) {
    results.clear();
    day = today();
  }
  return results.get(keyOf(range, contextId)) ?? null;
}

export function rememberInsights(range: InsightsRange, contextId: number | null, payload: InsightsPayload): void {
  if (day !== today()) {
    results.clear();
    day = today();
  }
  const key = keyOf(range, contextId);
  results.delete(key);
  results.set(key, payload);
  if (results.size > MAX_ENTRIES) results.delete(results.keys().next().value as string);
}

/** Goes up when history changed under the remembered results, so an open page knows to read again. */
export const historyChanges = $state({ count: 0, deletions: 0 });

/** Dictations arrived from another device. What is on screen is only out of date. */
export function refreshInsights(): void {
  results.clear();
  historyChanges.count += 1;
}

/** Deleted dictations must not stay in memory or on screen. */
export function forgetInsights(): void {
  refreshInsights();
  historyChanges.deletions += 1;
}

let watched = false;

/** History can be deleted or synced in while Insights is closed, so these stay on once it was opened. */
export function watchHistoryChanges(): void {
  if (watched) return;
  watched = true;
  Promise.all([listen('verenu:history-pruned', forgetInsights), listenForSyncCompletion(refreshInsights)])
    .catch(() => { watched = false; });
}

export const cachedPricing = () => pricing;
export const rememberPricing = (snapshot: PricingSnapshot | null) => { pricing = snapshot; };

export function resetInsightsSessionForTests(): void {
  results.clear();
  pricing = null;
  Object.assign(insightsSession, { range: 30, contextId: null, tab: null, metric: 'words', showStreak: false, fromHome: false });
}

const TYPING_KEY = 'verenu:typing-wpm';
export const TYPING_MIN = 20;
export const TYPING_MAX = 120;
export const TYPING_DEFAULT = 40;

function readTyping(): number {
  try {
    const saved = Number(localStorage.getItem(TYPING_KEY));
    return Number.isFinite(saved) && saved >= TYPING_MIN && saved <= TYPING_MAX ? Math.round(saved) : TYPING_DEFAULT;
  } catch {
    return TYPING_DEFAULT;
  }
}

/** The typing speed that "time saved" compares against. Kept per device: it is about the keyboard. */
export const typing = $state({ wpm: readTyping() });

export function setTypingWpm(wpm: number): void {
  typing.wpm = Math.max(TYPING_MIN, Math.min(TYPING_MAX, Math.round(wpm)));
  try {
    localStorage.setItem(TYPING_KEY, String(typing.wpm));
  } catch {
    // Private storage can be off. The choice still holds until the app closes.
  }
}
