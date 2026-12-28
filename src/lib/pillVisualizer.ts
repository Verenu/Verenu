/**
 * Turns the microphone's level into the pill's voice bars.
 *
 * The backend sends one unclipped level per 10 ms. Nothing in it says how loud
 * the speaker is or how noisy the room is, so this file keeps two estimates: the
 * room's floor and the voice's top. The bars show where the voice is between
 * them, which makes a whisper and a shout move the same way.
 *
 * Every number in TUNING was chosen by scripts/pill-motion. Change one, run the
 * score, and keep it only when both the tuning and the held-out clips agree.
 */
export const BARS = 12;
export const BAR_MIN_H = 3;
export const BAR_MAX_H = 20;

export const ENVELOPE_WINDOW_MS = 10;

export const TUNING = {
  /** The floor is the quietest stretch of the last few seconds. */
  floorBlockMs: 350,
  floorBlocks: 10,
  floorSmoothMs: 40,
  /** A level has to clear the floor by this much before a bar moves. */
  marginDb: 4,
  /** The voice's top follows a louder voice quickly and a quieter one slowly. */
  topRiseMs: 80,
  topFallMs: 750,
  headroomDb: 5,
  /** How much of the voice's own range fills the bars. */
  rangeDb: 20,
  leastRangeDb: 14,
  curve: 1.2,
  /** A sound this even for this long is a fan or a hum, so it becomes the floor. */
  steadyMs: 500,
  steadyDb: 4.5,
  /** Sound the speech detector does not take for a voice only reaches `unvoiced`. */
  voiceRiseMs: 8,
  voiceFallMs: 700,
  unvoiced: 0.15,
  /** Syllables stand out from the level of the last moment. */
  contrast: 0.7,
  contrastMs: 200,
  attackMs: 24,
  releaseMs: 70,
  /** Bars away from the middle show slightly older sound, so a word travels outwards. */
  ageStepMs: 40,
  latencyMs: 14,
  springOmega: 55,
  taper: 0.72,
};

const HALF_SPAN = (BARS - 1) / 2;
const SILENT_DB = -120;
const RING_LEN = 128;
const RESYNC_RATE = 0.06;

export function toDb(linear: number): number {
  return linear > 0 ? Math.max(SILENT_DB, 20 * Math.log10(linear)) : SILENT_DB;
}

const follow = (tauMs: number) => 1 - Math.exp(-ENVELOPE_WINDOW_MS / tauMs);

export interface PillVisualizer {
  /** `speech` is the live speech detector's answer, true when there is none. */
  pushEnvelope(samples: ArrayLike<number>, speech?: boolean): void;
  step(nowMs: number): number[];
  reset(): void;
}

export function createPillVisualizer(tuning = TUNING): PillVisualizer {
  const T = tuning;
  const ring = new Float32Array(RING_LEN);
  const barLevel = new Float32Array(BARS / 2);
  const barVel = new Float32Array(BARS / 2);
  const taper = barLevel.map((_, i) => 1 - ((HALF_SPAN - i) / HALF_SPAN) * (1 - T.taper));
  const age = barLevel.map((_, i) => (HALF_SPAN - i) * T.ageStepMs);

  const kFloor = follow(T.floorSmoothMs);
  const kRise = follow(T.topRiseMs);
  const kFall = follow(T.topFallMs);
  const kAttack = follow(T.attackMs);
  const kRelease = follow(T.releaseMs);
  const kVoice = follow(T.voiceRiseMs);
  const kQuiet = follow(T.voiceFallMs);
  const kContrast = follow(T.contrastMs);
  const steadyLen = T.steadyMs / ENVELOPE_WINDOW_MS;

  let written = 0;
  let heard = false;
  let slowDb = 0;
  let blocks: number[] = [];
  let blockMs = 0;
  let topDb = -Infinity;
  let voice = 0;
  let recent: number[] = [];
  let level = 0;
  let slow = 0;
  let readHeadMs = 0;
  let lastFrameAt = 0;

  const writeHeadMs = () => written * ENVELOPE_WINDOW_MS;

  function sampleAt(ms: number): number {
    const at = Math.min(Math.max(ms / ENVELOPE_WINDOW_MS, 0), written - 1);
    if (written === 0) return 0;
    const i = Math.floor(at);
    const a = ring[i % RING_LEN];
    const b = ring[Math.min(i + 1, written - 1) % RING_LEN];
    return a + (b - a) * (at - i);
  }

  function hear(value: number, speech: boolean): number {
    voice += speech ? (1 - voice) * kVoice : -voice * kQuiet;
    // Pure zeros are a muted or still-opening microphone. They say nothing about the room.
    if (value <= 0) return 0;
    const db = toDb(value);
    if (!heard) {
      heard = true;
      slowDb = db;
      blocks = [db];
    }
    slowDb += (db - slowDb) * kFloor;
    blockMs += ENVELOPE_WINDOW_MS;
    if (blockMs >= T.floorBlockMs) {
      blockMs = 0;
      blocks.push(slowDb);
      if (blocks.length > T.floorBlocks) blocks.shift();
    } else {
      blocks[blocks.length - 1] = Math.min(blocks[blocks.length - 1], slowDb);
    }
    recent.push(slowDb);
    if (recent.length > steadyLen) recent.shift();
    if (recent.length >= steadyLen) {
      const least = Math.min(...recent);
      if (Math.max(...recent) - least < T.steadyDb) blocks = blocks.map((b) => Math.max(b, least));
    }
    const open = Math.min(...blocks) + T.marginDb;
    if (db > open) {
      if (topDb < open) topDb = db;
      else topDb += (db - topDb) * (db > topDb ? kRise : kFall);
    }
    const high = Math.max(topDb + T.headroomDb, open + T.leastRangeDb);
    const low = Math.max(open, high - T.rangeDb);
    const part = Math.min(Math.max((db - low) / (high - low), 0), 1);
    return part ** T.curve * (T.unvoiced + (1 - T.unvoiced) * voice);
  }

  return {
    pushEnvelope(samples, speech = true) {
      for (let i = 0; i < samples.length; i++) {
        const now = hear(samples[i], speech);
        slow += (now - slow) * kContrast;
        const next = Math.min(1, Math.max(0, now + (now - slow) * T.contrast * voice));
        level += (next - level) * (next > level ? kAttack : kRelease);
        ring[written % RING_LEN] = level;
        written++;
      }
    },

    step(nowMs) {
      if (!lastFrameAt) lastFrameAt = nowMs;
      const dt = Math.min(nowMs - lastFrameAt, 50);
      lastFrameAt = nowMs;
      const wanted = writeHeadMs() - T.latencyMs;
      readHeadMs += dt;
      readHeadMs += (wanted - readHeadMs) * (Math.abs(wanted - readHeadMs) > 200 ? 1 : RESYNC_RATE);
      readHeadMs = Math.min(readHeadMs, writeHeadMs());

      const s = dt / 1000;
      const decay = Math.exp(-T.springOmega * s);
      const next: number[] = new Array(BARS);
      for (let i = 0; i < BARS / 2; i++) {
        const target = sampleAt(readHeadMs - age[i]) * taper[i];
        const off = barLevel[i] - target;
        const push = barVel[i] + T.springOmega * off;
        const left = (off + push * s) * decay;
        barLevel[i] = target + left;
        barVel[i] = push * decay - T.springOmega * left;
        next[i] = BAR_MIN_H + Math.min(Math.max(barLevel[i], 0), 1) * (BAR_MAX_H - BAR_MIN_H);
        next[BARS - 1 - i] = next[i];
      }
      return next;
    },

    reset() {
      ring.fill(0);
      barLevel.fill(0);
      barVel.fill(0);
      written = 0;
      heard = false;
      blocks = [];
      blockMs = 0;
      topDb = -Infinity;
      voice = 0;
      recent = [];
      level = 0;
      slow = 0;
      readHeadMs = 0;
      lastFrameAt = 0;
    },
  };
}
