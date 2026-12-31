//! Turns one moment of the engine into a picture. It paints what `draw` in
//! `src/lib/pill/engine.ts` and the markup and styles of `PillApp.svelte` show.
use super::engine::{row_at, Engine, ANGLE, BUTTON, CX, CY, FACE, FLIP, GLOW, HALF, INK, ROWS, SHOWN, STALE, THICK, VEIL, WORD, WORDS, X, Y};
use super::glyphs::{bent, STROKES};
use super::icons::{self, boxed};
use super::layout::{Button, Face, Tone, BUTTONS, LINE, RADIUS, ROW};
use super::raster::{Area, Canvas, Paint, Place, Rgb, Round};
use super::text::{Style, Writer};
use super::theme::{Look, HAIRLINE, QUIET};
use std::f64::consts::PI;

const SIDE: f64 = 24.0;
const HOVER_MS: f64 = 140.0;
const PRESS_MS: f64 = 90.0;
const PRESSED: f64 = 0.93;
/// A button grows a little as it appears.
const GROWS: f64 = 0.12;

/// How large an icon is, the box it is drawn in, and how thick its lines are there.
const PLAIN: [f64; 3] = [15.0, 24.0, 2.2];
const MAIN: [f64; 3] = [13.0, 24.0, 2.5];
const SMALL: [f64; 3] = [16.0, 16.0, 1.75];

/// One value that eases to the next, like a CSS transition.
#[derive(Clone, Copy, Debug, Default)]
struct Ease {
    from: f64,
    to: f64,
    since: f64,
    ms: f64,
}

impl Ease {
    fn at(&self, now: f64) -> f64 {
        if self.ms <= 0.0 || now >= self.since + self.ms {
            return self.to;
        }
        self.from + (self.to - self.from) * ease(((now - self.since) / self.ms).clamp(0.0, 1.0))
    }

    fn aim(&mut self, now: f64, to: f64, ms: f64) {
        if self.to != to {
            *self = Self { from: self.at(now), to, since: now, ms };
        }
    }

    fn moves(&self, now: f64) -> bool {
        now < self.since + self.ms
    }
}

/// The curve named `ease` in CSS: cubic-bezier(0.25, 0.1, 0.25, 1).
fn ease(x: f64) -> f64 {
    let curve = |t: f64, a: f64, b: f64| ((1.0 - 3.0 * b + 3.0 * a) * t + 3.0 * b - 6.0 * a) * t * t + 3.0 * a * t;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let t = (low + high) / 2.0;
        if curve(t, 0.25, 0.25) < x { low = t } else { high = t }
    }
    curve((low + high) / 2.0, 0.1, 1.0)
}

/// What the pointer does to the buttons.
#[derive(Default)]
pub(super) struct Touch {
    over: Option<usize>,
    down: Option<usize>,
    hover: [Ease; BUTTONS.len()],
    press: [Ease; BUTTONS.len()],
}

impl Touch {
    fn aim(&mut self, now: f64, reduced: bool) {
        let ms = |ms: f64| if reduced { 0.0 } else { ms };
        for i in 0..BUTTONS.len() {
            self.hover[i].aim(now, if self.over == Some(i) { 1.0 } else { 0.0 }, ms(HOVER_MS));
            let down = self.down == Some(i) && self.over == Some(i) && !reduced;
            self.press[i].aim(now, if down { 1.0 } else { 0.0 }, ms(PRESS_MS));
        }
    }

    /// The pointer is at this point of the canvas, or not on the pill. Returns whether that changes anything.
    pub(super) fn point(&mut self, now: f64, engine: &Engine, at: Option<[f64; 2]>) -> bool {
        let over = at.and_then(|at| button_at(engine, at)).map(|button| button as usize);
        let changed = self.over != over;
        self.over = over;
        self.aim(now, engine.is_reduced());
        changed
    }

    pub(super) fn press(&mut self, now: f64, engine: &Engine) {
        self.down = self.over;
        self.aim(now, engine.is_reduced());
    }

    /// The button that was pressed, if it is let go over the same one.
    pub(super) fn release(&mut self, now: f64, engine: &Engine) -> Option<Button> {
        let down = self.down.take();
        self.aim(now, engine.is_reduced());
        down.filter(|down| self.over == Some(*down) && engine.enabled[*down]).map(|down| BUTTONS[down])
    }

    pub(super) fn moves(&self, now: f64) -> bool {
        self.hover.iter().chain(&self.press).any(|ease| ease.moves(now))
    }
}

/// Where the inside of the capsule is on the canvas, before it is tilted.
fn inside(engine: &Engine) -> [f64; 2] {
    let pose = engine.pose();
    let [x, y] = engine.offset();
    [pose.sx + x, pose.sy + y]
}

/// The capsule can still be turning to a new edge.
fn tilted(engine: &Engine) -> Place {
    let pose = engine.pose();
    if pose.angle == 0.0 {
        return Place::HERE;
    }
    Place::at(pose.dx - pose.px, pose.dy - pose.py).then(Place::around(pose.px, pose.py, pose.angle, 1.0))
}

fn capsule(engine: &Engine) -> Round {
    let pose = engine.pose();
    Round { x: pose.x, y: pose.y, w: pose.w, h: pose.h, r: RADIUS.min(pose.w / 2.0).min(pose.h / 2.0) }
}

/// Where a button is on the canvas now, as x, y, width and height.
pub(super) fn button_box(engine: &Engine, button: Button) -> [f64; 4] {
    if button == Button::Unmute {
        // The whole capsule is this button.
        let Round { x, y, w, h, .. } = capsule(engine);
        let [cx, cy] = tilted(engine).map([x + w / 2.0, y + h / 2.0]);
        return [cx - w / 2.0, cy - h / 2.0, w, h];
    }
    let o = BUTTON + button as usize * 3;
    let p = &engine.springs.position;
    let [ox, oy] = inside(engine);
    let [x, y] = tilted(engine).map([p[o + 1] + ox + SIDE / 2.0, p[o + 2] + oy + SIDE / 2.0]);
    [x - SIDE / 2.0, y - SIDE / 2.0, SIDE, SIDE]
}

fn button_at(engine: &Engine, [x, y]: [f64; 2]) -> Option<Button> {
    // The last one is on top.
    BUTTONS.into_iter().rev().filter(|button| engine.enabled[*button as usize]).find(|button| {
        let [left, top, w, h] = button_box(engine, *button);
        x >= left && x < left + w && y >= top && y < top + h
    })
}

fn mix(from: Rgb, to: Rgb, share: f64) -> Rgb {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * share)
}

pub(super) struct Scene<'a> {
    pub(super) engine: &'a Engine,
    pub(super) look: &'a Look,
    pub(super) touch: &'a Touch,
    pub(super) now: f64,
}

impl Scene<'_> {
    /// Paints the pill, and returns the part of the canvas that changed.
    /// `ratio` is how many pixels the canvas has for one unit.
    pub(super) fn paint(&self, canvas: &mut Canvas, writer: &mut Writer, ratio: f64) -> Area {
        writer.set_ratio(ratio);
        let before = canvas.clear();
        let p = &self.engine.springs.position;
        let shown = p[SHOWN];
        if shown <= 0.0 {
            return before;
        }
        let place = Place::sized(ratio).then(tilted(self.engine));
        self.body(canvas, place);
        let inner = place.then(Place::at(inside(self.engine)[0], inside(self.engine)[1]));
        canvas.clip(place, Round { r: RADIUS, ..capsule(self.engine) });
        (0..WORDS).for_each(|i| self.word(canvas, writer, inner, i));
        (0..ROWS).for_each(|i| self.row(canvas, writer, inner, i));
        BUTTONS.into_iter().for_each(|button| self.button(canvas, inner, button, ratio));
        canvas.unclip();
        canvas.fade(shown);
        canvas.painted().with(before)
    }

    fn body(&self, canvas: &mut Canvas, place: Place) {
        let Self { engine, look, .. } = self;
        let p = &engine.springs.position;
        let shape = capsule(engine);
        canvas.fill(place, shape, Paint::solid(look.body));
        canvas.clip(place, shape);
        let pose = engine.pose();
        let [ox, oy] = engine.offset();
        // The mark stays inside the body while the body catches up with it.
        let within = |center: f64, start: f64, size: f64| {
            let inset = (size / 2.0).min(16.0);
            center.min(start + size - inset).max(start + inset)
        };
        let cx = within(p[CX] + ox, pose.x - pose.sx, pose.w) + pose.sx;
        let cy = within(p[CY] + oy, pose.y - pose.sy, pose.h) + pose.sy;
        let ink = [p[INK], p[INK + 1], p[INK + 2]];
        let glow_of = |i: usize| p[GLOW + i].clamp(0.0, 1.0) * p[VEIL];
        for i in 0..STROKES {
            let glow = glow_of(i);
            if glow < 0.02 {
                continue;
            }
            let half = p[HALF + i].max(0.02);
            let (x, y, angle) = (p[X + i], p[Y + i], p[ANGLE + i]);
            let mut stroke = |lines: &[[[f64; 2]; 2]], glow, alpha| {
                let lines: Vec<_> = lines.iter().map(|line| line.map(|[x, y]| [cx + x, cy + y])).collect();
                // Mixed with the body instead of see-through, so touching ends never show.
                canvas.strokes(place, &lines, p[THICK + i].max(0.5), Paint { color: mix(look.body, ink, glow), alpha });
            };
            if engine.circle > 0.0 {
                let bent = bent(i, [x, y], angle, half, engine.circle, glow_of);
                stroke(&bent.lines, glow, 1.0);
                if bent.flow > 0.0 {
                    bent.lines.iter().zip(bent.light).for_each(|(line, glow)| stroke(&[*line], glow, bent.flow));
                }
            } else {
                let (sin, cos) = angle.sin_cos();
                stroke(&[[[x - cos * half, y - sin * half], [x + cos * half, y + sin * half]]], glow, 1.0);
            }
        }
        canvas.unclip();
        let hair = super::springs::round(engine.scale).max(1.0) / engine.scale;
        canvas.outline(place, shape.grown(-hair / 2.0), hair, Paint::solid(mix(look.body, look.ink, HAIRLINE)));
    }

    fn word(&self, canvas: &mut Canvas, writer: &mut Writer, inner: Place, i: usize) {
        let p = &self.engine.springs.position;
        let word = &self.engine.words[i];
        let [alpha, x, y] = [0, 1, 2].map(|k| p[WORD + i * 3 + k]);
        let text = word.text.trim_start_matches(STALE);
        if alpha <= 0.0 || text.is_empty() {
            return;
        }
        for (n, line) in text.split('\n').enumerate() {
            let aside = if word.centered { ((word.w - writer.line(Style::Word, line).width) / 2.0).max(0.0) } else { 0.0 };
            let at = [x + aside, y + n as f64 * LINE + writer.baseline(Style::Word, LINE)];
            writer.write(canvas, inner, Style::Word, line, at, Paint { color: self.look.ink, alpha });
        }
    }

    fn row(&self, canvas: &mut Canvas, writer: &mut Writer, inner: Place, i: usize) {
        let p = &self.engine.springs.position;
        let slot = &self.engine.slots[i];
        let [alpha, x, y, words] = [0, 1, 2, 3].map(|k| p[row_at(i) + k]);
        if alpha <= 0.0 {
            return;
        }
        let Look { body, ink, danger, warning, .. } = *self.look;
        let color = match slot.shown_tone {
            Tone::Ink | Tone::Voice => ink,
            Tone::Muted => mix(body, ink, 0.66),
            Tone::Danger => mix(ink, danger, 0.78),
            Tone::Warning => mix(ink, warning, 0.72),
        };
        let y = y + writer.baseline(Style::Row, ROW);
        writer.write(canvas, inner, Style::Row, &slot.text, [x, y], Paint { color, alpha: alpha * words });
        let time = x + slot.w - writer.line(Style::Time, &slot.time).width;
        writer.write(canvas, inner, Style::Time, &slot.time, [time, y], Paint { color: mix(body, ink, 0.58), alpha });
    }

    fn button(&self, canvas: &mut Canvas, inner: Place, button: Button, ratio: f64) {
        let i = button as usize;
        let p = &self.engine.springs.position;
        let [alpha, x, y] = [0, 1, 2].map(|k| p[BUTTON + i * 3 + k]);
        if alpha <= 0.0 {
            return;
        }
        let Look { body, ink, danger, warning, hover, .. } = *self.look;
        let grows = if self.engine.is_reduced() { 0.0 } else { GROWS };
        // Icons stay level while the pill turns to another edge.
        let (cx, cy) = (x + SIDE / 2.0, y + SIDE / 2.0);
        let level = inner.then(Place::around(cx, cy, -self.engine.pose().angle, 1.0 - grows * (1.0 - alpha)));
        let pressed = level.then(Place::around(cx, cy, 0.0, 1.0 - (1.0 - PRESSED) * self.touch.press[i].at(self.now)));
        let over = self.touch.hover[i].at(self.now);
        let swapped = if button == Button::Confirm { p[FACE] } else { 0.0 };
        let face = alpha * (1.0 - swapped).clamp(0.0, 1.0);
        let icon = |canvas: &mut Canvas, place: Place, path: &str, [size, view, width]: [f64; 3], paint: Paint| {
            // Like in a browser, an icon's box starts on a whole pixel of its button.
            let aside = (SIDE - size) / 2.0;
            let aside = super::springs::round(aside * ratio) / ratio - aside;
            canvas.strokes(place.then(boxed(cx + aside, cy + aside, size, view)), &icons::lines(path), width, paint);
        };
        if button == Button::Sign || swapped > 0.0 {
            let (path, color) = if self.engine.sign == Face::Warning { (icons::WARNING, warning) } else { (icons::MIC_OFF, danger) };
            let (alpha, size) = if button == Button::Sign { (alpha, 1.0) } else { (alpha * swapped.clamp(0.0, 1.0), 0.7 + 0.3 * swapped) };
            icon(canvas, level.then(Place::around(cx, cy, 0.0, size)), path, PLAIN, Paint { color, alpha });
            if button == Button::Sign {
                return;
            }
        }
        if face <= 0.0 {
            return;
        }
        let quiet = matches!(button, Button::Dismiss | Button::Cancel | Button::More | Button::Unmute);
        if quiet {
            canvas.fill(pressed, Round::circle(cx, cy, 12.0), Paint { color: ink, alpha: hover * over * face });
        } else {
            canvas.fill(pressed, Round::circle(cx, cy, 11.0), Paint { color: mix(ink, body, 0.14 * over), alpha: face });
        }
        let (path, shape, paint) = match button {
            // Its icon is the speaker, which the strokes draw.
            Button::Unmute => return,
            Button::Confirm => (icons::CHECK, SMALL, Paint::solid(body)),
            Button::Dismiss | Button::Cancel => (icons::CROSS, SMALL, Paint { color: ink, alpha: QUIET }),
            Button::More => (icons::CHEVRON_UP, PLAIN, Paint::solid(ink)),
            Button::Retry => (icons::REFRESH, MAIN, Paint::solid(body)),
            Button::Resume => (icons::UNDO, MAIN, Paint::solid(body)),
            Button::Copy | Button::Sign => (icons::COPY, MAIN, Paint::solid(body)),
        };
        let turn = if button == Button::More { p[FLIP] * PI } else { 0.0 };
        // On a filled button the icon has the color behind the button, like the letters of a sign.
        let paint = if quiet { paint.faded(face) } else { paint };
        icon(canvas, pressed.then(Place::around(cx, cy, turn, 1.0)), path, shape, paint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_follows_the_css_curve() {
        for (x, y) in [(0.0, 0.0), (0.25, 0.4085), (0.5, 0.8024), (0.75, 0.9605), (1.0, 1.0)] {
            assert!((ease(x) - y).abs() < 0.001, "{x}: {}", ease(x));
        }
    }

    #[test]
    fn a_change_of_mind_starts_from_where_it_is() {
        let mut value = Ease::default();
        value.aim(0.0, 1.0, 100.0);
        let halfway = value.at(50.0);
        value.aim(50.0, 0.0, 100.0);
        assert!((value.at(50.0) - halfway).abs() < 1e-6);
        assert!(value.moves(149.0) && !value.moves(150.0));
        assert_eq!(value.at(150.0), 0.0);
    }
}
