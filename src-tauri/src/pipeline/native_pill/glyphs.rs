//! Port of `src/lib/pill/glyphs.ts`: the twelve strokes that are the pill's only ink.
use std::f64::consts::PI;

pub(super) const STROKES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "lowercase"))]
pub(super) enum Glyph {
    Row, Column, Stack, Dial, Spokes, Ring, Check, Bang, Flat, Broken, Micoff,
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
/// Seconds until strokes that leave the ring are straight.
pub(super) const UNBEND: f64 = 0.12;

/// A stroke on the ring, which follows the circle and passes its light on to the next one, as
/// short lines with their glow. `bend` of 1 is the full circle, 0 a straight line.
pub(super) fn bent(i: usize, [x, y]: [f64; 2], angle: f64, half: f64, bend: f64, glow: impl Fn(usize) -> f64) -> [([[f64; 2]; 2], f64); BITS] {
    let (radius, around) = (x.hypot(y), y.atan2(x));
    let along = (angle - around).sin();
    let round = bend * (1.0 - (radius - RADIUS).abs() / 1.5).max(0.0) * along * along;
    let at = |part: f64| {
        let (sin, cos) = (around + along.signum() * part * half / radius.max(1.0)).sin_cos();
        let mixed = |straight: f64, circle: f64| straight + (circle - straight) * round;
        [mixed(x + angle.cos() * part * half, cos * radius), mixed(y + angle.sin() * part * half, sin * radius)]
    };
    std::array::from_fn(|bit| {
        let part = |edge: usize| (bit + edge) as f64 / BITS as f64 * 2.0 - 1.0;
        let middle = (part(0) + part(1)) / 2.0 * along.signum() * half / RADIUS;
        // The strokes are numbered against the clock.
        let next = if middle > 0.0 { (i + STROKES - 1) % STROKES } else { (i + 1) % STROKES };
        let own = glow(i);
        ([at(part(0)), at(part(1))], own + (glow(next) - own) * round * middle.abs() * STROKES as f64 / (PI * 2.0))
    })
}

/// Where a stroke comes on the clock, counted clockwise from twelve.
pub(super) fn clockwise(i: usize) -> usize {
    (20 - i) % STROKES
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
        }
    })
}
