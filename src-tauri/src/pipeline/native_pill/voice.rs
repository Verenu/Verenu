//! Port of `src/lib/pillVisualizer.ts`: turns the microphone's level into the
//! pill's voice bars. The numbers were chosen by `scripts/pill-motion`, so change
//! them there first.
use std::collections::VecDeque;

pub(super) const BARS: usize = 12;
const HALF: usize = BARS / 2;
const HALF_SPAN: f64 = (BARS as f64 - 1.0) / 2.0;
pub(super) const BAR_MIN_H: f64 = 3.0;
const BAR_MAX_H: f64 = 20.0;
const WINDOW_MS: f64 = 10.0;

const FLOOR_BLOCK_MS: f64 = 350.0;
const FLOOR_BLOCKS: usize = 10;
const FLOOR_SMOOTH_MS: f64 = 40.0;
const MARGIN_DB: f64 = 4.0;
const TOP_RISE_MS: f64 = 80.0;
const TOP_FALL_MS: f64 = 750.0;
const HEADROOM_DB: f64 = 5.0;
const RANGE_DB: f64 = 20.0;
const LEAST_RANGE_DB: f64 = 14.0;
const CURVE: f64 = 1.2;
const STEADY: usize = 50;
const STEADY_DB: f64 = 4.5;
const VOICE_RISE_MS: f64 = 8.0;
const VOICE_FALL_MS: f64 = 700.0;
const UNVOICED: f64 = 0.15;
const CONTRAST: f64 = 0.7;
const CONTRAST_MS: f64 = 200.0;
const ATTACK_MS: f64 = 24.0;
const RELEASE_MS: f64 = 70.0;
const AGE_STEP_MS: f64 = 40.0;
const LATENCY_MS: f64 = 14.0;
const SPRING_OMEGA: f64 = 55.0;
const TAPER: f64 = 0.72;

const SILENT_DB: f64 = -120.0;
const RING: usize = 128;
const RESYNC_RATE: f64 = 0.06;

fn follow(tau_ms: f64) -> f64 {
    1.0 - (-WINDOW_MS / tau_ms).exp()
}

fn least(values: impl IntoIterator<Item = f64>) -> f64 {
    values.into_iter().fold(f64::INFINITY, f64::min)
}

pub(super) struct Voice {
    ring: [f32; RING],
    bar_level: [f32; HALF],
    bar_speed: [f32; HALF],
    written: usize,
    heard: bool,
    slow_db: f64,
    blocks: VecDeque<f64>,
    block_ms: f64,
    top_db: f64,
    voice: f64,
    recent: VecDeque<f64>,
    level: f64,
    slow: f64,
    read_head_ms: f64,
    last_frame_at: f64,
}

impl Voice {
    pub(super) fn new() -> Self {
        Self {
            ring: [0.0; RING],
            bar_level: [0.0; HALF],
            bar_speed: [0.0; HALF],
            written: 0,
            heard: false,
            slow_db: 0.0,
            blocks: VecDeque::new(),
            block_ms: 0.0,
            top_db: f64::NEG_INFINITY,
            voice: 0.0,
            recent: VecDeque::new(),
            level: 0.0,
            slow: 0.0,
            read_head_ms: 0.0,
            last_frame_at: 0.0,
        }
    }

    fn write_head_ms(&self) -> f64 {
        self.written as f64 * WINDOW_MS
    }

    fn sample_at(&self, ms: f64) -> f64 {
        if self.written == 0 {
            return 0.0;
        }
        let at = (ms / WINDOW_MS).max(0.0).min(self.written as f64 - 1.0);
        let i = at.floor() as usize;
        let a = f64::from(self.ring[i % RING]);
        let b = f64::from(self.ring[(i + 1).min(self.written - 1) % RING]);
        a + (b - a) * (at - i as f64)
    }

    fn hear(&mut self, value: f64, speech: bool) -> f64 {
        self.voice += if speech { (1.0 - self.voice) * follow(VOICE_RISE_MS) } else { -self.voice * follow(VOICE_FALL_MS) };
        // Pure zeros are a muted or still-opening microphone. They say nothing about the room.
        if value <= 0.0 {
            return 0.0;
        }
        let db = (20.0 * value.log10()).max(SILENT_DB);
        if !self.heard {
            self.heard = true;
            self.slow_db = db;
            self.blocks.clear();
            self.blocks.push_back(db);
        }
        self.slow_db += (db - self.slow_db) * follow(FLOOR_SMOOTH_MS);
        self.block_ms += WINDOW_MS;
        if self.block_ms >= FLOOR_BLOCK_MS {
            self.block_ms = 0.0;
            self.blocks.push_back(self.slow_db);
            if self.blocks.len() > FLOOR_BLOCKS {
                self.blocks.pop_front();
            }
        } else if let Some(last) = self.blocks.back_mut() {
            *last = last.min(self.slow_db);
        }
        self.recent.push_back(self.slow_db);
        if self.recent.len() > STEADY {
            self.recent.pop_front();
        }
        if self.recent.len() >= STEADY {
            let low = least(self.recent.iter().copied());
            let high = self.recent.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if high - low < STEADY_DB {
                self.blocks.iter_mut().for_each(|block| *block = block.max(low));
            }
        }
        let open = least(self.blocks.iter().copied()) + MARGIN_DB;
        if db > open {
            if self.top_db < open {
                self.top_db = db;
            } else {
                self.top_db += (db - self.top_db) * follow(if db > self.top_db { TOP_RISE_MS } else { TOP_FALL_MS });
            }
        }
        let high = (self.top_db + HEADROOM_DB).max(open + LEAST_RANGE_DB);
        let low = open.max(high - RANGE_DB);
        let part = ((db - low) / (high - low)).clamp(0.0, 1.0);
        part.powf(CURVE) * (UNVOICED + (1.0 - UNVOICED) * self.voice)
    }

    /// `speech` is the live speech detector's answer, true when there is none.
    pub(super) fn push(&mut self, samples: &[f32], speech: bool) {
        for sample in samples {
            let now = self.hear(f64::from(*sample), speech);
            self.slow += (now - self.slow) * follow(CONTRAST_MS);
            let next = (now + (now - self.slow) * CONTRAST * self.voice).clamp(0.0, 1.0);
            self.level += (next - self.level) * follow(if next > self.level { ATTACK_MS } else { RELEASE_MS });
            self.ring[self.written % RING] = self.level as f32;
            self.written += 1;
        }
    }

    /// The bars' heights at `now` milliseconds.
    pub(super) fn step(&mut self, now: f64) -> [f64; BARS] {
        if self.last_frame_at == 0.0 {
            self.last_frame_at = now;
        }
        let dt = (now - self.last_frame_at).min(50.0);
        self.last_frame_at = now;
        let wanted = self.write_head_ms() - LATENCY_MS;
        self.read_head_ms += dt;
        self.read_head_ms += (wanted - self.read_head_ms) * if (wanted - self.read_head_ms).abs() > 200.0 { 1.0 } else { RESYNC_RATE };
        self.read_head_ms = self.read_head_ms.min(self.write_head_ms());

        let s = dt / 1000.0;
        let decay = (-SPRING_OMEGA * s).exp();
        let mut next = [0.0; BARS];
        for i in 0..HALF {
            let out = HALF_SPAN - i as f64;
            // The page keeps these in single precision, and so does this.
            let taper = f64::from((1.0 - out / HALF_SPAN * (1.0 - TAPER)) as f32);
            let age = f64::from((out * AGE_STEP_MS) as f32);
            let target = self.sample_at(self.read_head_ms - age) * taper;
            let off = f64::from(self.bar_level[i]) - target;
            let push = f64::from(self.bar_speed[i]) + SPRING_OMEGA * off;
            let left = (off + push * s) * decay;
            self.bar_level[i] = (target + left) as f32;
            self.bar_speed[i] = (push * decay - SPRING_OMEGA * left) as f32;
            next[i] = BAR_MIN_H + f64::from(self.bar_level[i]).clamp(0.0, 1.0) * (BAR_MAX_H - BAR_MIN_H);
            next[BARS - 1 - i] = next[i];
        }
        next
    }
}

/// `pillBarHeight` in `src/lib/pillSizing.ts`.
pub(super) fn bar_height(height: f64, scale: f64, width: f64) -> f64 {
    let rest = 2.0 * (width * scale / 2.0).ceil() / scale;
    rest + (height - BAR_MIN_H) * (BAR_MAX_H - rest) / (BAR_MAX_H - BAR_MIN_H)
}
