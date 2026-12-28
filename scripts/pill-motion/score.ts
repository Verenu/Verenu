/**
 * Scores the pill's voice bars against the clips from make_clips.py.
 *
 *   node scripts/pill-motion/score.ts [--set tune|held] [--visualizer path] [--signal raw|old] [--clips] [--json file]
 *
 * It runs the real visualizer the way the pill does: envelope values arrive in
 * batches, and the bars are read once per frame at 120 Hz.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

export interface Truth { kind: string; speech: boolean; loudness: number[] }
export type Timed = [atMs: number, level: number];
/** The live speech detector's answers, saved from the app's own detector. */
export type Voice = [atMs: number, speech: number][];
export interface Visualizer {
  pushEnvelope(samples: ArrayLike<number>, speech?: boolean): void;
  step(nowMs: number): number[];
}

const FRAME_MS = 1000 / 120;
const IPC_MS = 4;
const SPRING = 85;
/** PipeWire hands the app 1024 samples at a time on this setup. */
const CALLBACK = 1024;
export const CLIPS = join(homedir(), '.cache/verenu/pill-motion/clips');

export function readWav(path: string): { rate: number; samples: Float32Array } {
  const bytes = readFileSync(path);
  const rate = bytes.readUInt32LE(24);
  const at = bytes.indexOf('data', 12, 'latin1') + 8;
  const samples = new Float32Array((bytes.length - at) >> 1);
  for (let i = 0; i < samples.length; i++) samples[i] = bytes.readInt16LE(at + i * 2) / 32768;
  return { rate, samples };
}

/** Mirrors `EnvelopeTap` in audio.rs: keep the band where voices carry, then one RMS value per 10 ms. */
export function envelope({ rate, samples }: { rate: number; samples: Float32Array }, options = { cut: 120, top: 2000 }): Timed[] {
  const window = Math.round(rate / 100);
  const w = 2 * Math.PI * options.cut / rate;
  const alpha = Math.sin(w) / Math.SQRT2;
  const cos = Math.cos(w);
  const a0 = 1 + alpha;
  const b0 = (1 + cos) / 2 / a0;
  const a1 = -2 * cos / a0;
  const a2 = (1 - alpha) / a0;
  const soften = options.top ? 1 - Math.exp(-2 * Math.PI * options.top / rate) : 1;
  let z1 = 0, z2 = 0, sum = 0, low = 0;
  const out: Timed[] = [];
  for (let i = 0; i < samples.length; i++) {
    const x = samples[i];
    let y = x;
    if (options.cut > 0) {
      y = b0 * x + z1;
      z1 = -2 * b0 * x - a1 * y + z2;
      z2 = b0 * x - a2 * y;
    }
    low += (y - low) * soften;
    sum += low * low;
    if ((i + 1) % window === 0) {
      const heard = Math.ceil((i + 1) / CALLBACK) * CALLBACK * 1000 / rate;
      out.push([heard, Math.sqrt(sum / window)]);
      sum = 0;
    }
  }
  return out;
}

/** The heights of all bars, 0 to 1, for each frame. */
export function play(signal: Timed[], visualizer: Visualizer, ms: number, everyMs: number, voice?: Voice, tallest = 20): number[][] {
  const frames: number[][] = [];
  const place: number[] = Array(12).fill(0);
  const speed: number[] = Array(12).fill(0);
  const settle = Math.exp(-SPRING * FRAME_MS / 1000);
  let next = 0;
  // Timers and messages are never exact. The same unevenness every run keeps scores comparable.
  let seed = 7;
  const uneven = (most: number) => { seed = (seed * 1103515245 + 12345) % 2147483648; return (seed / 2147483648) * most; };
  let send = 80;
  let arrives = send + IPC_MS;
  for (let now = 0; now < ms; now += FRAME_MS) {
    while (arrives <= now) {
      const batch: number[] = [];
      while (next < signal.length && signal[next][0] <= send) batch.push(signal[next++][1]);
      if (batch.length) visualizer.pushEnvelope(batch, voice ? voice.findLast(([t]) => t <= send)?.[1] === 1 : undefined);
      send += everyMs + uneven(4);
      arrives = Math.max(arrives, send + IPC_MS + (uneven(1) > 0.9 ? uneven(24) : uneven(4)));
    }
    // The pill's own spring for the bars (`voice` in engine.ts) comes after the visualizer.
    visualizer.step(now + 1).forEach((h, bar) => {
      const goal = (h - 3) / (tallest - 3);
      const off = place[bar] - goal;
      const push = speed[bar] + SPRING * off;
      const left = (off + push * FRAME_MS / 1000) * settle;
      place[bar] = goal + left;
      speed[bar] = push * settle - SPRING * left;
    });
    frames.push([...place]);
  }
  return frames;
}

const clamp = (x: number) => Math.min(1, Math.max(0, x));
const mean = (x: number[]) => x.reduce((a, b) => a + b, 0) / Math.max(1, x.length);
const quantile = (x: number[], q: number) => [...x].sort((a, b) => a - b)[Math.min(x.length - 1, Math.floor(q * x.length))] ?? 0;
function correlation(a: number[], b: number[]) {
  const ma = mean(a), mb = mean(b);
  let ab = 0, aa = 0, bb = 0;
  for (let i = 0; i < a.length; i++) {
    ab += (a[i] - ma) * (b[i] - mb);
    aa += (a[i] - ma) ** 2;
    bb += (b[i] - mb) ** 2;
  }
  return aa && bb ? ab / Math.sqrt(aa * bb) : 0;
}
const at = (frames: number, from: number, to: number) => [Math.max(0, Math.round(from / FRAME_MS)), Math.min(frames, Math.round(to / FRAME_MS))] as const;

/** The share of 300 ms stretches where the middle bar moves by at least `least`. */
function stretches(level: number[], from: number, to: number, wanted: (ms: number) => boolean): number[] {
  const out: number[] = [];
  for (let ms = from; ms + 300 <= to; ms += 50) {
    if (!wanted(ms)) continue;
    const [a, b] = at(level.length, ms, ms + 300);
    const part = level.slice(a, b);
    out.push(Math.max(...part) - Math.min(...part));
  }
  return out;
}

export interface Score { total: number; parts: Record<string, number>; facts: Record<string, number> }

/** How much the bars look like talking over a stretch without any: 1 means still. */
function stillness(level: number[], from: number, to: number) {
  const moves = stretches(level, from, to, () => true);
  const [a, b] = at(level.length, from, to);
  const high = mean(level.slice(a, b));
  const swing = mean(moves);
  return { swing, high, score: clamp(1 - Math.max(0, swing - 0.04) / 0.3) * clamp(1 - Math.max(0, high - 0.1) / 0.4) };
}

export function score(frames: number[][], truth: Truth): Score {
  const level = frames.map((f) => f[5]);
  const ms = frames.length * FRAME_MS;
  if (!truth.speech) {
    const still = stillness(level, 300, ms);
    return { total: still.score, parts: { still: still.score }, facts: { swing: still.swing, high: still.high } };
  }
  const loud = (t: number) => truth.loudness[Math.max(0, Math.floor(t / 10))] ?? 0;
  const first = truth.loudness.findIndex((v) => v > 0.35) * 10;
  const last = truth.loudness.findLastIndex((v) => v > 0.35) * 10;
  const [a, b] = at(level.length, first + 100, last + 100);
  const spoken = level.slice(a, b);
  const range = quantile(spoken, 0.95) - quantile(spoken, 0.05);

  const [quietFrom, quietTo] = at(level.length, Math.max(0, first - 400), Math.max(20, first));
  const rest = Math.max(...level.slice(quietFrom, quietTo));
  let reached = level.findIndex((v, i) => i * FRAME_MS >= first - 30 && v > Math.max(0.3, rest + 0.12));
  const onset = reached < 0 ? 600 : reached * FRAME_MS - first;

  // The bars follow the voice a little late. Judge the shape apart from the delay.
  let tracking = 0, lag = 0;
  for (let late = 0; late <= 240; late += 10) {
    const follow: number[] = [], voice: number[] = [];
    for (let i = a; i < b; i++) {
      follow.push(level[i]);
      voice.push(loud(i * FRAME_MS - late));
    }
    const r = correlation(follow, voice);
    if (r > tracking) { tracking = r; lag = late; }
  }
  // Syllables: the quick rise and fall left after half a second's average is removed.
  const quick = (x: number[]) => {
    const sums = [0];
    for (const v of x) sums.push(sums.at(-1)! + v);
    return x.map((v, i) => { const lo = Math.max(0, i - 30), hi = Math.min(x.length, i + 31); return v - (sums[hi] - sums[lo]) / (hi - lo); });
  };
  const pulse = quick(spoken);
  const beat = quick(spoken.map((_, i) => loud((a + i) * FRAME_MS - lag)));
  const swing = Math.sqrt(mean(pulse.map((v) => v * v)));
  const syllables = Math.max(0, correlation(pulse, beat));
  const talking = (t: number) => loud(t) > 0.45;
  const moves = stretches(level, first + 100, last, (t) => [0, 100, 200].some((d) => talking(t - lag + d)));
  const flat = moves.filter((m) => m < 0.18).length / Math.max(1, moves.length);
  // A row where only the size differs reads as one block. Compare each bar with its own tallest.
  const tallest = frames[0].map((_, bar) => Math.max(0.05, quantile(frames.slice(a, b).map((f) => f[bar]), 0.95)));
  const outer = quantile(frames.slice(a, b).map((f) => f[0]), 0.95) - quantile(frames.slice(a, b).map((f) => f[0]), 0.05);
  let top = 0, low = 0, counted = 0, row = 0;
  for (let i = a; i < b; i++) {
    // Parked at the top: high, and no visible movement for 100 ms.
    if (level[i] > 0.78 && Math.max(...level.slice(i - 6, i + 7)) - Math.min(...level.slice(i - 6, i + 7)) < 0.03) top++;
    if (talking(i * FRAME_MS - lag)) {
      counted++;
      if (level[i] < 0.12) low++;
      const shares = frames[i].map((v, bar) => v / tallest[bar]);
      const m = mean(shares);
      row += Math.sqrt(mean(shares.map((v) => (v - m) ** 2)));
    }
  }
  const ceiling = top / spoken.length;
  const missed = low / Math.max(1, counted);
  row /= Math.max(1, counted);

  // Shake: what is left after the slow movement a syllable makes (about 90 ms) is removed.
  const half = 5;
  let shake = 0;
  for (let i = a; i < b; i++) shake += Math.abs(level[i] - mean(level.slice(Math.max(0, i - half), i + half + 1)));
  shake /= spoken.length;

  // Stutter: speed that changes between neighbouring frames, as when a batch arrives late.
  let stutter = 0;
  for (let i = a + 2; i < b; i++) stutter += Math.abs(level[i] - 2 * level[i - 1] + level[i - 2]);
  stutter /= spoken.length;

  const before = first > 800 ? stillness(level, 400, first) : null;
  const after = stillness(level, last + 450, ms);
  const parts = {
    range: clamp(range / 0.75),
    onset: clamp(1 - (onset - 90) / 260),
    lively: clamp(1 - flat / 0.5),
    ceiling: clamp(1 - Math.max(0, ceiling - 0.04) / 0.3),
    missed: clamp(1 - missed / 0.4),
    tracking: clamp(tracking / 0.85),
    syllables: clamp(swing / 0.2) * clamp(syllables / 0.75),
    row: clamp(row / 0.18) * clamp(outer / 0.55),
    smooth: clamp(1 - Math.max(0, shake - 0.015) / 0.03) * clamp(1 - Math.max(0, stutter - 0.0015) / 0.006),
    still: before ? (before.score + after.score) / 2 : after.score,
  };
  const weights: Record<string, number> = { range: 2, onset: 1.5, lively: 2, ceiling: 1, missed: 1.5, tracking: 1.5, syllables: 2, row: 1, smooth: 1, still: 1.5 };
  let sum = 0, all = 0;
  for (const [name, weight] of Object.entries(weights)) {
    sum += weight * parts[name as keyof typeof parts];
    all += weight;
  }
  return { total: sum / all, parts, facts: { range, onset, lag, flat, ceiling, missed, tracking, swing, syllables, row, outer, shake, stutter, before: before?.swing ?? 0, after: after.swing } };
}

/** Mostly the average, partly the worst quarter, so one weak condition cannot hide. */
export function overall(scores: number[]) {
  const sorted = [...scores].sort((a, b) => a - b);
  return 0.7 * mean(sorted) + 0.3 * mean(sorted.slice(0, Math.ceil(sorted.length / 4)));
}

export interface Result { clip: string; truth: Truth; score: Score }

export function scoreSet(set: string, make: () => Visualizer, signalOf: (dir: string, clip: string) => Timed[], everyMs: number, voiced = true, tallest = 20): Result[] {
  const dir = join(CLIPS, set);
  const names: string[] = JSON.parse(readFileSync(join(dir, 'index.json'), 'utf8'));
  return names.map((clip) => {
    const truth: Truth = JSON.parse(readFileSync(join(dir, `${clip}.json`), 'utf8'));
    const frames = play(signalOf(dir, clip), make(), truth.loudness.length * 10, everyMs, voiced ? voiceOf(dir, clip) : undefined, tallest);
    return { clip, truth, score: score(frames, truth) };
  });
}

export function total(results: Result[]) {
  const spoken = overall(results.filter((r) => r.truth.speech).map((r) => r.score.total));
  const unspoken = overall(results.filter((r) => !r.truth.speech).map((r) => r.score.total));
  return { all: 0.65 * spoken + 0.35 * unspoken, spoken, unspoken };
}

const voices = new Map<string, Voice>();
export function voiceOf(dir: string, clip: string): Voice {
  const file = join(dir, 'vad', `${clip}.json`);
  if (!voices.has(file)) voices.set(file, JSON.parse(readFileSync(file, 'utf8')));
  return voices.get(file)!;
}
const cache = new Map<string, Timed[]>();
export const signals = {
  raw: (dir: string, clip: string) => {
    const key = `${dir}/${clip}`;
    if (!cache.has(key)) cache.set(key, envelope(readWav(join(dir, `${clip}.wav`))));
    return cache.get(key)!;
  },
  /** What the pill received before this work: saved from the old capture chain. */
  old: (dir: string, clip: string) => JSON.parse(readFileSync(join(dir, 'old', `${clip}.json`), 'utf8')) as Timed[],
};

async function main() {
  const args = process.argv.slice(2);
  const option = (name: string, fallback: string) => {
    const i = args.indexOf(`--${name}`);
    return i < 0 ? fallback : args[i + 1];
  };
  const file = option('visualizer', 'src/lib/pillVisualizer.ts');
  const { createPillVisualizer, BAR_MAX_H } = await import(pathToFileURL(resolve(file)).href);
  const signal = signals[option('signal', 'raw') as keyof typeof signals];
  const everyMs = Number(option('every', '33'));
  for (const set of option('set', 'tune,held').split(',')) {
    const results = scoreSet(set, () => createPillVisualizer(), signal, everyMs, !args.includes('--no-voice'), BAR_MAX_H);
    const { all, spoken, unspoken } = total(results);
    console.log(`\n${set}: ${(all * 100).toFixed(1)}  (speech ${(spoken * 100).toFixed(1)}, no speech ${(unspoken * 100).toFixed(1)})`);
    const kinds = Map.groupBy(results, (r) => args.includes('--clips') ? r.clip : r.truth.kind);
    for (const [kind, group] of kinds) {
      const names = Object.keys(group[0].score.parts);
      console.log(`  ${kind.padEnd(12)} ${(mean(group.map((r) => r.score.total)) * 100).toFixed(0).padStart(3)}  ${names.map((n) => `${n} ${(mean(group.map((r) => r.score.parts[n])) * 100).toFixed(0)}`).join('  ')}`);
    }
    const spokenFacts = results.filter((r) => r.truth.speech);
    console.log('  facts', Object.keys(spokenFacts[0].score.facts).map((n) => `${n} ${mean(spokenFacts.map((r) => r.score.facts[n])).toFixed(n === 'onset' || n === 'lag' ? 0 : 3)}`).join('  '));
    const to = option('json', '');
    if (to) writeFileSync(to.replace('.json', `-${set}.json`), JSON.stringify(results.map((r) => ({ clip: r.clip, kind: r.truth.kind, ...r.score })), null, 1));
  }
}
if (import.meta.filename === process.argv[1]) await main();
