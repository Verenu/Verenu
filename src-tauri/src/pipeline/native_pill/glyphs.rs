//! Port of `src/lib/pill/glyphs.ts`: the twelve strokes that are the pill's only ink.
use std::f64::consts::PI;

pub(super) const STROKES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "lowercase"))]
pub(super) enum Glyph {
    Row, Column, Stack, Dial, Spokes, Ring, Check, Bang, Flat, Broken, Micoff, Silent, Sound,
}

/// Where a stroke rests, from the glyph's centre.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stroke {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) angle: f64,
    pub(super) half: f64,
    pub(super) thickness: f64,
    pub(super) strength: f64,
}

const fn stroke(x: f64, y: f64, angle: f64, half: f64, thickness: f64) -> Stroke {
    Stroke { x, y, angle, half, thickness, strength: 1.0 }
}

fn line(x1: f64, y1: f64, x2: f64, y2: f64, thickness: f64) -> Stroke {
    stroke((x1 + x2) / 2.0, (y1 + y2) / 2.0, (y2 - y1).atan2(x2 - x1), (x2 - x1).hypot(y2 - y1) / 2.0, thickness)
}

/// The `i`th of `n` equal pieces of a line.
fn piece([x1, y1, x2, y2]: [f64; 4], n: usize, i: usize, thickness: f64) -> Stroke {
    let (n, i) = (n as f64, i as f64);
    line(
        x1 + (x2 - x1) * i / n,
        y1 + (y2 - y1) * i / n,
        x1 + (x2 - x1) * (i + 1.0) / n,
        y1 + (y2 - y1) * (i + 1.0) / n,
        thickness,
    )
}

/// How far the strokes of the ring are from its centre.
const RADIUS: f64 = 6.2;
/// Short lines that a bent stroke is drawn with.
const BITS: usize = 5;
/// Seconds in which strokes bend into the ring, or out of it.
pub(super) const BEND_TIME: f64 = 0.12;

/// A stroke on the ring, see `bent`.
pub(super) struct Bent {
    /// The short lines it is made of. Together they are one line.
    pub(super) lines: [[[f64; 2]; 2]; BITS],
    /// The glow of each, to lay over that line as strong as `flow`.
    pub(super) light: [f64; BITS],
    pub(super) flow: f64,
}

/// A stroke on the ring follows the circle, and passes its light on to the next one. `bend` of 1
/// is the full circle, 0 a straight line. With less bend nothing jumps.
pub(super) fn bent(i: usize, [x, y]: [f64; 2], angle: f64, half: f64, bend: f64, glow: impl Fn(usize) -> f64) -> Bent {
    let (radius, around) = (x.hypot(y), y.atan2(x));
    let along = (angle - around).sin();
    let round = bend * (1.0 - (radius - RADIUS).abs() / 1.5).max(0.0) * along * along;
    let point = |edge: usize| {
        let part = edge as f64 / BITS as f64 * 2.0 - 1.0;
        let (sin, cos) = (around + along.signum() * part * half / radius.max(1.0)).sin_cos();
        let mixed = |straight: f64, circle: f64| straight + (circle - straight) * round;
        [mixed(x + angle.cos() * part * half, cos * radius), mixed(y + angle.sin() * part * half, sin * radius)]
    };
    // How much of its share of the circle the stroke fills.
    let full = (half * STROKES as f64 / (PI * RADIUS)).min(1.0);
    let light = |bit: usize| {
        let middle = ((bit as f64 + 0.5) / BITS as f64 * 2.0 - 1.0) * along.signum() * full;
        // The strokes are numbered against the clock.
        let next = if middle > 0.0 { (i + STROKES - 1) % STROKES } else { (i + 1) % STROKES };
        glow(i) + (glow(next) - glow(i)) * middle.abs() / 2.0
    };
    Bent { lines: std::array::from_fn(|bit| [point(bit), point(bit + 1)]), light: std::array::from_fn(light), flow: round * full }
}

/// Where a stroke comes on the clock, counted clockwise from twelve.
pub(super) fn clockwise(i: usize) -> usize {
    (20 - i) % STROKES
}

/// A loudspeaker, open towards its right side.
const SPEAKER: [[f64; 2]; 8] = [[-7.0, -2.3], [-4.4, -2.3], [-1.0, -5.2], [-1.0, 0.0], [-1.0, 5.2], [-4.4, 2.3], [-7.0, 2.3], [-7.0, -2.3]];
/// The strokes beside it: a cross while it is silent, and the waves that the cross turns into.
const CROSS: [[f64; 4]; 5] = [[2.0, -2.5, 4.5, 0.0], [4.5, 0.0, 7.0, 2.5], [7.0, -2.5, 4.5, 0.0], [4.5, 0.0, 2.0, 2.5], [4.5, 0.0, 4.5, 0.0]];
const WAVES: [[f64; 3]; 5] = [[4.4, -0.75, 0.0], [4.4, 0.0, 0.75], [8.0, -0.85, -0.28], [8.0, -0.28, 0.28], [8.0, 0.28, 0.85]];

fn speaker(i: usize, silent: bool) -> Stroke {
    let [x1, y1, x2, y2] = if i < 7 {
        let ([x1, y1], [x2, y2]) = (SPEAKER[i], SPEAKER[i + 1]);
        [x1, y1, x2, y2]
    } else if silent {
        CROSS[i - 7]
    } else {
        let [radius, from, to] = WAVES[i - 7];
        [from.cos() * radius - 1.0, from.sin() * radius, to.cos() * radius - 1.0, to.sin() * radius]
    };
    // Quieter than the marks of a dictation, because it is not about one.
    Stroke { strength: if silent { 0.74 } else { 1.0 }, ..line(x1, y1, x2, y2, 1.6) }
}

/// `bar` and `pitch` come from the monitor's pixel grid, so bars stay crisp.
pub(super) fn glyph(name: Glyph, bar: f64, pitch: f64) -> [Stroke; STROKES] {
    let offset = |i: usize| (i as f64 - (STROKES as f64 - 1.0) / 2.0) * pitch;
    std::array::from_fn(|i| {
        let clock = PI - (i as f64 + 0.5) * PI * 2.0 / STROKES as f64;
        let round = |radius: f64, angle: f64, half: f64, thickness: f64| stroke(clock.cos() * radius, clock.sin() * radius, angle, half, thickness);
        match name {
            Glyph::Row => stroke(offset(i), 0.0, PI / 2.0, 0.0, bar),
            Glyph::Column => stroke(0.0, offset(i), 0.0, 0.0, bar),
            // The middle six, where there is only room for a short stack.
            Glyph::Stack => Stroke {
                strength: if (3..=8).contains(&i) { 1.0 } else { 0.0 },
                ..stroke(0.0, offset(i.clamp(3, 8)), 0.0, 0.0, bar)
            },
            // Twelve dots that join into a ring as a model loads.
            Glyph::Dial => round(6.2, clock - PI / 2.0, 0.0, 1.6),
            Glyph::Spokes => round(5.8, clock, 1.2, 1.6),
            Glyph::Ring => round(6.2, clock - PI / 2.0, 1.62, 1.6),
            Glyph::Check if i < 4 => piece([-5.0, 0.3, -1.6, 3.8], 4, i, 2.0),
            Glyph::Check => piece([-1.6, 3.8, 5.2, -3.8], 8, i - 4, 2.0),
            Glyph::Bang if i < 9 => piece([0.0, -5.6, 0.0, 1.1], 9, i, 2.1),
            Glyph::Bang => stroke(0.0, 5.2, PI / 2.0, 0.05, 2.4),
            Glyph::Flat => piece([-5.5, 0.0, 5.5, 0.0], 12, i, 2.0),
            Glyph::Broken if i < 6 => piece([-6.5, 0.0, -2.0, 0.0], 6, i, 2.0),
            Glyph::Broken => piece([2.0, 0.0, 6.5, 0.0], 6, i - 6, 2.0),
            Glyph::Micoff if i < 6 => {
                let at = |j: usize| PI - j as f64 * PI / 6.0;
                line(at(i).cos() * 5.0, at(i).sin() * 5.0 - 0.8, at(i + 1).cos() * 5.0, at(i + 1).sin() * 5.0 - 0.8, 1.5)
            }
            Glyph::Micoff if i == 6 => line(0.0, 4.2, 0.0, 6.8, 1.5),
            Glyph::Micoff if i == 7 => stroke(0.0, -2.7, PI / 2.0, 2.0, 4.4),
            Glyph::Micoff => piece([-6.6, -6.6, 6.6, 6.6], 4, i - 8, 1.6),
            Glyph::Silent => speaker(i, true),
            Glyph::Sound => speaker(i, false),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_bends_into_the_ring_without_a_jump() {
        let Stroke { x, y, angle, half, .. } = glyph(Glyph::Ring, 3.0, 5.0)[2];
        let bend = |bend: f64| bent(2, [x, y], angle, half, bend, |i| i as f64);
        let points = |bent: &Bent| bent.lines.as_flattened().to_vec();
        assert!(points(&bend(1.0)).iter().all(|[x, y]| (x.hypot(*y) - RADIUS).abs() < 1e-6));
        let barely = bend(1e-6);
        assert!(barely.flow < 1e-5);
        assert!((barely.lines[0][0][0] - (x - angle.cos() * half)).abs() < 1e-5);
    }
}
