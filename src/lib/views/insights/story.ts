import { pctDelta, fmtDay, fmtNumber, parseLocalDay } from './helpers';
import { peakWeekday, timeSavedMs, weekdayStats, WEEKDAY_LONG } from './analytics';
import type { InsightsDay, InsightsPayload } from './types';

export type InsightsTab = 'habits' | 'places' | 'words' | 'speed' | 'cost';
export type ChartUnit = 'day' | 'week' | 'month';
export type ChartMetric = 'words' | 'time' | 'pace';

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

export function metricValue(bucket: ActivityBucket, metric: ChartMetric): number | null {
  if (metric === 'words') return Math.max(0, bucket.words);
  if (metric === 'time') return Math.max(0, bucket.speaking_ms) / 60_000;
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

/** Bar with a rounded data end and a square baseline. */
export function barPath(x: number, y: number, width: number, height: number, radius = 4): string {
  if (!(height > 0) || !(width > 0)) return '';
  const r = Math.min(radius, width / 2, height);
  return `M${x} ${y + height}V${y + r}Q${x} ${y} ${x + r} ${y}H${x + width - r}Q${x + width} ${y} ${x + width} ${y + r}V${y + height}Z`;
}

/**
 * Time saved against typing the finished text. Clean-up shortens what was said, and nobody
 * would have typed the part it removed, so only the words that were kept count.
 */
export function savedAgainstTyping(data: InsightsPayload, typingWpm: number): number {
  const { raw_words, clean_words } = data.cleanup;
  const kept = raw_words > 0 && clean_words > 0 ? Math.min(1, clean_words / raw_words) : 1;
  return timeSavedMs(data.totals.words_in_range * kept, data.totals.total_speaking_ms, typingWpm);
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
  previous: number;
  next: number;
  progress: number;
  /** Whole days until `next` at the pace of the last 30 days, or null when idle or far off. */
  daysAway: number | null;
}

export function nextMilestone(totalWords: number, recentDaily: InsightsDay[]): Milestone {
  let next = MILESTONES.find((mark) => mark > totalWords);
  let previous = [...MILESTONES].reverse().find((mark) => mark <= totalWords) ?? 0;
  if (next === undefined) {
    previous = Math.floor(totalWords / 500_000) * 500_000;
    next = previous + 500_000;
  }
  const recent = recentDaily.slice(-30);
  const active = recent.findIndex((day) => day.words > 0);
  const span = active < 0 ? [] : recent.slice(active);
  // Two busy days are not a pace yet.
  const perDay = span.filter((day) => day.words > 0).length >= 3 ? span.reduce((sum, day) => sum + day.words, 0) / span.length : 0;
  const daysAway = perDay > 0 ? Math.ceil((next - totalWords) / perDay) : null;
  return {
    previous,
    next,
    progress: Math.max(0, Math.min(1, (totalWords - previous) / (next - previous))),
    daysAway: daysAway !== null && daysAway <= 730 ? daysAway : null,
  };
}

/** The date `days` from now, with the year once it is not this one. */
export function fmtFutureDay(days: number, from = new Date()): string {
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

export interface Fact {
  id: string;
  icon: 'trophy' | 'target' | 'trend' | 'sparkle' | 'calendar' | 'zap' | 'book' | 'quote';
  title: string;
  text: string;
  tab: InsightsTab;
}

interface FactLabels {
  placeName: (name: string, kind: 'app' | 'site') => string;
  /** "the 30 days before". Null for all time, where there is nothing before. */
  before: string | null;
}

/**
 * A few things worth noticing, best first, at most one per tab. Each has to clear a bar that
 * keeps it from being noise: a comparison needs a fair past, a habit needs enough days.
 */
export function pickFacts(data: InsightsPayload, labels: FactLabels, limit = 3): Fact[] {
  const facts: Fact[] = [];
  const { totals, records, places, fillers, vocabulary, speed } = data;
  const activeDays = data.daily.filter((day) => day.words > 0).length;

  const best = records.best_day;
  if (best && activeDays >= 5 && data.daily.length <= 90 && data.daily.some((day) => day.day === best.day)) {
    facts.push({ id: 'best-day', icon: 'trophy', tab: 'habits', title: 'Your biggest day yet', text: `${fmtNumber(best.words)} words on ${fmtDay(best.day)}.` });
  }

  if (data.context_id === null && totals.total_words > 0) {
    const milestone = nextMilestone(totals.total_words, data.streak_daily);
    const lastWeek = data.streak_daily.slice(-7).reduce((sum, day) => sum + day.words, 0);
    if (milestone.previous >= 1_000 && totals.total_words - milestone.previous < lastWeek) {
      facts.push({
        id: 'passed', icon: 'trophy', tab: 'habits',
        title: `You passed ${fmtNumber(milestone.previous)} words`,
        text: `The next mark is ${fmtNumber(milestone.next)}.`,
      });
    } else if (milestone.daysAway !== null && milestone.daysAway <= 60) {
      facts.push({
        id: 'milestone', icon: 'target', tab: 'habits',
        title: `${fmtNumber(milestone.next)} words is close`,
        text: `Around ${fmtFutureDay(milestone.daysAway)} at this pace.`,
      });
    }
  }

  if (labels.before && places.prev_comparable && totals.words_in_range > 0) {
    const mover = places.top
      .filter((place) => place.prev_words >= 100 && place.words >= totals.words_in_range * 0.05)
      .map((place) => ({ place, pct: pctDelta(place.words, place.prev_words) ?? 0 }))
      .filter(({ pct }) => pct >= 20)
      .sort((a, b) => b.pct - a.pct)[0];
    if (mover) {
      facts.push({
        id: 'mover', icon: 'trend', tab: 'places',
        title: `More in ${labels.placeName(mover.place.name, mover.place.kind)}`,
        text: `Up ${fmtChange(mover.place.words, mover.place.prev_words)?.text} on ${labels.before}.`,
      });
    }
  }

  if (vocabulary.suggestions.length > 0) {
    const first = vocabulary.suggestions[0];
    facts.push({
      id: 'suggestion', icon: 'book', tab: 'words',
      title: `Teach it "${first.correct}"`,
      text: `You corrected this ${fmtNumber(first.seen)} times.`,
    });
  } else if (fillers.removed >= 10) {
    facts.push({
      id: 'fillers', icon: 'sparkle', tab: 'words',
      title: `${fmtNumber(fillers.removed)} filler words gone`,
      text: fillers.top[0] ? `Mostly "${fillers.top[0].word}".` : 'Removed by clean-up.',
    });
  }

  if (activeDays >= 5) {
    const stats = weekdayStats(data.daily);
    const top = peakWeekday(stats);
    const mean = stats.reduce((sum, slot) => sum + slot.average, 0) / 7;
    if (top && data.daily.length >= 14 && top.average >= mean * 1.25) {
      facts.push({
        id: 'weekday', icon: 'calendar', tab: 'habits',
        title: `Most words on ${WEEKDAY_LONG[top.weekday]}s`,
        text: `${fmtNumber(top.average)} on average.`,
      });
    }
  }

  if (speed.measured >= 20) {
    facts.push({
      id: 'speed', icon: 'zap', tab: 'speed',
      title: `${fmtWait(speed.median_ms)} to your text`,
      text: 'Half of your dictations arrive faster.',
    });
  }

  const seen = new Set<InsightsTab>();
  return facts.filter((fact) => !seen.has(fact.tab) && seen.add(fact.tab)).slice(0, limit);
}
