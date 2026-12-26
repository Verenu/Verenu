import { describe, expect, it } from 'vitest';
import {
  barPath, bucketDays, chartUnit, fmtChange, fmtFutureDay, fmtSpokenDuration, fmtWait, labelIndexes, metricValue,
  nextMilestone, niceBand, novelsOf, paceOf, peakHour, pickFacts, savedAgainstTyping,
} from './story';
import { EMPTY_INSIGHTS, type InsightsDay, type InsightsPayload } from './types';

const entry = (day: string, words: number): InsightsDay => ({ day, words, transcriptions: words ? 1 : 0, speaking_ms: words * 400 });
/** `count` days ending on 2026-11-29, a Sunday. */
function series(count: number, words: (i: number) => number): InsightsDay[] {
  return Array.from({ length: count }, (_, i) => {
    const date = new Date(2026, 10, 29 - (count - 1 - i), 12);
    const pad = (n: number) => String(n).padStart(2, '0');
    return entry(`${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`, words(i));
  });
}

describe('main chart buckets', () => {
  it('moves from days to weeks to months as the range grows', () => {
    expect([7, 90, 120, 121, 730, 731].map(chartUnit)).toEqual(['day', 'day', 'day', 'week', 'week', 'month']);
  });

  it('groups by calendar week and month without losing a word', () => {
    const daily = series(200, (i) => i);
    const total = daily.reduce((sum, day) => sum + day.words, 0);
    for (const unit of ['day', 'week', 'month'] as const) {
      const buckets = bucketDays(daily, unit);
      expect(buckets.reduce((sum, bucket) => sum + bucket.words, 0)).toBe(total);
      expect(buckets.reduce((sum, bucket) => sum + bucket.days, 0)).toBe(200);
    }
    expect(bucketDays(daily, 'week').slice(-1)[0]).toMatchObject({ day: '2026-11-23', endDay: '2026-11-29', days: 7 });
    expect(bucketDays(daily, 'month').slice(-1)[0]).toMatchObject({ day: '2026-11-01', endDay: '2026-11-29' });
  });

  it('keeps unknown GitHub days apart from quiet ones', () => {
    const daily = series(14, () => 1);
    const activity = daily.map((_, i) => (i < 7 ? null : i === 8 ? 3 : 0));
    expect(bucketDays(daily, 'week', activity).map((bucket) => bucket.activity)).toEqual([null, 3]);
  });

  it('has no pace where nothing was measured', () => {
    const [bucket] = bucketDays([entry('2026-11-02', 0)], 'day');
    expect(metricValue(bucket, 'pace')).toBeNull();
    expect(metricValue(bucket, 'words')).toBe(0);
    expect(paceOf(300, 120_000)).toBe(150);
  });

  it('fits a band around pace values', () => {
    const band = niceBand([128, 164]);
    expect(band.min).toBeLessThan(128);
    expect(band.max).toBeGreaterThan(164);
    expect(niceBand([])).toEqual({ min: 0, max: 1 });
    expect(niceBand([5]).min).toBe(0);
  });

  it('always labels the last bar and never crowds the axis', () => {
    expect(labelIndexes(0, 500)).toEqual([]);
    expect(labelIndexes(30, 700).slice(-1)[0]).toBe(29);
    expect(labelIndexes(30, 20)).toEqual([29]);
    expect(labelIndexes(90, 700).length).toBeLessThanOrEqual(10);
  });

  it('draws nothing for an empty bar', () => {
    expect(barPath(0, 0, 10, 0)).toBe('');
    expect(barPath(0, 90, 10, 10)).toMatch(/^M0 100V94Q/);
  });
});

describe('words for numbers', () => {
  it('counts only the words that were kept as typing saved', () => {
    const data: InsightsPayload = {
      ...EMPTY_INSIGHTS,
      totals: { ...EMPTY_INSIGHTS.totals, words_in_range: 1_000, total_speaking_ms: 5 * 60_000 },
      cleanup: { ...EMPTY_INSIGHTS.cleanup, raw_words: 500, clean_words: 400 },
    };
    expect(savedAgainstTyping(data, 40)).toBe(15 * 60_000);
    // A fast typist saves nothing, and never "loses" time.
    expect(savedAgainstTyping(data, 400)).toBe(0);
  });

  it('formats spans, waits, and sizes', () => {
    expect([60_000, 45 * 60_000, 90 * 60_000, 3_600_000 * 128].map(fmtSpokenDuration)).toEqual(['1 minute', '45 minutes', '1.5 hours', '128 hours']);
    expect([0, 420, 12_300, 126_000, 120_000].map(fmtWait)).toEqual(['0 s', '0.4 s', '12 s', '2 min 6 s', '2 min']);
    expect([100, 40_000, 80_000, 500_000].map(novelsOf)).toEqual([null, '50% of a novel', '1 novel', '6.3 novels']);
    expect(fmtFutureDay(5, new Date(2026, 11, 30))).toMatch(/2027/);
  });

  it('turns large growth into a factor and caps the absurd', () => {
    expect(fmtChange(110, 100)).toEqual({ text: '10%', direction: 'up' });
    expect(fmtChange(50, 100)).toEqual({ text: '50%', direction: 'down' });
    expect(fmtChange(100, 100)?.direction).toBe('same');
    expect(fmtChange(4_000, 100)?.text).toBe('40×');
    expect(fmtChange(1e9, 3)?.text).toBe('Over 1,000×');
    expect(fmtChange(10, 0)).toBeNull();
  });

  it('finds the busiest hour, or none', () => {
    expect(peakHour(new Array(24).fill(0))).toBeNull();
    const hourly = new Array(24).fill(0);
    hourly[9] = 10;
    hourly[21] = 30;
    expect(peakHour(hourly)).toEqual({ hour: 21, share: 0.75 });
  });
});

describe('nextMilestone', () => {
  it('estimates a date only from a real pace', () => {
    expect(nextMilestone(900, series(30, () => 10))).toMatchObject({ previous: 500, next: 1_000, progress: 0.8, daysAway: 10 });
    expect(nextMilestone(12, series(30, (i) => (i === 29 ? 12 : 0))).daysAway).toBeNull();
    expect(nextMilestone(0, []).daysAway).toBeNull();
  });

  it('keeps going past the last fixed mark', () => {
    expect(nextMilestone(1_200_000, [])).toMatchObject({ previous: 1_000_000, next: 1_500_000 });
  });
});

describe('pickFacts', () => {
  const labels = { placeName: (name: string) => name, before: 'the 30 days before' };

  it('says nothing after a single dictation', () => {
    const daily = series(30, (i) => (i === 29 ? 12 : 0));
    const data: InsightsPayload = {
      ...EMPTY_INSIGHTS, daily, streak_daily: daily,
      totals: { ...EMPTY_INSIGHTS.totals, total_words: 12, words_in_range: 12 },
      records: { best_day: { day: '2026-11-29', words: 12, duration_ms: 1 }, longest: null, fastest: null },
      speed: { ...EMPTY_INSIGHTS.speed, measured: 1, median_ms: 900 },
    };
    expect(pickFacts(data, labels)).toEqual([]);
  });

  it('shows at most three, one per section, and only fair comparisons', () => {
    const daily = series(30, (i) => 100 + i);
    const place = { name: 'code', kind: 'app' as const, words: 900, transcriptions: 9, speaking_ms: 1, prev_words: 300 };
    const data: InsightsPayload = {
      ...EMPTY_INSIGHTS, daily, streak_daily: daily,
      totals: { ...EMPTY_INSIGHTS.totals, total_words: 3_435, words_in_range: 3_435 },
      records: { best_day: { day: '2026-11-29', words: 129, duration_ms: 1 }, longest: null, fastest: null },
      places: { top: [place], count: 1, dictations: 30, prev_comparable: true },
      vocabulary: { ...EMPTY_INSIGHTS.vocabulary, suggestions: [{ context_id: 1, wrong: 'cube control', correct: 'kubectl', seen: 4 }] },
      speed: { ...EMPTY_INSIGHTS.speed, measured: 30, median_ms: 900 },
    };
    const facts = pickFacts(data, labels);
    expect(facts.map((fact) => fact.tab)).toEqual(['habits', 'places', 'words']);
    const unfair = pickFacts({ ...data, places: { ...data.places, prev_comparable: false } }, labels);
    expect(unfair.some((fact) => fact.tab === 'places')).toBe(false);
    expect(pickFacts(data, { ...labels, before: null }).some((fact) => fact.tab === 'places')).toBe(false);
  });
});
