//! Port of `src/lib/pill/engine.ts`: how the pill moves. One persistent capsule
//! whose body, strokes, words and buttons all ride on springs. This decides where
//! everything is in each frame; `scene` turns that into something to paint. Frames
//! are only needed while something moves.
//!
//! `golden.rs` plays recorded sessions of the page through it and compares every value.
use super::audio_status::Status;
use super::card::{card_rows, row_time, trouble_of, trouble_text, Key, Row, MAX_ROWS};
use super::controller::{Model, State, View};
use super::glyphs::{clockwise, glyph, Glyph, Stroke, STROKES, BEND_TIME};
use super::layout::{
    anchors, bar_sizing, describe, ellipsis, held, resized, Button, Face, Input, Layout, Tone, BUTTONS, CANVAS_H, CANVAS_W, EDGE_GAP,
    LINE, ROW as ROW_H, TIME_W,
};
use super::notices::notice_of;
use super::springs::{round, Feel, Springs, INK as INK_FEELS};
use super::voice::{bar_height, Voice};
use crate::pipeline::pill_position::PillEdge;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};

const SLIDE: f64 = 10.0;
/// How far a sign reaches from its middle.
const MARK: f64 = 10.0;
pub(super) const HIDDEN: f64 = 0.04;
/// Nothing new shows until what it replaces is this faint.
const CLEAR: f64 = 0.1;
/// Working states explain themselves after this long, or for a new user.
const SLOW_MS: f64 = 1500.0;
const NOTE_MS: f64 = 1700.0;
/// A load expected to be quick only gets words once it is not.
const QUICK_LOAD_MS: f64 = 1200.0;
const LOAD_WORDS_MS: f64 = 400.0;
/// The bars take on the voice color after this many updates in a row with a voice in them.
const VOICED_UPDATES: u32 = 2;

// Indices into the spring field. Strokes sit around the glyph centre, CX and CY, and
// VEIL fades them on their own.
pub(super) const X: usize = 0;
pub(super) const Y: usize = STROKES;
pub(super) const ANGLE: usize = STROKES * 2;
pub(super) const HALF: usize = STROKES * 3;
pub(super) const THICK: usize = STROKES * 4;
pub(super) const GLOW: usize = STROKES * 5;
pub(super) const W: usize = STROKES * 6;
pub(super) const H: usize = W + 1;
pub(super) const SHIFT: usize = W + 2;
pub(super) const SHOWN: usize = W + 3;
pub(super) const INK: usize = W + 4;
pub(super) const WORDS: usize = 4;
pub(super) const WORD: usize = W + 7;
pub(super) const BUTTON: usize = WORD + WORDS * 3;
pub(super) const CX: usize = BUTTON + BUTTONS.len() * 3;
pub(super) const CY: usize = CX + 1;
pub(super) const VEIL: usize = CX + 2;
/// AX and AY hold the pill to its edge. FACE swaps the check for a sign, FLIP turns
/// the arrow. TURN is the angle of the whole pill: 0 lying down, a quarter turn standing up.
pub(super) const AX: usize = CX + 3;
pub(super) const AY: usize = CX + 4;
pub(super) const FACE: usize = CX + 5;
pub(super) const FLIP: usize = CX + 6;
pub(super) const TURN: usize = CX + 7;
/// Each row: strength, x, y, and the strength of its words alone.
pub(super) const ROWS: usize = MAX_ROWS + 3;
pub(super) const ROW: usize = CX + 8;
pub(super) const PER_ROW: usize = 4;
pub(super) const COUNT: usize = ROW + ROWS * PER_ROW;

pub(super) const fn row_at(slot: usize) -> usize {
    ROW + slot * PER_ROW
}

pub(super) type Rgb = [f64; 3];

/// The colors strokes can take. The scene knows the rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tones {
    pub(super) ink: Rgb,
    pub(super) voice: Rgb,
    pub(super) danger: Rgb,
    pub(super) warning: Rgb,
}

impl Tones {
    fn of(&self, tone: Tone) -> Rgb {
        match tone {
            Tone::Ink | Tone::Muted => self.ink,
            Tone::Voice => self.voice,
            Tone::Danger => self.danger,
            Tone::Warning => self.warning,
        }
    }
}

/// What the wiring needs to know about a new resting layout.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rest {
    /// x, y, width and height on the canvas.
    pub(super) rect: [f64; 4],
    pub(super) interactive: bool,
    /// For a screen reader.
    pub(super) text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Said {
    Rest(Rest),
    /// The pill has turned to its new edge, so its window has to follow.
    Edge { animate: bool },
    Hidden,
}

/// A piece of text beside the mark.
#[derive(Clone, Debug, Default)]
pub(super) struct Word {
    pub(super) text: String,
    pub(super) centered: bool,
    pub(super) w: f64,
    pub(super) h: f64,
}

#[derive(Clone, Debug)]
pub(super) struct Slot {
    key: Option<Key>,
    row: Option<Row>,
    waits: bool,
    next: String,
    tone: Tone,
    /// What is on screen.
    pub(super) text: String,
    pub(super) shown_tone: Tone,
    pub(super) time: String,
    pub(super) w: f64,
}

/// The capsule. `x` and `y` are its corner before it is tilted by `angle` around `px`, `py`, which is drawn at `dx`, `dy`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pose {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
    pub(super) sx: f64,
    pub(super) sy: f64,
    pub(super) angle: f64,
    pub(super) px: f64,
    pub(super) py: f64,
    pub(super) dx: f64,
    pub(super) dy: f64,
}

/// Measures one line of the pill's text, in CSS pixels.
pub(super) type Ruler = Box<dyn FnMut(&str) -> f64>;

pub(super) struct Engine {
    pub(super) springs: Springs<COUNT>,
    view: View,
    first: bool,
    pub(super) state: State,
    pub(super) edge: PillEdge,
    next_edge: PillEdge,
    layout: Option<Layout>,
    reduced: bool,
    /// Reduced motion and edge changes swap what they must while it is not visible.
    swapping: Option<usize>,
    /// The pill faded out only to come back on another edge.
    swapped: bool,
    slow: bool,
    note_for: Option<String>,
    known_context: String,
    /// This recording has said which app it is for.
    app_named: bool,
    slow_at: Option<f64>,
    note_at: Option<f64>,
    ratio: f64,
    pub(super) scale: f64,
    bar: f64,
    pitch: f64,
    lead: f64,
    gap: f64,
    ruler: Ruler,
    measured: HashMap<String, f64>,
    tones: Tones,
    voice: Voice,
    voicing: bool,
    voiced: u32,
    chasing: f64,
    /// The strokes make up a circle, also while it fades away.
    circling: bool,
    /// How much they bend for it, from 0 to 1.
    pub(super) circle: f64,
    /// A model is loading, for this many seconds, and how much of its finish is left to show.
    filling: bool,
    filled: f64,
    bloom: f64,
    turn: f64,
    spoken: f64,
    pace: [Feel; 2],
    strength: [f64; STROKES],
    pub(super) words: [Word; WORDS],
    word: Option<usize>,
    word_waits: bool,
    pub(super) enabled: [bool; BUTTONS.len()],
    button_waits: [bool; BUTTONS.len()],
    pub(super) slots: [Slot; ROWS],
    frame: [f64; 2],
    was_working: bool,
    interactive: bool,
    /// Which sign the finish button has swapped to last.
    pub(super) sign: Face,
    /// Whether another frame is wanted, and when the one before it was.
    awake: bool,
    before: Option<f64>,
    count_at: Option<f64>,
    pub(super) explain: bool,
    said: Vec<Said>,
}

/// Syllables inside phrases, for the preview in Settings.
fn made_up_voice(s: f64) -> f64 {
    let phrase = (1.6 * (s * 1.5 + 0.4).sin() + 0.9).clamp(0.0, 1.0);
    let syllable = 0.5 + 0.5 * (s * 21.0 + 2.2 * (s * 5.3).sin()).sin();
    phrase * (0.16 + 0.84 * syllable * (0.6 + 0.4 * (s * 8.1 + 1.0).sin()))
}

/// Measured widths are kept, because a card asks for the same words in every update.
fn measure(ruler: &mut Ruler, measured: &mut HashMap<String, f64>, text: &str) -> f64 {
    if let Some(width) = measured.get(text) {
        return *width;
    }
    let width = ruler(text).ceil() + 2.0;
    if measured.len() > 400 {
        measured.clear();
    }
    measured.insert(text.to_string(), width);
    width
}

fn is_upright(edge: PillEdge) -> bool {
    matches!(edge, PillEdge::Left | PillEdge::Right)
}

/// What a tilted capsule takes up along one axis.
fn span(w: f64, h: f64, share: f64) -> f64 {
    let least = w.min(h);
    least + share.abs() * (w - least)
}

impl Engine {
    pub(super) fn new(view: &View, tones: Tones, ruler: Ruler) -> Self {
        let mut springs = Springs::new();
        let near = &mut springs.near;
        near[ANGLE..HALF].fill(0.012);
        near[GLOW..W].fill(0.01);
        near[SHOWN] = 0.006;
        near[VEIL] = 0.006;
        near[INK..WORD].fill(0.5);
        (0..WORDS).for_each(|i| near[WORD + i * 3] = 0.006);
        (0..BUTTONS.len()).for_each(|i| near[BUTTON + i * 3] = 0.006);
        near[AX] = 0.0004;
        near[AY] = 0.0004;
        near[FACE] = 0.006;
        near[FLIP] = 0.006;
        near[TURN] = 0.002;
        for i in 0..ROWS {
            near[row_at(i)] = 0.006;
            near[row_at(i) + 3] = 0.006;
        }
        let [ax, ay] = anchors(PillEdge::Bottom);
        for (i, to) in [(W, 48.0), (H, 16.0), (SHIFT, SLIDE), (AX, ax), (AY, ay)] {
            springs.snap(i, to);
        }
        let slot = Slot {
            key: None, row: None, waits: false, next: String::new(), tone: Tone::Ink, text: String::new(), shown_tone: Tone::Ink,
            time: String::new(), w: 0.0,
        };
        Self {
            springs,
            view: view.clone(),
            first: true,
            state: State::Idle,
            edge: PillEdge::Bottom,
            next_edge: PillEdge::Bottom,
            layout: None,
            reduced: false,
            swapping: None,
            swapped: false,
            slow: false,
            note_for: None,
            known_context: String::new(),
            app_named: false,
            slow_at: None,
            note_at: None,
            ratio: 1.0,
            scale: 1.0,
            bar: 3.0,
            pitch: 5.0,
            lead: 0.0,
            gap: EDGE_GAP,
            ruler,
            measured: HashMap::new(),
            tones,
            voice: Voice::new(),
            voicing: false,
            voiced: 0,
            chasing: 0.0,
            circling: false,
            circle: 0.0,
            filling: false,
            filled: 0.0,
            bloom: 0.0,
            turn: 0.0,
            spoken: 0.0,
            pace: [Feel::Move; 2],
            strength: [0.0; STROKES],
            words: Default::default(),
            word: None,
            word_waits: false,
            enabled: [false; BUTTONS.len()],
            button_waits: [false; BUTTONS.len()],
            slots: std::array::from_fn(|_| slot.clone()),
            frame: [48.0, 16.0],
            was_working: false,
            interactive: false,
            sign: Face::Micoff,
            awake: false,
            before: None,
            count_at: None,
            explain: false,
            said: Vec::new(),
        }
    }

    pub(super) fn take_said(&mut self) -> Vec<Said> {
        std::mem::take(&mut self.said)
    }

    /// Whether the next screen refresh has to call `tick`.
    pub(super) fn wants_frame(&self) -> bool {
        self.awake
    }

    /* ---------- pixel grid ---------- */

    fn grid(&self, at: f64) -> f64 {
        round(at * self.scale) / self.scale
    }

    /// Lands the first bar's side on a device pixel. The whole-pixel pitch does the rest.
    fn on_grid(&self, center: f64) -> f64 {
        self.grid(center - self.lead) + self.lead
    }

    /// An even number of device pixels, so a centred edge lands on one.
    fn even(&self, size: f64) -> f64 {
        round(size * self.scale / 2.0) * 2.0 / self.scale
    }

    fn glyph(&self, name: Glyph) -> [Stroke; STROKES] {
        glyph(name, self.bar, self.pitch)
    }

    fn resize(&mut self) {
        self.scale = self.view.monitor_scale.unwrap_or(self.ratio);
        let (bar, space) = bar_sizing(self.scale, self.ratio);
        self.bar = bar;
        self.pitch = bar + space;
        self.lead = (STROKES as f64 - 1.0) / 2.0 * self.pitch + bar / 2.0;
        self.gap = self.grid(EDGE_GAP);
        self.layout = None;
        if self.state != State::Idle {
            self.update(false);
        }
    }

    /// How many pixels the window has for each unit of the canvas.
    pub(super) fn set_ratio(&mut self, ratio: f64) {
        if self.ratio != ratio {
            self.ratio = ratio;
            self.resize();
        }
    }

    pub(super) fn set_tones(&mut self, tones: Tones) {
        self.tones = tones;
        if self.state != State::Idle {
            self.layout = None;
            self.update(false);
        }
    }

    /// The words and times of the card, from top to bottom. A time that still runs is left out.
    pub(super) fn listed(&self) -> Vec<String> {
        let mut rows: Vec<_> = (0..ROWS).filter_map(|i| Some((self.springs.target[row_at(i) + 2], self.slots[i].row.as_ref()?, &self.slots[i]))).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut lines: Vec<String> = Vec::new();
        let mut in_detail = false;
        for (_, row, slot) in rows {
            let line = if row.took.is_some() && !slot.time.is_empty() { format!("{} {}", row.text, slot.time) } else { row.text.clone() };
            // One sentence can take several lines.
            let is_detail = matches!(row.key, Key::Detail(_));
            match lines.last_mut().filter(|_| is_detail && in_detail) {
                Some(before) => *before = format!("{before} {line}"),
                None => lines.push(line),
            }
            in_detail = is_detail;
        }
        lines
    }

    pub(super) fn set_reduced(&mut self, reduced: bool) {
        // Systems announce more changes than there are.
        if self.reduced == reduced {
            return;
        }
        self.reduced = reduced;
        self.layout = None;
        if self.state != State::Idle {
            self.update(false);
        }
    }

    pub(super) fn is_reduced(&self) -> bool {
        self.reduced
    }

    /* ---------- aiming ---------- */

    fn aim_ink(&mut self, l: &Layout, ox: f64, oy: f64, jump: bool) {
        let g = self.glyph(l.glyph);
        let bars = matches!(l.glyph, Glyph::Row | Glyph::Column | Glyph::Stack);
        self.voicing = self.state.is_listening() && bars;
        self.circling = matches!(l.glyph, Glyph::Ring | Glyph::Dial);
        self.chasing = match l.glyph {
            Glyph::Spokes => 0.95,
            Glyph::Ring => 0.8,
            _ => 0.0,
        };
        if l.glyph == Glyph::Dial {
            if !self.filling {
                self.filled = 0.0;
            }
            self.filling = true;
        } else if self.filling {
            // The model is ready: the whole circle lights up, then starts to turn from the top.
            self.filling = false;
            self.bloom = 1.0;
            self.turn = 1.0 / 3.0;
        }
        let (gx, gy) = (ox + l.gx, oy + l.gy);
        let (dx, dy) = match (l.glyph == Glyph::Row, bars) {
            (true, _) => (self.on_grid(gx), self.grid(gy)),
            (_, true) => (self.grid(gx), self.on_grid(gy)),
            _ => (gx, gy),
        };
        // A sign beside words keeps its distance to them.
        let worded = !l.text.is_empty();
        let s = &mut self.springs;
        s.aim(CX, dx, if worded { self.pace[0] } else { Feel::Grow });
        s.aim(CY, dy, if worded { self.pace[1] } else { Feel::Grow });
        if jump {
            s.snap(CX, dx);
            s.snap(CY, dy);
        }
        for (i, g) in g.iter().enumerate() {
            let feel = INK_FEELS[i >> 2];
            s.aim(X + i, g.x, feel);
            s.aim(Y + i, g.y, feel);
            // The nearest equivalent angle, so a stroke never spins to get there.
            s.aim(ANGLE + i, g.angle + PI * round((s.position[ANGLE + i] - g.angle) / PI), feel);
            s.aim(THICK + i, g.thickness, feel);
            if self.voicing || self.filling {
                s.aim(HALF + i, s.target[HALF + i], Feel::Voice);
            } else {
                s.aim(HALF + i, g.half, feel);
            }
            self.strength[i] = g.strength;
            let lit = self.chasing > 0.0 || self.filling;
            s.aim(GLOW + i, if lit { s.target[GLOW + i] } else { g.strength }, if lit { Feel::Voice } else { Feel::Glow });
            s.ambient[HALF + i] = self.voicing || self.filling;
            s.ambient[GLOW + i] = lit;
            if jump {
                for k in [X, Y, ANGLE, THICK, HALF, GLOW] {
                    s.snap(k + i, s.target[k + i]);
                }
            }
        }
    }

    fn aim_words(&mut self, l: &Layout, ox: f64, oy: f64, jump: bool, roll: bool) {
        let (x, y) = (self.grid(ox + l.tx), self.grid(oy + l.ty));
        let level = !is_upright(self.edge);
        let s = &mut self.springs;
        if let Some(word) = self.word.filter(|word| self.words[*word].text != l.text) {
            let o = WORD + word * 3;
            s.aim(o, 0.0, Feel::FadeOut);
            if roll {
                s.aim(o + 2, s.target[o + 2] - 7.0, Feel::Move);
            }
            self.word = None;
            self.word_waits = false;
        }
        if !l.text.is_empty() {
            let word = self.word.unwrap_or_else(|| {
                let mut word = 0;
                let mut revive = false;
                for i in 0..WORDS {
                    if self.words[i].text == l.text && s.position[WORD + i * 3] > HIDDEN {
                        word = i;
                        revive = true;
                        break;
                    }
                    if s.position[WORD + i * 3] < s.position[WORD + word * 3] {
                        word = i;
                    }
                }
                let node = &mut self.words[word];
                if !revive {
                    node.text.clone_from(&l.text);
                    self.word_waits = true;
                    let aside = if self.edge == PillEdge::Right { 5.0 } else { -5.0 };
                    s.snap(WORD + word * 3, 0.0);
                    s.snap(WORD + word * 3 + 1, x + if roll || level { 0.0 } else { aside });
                    s.snap(WORD + word * 3 + 2, y + if roll { 7.0 } else { 0.0 });
                }
                node.w = l.tw;
                node.h = l.lines as f64 * LINE;
                node.centered = self.state.is_listening() && level;
                word
            });
            self.word = Some(word);
            let o = WORD + word * 3;
            if !self.word_waits {
                s.aim(o, 1.0, Feel::FadeIn);
            }
            s.aim(o + 1, x, self.pace[0]);
            s.aim(o + 2, y, self.pace[1]);
            if jump {
                self.word_waits = false;
                s.snap(o, 1.0);
                s.snap(o + 1, x);
                s.snap(o + 2, y);
            }
        }
        if jump {
            (0..WORDS).filter(|i| Some(*i) != self.word).for_each(|i| s.snap(WORD + i * 3, 0.0));
        }
    }

    fn aim_buttons(&mut self, l: &Layout, ox: f64, oy: f64, jump: bool) {
        let s = &mut self.springs;
        for (i, at) in l.buttons.iter().enumerate() {
            let o = BUTTON + i * 3;
            if let Some((x, y)) = at.map(|(x, y)| (ox + x, oy + y)) {
                if jump || s.position[o] < HIDDEN {
                    s.snap(o + 1, x);
                    s.snap(o + 2, y);
                    self.button_waits[i] = !jump;
                } else {
                    s.aim(o + 1, x, self.pace[0]);
                    s.aim(o + 2, y, self.pace[1]);
                }
                if !self.button_waits[i] {
                    s.aim(o, 1.0, Feel::FadeIn);
                }
            } else {
                self.button_waits[i] = false;
                s.aim(o, 0.0, Feel::FadeOut);
            }
            if jump {
                s.snap(o, if at.is_some() { 1.0 } else { 0.0 });
            }
            self.enabled[i] = at.is_some() && i != Button::Sign as usize;
        }
    }

    /* ---------- the card's rows ---------- */

    fn set_text(&mut self, i: usize, text: String) {
        let slot = &mut self.slots[i];
        slot.next.clone_from(&text);
        slot.text = text;
        // The color belongs to the words, so it never reaches the ones that are fading out.
        slot.shown_tone = slot.tone;
    }

    fn aim_rows(&mut self, rows: &[Row], l: &Layout, ox: f64, oy: f64, jump: bool) {
        let shown = if l.rows.is_some() { rows } else { &[] };
        // Older steps go up when a newer one arrives, whichever edge the pill is on.
        for i in 0..ROWS {
            let slot = &mut self.slots[i];
            if slot.row.is_none() || shown.iter().any(|row| Some(&row.key) == slot.key.as_ref()) {
                continue;
            }
            slot.row = None;
            slot.waits = false;
            let s = &mut self.springs;
            s.aim(row_at(i), 0.0, Feel::FadeOut);
            if l.rows.is_some() && !jump && !self.reduced {
                s.aim(row_at(i) + 2, s.target[row_at(i) + 2] - 6.0, Feel::Move);
            }
            if jump {
                s.snap(row_at(i), 0.0);
            }
        }
        let Some(place) = l.rows else { return };
        let x = self.grid(ox + place.x);
        for (n, row) in shown.iter().enumerate() {
            let y = self.grid(oy + place.y + n as f64 * ROW_H);
            let timed = row.took.is_some() || row.since.is_some();
            let (ruler, measured) = (&mut self.ruler, &mut self.measured);
            let text = ellipsis(&row.text, place.w - if timed { TIME_W } else { 0.0 }, &mut |text| measure(ruler, measured, text));
            let strength = |k: usize, s: &Springs<COUNT>| s.position[row_at(k)];
            let known = (0..ROWS).find(|k| {
                let slot = &self.slots[*k];
                slot.key.as_ref() == Some(&row.key) && (slot.row.is_some() || strength(*k, &self.springs) > HIDDEN)
            });
            let i = match known {
                Some(i) => i,
                None => {
                    let mut best: Option<usize> = None;
                    for k in 0..ROWS {
                        if self.slots[k].row.is_none() && best.is_none_or(|best| strength(k, &self.springs) < strength(best, &self.springs)) {
                            best = Some(k);
                        }
                    }
                    let Some(i) = best else { return };
                    let slot = &mut self.slots[i];
                    slot.key = Some(row.key.clone());
                    slot.time.clear();
                    slot.tone = row.tone;
                    self.set_text(i, text.clone());
                    let s = &mut self.springs;
                    s.snap(row_at(i), 0.0);
                    s.snap(row_at(i) + 1, x);
                    s.snap(row_at(i) + 2, y + 6.0);
                    s.snap(row_at(i) + 3, 1.0);
                    self.slots[i].waits = true;
                    i
                }
            };
            let slot = &mut self.slots[i];
            slot.row = Some(row.clone());
            slot.w = place.w;
            slot.tone = row.tone;
            // The words change in place, so the row and its time never blink. They can
            // change back while the old ones fade, so this looks at what is on screen.
            slot.next.clone_from(&text);
            if slot.text == text || jump || slot.waits {
                self.set_text(i, text.clone());
            }
            let slot = &mut self.slots[i];
            let s = &mut self.springs;
            let o = row_at(i);
            let same = slot.text == text;
            s.aim(o + 3, if same { 1.0 } else { 0.0 }, if same { Feel::FadeIn } else { Feel::FadeOut });
            if !slot.waits {
                s.aim(o, 1.0, Feel::FadeIn);
            }
            s.aim(o + 1, x, Feel::Move);
            s.aim(o + 2, y, Feel::Move);
            // With reduced motion, rows fade but never slide.
            if jump || self.reduced {
                s.snap(o + 1, x);
                s.snap(o + 2, y);
            }
            if jump {
                slot.waits = false;
                s.snap(o, 1.0);
                s.snap(o + 3, 1.0);
            }
        }
    }

    /// Times count on their own, without a new layout. Returns whether any is still counting.
    fn tell_time(&mut self, now: f64) -> bool {
        let mut counting = false;
        for slot in &mut self.slots {
            let Some(row) = &slot.row else { continue };
            counting |= row.since.is_some();
            // A time belongs to its words, so it waits while those are being swapped.
            if slot.next == slot.text {
                slot.time = row_time(row, now);
            }
        }
        counting
    }

    /// Lets new words and buttons in once there is room. These are conditions on
    /// the springs, not timers, so an interruption can never strand one.
    fn open_gates(&mut self, now: f64) -> bool {
        let Some(layout) = &self.layout else { return false };
        let (buttons, rows_shown, layout_w, layout_h, tw, lines) = (layout.buttons, layout.rows.is_some(), layout.w, layout.h, layout.tw, layout.lines);
        let [off_x, off_y] = self.offset();
        let s = &self.springs;
        let p = |i: usize| s.position[i];
        let mut waiting = false;
        let mut leaving = (0..WORDS).any(|i| Some(i) != self.word && p(WORD + i * 3) > CLEAR)
            || (0..BUTTONS.len()).any(|i| buttons[i].is_none() && p(BUTTON + i * 3) > CLEAR);
        let left = held(p(AX), CANVAS_W, p(W), self.gap) - off_x;
        let top = held(p(AY), CANVAS_H, p(H), self.gap) - off_y;
        let crossing = |o: usize| (p(o) - s.target[o]).abs() > 18.0 || (p(o + 1) - s.target[o + 1]).abs() > 18.0;
        // Nothing is written where the mark or a button still has to pass.
        let passing = crossing(CX) || (0..BUTTONS.len()).any(|i| p(BUTTON + i * 3) > CLEAR && crossing(BUTTON + i * 3 + 1));
        let (width, height) = (p(W), p(H));
        for i in 0..ROWS {
            let o = row_at(i);
            if self.slots[i].next != self.slots[i].text {
                waiting = true;
                if self.springs.position[o + 3] < CLEAR {
                    let next = self.slots[i].next.clone();
                    self.set_text(i, next);
                    self.springs.aim(o + 3, 1.0, Feel::FadeIn);
                }
            }
            if !self.slots[i].waits {
                continue;
            }
            let s = &mut self.springs;
            let y = s.target[o + 2];
            // Not over words that are still on their way out of the same place.
            let taken = leaving || passing || (0..ROWS).any(|k| k != i && s.position[row_at(k)] > CLEAR && (s.position[row_at(k) + 2] - y).abs() < ROW_H - 4.0);
            let inside = y > top - 6.0 && y + ROW_H < top + height + 6.0;
            let not_before = self.slots[i].row.as_ref().map_or(0.0, |row| row.not_before);
            if now < not_before || taken || width < layout_w - 40.0 || !inside {
                waiting = true;
            } else {
                self.slots[i].waits = false;
                s.aim(o, 1.0, Feel::FadeIn);
            }
        }
        let s = &mut self.springs;
        leaving |= !rows_shown && (0..ROWS).any(|i| s.position[row_at(i)] > CLEAR);
        if let Some(word) = self.word.filter(|_| self.word_waits) {
            let o = WORD + word * 3;
            let at = s.target[o + 1];
            let fits = at > left - 20.0 && at + tw < left + width + 20.0 && height > layout_h - 14.0;
            // The mark comes to rest just beside them, so its last few pixels count too.
            let tall = lines as f64 * LINE / 2.0;
            let touching = (s.position[CX] - at - tw / 2.0).abs() < tw / 2.0 + MARK
                && (s.position[CY] - s.target[o + 2] - tall).abs() < tall + MARK;
            if leaving || passing || touching || !fits {
                waiting = true;
            } else {
                self.word_waits = false;
                s.aim(o, 1.0, Feel::FadeIn);
            }
        }
        for i in 0..BUTTONS.len() {
            if !self.button_waits[i] {
                continue;
            }
            let o = BUTTON + i * 3;
            let (x, y) = (s.position[o + 1], s.position[o + 2]);
            let fits = x > left - 1.0 && x + 24.0 < left + width + 1.0 && y > top - 1.0 && y + 24.0 < top + height + 1.0;
            if leaving || self.word_waits || !fits {
                waiting = true;
            } else {
                self.button_waits[i] = false;
                s.aim(o, 1.0, Feel::FadeIn);
            }
        }
        waiting
    }

    fn note(&self) -> String {
        self.note_for.clone().filter(|_| self.state.is_listening() && !self.view.demo).unwrap_or_default()
    }

    /// `mark_faded` means the old mark has just faded out inside a capsule that stays.
    fn update(&mut self, mark_faded: bool) {
        if self.state == State::Idle {
            return self.leave();
        }
        if self.swapping.is_some() {
            return self.wake();
        }
        let mut from = None;
        let leaves = self.edge;
        if self.next_edge != self.edge {
            let visible = self.springs.position[SHOWN] > HIDDEN;
            if visible && self.reduced {
                self.swapping = Some(SHOWN);
                self.springs.aim(SHOWN, 0.0, Feel::Leave);
                return self.wake();
            }
            if visible {
                from = self.layout.take();
            }
            self.turn_to(self.next_edge, visible);
        }
        let (mut rows, more) = if self.view.open { card_rows(&self.view, self.view.all) } else { (Vec::new(), false) };
        let trouble = trouble_of(&self.view);
        let mut notice = notice_of(&self.view);
        let spoken = notice.as_ref().map(|said| if said.detail.is_empty() { said.text.clone() } else { format!("{}. {}", said.text, said.detail) });
        let tone = if self.state.is_listening() {
            // The sign has the color of the trouble. The voice stays plain.
            match self.view.audio {
                Status::Muted if self.state == State::Handsfree => Tone::Ink,
                Status::Muted => Tone::Danger,
                Status::Healthy => Tone::Voice,
                _ if self.voiced >= VOICED_UPDATES => Tone::Voice,
                _ => Tone::Ink,
            }
        } else {
            notice.as_ref().map_or(Tone::Ink, |said| said.tone)
        };
        if let Some(said) = notice.as_mut().filter(|_| !self.view.open) {
            said.detail.clear();
        }
        let label = match (self.state, self.view.loading) {
            (State::Muted, _) if self.view.open => self.view.message.as_str(),
            (State::LoadingModel, Model::Speech) if self.slow => "Loading speech model",
            (State::LoadingModel, Model::Cleanup) if self.slow => "Loading cleanup model",
            (State::Transcribing, _) if self.slow || self.explain => "Transcribing",
            (State::Cleaning, _) if self.slow || self.explain => "Cleaning up",
            (State::Pasting, _) if self.slow || self.explain => "Pasting",
            _ => "",
        };
        let note = self.note();
        let input = Input {
            edge: self.edge, state: self.state, note: &note, app: self.view.app, label, notice: notice.as_ref(), trouble,
            rows: rows.len(), more, tone,
        };
        let (ruler, measured) = (&mut self.ruler, &mut self.measured);
        let wanted = describe(&input, &mut |text| measure(ruler, measured, text));
        let (w, h) = (self.even(wanted.w), self.even(wanted.h));
        let next = resized(wanted, self.edge, w, h);
        if !next.detail.is_empty() {
            rows = next.detail.iter().enumerate().map(|(i, text)| Row::new(Key::Detail(i), text.clone(), Tone::Muted)).collect();
        }
        let entering = self.springs.position[SHOWN] < HIDDEN;
        let live = next.is_live();
        if live == self.interactive && self.layout.as_ref() == Some(&next) && self.springs.target[SHOWN] == 1.0 {
            if next.rows.is_some() {
                let [ox, oy] = self.home(&next);
                self.aim_rows(&rows, &next, ox, oy, false);
            }
            return self.wake();
        }
        let old = self.layout.as_ref();
        let moved = old.is_none_or(|old| {
            old.w != next.w || old.h != next.h || old.glyph != next.glyph || old.text != next.text || old.rows.map(|rows| rows.n) != next.rows.map(|rows| rows.n)
        });
        // The capsule stays if only the mark inside it changes.
        let mark_only = old.filter(|old| old.w == next.w && old.h == next.h && old.text == next.text);
        if self.reduced && !entering && moved && !mark_only.is_some_and(|old| mark_faded || old.glyph == next.glyph) {
            let which = if mark_only.is_some() { VEIL } else { SHOWN };
            self.swapping = Some(which);
            self.springs.aim(which, 0.0, Feel::FadeOut);
            return self.wake();
        }
        if let Some(from) = &from {
            if is_upright(leaves) == is_upright(self.edge) || !self.rotate(from, &next) {
                self.clear_words();
            }
        }
        self.recount(|engine| engine.frame = [next.w, next.h]);
        let [ox, oy] = self.home(&next);
        let jump = entering || self.reduced;
        if entering {
            self.springs.snap(VEIL, 1.0);
        } else {
            self.springs.aim(VEIL, 1.0, Feel::Enter);
        }
        let dw = next.w - self.springs.position[W];
        let dh = next.h - self.springs.position[H];
        // When one side opens while the other closes, the closing one goes first.
        let turn = dw * dh < 0.0;
        let side = |d: f64| match (d < 0.0, turn) {
            (true, true) => Feel::Fold,
            (true, false) => Feel::Shrink,
            (false, true) => Feel::Open,
            (false, false) => Feel::Grow,
        };
        self.pace = [dw, dh].map(|d| if d.abs() < 0.5 { Feel::Move } else { side(d) });
        let roll = !entering && !self.reduced && self.was_working && self.state.is_working();
        self.was_working = self.state.is_working();
        self.aim_ink(&next, ox, oy, jump);
        self.aim_words(&next, ox, oy, jump, roll);
        self.aim_buttons(&next, ox, oy, jump);
        self.aim_rows(&rows, &next, ox, oy, entering);
        let s = &mut self.springs;
        let checked = next.face == Face::Check;
        if !checked {
            self.sign = next.face;
        }
        s.aim(FACE, if checked { 0.0 } else { 1.0 }, if checked { Feel::FadeIn } else { Feel::Flip });
        // The arrow points the way the card would grow, or back.
        s.aim(FLIP, if self.view.all == (self.edge == PillEdge::Bottom) { 1.0 } else { 0.0 }, Feel::Flip);
        if jump {
            s.snap(FACE, s.target[FACE]);
            s.snap(FLIP, s.target[FLIP]);
        }
        for (i, c) in self.tones.of(next.tone).into_iter().enumerate() {
            s.aim(INK + i, c, Feel::Tint);
            if jump {
                s.snap(INK + i, c);
            }
        }
        if self.reduced {
            s.snap(W, next.w);
            s.snap(H, next.h);
            s.snap(SHIFT, 0.0);
        } else {
            if entering {
                self.seed(&next);
            }
            let s = &mut self.springs;
            s.aim(W, next.w, side(dw));
            s.aim(H, next.h, side(dh));
            s.aim(SHIFT, 0.0, Feel::Grow);
        }
        self.springs.aim(SHOWN, 1.0, Feel::Enter);
        self.interactive = live;
        let spoken = match self.state {
            State::Muted => Some(self.view.message.clone()),
            State::Unmuted => Some("Unmuted".into()),
            _ => spoken,
        };
        let text = spoken.unwrap_or_else(|| if trouble.is_some() { trouble_text(trouble).into() } else { next.text.replace('\n', " ") });
        self.said.push(Said::Rest(Rest { rect: [ox, oy, next.w, next.h], interactive: live, text }));
        self.layout = Some(next);
        self.wake();
    }

    /// The middle of a box of this size, held where the pill is between the edges.
    fn middle(&self, axis: usize, room: f64, size: f64) -> f64 {
        held(self.springs.position[axis], room, size, self.gap) + size / 2.0
    }

    /// Where the capsule's top left corner belongs.
    fn home(&self, l: &Layout) -> [f64; 2] {
        let [ax, ay] = anchors(self.edge);
        [held(ax, CANVAS_W, l.w, self.gap), held(ay, CANVAS_H, l.h, self.gap)]
    }

    /// How far the frame that the contents are laid out in still is from its edge.
    /// Everything in it travels along.
    pub(super) fn offset(&self) -> [f64; 2] {
        let [ax, ay] = anchors(self.edge);
        [
            (self.springs.position[AX] - ax) * (CANVAS_W - self.gap * 2.0 - self.frame[0]),
            (self.springs.position[AY] - ay) * (CANVAS_H - self.gap * 2.0 - self.frame[1]),
        ]
    }

    /// Changes what positions are counted from, without moving anything on screen.
    fn recount(&mut self, change: impl FnOnce(&mut Self)) {
        let [from_x, from_y] = self.offset();
        change(self);
        let [to_x, to_y] = self.offset();
        let (dx, dy) = (from_x - to_x, from_y - to_y);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let p = &mut self.springs.position;
        p[CX] += dx;
        p[CY] += dy;
        for o in (WORD..CX).step_by(3) {
            p[o + 1] += dx;
            p[o + 2] += dy;
        }
        for i in 0..ROWS {
            p[row_at(i) + 1] += dx;
            p[row_at(i) + 2] += dy;
        }
    }

    /// How far the pill still has to rotate until it lies the way its layout is written.
    fn tilt(&self) -> f64 {
        self.springs.position[TURN] - self.springs.target[TURN]
    }

    /// Between a lying and a standing edge, the whole pill rotates like one object.
    /// The new layout is the old one a quarter turn on, so everything is counted from
    /// the turned axes, at the same place on screen, and TURN takes it from there.
    /// Words stay level, so a pill with words changes its shape instead. Returns
    /// whether it rotates.
    fn rotate(&mut self, from: &Layout, to: &Layout) -> bool {
        if from.w != to.h || from.h != to.w || !from.text.is_empty() || !to.text.is_empty() || from.rows.is_some() || to.rows.is_some() {
            return false;
        }
        // A card that is still folding up has a shape of its own.
        if (self.springs.position[W] - from.w).abs() > 6.0 || (self.springs.position[H] - from.h).abs() > 6.0 {
            return false;
        }
        let way = if is_upright(self.edge) { 1.0 } else { -1.0 };
        let centre = |engine: &Self| {
            let [off_x, off_y] = engine.offset();
            [engine.middle(AX, CANVAS_W, engine.frame[0]) - off_x, engine.middle(AY, CANVAS_H, engine.frame[1]) - off_y]
        };
        let around = centre(self);
        self.frame = [to.w, to.h];
        let to = centre(self);
        let Springs { position: p, velocity: v, .. } = &mut self.springs;
        let mut quarter = |x: usize, y: usize, half: f64, around: [f64; 2], to: [f64; 2]| {
            let dx = p[x] + half - around[0];
            let dy = p[y] + half - around[1];
            p[x] = to[0] - way * dy - half;
            p[y] = to[1] + way * dx - half;
            let speed = v[x];
            v[x] = -way * v[y];
            v[y] = way * speed;
        };
        quarter(CX, CY, 0.0, around, to);
        for i in 0..BUTTONS.len() {
            quarter(BUTTON + i * 3 + 1, BUTTON + i * 3 + 2, 12.0, around, to);
        }
        for i in 0..STROKES {
            quarter(X + i, Y + i, 0.0, [0.0; 2], [0.0; 2]);
        }
        for i in 0..STROKES {
            p[ANGLE + i] += way * PI / 2.0;
        }
        p.swap(W, H);
        v.swap(W, H);
        p[TURN] -= way * PI / 2.0;
        true
    }

    /// Words come back once everything is in its new place, so nothing slides across them.
    fn clear_words(&mut self) {
        if let Some(word) = self.word.take() {
            self.springs.aim(WORD + word * 3, 0.0, Feel::FadeOut);
        }
        // What was written stays on screen while it fades, but nothing new may continue it.
        self.words.iter_mut().for_each(|word| word.text.insert(0, STALE));
        self.word_waits = false;
        for (i, slot) in self.slots.iter_mut().enumerate() {
            slot.row = None;
            slot.key = None;
            slot.waits = false;
            self.springs.aim(row_at(i), 0.0, Feel::FadeOut);
        }
    }

    fn turn_to(&mut self, next: PillEdge, visible: bool) {
        self.recount(|engine| engine.edge = next);
        let left = self.tilt();
        let [ax, ay] = anchors(next);
        let s = &mut self.springs;
        s.aim(AX, ax, Feel::Fly);
        s.aim(AY, ay, Feel::Fly);
        if !visible {
            s.snap(AX, ax);
            s.snap(AY, ay);
        }
        s.aim(TURN, if is_upright(next) { FRAC_PI_2 } else { 0.0 }, Feel::Fly);
        s.position[TURN] = s.target[TURN] + if visible { left } else { 0.0 };
        if !visible {
            s.velocity[TURN] = 0.0;
        }
        // It leaves the pointer behind, so nobody points at it any more.
        if visible || self.swapped {
            self.view.open = false;
            self.said.push(Said::Edge { animate: visible });
        }
        self.swapped = false;
        self.layout = None;
    }

    /// Starts as a small drop on the edge side that opens inward.
    fn seed(&mut self, l: &Layout) {
        let side = is_upright(self.edge);
        let s = &mut self.springs;
        s.snap(W, if side { 16.0 } else { l.w.min(48.0) });
        s.snap(H, if side { l.h.min(48.0) } else { 16.0 });
        s.snap(SHIFT, SLIDE);
        for i in 0..STROKES {
            s.position[X + i] = s.target[X + i] * 0.45;
            s.position[Y + i] = s.target[Y + i] * 0.45;
            s.position[GLOW + i] = 0.0;
            if !self.voicing {
                s.position[HALF + i] = 0.0;
            }
        }
        if let Some(word) = self.word {
            s.position[WORD + word * 3] = 0.0;
            s.aim(WORD + word * 3, 0.0, Feel::FadeOut);
            self.word_waits = true;
        }
        for i in 0..BUTTONS.len() {
            s.position[BUTTON + i * 3] = 0.0;
            if self.enabled[i] {
                s.aim(BUTTON + i * 3, 0.0, Feel::FadeOut);
                self.button_waits[i] = true;
            }
        }
    }

    fn leave(&mut self) {
        self.swapping = None;
        let s = &mut self.springs;
        if self.interactive || s.target[SHOWN] != 0.0 || self.layout.is_some() {
            self.layout = None;
            self.interactive = false;
            s.aim(SHOWN, 0.0, Feel::Leave);
            if !self.reduced {
                s.aim(SHIFT, SLIDE, Feel::Leave);
                // A card folds up on its way out instead of fading at full size.
                for side in [W, H] {
                    if s.target[side] > 90.0 {
                        s.aim(side, 60.0, Feel::Fold);
                    }
                }
            }
            self.word_waits = false;
            self.button_waits = [false; BUTTONS.len()];
            self.enabled = [false; BUTTONS.len()];
            if let Some(word) = self.word.take() {
                s.aim(WORD + word * 3, 0.0, Feel::FadeOut);
            }
            (0..BUTTONS.len()).for_each(|i| s.aim(BUTTON + i * 3, 0.0, Feel::FadeOut));
            for (i, slot) in self.slots.iter_mut().enumerate() {
                slot.row = None;
                slot.waits = false;
                s.aim(row_at(i), 0.0, Feel::FadeOut);
            }
            self.was_working = false;
            let [ax, ay] = anchors(self.edge);
            let rect = [held(ax, CANVAS_W, 0.0, self.gap), held(ay, CANVAS_H, 0.0, self.gap), 0.0, 0.0];
            self.said.push(Said::Rest(Rest { rect, interactive: false, text: String::new() }));
        }
        self.wake();
    }

    /* ---------- signals that move the strokes ---------- */

    fn sample_voice(&mut self, now: f64, dt: f64) {
        self.spoken += dt;
        let heights = (!self.view.demo).then(|| self.voice.step(now));
        let quiet = self.view.audio == Status::Starting && self.voiced < VOICED_UPDATES || self.view.audio == Status::Unheard && !self.view.trouble;
        for i in 0..STROKES {
            let out = (i as f64 - 5.5).abs();
            let height = heights.map_or_else(|| 3.0 + 13.0 * made_up_voice(self.spoken - out * 0.045).max(0.0) * (1.0 - out * 0.05), |heights| heights[i]);
            self.springs.target[HALF + i] = ((bar_height(height, self.scale, self.bar) - self.bar) / 2.0).max(0.0);
            if self.chasing == 0.0 {
                self.springs.target[GLOW + i] = self.strength[i] * if quiet && !self.view.demo { 0.5 } else { 1.0 };
            }
        }
    }

    /// Light runs round the strokes. Nothing rotates.
    fn sample_work(&mut self, dt: f64) {
        self.turn += dt / if self.reduced { 1.8 } else { self.chasing };
        self.bloom = (self.bloom - dt / 0.4).max(0.0);
        for i in 0..STROKES {
            let f = (self.turn + i as f64 / STROKES as f64) % 1.0;
            self.springs.target[GLOW + i] = (0.24 + 0.76 * f * f).max(self.bloom);
        }
    }

    /// Dots light up clockwise and join into an arc. The pace comes from the last
    /// load and keeps slowing, so the last dot waits for the model itself.
    fn sample_load(&mut self, dt: f64) {
        self.filled += dt;
        let reach = (STROKES as f64 - 0.6) * (1.0 - (-2000.0 * self.filled / self.view.load_ms).exp());
        let breath = if self.reduced { 0.0 } else { 0.16 * (1.0 - (self.filled * 4.6).cos()) };
        let ring = self.glyph(Glyph::Ring);
        for (i, stroke) in ring.iter().enumerate().take(STROKES) {
            let place = clockwise(i) as f64;
            let part = (reach - place).clamp(0.0, 1.0);
            let on = part * part * (3.0 - 2.0 * part);
            let next = if place == reach.floor() { breath } else { 0.0 };
            self.springs.target[GLOW + i] = (0.28 + 0.72 * on + next).min(1.0);
            self.springs.target[HALF + i] = stroke.half * if self.reduced { 1.0 } else { on };
        }
    }

    pub(super) fn pose(&self) -> Pose {
        let p = &self.springs.position;
        let (w, h) = (p[W].max(4.0), p[H].max(4.0));
        let (sx, sy) = ((p[AX] * 2.0 - 1.0) * p[SHIFT], (p[AY] * 2.0 - 1.0) * p[SHIFT]);
        let angle = self.tilt();
        let cos = angle.cos();
        let [fw, fh] = self.frame;
        Pose {
            x: held(p[AX], CANVAS_W, w, self.gap) + sx,
            y: held(p[AY], CANVAS_H, h, self.gap) + sy,
            w, h, sx, sy, angle,
            // It rotates around its middle, and stays inside the edges while it does.
            px: self.middle(AX, CANVAS_W, fw) + sx,
            py: self.middle(AY, CANVAS_H, fh) + sy,
            dx: self.middle(AX, CANVAS_W, span(fw, fh, cos)) + sx,
            dy: self.middle(AY, CANVAS_H, span(fh, fw, cos)) + sy,
        }
    }

    /* ---------- the loop ---------- */

    fn wake(&mut self) {
        if !self.awake {
            self.count_at = None;
            self.before = None;
            self.awake = true;
        }
    }

    /// Moves everything to `now`. Call it once for every frame it asks for.
    pub(super) fn tick(&mut self, now: f64) {
        let passed = self.before.map_or(0.0, |before| now - before);
        self.before = Some(now);
        let dt = if passed > 0.0 { passed.min(50.0) / 1000.0 } else { 0.008 };
        if self.voicing {
            self.sample_voice(now, dt);
        } else if self.filling {
            // The ring follows the clock, also when a busy computer drops frames.
            self.sample_load(passed / 1000.0);
        } else if self.chasing > 0.0 {
            self.sample_work(dt);
        }
        let waiting = self.state != State::Idle && self.swapping.is_none() && self.open_gates(now);
        let still = self.springs.advance(dt);
        self.circle = (self.circle + (if self.circling { dt } else { -dt }) / BEND_TIME).clamp(0.0, 1.0);
        let counting = self.tell_time(now);
        if let Some(which) = self.swapping.filter(|which| self.springs.position[*which] < HIDDEN) {
            let mark_faded = which == VEIL;
            self.springs.snap(which, 0.0);
            self.swapping = None;
            if !mark_faded {
                self.layout = None;
            }
            self.swapped = !mark_faded && self.next_edge != self.edge;
            self.update(mark_faded);
        }
        if still && !waiting && self.state == State::Idle && self.swapping.is_none() {
            self.awake = false;
            self.voicing = false;
            self.filling = false;
            self.chasing = 0.0;
            self.said.push(Said::Hidden);
            return;
        }
        self.awake = !still || waiting || self.swapping.is_some() || self.voicing || self.filling || self.chasing > 0.0 || self.circle != f64::from(u8::from(self.circling));
        // Nothing moves, so the time alone needs only as many frames as it has digits.
        if !self.awake && counting {
            self.count_at = Some(now + 100.0);
        }
    }

    /* ---------- from outside ---------- */

    /// Applies the newest view. Call it as often as it changes.
    pub(super) fn show(&mut self, now: f64, next: &View) {
        let from = self.state;
        let rescaled = !self.first && self.scale != next.monitor_scale.unwrap_or(self.ratio);
        self.view.clone_from(next);
        self.state = next.state;
        self.next_edge = next.edge;
        if std::mem::take(&mut self.first) || rescaled {
            self.resize();
        }
        if self.state != from {
            self.slow_at = None;
            self.note_at = None;
            // Once there are words they stay, so the capsule does not shrink between steps.
            self.slow &= self.state.is_working();
            if !self.state.is_listening() {
                self.note_for = None;
                self.app_named = false;
            }
            if self.state.is_working() && !self.slow {
                let wait = if self.state != State::LoadingModel {
                    SLOW_MS
                } else if next.load_ms < QUICK_LOAD_MS {
                    QUICK_LOAD_MS
                } else {
                    LOAD_WORDS_MS
                };
                self.slow_at = Some(now + wait);
            }
        }
        // Only news gets words: a context that differs from the last dictation's.
        // An app that starts to record always is.
        if let Some(context) = next.context.as_ref().filter(|_| self.state.is_listening() && !next.demo) {
            let is_news = if next.app { !self.app_named } else { *context != self.known_context };
            if is_news {
                if next.app {
                    self.app_named = true;
                } else {
                    self.known_context.clone_from(context);
                }
                if next.app || context != "Everywhere" {
                    self.note_for = Some(context.clone());
                    self.note_at = Some(now + NOTE_MS);
                }
            }
        }
        self.update(false);
    }

    /// A new dictation: forgets the last room and voice. The pill may not be visible yet.
    pub(super) fn listen(&mut self) {
        self.voice = Voice::new();
        self.voiced = 0;
    }

    /// One loudness value per 10 ms, and whether the speech detector hears a voice.
    pub(super) fn hear(&mut self, levels: &[f32], voice: Option<bool>) {
        self.voice.push(levels, voice.unwrap_or(true));
        if self.voiced >= VOICED_UPDATES {
            return;
        }
        self.voiced = if voice == Some(true) { self.voiced + 1 } else { 0 };
        if self.voiced == VOICED_UPDATES && self.state.is_listening() {
            self.update(false);
        }
    }

    pub(super) fn next_timer(&self) -> Option<f64> {
        [self.slow_at, self.note_at, self.count_at].into_iter().flatten().reduce(f64::min)
    }

    /// Runs the one timer that is due first.
    pub(super) fn fire(&mut self) {
        let Some(first) = self.next_timer() else { return };
        if self.slow_at == Some(first) {
            self.slow_at = None;
            self.slow = true;
            self.update(false);
        } else if self.note_at == Some(first) {
            self.note_at = None;
            self.note_for = None;
            self.update(false);
        } else {
            self.count_at = None;
            self.wake();
        }
    }
}

/// Marks words that are only on screen until they have faded. It is never painted.
pub(super) const STALE: char = '\u{0}';
