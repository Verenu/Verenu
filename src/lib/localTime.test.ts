import { afterEach, describe, expect, it } from 'vitest';
import { formatLocal, fromWallClock, localDay, setLocalOffsets, type OffsetStep } from './localTime.svelte';
import { fmtTime, historyItems, itemOrder, localDayKey, type Entry } from './views/home/helpers';

/** Vancouver by the current rules: one last change in March 2026, then UTC-7 all year. */
const VANCOUVER: OffsetStep[] = [
  [Date.UTC(2025, 2, 9, 10), -7 * 3600],
  [Date.UTC(2025, 10, 2, 9), -8 * 3600],
  [Date.UTC(2026, 2, 8, 10), -7 * 3600],
];

const entry = (id: number, created_at: string): Entry => ({ id, created_at, clean_text: 'made up', words: 2 });

afterEach(() => setLocalOffsets([]));

describe('local time by the system rules', () => {
  it('shows the system clock, whatever the web view believes', () => {
    setLocalOffsets(VANCOUVER);
    const clock = { hour: 'numeric', minute: '2-digit' } as const;
    const shown = (hour: number) => new Date(Date.UTC(2026, 0, 1, hour, 41)).toLocaleString([], { ...clock, timeZone: 'UTC' });
    expect(fmtTime('2026-12-30 01:41:00')).toBe(shown(18));
    expect(formatLocal(Date.UTC(2025, 11, 30, 1, 41), clock)).toBe(shown(17));
    expect(formatLocal(Date.UTC(2026, 11, 30, 1, 41), { month: 'short', day: 'numeric' })).toMatch(/29/);
  });

  it('puts dictations near midnight on the right day', () => {
    setLocalOffsets(VANCOUVER);
    // 00:20 on the 29th by the current rules, 23:20 on the 28th by the old ones.
    expect(localDayKey('2026-12-29 07:20:00')).toBe('2026-12-29');
    expect(localDayKey('2026-12-29 06:59:59')).toBe('2026-12-28');
    const items = historyItems([entry(3, '2026-12-29 07:20:00'), entry(2, '2026-12-29 06:50:00'), entry(1, '2026-12-28 20:00:00')]);
    expect(items.map((item) => item.type)).toEqual(['row', 'header', 'row', 'row']);
    const [newer, header, older] = items.map((item) => itemOrder(item)[0]);
    expect(newer).toBeGreaterThan(header);
    expect(header).toBeGreaterThan(older);
  });

  it('finds the start of a day on both sides of a clock change', () => {
    setLocalOffsets(VANCOUVER);
    for (const day of ['2025-11-02', '2025-11-03', '2026-03-08', '2026-03-09', '2026-12-29']) {
      const start = fromWallClock(Date.parse(day));
      expect(localDay(start)).toBe(day);
      expect(localDay(start - 1)).not.toBe(day);
    }
  });

  it('starts a day where the clock skips or repeats midnight', () => {
    // Santiago goes from 24:00 to 01:00 in September, and from 24:00 back to 23:00 in April.
    const skipped = Date.UTC(2026, 8, 6, 4);
    const repeated = Date.UTC(2026, 3, 5, 3);
    setLocalOffsets([[Date.UTC(2025, 8, 7, 4), -3 * 3600], [repeated, -4 * 3600], [skipped, -3 * 3600]]);
    expect(fromWallClock(Date.parse('2026-09-06'))).toBe(skipped);
    expect(fromWallClock(Date.parse('2026-04-05'))).toBe(repeated + 3600_000);
    // An hour that comes twice counts from its first time.
    expect(fromWallClock(Date.UTC(2026, 3, 4, 23))).toBe(repeated - 3600_000);
  });

  it('falls back to the web view before the first known moment', () => {
    setLocalOffsets(VANCOUVER);
    const old = new Date(Date.UTC(2020, 5, 1, 12));
    expect(formatLocal(old, { hour: 'numeric' })).toBe(old.toLocaleString([], { hour: 'numeric' }));
  });
});
