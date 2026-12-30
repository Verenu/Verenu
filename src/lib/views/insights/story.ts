import { pctDelta, fmtNumber, parseLocalDay } from './helpers';
import { localDay } from '../../localTime.svelte';
import { timeSavedMs } from './analytics';
import type { InsightsDay, InsightsPayload } from './types';

export type InsightsTab = 'habits' | 'places' | 'words' | 'speed';
export type ChartUnit = 'day' | 'week' | 'month';
export type ChartMetric = 'words' | 'saved' | 'pace';

/** One bar of the main chart: a day, or a week or month once days get too thin to read. */
export interface ActivityBucket {
  day: string;
  /** Last day covered, equal to `day` for a daily bucket. */
  endDay: string;
  days: number;
  words: number;
  transcriptions: number;
  speaking_ms: number;
  /** GitHub activity, or null where nothing is known. */
  activity: number | null;
}

const DAILY_LIMIT = 120;
const WEEKLY_LIMIT = 730;

export function chartUnit(days: number): ChartUnit {
  if (days <= DAILY_LIMIT) return 'day';
  return days <= WEEKLY_LIMIT ? 'week' : 'month';
}

export function bucketDays(daily: InsightsDay[], unit: ChartUnit, activity: Array<number | null> = []): ActivityBucket[] {
  const buckets: ActivityBucket[] = [];
  let openKey = '';
  daily.forEach((entry, i) => {
    let key = entry.day;
    if (unit === 'month') key = entry.day.slice(0, 7);
    else if (unit === 'week') {
      const monday = parseLocalDay(entry.day);
      if (Number.isNaN(monday.getTime())) return;
      monday.setDate(monday.getDate() - ((monday.getDay() + 6) % 7));
      key = monday.toDateString();
    }
    const known = activity[i] ?? null;
    const last = buckets[buckets.length - 1];
    if (last && key === openKey) {
      last.endDay = entry.day;
      last.days += 1;
      last.words += entry.words;
      last.transcriptions += entry.transcriptions;
      last.speaking_ms += entry.speaking_ms;
      if (known !== null) last.activity = (last.activity ?? 0) + known;
      return;
    }
    openKey = key;
    buckets.push({
      day: entry.day, endDay: entry.day, days: 1, words: entry.words,
      transcriptions: entry.transcriptions, speaking_ms: entry.speaking_ms, activity: known,
    });
  });
  return buckets;
}

/** Words per minute, or null when nothing was measured. */
export function paceOf(words: number, speakingMs: number): number | null {
  if (!(words > 0) || !(speakingMs > 0)) return null;
  return words / (speakingMs / 60_000);
}

/** Words, minutes saved against typing, or words a minute. */
export function metricValue(bucket: ActivityBucket, metric: ChartMetric, typingWpm: number, kept = 1): number | null {
  if (metric === 'words') return Math.max(0, bucket.words);
  if (metric === 'saved') return timeSavedMs(bucket.words * kept, bucket.speaking_ms, typingWpm) / 60_000;
  return paceOf(bucket.words, bucket.speaking_ms);
}

/** Axis from a round floor to a round ceiling, for a series that never gets near zero. */
export function niceBand(values: number[]): { min: number; max: number } {
  const known = values.filter(Number.isFinite);
  if (known.length === 0) return { min: 0, max: 1 };
  const low = Math.min(...known);
  const high = Math.max(...known);
  const step = Math.max(10, 10 ** Math.floor(Math.log10(Math.max(1, high))) / 5);
  const min = Math.max(0, Math.floor((low - step / 2) / step) * step);
  const max = Math.ceil((high + step / 2) / step) * step;
  return { min, max: max > min ? max : min + step };
}

/** Which buckets get a date label, with at least `minGap` pixels between two labels. */
export function labelIndexes(count: number, width: number, minGap = 68): number[] {
  if (count <= 0) return [];
  const step = Math.max(1, Math.ceil(count / Math.max(1, Math.floor(width / minGap))));
  const indexes: number[] = [];
  for (let i = count - 1; i >= 0; i -= step) indexes.unshift(i);
  return indexes;
}

/** Bar with both ends rounded, like every other bar in Insights. */
export function barPath(x: number, y: number, width: number, height: number, radius = 4, round = false): string {
  if (!(height > 0) || !(width > 0)) return '';
  const r = Math.min(radius, width / 2, round ? height / 2 : height);
  const [right, bottom] = [x + width, y + height];
  const top = `V${y + r}Q${x} ${y} ${x + r} ${y}H${right - r}Q${right} ${y} ${right} ${y + r}`;
  if (!round) return `M${x} ${bottom}${top}V${bottom}Z`;
  return `M${x} ${bottom - r}${top}V${bottom - r}Q${right} ${bottom} ${right - r} ${bottom}H${x + r}Q${x} ${bottom} ${x} ${bottom - r}Z`;
}

/** The share of what was said that is in the finished text. Nobody would have typed the rest. */
export function keptShare(data: InsightsPayload): number {
  const { raw_words, clean_words } = data.cleanup;
  return raw_words > 0 && clean_words > 0 ? Math.min(1, clean_words / raw_words) : 1;
}

/** Time saved against typing the finished text. */
export function savedAgainstTyping(data: InsightsPayload, typingWpm: number): number {
  return timeSavedMs(data.totals.words_in_range * keptShare(data), data.totals.total_speaking_ms, typingWpm);
}

/** Duration in words: "45 minutes", "1.5 hours", "128 hours". */
export function fmtSpokenDuration(ms: number): string {
  const minutes = Math.round(Math.max(0, Number.isFinite(ms) ? ms : 0) / 60_000);
  if (minutes < 60) return `${minutes} ${minutes === 1 ? 'minute' : 'minutes'}`;
  const hours = minutes / 60;
  const value = hours < 10 ? Number(hours.toFixed(1)) : Math.round(hours);
  return `${value.toLocaleString()} ${value === 1 ? 'hour' : 'hours'}`;
}

/** A wait, as someone would say it: "0.4 s", "12 s", "2 min 6 s". */
export function fmtWait(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return '0 s';
  if (ms < 9_950) return `${(ms / 1000).toFixed(1)} s`;
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds} s`;
  const rest = seconds % 60;
  return `${Math.floor(seconds / 60).toLocaleString()} min${rest ? ` ${rest} s` : ''}`;
}

/** "12% more", "40 times", or null when there is nothing fair to compare. */
export function fmtChange(current: number, previous: number): { text: string; direction: 'up' | 'down' | 'same' } | null {
  const pct = pctDelta(current, previous);
  if (pct === null) return null;
  if (Math.abs(pct) < 0.5) return { text: 'Same', direction: 'same' };
  if (pct >= 1000) return { text: pct >= 100_000 ? 'Over 1,000×' : `${fmtNumber(1 + pct / 100)}×`, direction: 'up' };
  return { text: `${Math.max(1, Math.round(Math.abs(pct)))}%`, direction: pct > 0 ? 'up' : 'down' };
}

const MILESTONES = [100, 500, 1_000, 5_000, 10_000, 25_000, 50_000, 100_000, 250_000, 500_000, 1_000_000];

export interface Milestone {
  next: number;
  progress: number;
  /** Whole days until `next` at the pace of the last 30 days, or null when idle or far off. */
  daysAway: number | null;
}

export function nextMilestone(totalWords: number, recentDaily: InsightsDay[]): Milestone {
  const next = MILESTONES.find((mark) => mark > totalWords) ?? (Math.floor(totalWords / 500_000) + 1) * 500_000;
  const recent = recentDaily.slice(-30);
  const active = recent.findIndex((day) => day.words > 0);
  const span = active < 0 ? [] : recent.slice(active);
  // Two busy days are not a pace yet.
  const perDay = span.filter((day) => day.words > 0).length >= 3 ? span.reduce((sum, day) => sum + day.words, 0) / span.length : 0;
  const daysAway = perDay > 0 ? Math.ceil((next - totalWords) / perDay) : null;
  return {
    next,
    progress: Math.max(0, Math.min(1, totalWords / next)),
    daysAway: daysAway !== null && daysAway <= 730 ? daysAway : null,
  };
}

/** The date `days` from now, with the year once it is not this one. */
export function fmtFutureDay(days: number, from = parseLocalDay(localDay())): string {
  const date = new Date(from.getFullYear(), from.getMonth(), from.getDate() + days);
  return date.toLocaleDateString([], {
    month: 'long', day: 'numeric', ...(date.getFullYear() !== from.getFullYear() ? { year: 'numeric' as const } : {}),
  });
}

/** A long novel. Only used to give a word count a size. */
const NOVEL_WORDS = 80_000;

export function novelsOf(words: number): string | null {
  const novels = words / NOVEL_WORDS;
  if (novels < 0.1) return null;
  if (novels < 0.95) return `${Math.round(novels * 100)}% of a novel`;
  const value = novels < 10 ? Number(novels.toFixed(1)) : Math.round(novels);
  return `${value.toLocaleString()} ${value === 1 ? 'novel' : 'novels'}`;
}

/** Busiest hour, or null when words are spread too thin to call it a habit. */
export function peakHour(hourly: number[]): { hour: number; share: number } | null {
  const total = hourly.reduce((sum, n) => sum + (n > 0 ? n : 0), 0);
  if (!(total > 0)) return null;
  let hour = 0;
  hourly.forEach((n, i) => { if (n > hourly[hour] || !(hourly[hour] > 0)) hour = i; });
  return { hour, share: hourly[hour] / total };
}
