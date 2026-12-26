import { describe, expect, it } from 'vitest';
import { indexAt, offsets, viewFor } from './virtualWindow';

describe('virtual history window', () => {
  const tops = offsets(1000, (index) => (index % 10 === 0 ? 100 : 40));

  it('finds the item under a scroll position and clamps outside the list', () => {
    expect(indexAt(tops, -50)).toBe(0);
    expect(indexAt(tops, 99)).toBe(0);
    expect(indexAt(tops, 100)).toBe(1);
    expect(indexAt(tops, 1e9)).toBe(999);
  });

  it('draws only the rows near the viewport and keeps the full height', () => {
    const view = viewFor(tops, 20_000, 800, 200);
    expect(tops[view.start]).toBeLessThanOrEqual(19_800);
    expect(tops[view.end]).toBeGreaterThanOrEqual(21_000);
    expect(view.end - view.start).toBeLessThan(40);
    expect(view.above + (tops[view.end] - tops[view.start]) + view.below).toBe(tops[1000]);
  });

  it('handles empty lists and scrolling past the end after rows were removed', () => {
    expect(viewFor(offsets(0, () => 40), 500, 800)).toEqual({ start: 0, end: 0, above: 0, below: 0 });
    const short = offsets(3, () => 40);
    expect(viewFor(short, 50_000, 800)).toEqual({ start: 2, end: 3, above: 80, below: 0 });
  });
});
