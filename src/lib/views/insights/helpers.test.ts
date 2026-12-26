import { describe, expect, it } from 'vitest';
import { niceCeiling } from './helpers';

describe('niceCeiling', () => {
  it('rounds up without leaving most of the chart empty', () => {
    expect([12, 31, 4_460, 5_001, 8_100].map(niceCeiling)).toEqual([20, 40, 5_000, 6_000, 10_000]);
    for (let max = 1; max < 5_000; max += 7) {
      expect(niceCeiling(max)).toBeGreaterThanOrEqual(max);
      expect(max / niceCeiling(max)).toBeGreaterThanOrEqual(0.5);
    }
  });

  it('keeps a usable axis with nothing to show', () => {
    expect([0, -4, Number.NaN].map(niceCeiling)).toEqual([1, 1, 1]);
  });
});
