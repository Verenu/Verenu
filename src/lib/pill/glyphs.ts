/**
 * The twelve strokes that are the pill's only ink. They stand up as voice, gather
 * into spokes, lie down into a ring, open into a check. Each glyph lists where
 * every stroke rests, in an order that keeps strokes from crossing on the way.
 */
export const STROKES = 12;
/** Values per stroke: centre x, centre y, angle, half length, thickness, strength. */
export const FIELDS = 6;

export type GlyphName =
  | 'row' | 'column' | 'stack' | 'dial' | 'spokes' | 'ring' | 'check' | 'bang' | 'flat' | 'broken' | 'micoff'
  | 'silent' | 'sound';
type Stroke = [x: number, y: number, angle: number, half: number, thickness: number, strength?: number];

const glyph = (stroke: (i: number) => Stroke) => {
  const out = new Float64Array(STROKES * FIELDS);
  for (let i = 0; i < STROKES; i++) {
    const [x, y, angle, half, thickness, strength = 1] = stroke(i);
    out.set([x, y, angle, half, thickness, strength], i * FIELDS);
  }
  return out;
};

const line = (x1: number, y1: number, x2: number, y2: number, thickness: number): Stroke =>
  [(x1 + x2) / 2, (y1 + y2) / 2, Math.atan2(y2 - y1, x2 - x1), Math.hypot(x2 - x1, y2 - y1) / 2, thickness];

/** The `i`th of `n` equal pieces of a line. */
const piece = (x1: number, y1: number, x2: number, y2: number, n: number, i: number, thickness: number) =>
  line(x1 + ((x2 - x1) * i) / n, y1 + ((y2 - y1) * i) / n,
    x1 + ((x2 - x1) * (i + 1)) / n, y1 + ((y2 - y1) * (i + 1)) / n, thickness);

const clock = (i: number) => Math.PI - ((i + 0.5) * Math.PI * 2) / STROKES;
/** How far the strokes of the ring are from its centre. */
const RADIUS = 6.2;
/** Short lines that a bent stroke is drawn with. */
const BITS = 5;
/** Seconds in which strokes bend into the ring, or out of it. */
export const BEND_TIME = 0.12;
export type Point = readonly [x: number, y: number];
/**
 * A stroke on the ring follows the circle, and passes its light on to the next one. `bend` of 1
 * is the full circle, 0 a straight line. The points make one line. `light` is the glow of each
 * short line between them, to lay over it as strong as `flow`: with less bend nothing jumps.
 */
export function bent(i: number, x: number, y: number, angle: number, half: number, bend: number, glow: (i: number) => number) {
  const radius = Math.hypot(x, y), around = Math.atan2(y, x);
  const along = Math.sin(angle - around), way = Math.sign(along) || 1;
  const round = bend * Math.max(0, 1 - Math.abs(radius - RADIUS) / 1.5) * along * along;
  const points = Array.from({ length: BITS + 1 }, (_, edge): Point => {
    const part = (edge / BITS) * 2 - 1;
    const on = around + (way * part * half) / Math.max(1, radius);
    const sx = x + Math.cos(angle) * part * half, sy = y + Math.sin(angle) * part * half;
    return [sx + (Math.cos(on) * radius - sx) * round, sy + (Math.sin(on) * radius - sy) * round];
  });
  // How much of its share of the circle the stroke fills.
  const full = Math.min(1, (half * STROKES) / (Math.PI * RADIUS));
  const light = Array.from({ length: BITS }, (_, bit) => {
    const middle = ((bit + 0.5) / BITS * 2 - 1) * way * full;
    // The strokes are numbered against the clock.
    const next = (i + (middle > 0 ? STROKES - 1 : 1)) % STROKES;
    return glow(i) + ((glow(next) - glow(i)) * Math.abs(middle)) / 2;
  });
  return { points, light, flow: round * full };
}

/** Where a stroke comes on the clock, counted clockwise from twelve. */
export const clockwise = (i: number) => (20 - i) % STROKES;

/** A loudspeaker, open towards its right side. */
const SPEAKER: readonly (readonly [number, number])[] = [[-7, -2.3], [-4.4, -2.3], [-1, -5.2], [-1, 0], [-1, 5.2], [-4.4, 2.3], [-7, 2.3], [-7, -2.3]];
/** The strokes beside it: a cross while it is silent, and the waves that the cross turns into. */
const CROSS: readonly (readonly [number, number, number, number])[] = [[2, -2.5, 4.5, 0], [4.5, 0, 7, 2.5], [7, -2.5, 4.5, 0], [4.5, 0, 2, 2.5], [4.5, 0, 4.5, 0]];
const WAVES: readonly (readonly [number, number, number])[] = [[4.4, -0.75, 0], [4.4, 0, 0.75], [8, -0.85, -0.28], [8, -0.28, 0.28], [8, 0.28, 0.85]];
const speaker = (i: number, silent: boolean): Stroke => {
  // Quieter than the marks of a dictation, because it is not about one.
  const strength = silent ? 0.74 : 1;
  const drawn = (x1: number, y1: number, x2: number, y2: number): Stroke => {
    const [x, y, angle, half, thickness] = line(x1, y1, x2, y2, 1.6);
    return [x, y, angle, half, thickness, strength];
  };
  if (i < 7) return drawn(...SPEAKER[i], ...SPEAKER[i + 1]);
  if (silent) return drawn(...CROSS[i - 7]);
  const [radius, from, to] = WAVES[i - 7];
  return drawn(Math.cos(from) * radius - 1, Math.sin(from) * radius, Math.cos(to) * radius - 1, Math.sin(to) * radius);
};

/** `bar` and `pitch` come from the monitor's pixel grid, so bars stay crisp. */
export function createGlyphs(bar = 3, pitch = 5): Record<GlyphName, Float64Array> {
  const offset = (i: number) => (i - (STROKES - 1) / 2) * pitch;
  return {
    row: glyph((i) => [offset(i), 0, Math.PI / 2, 0, bar]),
    column: glyph((i) => [0, offset(i), 0, 0, bar]),
    // The middle six, where there is only room for a short stack.
    stack: glyph((i) => [0, offset(Math.min(8, Math.max(3, i))), 0, 0, bar, i < 3 || i > 8 ? 0 : 1]),
    // Twelve dots that join into a ring as a model loads.
    dial: glyph((i) => [Math.cos(clock(i)) * 6.2, Math.sin(clock(i)) * 6.2, clock(i) - Math.PI / 2, 0, 1.6]),
    spokes: glyph((i) => [Math.cos(clock(i)) * 5.8, Math.sin(clock(i)) * 5.8, clock(i), 1.2, 1.6]),
    ring: glyph((i) => [Math.cos(clock(i)) * 6.2, Math.sin(clock(i)) * 6.2, clock(i) - Math.PI / 2, 1.62, 1.6]),
    check: glyph((i) => i < 4 ? piece(-5, 0.3, -1.6, 3.8, 4, i, 2) : piece(-1.6, 3.8, 5.2, -3.8, 8, i - 4, 2)),
    bang: glyph((i) => i < 9 ? piece(0, -5.6, 0, 1.1, 9, i, 2.1) : [0, 5.2, Math.PI / 2, 0.05, 2.4]),
    flat: glyph((i) => piece(-5.5, 0, 5.5, 0, 12, i, 2)),
    broken: glyph((i) => i < 6 ? piece(-6.5, 0, -2, 0, 6, i, 2) : piece(2, 0, 6.5, 0, 6, i - 6, 2)),
    micoff: glyph((i) => {
      if (i < 6) {
        const at = (j: number) => Math.PI - (j * Math.PI) / 6;
        return line(Math.cos(at(i)) * 5, Math.sin(at(i)) * 5 - 0.8, Math.cos(at(i + 1)) * 5, Math.sin(at(i + 1)) * 5 - 0.8, 1.5);
      }
      if (i === 6) return line(0, 4.2, 0, 6.8, 1.5);
      if (i === 7) return [0, -2.7, Math.PI / 2, 2, 4.4];
      return piece(-6.6, -6.6, 6.6, 6.6, 4, i - 8, 1.6);
    }),
    silent: glyph((i) => speaker(i, true)),
    sound: glyph((i) => speaker(i, false)),
  };
}
