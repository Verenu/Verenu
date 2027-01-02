import { describe, expect, it } from 'vitest';
import { buildSegments, segmentsToPath, type Point } from './chartCurve';

const MIN_Y = 12;
const MAX_Y = 148;

function points(ys: number[]): Point[] {
  return ys.map((y, i) => ({ x: i * 50, y }));
}

describe('chartCurve', () => {
  it('builds one segment per gap, anchored on the data points', () => {
    const pts = points([100, 40, 90, 20]);
    const segments = buildSegments(pts, MIN_Y, MAX_Y);
    expect(segments).toHaveLength(3);
    segments.forEach((s, i) => {
      expect(s.p1).toEqual(pts[i]);
      expect(s.p2).toEqual(pts[i + 1]);
    });
  });

  it('keeps the curve inside the plot bounds over a spike next to a zero day', () => {
    const segments = buildSegments(points([MAX_Y, MIN_Y, MAX_Y, MIN_Y]), MIN_Y, MAX_Y);
    for (const { y } of segments.flatMap(({ c1, c2 }) => [c1, c2])) {
      expect(y).toBeGreaterThanOrEqual(MIN_Y);
      expect(y).toBeLessThanOrEqual(MAX_Y);
    }
  });

  it('emits an empty path when there is nothing to draw', () => {
    expect(segmentsToPath([])).toBe('');
    expect(segmentsToPath(buildSegments(points([50]), MIN_Y, MAX_Y))).toBe('');
  });
});
