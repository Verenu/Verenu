import { describe, expect, it } from 'vitest';
import { buildCalendar, levelEdges } from './calendar';

const entry = (day: string, words: number) => ({ day, words, transcriptions: words ? 1 : 0, speaking_ms: 0 });

describe('levelEdges', () => {
  it('uses quartiles of the active days, so one huge day does not flatten the rest', () => {
    expect(levelEdges([0, 10, 20, 30, 1_000_000])).toEqual([20, 30, 1_000_000]);
    expect(levelEdges([0, 0])).toEqual([0, 0, 0]);
  });
});

describe('buildCalendar', () => {
  // 2026-11-04 is a Wednesday.
  const daily = [entry('2026-11-01', 0), entry('2026-11-02', 40), entry('2026-11-03', 0), entry('2026-11-04', 90)];
  const grid = buildCalendar(daily, 4, '2026-11-02');
  const levels = Object.fromEntries(grid.days.map((day) => [day.day, day.level]));

  it('fills whole weeks, Sunday first, ending in the current one', () => {
    expect(grid.days).toHaveLength(28);
    expect(grid.days[21].day).toBe('2026-11-01');
    expect(grid.days[27].day).toBe('2026-11-07');
  });

  it('tells a quiet day from one before the first dictation or still to come', () => {
    expect(levels['2026-11-03']).toBe(0);
    expect(levels['2026-11-01']).toBeNull();
    expect(levels['2026-11-05']).toBeNull();
    expect(levels['2026-11-02']).toBeGreaterThan(0);
  });

  it('skips month labels that would run into each other', () => {
    const { months } = buildCalendar(daily, 53, '2026-11-02');
    for (let i = 1; i < months.length; i++) expect(months[i].week - months[i - 1].week).toBeGreaterThanOrEqual(3);
  });

  it('survives no data', () => {
    expect(buildCalendar([], 4, null).days.every((day) => day.level === null)).toBe(true);
  });
});
