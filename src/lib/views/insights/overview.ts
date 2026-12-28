import { activeDayCount, costPerThousandWords, peakWeekday, weekdayStats, WEEKDAY_LONG } from './analytics';
import { fmtHour, fmtNumber, fmtUsd } from './helpers';
import { estimateCost, type PricingSnapshot } from './pricing';
import { fmtWait, peakHour, type InsightsTab } from './story';
import type { InsightsModelSpeed, InsightsPayload, InsightsPlace, InsightsProviderUsage } from './types';

/** One line on the overview: a name and its single most useful answer. */
export interface InsightsRow { tab: InsightsTab; label: string; value: string }

export const TAB_TITLES: Record<InsightsTab, string> = {
  habits: 'Your habits',
  places: 'Apps and sites',
  words: 'Your words',
  speed: 'Speed and cost',
};

export const isLocalModel = (row: { provider: string }) => row.provider === 'local' || row.provider === 'apple-intelligence';

/** A model on this device costs nothing, which is a known price. */
export const hasUnknownPrice = (rows: { provider: string; cost: number | null }[]) => rows.some((row) => row.cost === null && !isLocalModel(row));

/** Dollars from a dollar up, cents with two useful digits below that. */
export function money(n: number): string {
  if (n <= 0 || n >= 1) return fmtUsd(n);
  const cents = Number((n * 100).toPrecision(2));
  return cents < 0.01 ? 'Under 0.01¢' : `${cents}¢`;
}

type PricedUsage = InsightsProviderUsage & { cost: number | null };
export interface ModelRow { key: string; provider: string; model: string; task: string; median_ms: number | null; usage: PricedUsage | null }

/** One line per model and job, with its time and its cost. A model can have only one of the two. */
export function modelRows(speeds: InsightsModelSpeed[], costs: PricedUsage[]): ModelRow[] {
  const rows = new Map<string, ModelRow>();
  const row = ({ provider, model, task }: { provider: string; model: string; task: string }) => {
    const key = `${task}:${provider}:${model}`;
    const found = rows.get(key) ?? { key, provider, model, task, median_ms: null, usage: null };
    rows.set(key, found);
    return found;
  };
  for (const speed of speeds) row(speed).median_ms = speed.median_ms;
  for (const usage of costs) row(usage).usage = usage;
  return [...rows.values()];
}

export function overviewRows(
  data: InsightsPayload,
  pricing: PricingSnapshot | null,
  placeName: (name: string, kind: InsightsPlace['kind']) => string,
): InsightsRow[] {
  const rows: InsightsRow[] = [];
  const add = (tab: InsightsTab, value: string) => rows.push({ tab, label: TAB_TITLES[tab], value });

  // Under three days there is no habit to name yet.
  const active = activeDayCount(data.daily);
  const hour = active >= 3 ? peakHour(data.hourly) : null;
  const weekday = active >= 3 ? peakWeekday(weekdayStats(data.daily)) : null;
  const streak = data.streak.current_days;
  add('habits', [weekday && `${WEEKDAY_LONG[weekday.weekday]}s`, hour && `around ${fmtHour(hour.hour)}`].filter(Boolean).join(', ')
    || (streak > 1 ? `${fmtNumber(streak)} day streak` : ''));

  const top = data.places.top[0];
  add('places', top ? `Mostly ${placeName(top.name, top.kind)}` : '');

  add('words', data.vocabulary.suggestions.length > 0
    ? `${fmtNumber(data.vocabulary.suggestions.length)} ${data.vocabulary.suggestions.length === 1 ? 'word' : 'words'} to add`
    : data.fillers.removed > 0 ? `${fmtNumber(data.fillers.removed)} fillers removed` : '');

  const summary = estimateCost(data.providers, pricing);
  // "Free" is only true when every model has a known price of nothing.
  const free = summary.rows.length > 0 && !hasUnknownPrice(summary.rows);
  add('speed', [
    hasWaits(data) && fmtWait(data.speed.median_ms),
    summary.total > 0 ? `about ${money(summary.total)}` : free && 'free',
  ].filter(Boolean).join(', '));
  return rows;
}

/** Older logs count as dictations but do not say how long they took. */
export const hasWaits = (data: InsightsPayload) => data.speed.waits.some((count) => count > 0);

/** The figures about speed and cost worth a place on the overview. Only the ones that are known. */
export function overviewFacts(data: InsightsPayload, pricing: PricingSnapshot | null): { label: string; value: string }[] {
  const { measured, median_ms, fallbacks, insert_failures } = data.speed;
  const { total, rows } = estimateCost(data.providers, pricing);
  const free = rows.length > 0 && !hasUnknownPrice(rows);
  const perThousand = costPerThousandWords(total, data.totals.words_in_range);
  const ofAll = (count: number) => (count > 0 ? `${fmtNumber(count)} of ${fmtNumber(measured)}` : 'None');
  return [
    ...(hasWaits(data) ? [{ label: 'Usual wait', value: fmtWait(median_ms) }] : []),
    ...(total > 0 ? [{ label: 'Estimated cost', value: money(total) }] : free ? [{ label: 'Cost', value: 'Free' }] : []),
    ...(total > 0 && perThousand !== null ? [{ label: 'Per 1,000 words', value: money(perThousand) }] : []),
    ...(measured > 0 ? [{ label: 'Used a backup model', value: ofAll(fallbacks) }, { label: 'Could not insert the text', value: ofAll(insert_failures) }] : []),
  ];
}
