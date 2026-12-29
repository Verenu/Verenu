//! Port of `src/lib/pill/springs.ts`. Every moving value lives in one flat field
//! of springs, and a new state only writes new targets.

/// How a value moves: angular frequency in rad/s, and damping. 1 settles without overshoot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Feel {
    Grow, Shrink, Fold, Open, Ink0, Ink1, Ink2, Ink3, Voice, Glow, Enter, Leave, FadeIn, FadeOut, Move, Tint, Fly, Flip,
}

const FEELS: [(f64, f64); 18] = [
    (18.5, 0.82), (23.0, 0.9), (33.0, 0.92), (15.5, 0.84), (28.0, 0.84), (26.0, 0.84), (24.0, 0.84), (22.0, 0.84),
    (85.0, 1.0), (30.0, 1.0), (40.0, 1.0), (46.0, 1.0), (28.0, 1.0), (70.0, 1.0), (26.0, 0.9), (26.0, 1.0),
    (13.0, 0.86), (20.0, 0.72),
];

pub(super) const INK: [Feel; 4] = [Feel::Ink0, Feel::Ink1, Feel::Ink2, Feel::Ink3];

pub(super) struct Springs<const N: usize> {
    pub(super) position: [f64; N],
    pub(super) velocity: [f64; N],
    pub(super) target: [f64; N],
    /// How close counts as arrived.
    pub(super) near: [f64; N],
    /// Values that never stop on their own, like the voice, do not keep the pill "moving".
    pub(super) ambient: [bool; N],
    feel: [Feel; N],
}

impl<const N: usize> Springs<N> {
    pub(super) fn new() -> Self {
        Self {
            position: [0.0; N],
            velocity: [0.0; N],
            target: [0.0; N],
            near: [0.05; N],
            ambient: [false; N],
            feel: [Feel::Grow; N],
        }
    }

    pub(super) fn aim(&mut self, i: usize, to: f64, feel: Feel) {
        self.target[i] = to;
        self.feel[i] = feel;
    }

    pub(super) fn snap(&mut self, i: usize, to: f64) {
        self.target[i] = to;
        self.position[i] = to;
        self.velocity[i] = 0.0;
    }

    /// Moves everything by `dt` seconds with the exact solution. Returns whether the pill is at rest.
    pub(super) fn advance(&mut self, dt: f64) -> bool {
        let steps = FEELS.map(|(omega, damping)| {
            let decay = (-damping * omega * dt).exp();
            if damping >= 1.0 {
                [decay * (1.0 + omega * dt), decay * dt, -decay * omega * omega * dt, decay * (1.0 - omega * dt)]
            } else {
                let d = omega * (1.0 - damping * damping).sqrt();
                let (sin, cos) = (d * dt).sin_cos();
                let r = damping * omega / d;
                [decay * (cos + r * sin), decay * sin / d, -decay * omega * omega / d * sin, decay * (cos - r * sin)]
            }
        });
        let mut still = true;
        for i in 0..N {
            let x = self.position[i] - self.target[i];
            let s = self.velocity[i];
            if x == 0.0 && s == 0.0 {
                continue;
            }
            let [a, b, c, d] = steps[self.feel[i] as usize];
            let (next_x, next_s) = (a * x + b * s, c * x + d * s);
            let near = self.near[i];
            if next_x.abs() < near && next_s.abs() < near * 24.0 {
                self.position[i] = self.target[i];
                self.velocity[i] = 0.0;
            } else {
                self.position[i] = self.target[i] + next_x;
                self.velocity[i] = next_s;
                if !self.ambient[i] {
                    still = false;
                }
            }
        }
        still
    }
}

/// `Math.round`: halves go up, also below zero.
pub(super) fn round(value: f64) -> f64 {
    // Adding a half first would lift a value just below one.
    let whole = value.floor();
    if value - whole >= 0.5 { whole + 1.0 } else { whole }
}
