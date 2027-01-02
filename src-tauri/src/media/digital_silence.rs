use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const DIGITAL_SILENCE_EPS: f32 = 1.0 / 32768.0;

const MUTE_SILENT_FRACTION: f64 = 0.98;
const UNMUTE_SILENT_FRACTION: f64 = 0.90;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilenceTransition {
    BecameMuted,
    BecameUnmuted,
}

#[derive(Debug, Clone, Copy)]
struct ChunkStat {
    at: Instant,
    silent: u32,
    total: u32,
    abs_max: f32,
}

#[derive(Debug, Clone)]
pub struct DigitalSilenceDetector {
    window: Duration,
    mute: MuteDebouncer,
    chunks: VecDeque<ChunkStat>,
    silent_count: u64,
    total_count: u64,
    abs_max: f32,
}

impl DigitalSilenceDetector {
    pub fn new(window: Duration, debounce: Duration) -> Self {
        Self {
            window,
            mute: MuteDebouncer::new(debounce),
            chunks: VecDeque::new(),
            silent_count: 0,
            total_count: 0,
            abs_max: 0.0,
        }
    }

    pub fn push(
        &mut self,
        magnitudes: impl Iterator<Item = f32>,
        now: Instant,
    ) -> Option<SilenceTransition> {
        let mut chunk = ChunkStat { at: now, silent: 0, total: 0, abs_max: 0.0 };
        for magnitude in magnitudes {
            chunk.total += 1;
            chunk.abs_max = chunk.abs_max.max(magnitude);
            chunk.silent += u32::from(magnitude <= DIGITAL_SILENCE_EPS);
        }
        if chunk.total > 0 {
            self.chunks.push_back(chunk);
            self.silent_count += u64::from(chunk.silent);
            self.total_count += u64::from(chunk.total);
            self.abs_max = self.abs_max.max(chunk.abs_max);
        }
        self.prune(now);
        self.evaluate(now)
    }

    fn prune(&mut self, now: Instant) {
        let mut removed = false;
        while let Some(front) = self.chunks.front().copied() {
            if now.saturating_duration_since(front.at) <= self.window {
                break;
            }
            self.chunks.pop_front();
            self.silent_count = self.silent_count.saturating_sub(u64::from(front.silent));
            self.total_count = self.total_count.saturating_sub(u64::from(front.total));
            removed = true;
        }
        if removed {
            self.abs_max = self.chunks.iter().map(|c| c.abs_max).fold(0.0f32, f32::max);
        }
    }

    fn evaluate(&mut self, now: Instant) -> Option<SilenceTransition> {
        if self.total_count == 0 {
            return None;
        }
        let silent_fraction = self.silent_count as f64 / self.total_count as f64;
        let looks_muted = silent_fraction >= MUTE_SILENT_FRACTION;
        let looks_unmuted =
            self.abs_max > DIGITAL_SILENCE_EPS && silent_fraction < UNMUTE_SILENT_FRACTION;
        let want_muted = if self.mute.last_stable == Some(true) {
            !looks_unmuted
        } else {
            looks_muted
        };

        self.mute.observe(want_muted, now).map(|muted| {
            if muted {
                SilenceTransition::BecameMuted
            } else {
                SilenceTransition::BecameUnmuted
            }
        })
    }
}

#[derive(Debug, Clone)]
pub struct MuteDebouncer {
    debounce: Duration,
    last_stable: Option<bool>,
    pending: Option<(bool, Instant)>,
}

impl MuteDebouncer {
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            last_stable: None,
            pending: None,
        }
    }

    pub fn seed(&mut self, muted: bool) {
        self.last_stable = Some(muted);
        self.pending = None;
    }

    pub fn observe(&mut self, muted: bool, now: Instant) -> Option<bool> {
        let Some(last) = self.last_stable else {
            self.last_stable = Some(muted);
            return None;
        };
        if muted == last {
            self.pending = None;
            return None;
        }
        match self.pending {
            Some((target, since)) if target == muted => {
                if now.saturating_duration_since(since) < self.debounce {
                    return None;
                }
                self.pending = None;
                self.last_stable = Some(muted);
                Some(muted)
            }
            _ => {
                self.pending = Some((muted, now));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detector() -> DigitalSilenceDetector {
        DigitalSilenceDetector::new(Duration::from_millis(200), Duration::from_millis(100))
    }

    #[test]
    fn whisper_quiet_noise_is_not_muted() {
        let start = Instant::now();
        let mut det = detector();
        for millis in [0, 50, 150, 250] {
            let quiet = std::iter::repeat_n(0.001, 2048);
            assert!(det.push(quiet, start + Duration::from_millis(millis)).is_none());
        }
        assert_eq!(det.mute.last_stable, Some(false));
    }

    #[test]
    fn mute_and_unmute_need_sustained_evidence() {
        let start = Instant::now();
        let mut det = detector();
        let mut push = |silent: usize, loud: usize, magnitude: f32, millis: u64| {
            let samples = std::iter::repeat_n(0.0, silent).chain(std::iter::repeat_n(magnitude, loud));
            det.push(samples, start + Duration::from_millis(millis))
        };
        assert_eq!(push(0, 256, 0.01, 0), None);
        assert_eq!(push(4096, 0, 0.0, 50), None);
        assert_eq!(push(4096, 0, 0.0, 220), None);
        assert_eq!(push(4096, 0, 0.0, 330), Some(SilenceTransition::BecameMuted));
        assert_eq!(push(999, 1, 0.05, 340), None, "one click is not speech");
        assert_eq!(push(0, 4096, 0.02, 350), None);
        assert_eq!(push(0, 4096, 0.02, 560), Some(SilenceTransition::BecameUnmuted));
    }

    #[test]
    fn mute_debouncer_ignores_seed_and_short_glitches() {
        let start = Instant::now();
        let mut deb = MuteDebouncer::new(Duration::from_millis(120));
        deb.seed(true);
        assert!(deb.observe(false, start).is_none());
        assert!(deb
            .observe(false, start + Duration::from_millis(50))
            .is_none());
        assert!(deb
            .observe(true, start + Duration::from_millis(60))
            .is_none());
        assert!(deb
            .observe(false, start + Duration::from_millis(70))
            .is_none());
        assert_eq!(
            deb.observe(false, start + Duration::from_millis(200)),
            Some(false)
        );
    }
}
