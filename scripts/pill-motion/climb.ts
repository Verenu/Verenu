/**
 * Climbs the numbers in pillVisualizer.ts, one at a time.
 *
 * A change is kept only when the tuning clips score better with it. The held-out
 * clips are printed next to each kept change and never decide anything: when they
 * stop following the tuning score, the climb is fitting the test, not the voice.
 */
import { createPillVisualizer, TUNING } from '../../src/lib/pillVisualizer.ts';
import { scoreSet, signals, total } from './score.ts';

/** The row's shape at rest is drawn, not scored. */
const DRAWN = ['taper'];
const EVERY_MS = 33;
const LEAST_GAIN = 0.0002;
const all = (set: string, tuning: typeof TUNING, voiced: boolean) => total(scoreSet(set, () => createPillVisualizer(tuning), signals.raw, EVERY_MS, voiced)).all;
/** The speech detector can be missing or miss a voice, so the bars must also hold up without it. */
const rate = (set: string, tuning: typeof TUNING) => 0.8 * all(set, tuning, true) + 0.2 * all(set, tuning, false);
const show = (x: number) => (x * 100).toFixed(2);

let best = { ...TUNING };
let top = rate('tune', best);
console.log(`start  tune ${show(top)}  held ${show(rate('held', best))}`);
for (const step of [0.35, 0.15, 0.06]) {
  for (let round = 1, moved = true; moved && round <= 6; round++) {
    moved = false;
    for (const name of Object.keys(best) as (keyof typeof TUNING)[]) {
      if (DRAWN.includes(name)) continue;
      for (const factor of [1 + step, 1 / (1 + step)]) {
        const next = { ...best, [name]: name === 'floorBlocks' ? Math.max(1, Math.round(best[name] * factor)) : +(best[name] * factor).toFixed(3) };
        const now = rate('tune', next);
        if (now <= top + LEAST_GAIN) continue;
        console.log(`${name.padEnd(14)} ${best[name]} -> ${next[name]}  tune ${show(now)}  held ${show(rate('held', next))}`);
        best = next;
        top = now;
        moved = true;
        break;
      }
    }
  }
}
console.log(JSON.stringify(best, null, 2));
