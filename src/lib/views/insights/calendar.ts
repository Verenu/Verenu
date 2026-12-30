import { localDay } from '../../localTime.svelte';
import { parseLocalDay } from './helpers';
import type { InsightsDay } from './types';

export interface CalendarDay {
  day: string;
  words: number;
  transcriptions: number;
  /** 0 is a quiet day, 1 to 4 are quarters of the active days, null is before the first dictation or ahead of today. */
  level: 0 | 1 | 2 | 3 | 4 | null;
}

export interface CalendarGrid {
  /** Sunday first, seven per week, oldest first. */
  days: CalendarDay[];
  weeks: number;
  months: Array<{ week: number; label: string }>;
}

function dayKey(date: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Quartile edges of the active days, so one huge day does not wash out every other one. */
export function levelEdges(words: number[]): [number, number, number] {
  const sorted = words.filter((n) => n > 0).sort((a, b) => a - b);
  if (sorted.length === 0) return [0, 0, 0];
  const at = (q: number) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * q))];
  return [at(0.25), at(0.5), at(0.75)];
}

export function buildCalendar(daily: InsightsDay[], weeks: number, historyStartedOn: string | null): CalendarGrid {
  const last = daily.length ? parseLocalDay(daily[daily.length - 1].day) : parseLocalDay(localDay());
  const lastKey = dayKey(last);
  const cursor = new Date(last.getFullYear(), last.getMonth(), last.getDate() + (6 - last.getDay()) - (weeks * 7 - 1), 12);
  const byDay = new Map(daily.map((entry) => [entry.day, entry]));
  const entries = Array.from({ length: weeks * 7 }, () => {
    const day = dayKey(cursor);
    cursor.setDate(cursor.getDate() + 1);
    return { day, found: byDay.get(day) };
  });
  const [low, middle, high] = levelEdges(entries.map(({ found }) => found?.words ?? 0));
  const days = entries.map(({ day, found }): CalendarDay => {
    const words = found?.words ?? 0;
    const known = found !== undefined && day <= lastKey && historyStartedOn !== null && day >= historyStartedOn;
    let level: CalendarDay['level'] = null;
    if (words > 0) level = words > high ? 4 : words > middle ? 3 : words > low ? 2 : 1;
    else if (known) level = 0;
    return { day, words, transcriptions: found?.transcriptions ?? 0, level };
  });

  const months: CalendarGrid['months'] = [];
  for (let week = 0; week < weeks; week++) {
    const month = days[week * 7].day.slice(0, 7);
    if (week > 0 && month === days[(week - 1) * 7].day.slice(0, 7)) continue;
    const previous = months[months.length - 1];
    // A label needs three columns, or it runs into the next one.
    if (previous && week - previous.week < 3) months.pop();
    if (week > weeks - 2) continue;
    months.push({ week, label: parseLocalDay(days[week * 7].day).toLocaleDateString([], { month: 'short' }) });
  }
  return { days, weeks, months };
}
