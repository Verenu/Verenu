import { activeDayCount, peakWeekday, weekdayStats, WEEKDAY_LONG } from './analytics';
import { fmtHour, fmtNumber, fmtUsd } from './helpers';
import { estimateCost, type PricingSnapshot } from './pricing';
import { fmtWait, peakHour, type InsightsTab } from './story';
import type { InsightsPayload, InsightsPlace, InsightsProviderUsage } from './types';

/** One line on the overview: a name and its single most useful answer. */
export interface InsightsRow { tab: InsightsTab; label: string; value: string }

export const TAB_TITLES: Record<InsightsTab, string> = {
  habits: 'When you talk',
  places: 'Apps and sites',
  words: 'Your words',
  records: 'Records',
  speed: 'Speed',
  cost: 'Cost',
};

export const isLocalModel = (row: Pick<InsightsProviderUsage, 'provider'>) => row.provider === 'local' || row.provider === 'apple-intelligence';

/** Dollars from a dollar up, cents with two useful digits below that. */
export function money(n: number): string {
  if (n <= 0 || n >= 1) return fmtUsd(n);
  const cents = Number((n * 100).toPrecision(2));
  return cents < 0.01 ? 'Under 0.01¢' : `${cents}¢`;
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
  add('habits', [weekday && `${WEEKDAY_LONG[weekday.weekday]}s`, hour && `around ${fmtHour(hour.hour)}`].filter(Boolean).join(', '));

  const top = data.places.top[0];
  add('places', top ? `Mostly ${placeName(top.name, top.kind)}` : '');

  add('words', data.vocabulary.suggestions.length > 0
    ? `${fmtNumber(data.vocabulary.suggestions.length)} ${data.vocabulary.suggestions.length === 1 ? 'word' : 'words'} to add`
    : data.fillers.removed > 0 ? `${fmtNumber(data.fillers.removed)} fillers removed` : '');

  const streak = data.streak.current_days;
  add('records', streak > 1 ? `${fmtNumber(streak)} day streak` : data.records.best_day ? `${fmtNumber(data.records.best_day.words)} words in a day` : '');

  add('speed', data.speed.measured > 0 ? `Text in ${fmtWait(data.speed.median_ms)}` : '');

  const summary = estimateCost(data.providers, pricing);
  const priced = summary.rows.some((row) => row.cost !== null || isLocalModel(row));
  add('cost', priced ? (summary.total > 0 ? `About ${money(summary.total)}` : 'Free') : '');
  return rows;
}
