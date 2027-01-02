import { listenForSyncCompletion } from '../../syncStore.svelte';
import { localDay } from '../../localTime.svelte';
import { listen } from '../../tauri';
import type { PricingSnapshot } from './pricing';
import type { ChartMetric, InsightsTab } from './story';
import type { InsightsPayload, InsightsRange } from './types';

export const insightsSession = $state({
  range: 30 as InsightsRange,
  contextId: null as number | null,
  tab: null as InsightsTab | null,
  metric: 'words' as ChartMetric,
  showStreak: false,
  fromHome: false,
});

const MAX_ENTRIES = 6;
const results = new Map<string, InsightsPayload>();
let pricing: PricingSnapshot | null = null;

const keyOf = (range: InsightsRange, contextId: number | null) => `${range}:${contextId ?? 'all'}`;

let day = '';

export function cachedInsights(range: InsightsRange, contextId: number | null): InsightsPayload | null {
  if (day !== localDay()) {
    results.clear();
    day = localDay();
  }
  return results.get(keyOf(range, contextId)) ?? null;
}

export function rememberInsights(range: InsightsRange, contextId: number | null, payload: InsightsPayload): void {
  if (day !== localDay()) {
    results.clear();
    day = localDay();
  }
  const key = keyOf(range, contextId);
  results.delete(key);
  results.set(key, payload);
  if (results.size > MAX_ENTRIES) results.delete(results.keys().next().value as string);
}

export const historyChanges = $state({ count: 0, deletions: 0 });

export function refreshInsights(): void {
  results.clear();
  historyChanges.count += 1;
}

export function forgetInsights(): void {
  refreshInsights();
  historyChanges.deletions += 1;
}

let watched = false;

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

export const typing = $state({ wpm: readTyping() });

export function setTypingWpm(wpm: number): void {
  typing.wpm = Math.max(TYPING_MIN, Math.min(TYPING_MAX, Math.round(wpm)));
  try {
    localStorage.setItem(TYPING_KEY, String(typing.wpm));
  } catch {
  }
}
