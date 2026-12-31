import { describe, expect, it } from 'vitest';
import { bent, createGlyphs, FIELDS, STROKES } from './glyphs';

const { ring } = createGlyphs();
const glow = (i: number) => i / STROKES;
const stroke = (i: number, bend: number) => {
  const [x, y, angle, half] = ring.subarray(i * FIELDS);
  return { x, y, angle, half, ...bent(i, x, y, angle, half, bend, glow) };
};

describe('the ring', () => {
  it('is a circle whose strokes share their light where they meet', () => {
    for (let i = 1; i < STROKES; i++) {
      const one = stroke(i, 1), before = stroke(i - 1, 1);
      for (const [x, y] of one.points) expect(Math.hypot(x, y)).toBeCloseTo(6.2, 6);
      const lights = [one.light[0], one.light[4]], others = [before.light[0], before.light[4]];
      const gap = Math.min(...lights.flatMap((a) => others.map((b) => Math.abs(a - b))));
      expect(gap).toBeLessThan(0.25 / STROKES);
    }
  });

  it('comes and goes without a jump', () => {
    const { x, y, angle, half, points, flow } = stroke(2, 1e-6);
    expect(flow).toBeLessThan(1e-5);
    expect(points[0][0]).toBeCloseTo(x - Math.cos(angle) * half, 5);
    expect(points[5][1]).toBeCloseTo(y + Math.sin(angle) * half, 5);
  });
});
