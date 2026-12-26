/** Decides what the pill says about the microphone, without flickering. */
export type AudioStatus = 'starting' | 'healthy' | 'weak' | 'unheard' | 'muted';

const START_GRACE_MS = 800;
const ZERO_DEBOUNCE_MS = 600;
const STABLE_MS = 900;
const ZERO_RMS = 0.00001;
const MIN_SIGNAL_RMS = 0.0008;
const NOISE_SEED_RMS = 0.0002;
const NOISE_MULTIPLIER = 2.5;

export function createAudioStatus(onChange: (status: AudioStatus) => void) {
  let running = false;
  let status: AudioStatus = 'starting';
  let level = 0;
  let speech = false;
  let silent = false;
  let noiseFloor = NOISE_SEED_RMS;
  let startedAt = 0;
  let candidate: AudioStatus | null = null;
  let candidateAt = 0;
  let graceTimer: ReturnType<typeof setTimeout> | undefined;
  let zeroTimer: ReturnType<typeof setTimeout> | undefined;
  let stableTimer: ReturnType<typeof setTimeout> | undefined;

  function clearTimers() {
    clearTimeout(graceTimer);
    clearTimeout(zeroTimer);
    clearTimeout(stableTimer);
    graceTimer = zeroTimer = stableTimer = undefined;
  }

  function reset() {
    clearTimers();
    level = 0;
    speech = silent = false;
    noiseFloor = NOISE_SEED_RMS;
    candidate = null;
    commit('starting');
  }

  function commit(next: AudioStatus) {
    candidate = null;
    clearTimeout(stableTimer);
    stableTimer = undefined;
    if (status === next) return;
    status = next;
    onChange(status);
  }

  function desired(now: number): AudioStatus {
    if (!speech && now - startedAt < START_GRACE_MS) return 'starting';
    if (silent) return 'muted';
    if (speech) return 'healthy';
    return level >= Math.max(MIN_SIGNAL_RMS, noiseFloor * NOISE_MULTIPLIER) ? 'weak' : 'unheard';
  }

  function refresh(immediate = false) {
    if (!running) return;
    const now = performance.now();
    const next = desired(now);
    if (immediate || next === status) return commit(next);
    if (candidate !== next) {
      candidate = next;
      candidateAt = now;
    }
    const wait = STABLE_MS - (now - candidateAt);
    if (wait <= 0) return commit(next);
    stableTimer ??= setTimeout(() => {
      stableTimer = undefined;
      refresh();
    }, wait);
  }

  return {
    start() {
      reset();
      running = true;
      startedAt = performance.now();
      graceTimer = setTimeout(refresh, START_GRACE_MS);
    },
    stop() {
      running = false;
      reset();
    },
    level(value: number) {
      if (!running) return;
      level = Number.isFinite(value) ? Math.max(0, value) : 0;
      if (level <= ZERO_RMS) {
        zeroTimer ??= setTimeout(() => {
          silent = true;
          refresh(true);
        }, ZERO_DEBOUNCE_MS);
        return;
      }
      clearTimeout(zeroTimer);
      zeroTimer = undefined;
      silent = false;
      if (!speech) noiseFloor += (level - noiseFloor) * (level < noiseFloor ? 0.25 : 0.03);
      refresh(speech && status === 'muted');
    },
    speech() {
      if (!running) return;
      clearTimeout(zeroTimer);
      zeroTimer = undefined;
      silent = false;
      speech = true;
      refresh(true);
    },
    get heard() {
      return speech;
    },
  };
}

export function describeAudioStatus(status: AudioStatus) {
  switch (status) {
    case 'healthy': return 'Speech detected';
    case 'weak': return 'Audio is present, but speech detection is marginal';
    case 'unheard': return 'Speech has not been detected';
    case 'muted': return 'No microphone input';
    default: return 'Listening for speech';
  }
}
