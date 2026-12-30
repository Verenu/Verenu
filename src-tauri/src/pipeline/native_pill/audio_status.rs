//! Port of `src/lib/pill/audioStatus.ts`: decides what the pill says about the
//! microphone, without flickering.
const START_GRACE_MS: f64 = 800.0;
const ZERO_DEBOUNCE_MS: f64 = 600.0;
const STABLE_MS: f64 = 900.0;
const ZERO_RMS: f64 = 0.00001;
const MIN_SIGNAL_RMS: f64 = 0.0008;
const NOISE_SEED_RMS: f64 = 0.0002;
const NOISE_MULTIPLIER: f64 = 2.5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Starting,
    Healthy,
    Weak,
    Unheard,
    Muted,
}

impl Status {
    /// For a screen reader.
    pub(super) fn describe(self) -> &'static str {
        match self {
            Self::Healthy => "Speech detected",
            Self::Weak => "Audio is present, but speech detection is marginal",
            Self::Unheard => "Speech has not been detected",
            Self::Muted => "No microphone input",
            Self::Starting => "Listening for speech",
        }
    }
}

/// Every call that can change the status returns the new one if it did.
#[derive(Default)]
pub(super) struct AudioStatus {
    running: bool,
    status: Status,
    level: f64,
    speech: bool,
    silent: bool,
    noise_floor: f64,
    started_at: f64,
    candidate: Option<(Status, f64)>,
    grace: Option<f64>,
    zero: Option<f64>,
    stable: Option<f64>,
}

impl AudioStatus {
    fn reset(&mut self) -> Option<Status> {
        let status = self.status;
        *self = Self { status, noise_floor: NOISE_SEED_RMS, ..Self::default() };
        self.commit(Status::Starting)
    }

    fn commit(&mut self, next: Status) -> Option<Status> {
        self.candidate = None;
        self.stable = None;
        (std::mem::replace(&mut self.status, next) != next).then_some(next)
    }

    fn desired(&self, now: f64) -> Status {
        if !self.speech && now - self.started_at < START_GRACE_MS {
            Status::Starting
        } else if self.silent {
            Status::Muted
        } else if self.speech {
            Status::Healthy
        } else if self.level >= MIN_SIGNAL_RMS.max(self.noise_floor * NOISE_MULTIPLIER) {
            Status::Weak
        } else {
            Status::Unheard
        }
    }

    fn refresh(&mut self, now: f64, immediate: bool) -> Option<Status> {
        if !self.running {
            return None;
        }
        let next = self.desired(now);
        if immediate || next == self.status {
            return self.commit(next);
        }
        let since = match self.candidate {
            Some((status, since)) if status == next => since,
            _ => {
                self.candidate = Some((next, now));
                now
            }
        };
        let wait = STABLE_MS - (now - since);
        if wait <= 0.0 {
            return self.commit(next);
        }
        self.stable.get_or_insert(now + wait);
        None
    }

    pub(super) fn start(&mut self, now: f64) -> Option<Status> {
        let changed = self.reset();
        self.running = true;
        self.started_at = now;
        self.grace = Some(now + START_GRACE_MS);
        changed
    }

    pub(super) fn stop(&mut self) -> Option<Status> {
        self.reset()
    }

    pub(super) fn level(&mut self, now: f64, value: f32) -> Option<Status> {
        if !self.running {
            return None;
        }
        self.level = if value.is_finite() { f64::from(value).max(0.0) } else { 0.0 };
        if self.level <= ZERO_RMS {
            self.zero.get_or_insert(now + ZERO_DEBOUNCE_MS);
            return None;
        }
        self.zero = None;
        self.silent = false;
        if !self.speech {
            self.noise_floor += (self.level - self.noise_floor) * if self.level < self.noise_floor { 0.17 } else { 0.02 };
        }
        self.refresh(now, self.speech && self.status == Status::Muted)
    }

    pub(super) fn speech(&mut self, now: f64) -> Option<Status> {
        if !self.running {
            return None;
        }
        self.zero = None;
        self.silent = false;
        self.speech = true;
        self.refresh(now, true)
    }

    pub(super) fn next_timer(&self) -> Option<f64> {
        [self.grace, self.zero, self.stable].into_iter().flatten().filter(|at| at.is_finite()).reduce(f64::min)
    }

    /// Runs the one timer that is due first.
    pub(super) fn fire(&mut self, now: f64) -> Option<Status> {
        let first = self.next_timer()?;
        if self.grace == Some(first) {
            self.grace = None;
            self.refresh(now, false)
        } else if self.zero == Some(first) {
            // It stays set, so silence is only counted once until there is a sound again.
            self.zero = Some(f64::INFINITY);
            self.silent = true;
            self.refresh(now, true)
        } else {
            self.stable = None;
            self.refresh(now, false)
        }
    }
}
