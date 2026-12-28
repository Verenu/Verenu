import { describe, expect, it } from 'vitest';
import {
  BARS,
  BAR_MAX_H,
  BAR_MIN_H,
  ENVELOPE_WINDOW_MS,
  createPillVisualizer,
  toDb,
} from './pillVisualizer';

const FRAME_MS = 1000 / 120;
const BATCH_MS = 30;
const CENTER = 5;

type Sound = (tMs: number) => number;
interface Frame {
  t: number;
  h: number[];
}

/** Feeds a sound the way the backend does, in batches, and reads the bars once per frame. */
function play(
  sound: Sound,
  durationMs: number,
  speaking: (tMs: number) => boolean = () => true,
  viz = createPillVisualizer()
): Frame[] {
  const frames: Frame[] = [];
  let sent = 0;
  for (let t = FRAME_MS; t <= durationMs; t += FRAME_MS) {
    while (sent + BATCH_MS <= t) {
      const batch: number[] = [];
      for (let s = 0; s < BATCH_MS; s += ENVELOPE_WINDOW_MS) batch.push(sound(sent + s));
      viz.pushEnvelope(batch, speaking(sent));
      sent += BATCH_MS;
    }
    frames.push({ t, h: viz.step(t) });
  }
  return frames;
}

function noise(level: number, seed = 7): Sound {
  let s = seed;
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    return level * 10 ** (((s / 2 ** 32) * 4 - 2) / 20);
  };
}

/** Four syllables a second with a gap between phrases, 24 dB from vowel to gap. */
const voice =
  (level: number): Sound =>
  (t) => {
    if (t % 2400 > 1900) return level * 0.01;
    const syllable = Math.abs(Math.sin((t / 1000) * Math.PI * 4)) ** 1.5;
    return level * 10 ** ((syllable - 1) * 1.2);
  };

const mix = (a: Sound, b: Sound): Sound => (t) => Math.hypot(a(t), b(t));
const between = (frames: Frame[], from: number, to = Infinity) =>
  frames.filter((f) => f.t >= from && f.t <= to);
const centre = (frames: Frame[]) => frames.map((f) => (f.h[CENTER] - BAR_MIN_H) / (BAR_MAX_H - BAR_MIN_H));
const mean = (v: number[]) => v.reduce((a, b) => a + b, 0) / v.length;
const quantile = (v: number[], q: number) => [...v].sort((a, b) => a - b)[Math.floor(q * (v.length - 1))];

describe('voice bars at any loudness', () => {
  const loudness: [string, number][] = [
    ['a whisper', 0.002],
    ['quiet speech', 0.008],
    ['normal speech', 0.05],
    ['loud speech', 0.3],
    ['a voice right at the microphone', 0.9],
  ];

  it.each(loudness)('moves through most of its height for %s', (_name, level) => {
    const bars = centre(between(play(mix(voice(level), noise(level * 0.02)), 6000), 1000));
    expect(quantile(bars, 0.95)).toBeGreaterThan(0.6);
    expect(quantile(bars, 0.1)).toBeLessThan(0.2);
  });

  it.each(loudness)('does not sit at the top for %s', (_name, level) => {
    const bars = centre(between(play(mix(voice(level), noise(level * 0.02)), 6000), 1000));
    expect(bars.filter((b) => b > 0.97).length / bars.length).toBeLessThan(0.08);
  });

  it('adjusts when the speaker drops from loud to quiet', () => {
    const sound: Sound = (t) => voice(t < 3000 ? 0.4 : 0.02)(t);
    const bars = centre(between(play(mix(sound, noise(0.0005)), 8000), 5000));
    expect(quantile(bars, 0.95)).toBeGreaterThan(0.5);
  });

  it('reacts to the first word at once', () => {
    const sound = mix((t) => (t < 1500 ? 0 : 0.05), noise(0.001));
    const first = play(sound, 2500, (t) => t >= 1500).find((f) => f.t > 1500 && f.h[CENTER] > BAR_MIN_H + 4);
    expect(first!.t - 1500).toBeLessThan(120);
  });

  it('shows a voice over a loud fan', () => {
    const frames = play(mix(noise(0.03), (t) => (t > 2000 ? voice(0.2)(t) : 0)), 6000, (t) => t > 2000);
    const quiet = mean(centre(between(frames, 1000, 1900)));
    expect(quantile(centre(between(frames, 2500)), 0.9)).toBeGreaterThan(quiet + 0.4);
  });
});

describe('voice bars without a voice', () => {
  it.each([
    ['a quiet room', 0.0008],
    ['a fan', 0.01],
    ['a loud fan', 0.06],
  ])('stay down in %s', (_name, level) => {
    const bars = centre(between(play(noise(level), 5000, () => false), 800));
    expect(Math.max(...bars)).toBeLessThan(0.08);
  });

  it('barely answer knocks and clicks', () => {
    const knock: Sound = (t) => (t % 900 < 40 ? 0.3 : 0);
    const bars = centre(between(play(mix(noise(0.001), knock), 5000, () => false), 800));
    expect(Math.max(...bars)).toBeLessThan(0.25);
  });

  it('rest on the idle height when the microphone sends nothing', () => {
    const last = play(() => 0, 1000).pop()!;
    for (const h of last.h) expect(h).toBeCloseTo(BAR_MIN_H, 5);
  });

  it('settle soon after the last word', () => {
    const frames = play(mix(noise(0.0005), (t) => (t < 2000 ? voice(0.05)(t) : 0)), 4000, (t) => t < 2000);
    expect(Math.max(...centre(between(frames, 2500)))).toBeLessThan(0.08);
  });
});

describe('voice bar motion', () => {
  it('stays finite, in range and mirrored for any input', () => {
    const wild: Sound = (t) => [0, 1, 1e-9, 0.5, 4][Math.floor(t / 70) % 5];
    for (const { h } of play(wild, 4000, (t) => t % 500 < 200)) {
      expect(h).toHaveLength(BARS);
      h.forEach((v, i) => {
        expect(v).toBeGreaterThanOrEqual(BAR_MIN_H);
        expect(v).toBeLessThanOrEqual(BAR_MAX_H);
        expect(v).toBe(h[BARS - 1 - i]);
      });
    }
  });

  it('never jumps between two frames', () => {
    const frames = play(mix(voice(0.2), noise(0.002)), 6000);
    for (let i = 1; i < frames.length; i++) {
      expect(Math.abs(frames[i].h[CENTER] - frames[i - 1].h[CENTER])).toBeLessThan(4);
    }
  });

  it('carries a word from the middle outwards', () => {
    const frames = play(mix((t) => (t > 1500 && t < 1650 ? 0.1 : 0), noise(0.0005)), 2600, (t) => t > 1500 && t < 1650);
    const peakAt = (bar: number) => frames.reduce((a, b) => (b.h[bar] > a.h[bar] ? b : a)).t;
    expect(peakAt(3)).toBeGreaterThan(peakAt(5));
    expect(peakAt(0)).toBeGreaterThan(peakAt(3));
  });

  it('starts the next recording exactly like the first', () => {
    const viz = createPillVisualizer();
    const sound = () => mix(voice(0.05), noise(0.001));
    const first = play(sound(), 1500, undefined, viz);
    play(voice(0.9), 1500, undefined, viz);
    viz.reset();
    expect(play(sound(), 1500, undefined, viz)).toEqual(first);
  });

  it('puts full scale at 0 dB and silence far below', () => {
    expect(toDb(1)).toBeCloseTo(0, 5);
    expect(toDb(0)).toBeLessThan(-80);
  });
});
