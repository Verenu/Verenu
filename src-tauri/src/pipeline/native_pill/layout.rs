use super::controller::State;
use super::glyphs::Glyph;
use super::notices::{Action, Notice};
use super::springs::round;
use crate::pipeline::pill_position::PillEdge;

pub(super) const CANVAS_W: f64 = 400.0;
pub(super) const CANVAS_H: f64 = 200.0;
pub(super) const EDGE_GAP: f64 = 14.0;
const SHORT: f64 = 32.0;
pub(super) const RADIUS: f64 = 16.0;
pub(super) const LINE: f64 = 16.0;
const VOICE: f64 = 86.0;
const HANDS: f64 = 126.0;
const MAX_LINES: usize = 6;
const APP_W: f64 = 300.0;
const BUTTON: f64 = 24.0;
const END: f64 = 4.0;
const CARD_W: f64 = 256.0;
pub(super) const ROW: f64 = 18.0;
pub(super) const TIME_W: f64 = 42.0;
const PAD: f64 = 14.0;
const DETAIL_W: [f64; 2] = [256.0, 344.0];
const DETAIL_SIDE_W: [f64; 2] = [220.0, 272.0];
const MUTED_W: f64 = 320.0;
const MAX_DETAIL: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    Dismiss, Cancel, Confirm, Retry, Resume, Copy, More, Sign, Unmute,
}
pub(super) const BUTTONS: [Button; 9] =
    [Button::Dismiss, Button::Cancel, Button::Confirm, Button::Retry, Button::Resume, Button::Copy, Button::More, Button::Sign, Button::Unmute];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "lowercase"))]
pub(super) enum Tone {
    Ink, Voice, Danger, Warning, Muted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Face {
    Check, Micoff, Warning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trouble {
    Muted, Unheard, Weak,
}

pub(super) struct Input<'a> {
    pub(super) edge: PillEdge,
    pub(super) state: State,
    pub(super) note: &'a str,
    pub(super) app: bool,
    pub(super) label: &'a str,
    pub(super) notice: Option<&'a Notice>,
    pub(super) trouble: Option<Trouble>,
    pub(super) rows: usize,
    pub(super) more: bool,
    pub(super) tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rows {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) n: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layout {
    pub(super) w: f64,
    pub(super) h: f64,
    pub(super) glyph: Glyph,
    pub(super) gx: f64,
    pub(super) gy: f64,
    pub(super) text: String,
    pub(super) lines: usize,
    pub(super) tx: f64,
    pub(super) ty: f64,
    pub(super) tw: f64,
    pub(super) tone: Tone,
    pub(super) face: Face,
    pub(super) detail: Vec<String>,
    pub(super) rows: Option<Rows>,
    pub(super) buttons: [Option<(f64, f64)>; BUTTONS.len()],
}

impl Layout {
    fn button(&mut self, name: Button, x: f64, y: f64) {
        self.buttons[name as usize] = Some((x, y));
    }

    pub(super) fn is_live(&self) -> bool {
        self.buttons.iter().enumerate().any(|(i, at)| at.is_some() && i != Button::Sign as usize)
    }
}

pub(super) type Measure<'a> = &'a mut dyn FnMut(&str) -> f64;

fn head(text: &str, chars: usize) -> &str {
    text.char_indices().nth(chars).map_or(text, |(at, _)| &text[..at])
}

fn wrap(text: &str, max: f64, width: Measure) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let joined = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if width(&joined) <= max {
            line = joined;
            continue;
        }
        if !line.is_empty() {
            out.push(line);
        }
        line = word.to_string();
        while width(&line) > max && line.chars().count() > 1 {
            let count = line.chars().count();
            let mut n = 1;
            while n < count && width(head(&line, n + 1)) <= max {
                n += 1;
            }
            let rest = line.split_off(head(&line, n).len());
            out.push(std::mem::replace(&mut line, rest));
        }
    }
    out.push(line);
    out
}

fn paragraph(text: &str, widths: [f64; 2], width: Measure) -> Vec<String> {
    let Some(max) = widths.into_iter().find(|one| wrap(text, *one, width).len() <= MAX_DETAIL) else {
        let mut lines = wrap(text, widths[1], width);
        let rest = lines[MAX_DETAIL - 1..=MAX_DETAIL].join(" ");
        lines.truncate(MAX_DETAIL - 1);
        lines.push(ellipsis(&rest, widths[1], width));
        return lines;
    };
    let count = wrap(text, max, width).len();
    let (mut lo, mut hi) = (max / 2.0, max);
    while hi - lo > 4.0 {
        let mid = (hi + lo) / 2.0;
        if wrap(text, mid, width).len() > count {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    wrap(text, hi, width)
}

pub(super) fn ellipsis(text: &str, max: f64, width: Measure) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    let cut = |n: usize| format!("{}…", head(text, n).trim_end());
    let mut n = text.chars().count();
    while n > 1 && width(&cut(n)) > max {
        n -= 1;
    }
    cut(n)
}

fn even(n: f64) -> f64 {
    n + f64::from(n as i32 & 1)
}

fn is_side(edge: PillEdge) -> bool {
    matches!(edge, PillEdge::Left | PillEdge::Right)
}

pub(super) fn describe(input: &Input, width: Measure) -> Layout {
    let Input { edge, state, .. } = *input;
    let side = is_side(edge);
    let mirror = edge == PillEdge::Right;
    let mut out = Layout {
        w: SHORT, h: SHORT, glyph: Glyph::Check, gx: 16.0, gy: 16.0, text: String::new(), lines: 1,
        tx: 0.0, ty: 8.0, tw: 0.0, tone: input.tone, face: Face::Check, detail: Vec::new(), rows: None,
        buttons: [None; BUTTONS.len()],
    };
    let open = input.rows > 0;

    if state.is_listening() {
        let hands = state == State::Handsfree;
        let muted = input.trouble == Some(Trouble::Muted);
        let sign = input.trouble.map(|_| if muted { Face::Micoff } else { Face::Warning });
        let beside = !hands && !open && sign == Some(Face::Warning);
        let long = if hands { HANDS } else { VOICE + if beside { BUTTON } else { 0.0 } };
        if let Some(sign) = sign.filter(|_| !open) {
            out.face = sign;
        }
        let muted = muted && !hands;
        if open {
            out.glyph = if muted { Glyph::Micoff } else if side { Glyph::Column } else { Glyph::Row };
            card(&mut out, edge, input.rows, if side { long } else { 0.0 });
            if hands {
                let (gx, gy) = (out.gx, out.gy);
                if side {
                    out.button(Button::Cancel, gx - 12.0, gy - HANDS / 2.0 + 4.0);
                    out.button(Button::Confirm, gx - 12.0, gy + HANDS / 2.0 - 28.0);
                } else {
                    out.button(Button::Cancel, gx - HANDS / 2.0 + 4.0, gy - 12.0);
                    out.button(Button::Confirm, gx + HANDS / 2.0 - 28.0, gy - 12.0);
                }
            }
            return out;
        }
        if !input.note.is_empty() {
            let parts = input.note.split('\n');
            let rows: Vec<String> = if input.app {
                parts.flat_map(|part| wrap(part, APP_W, width)).take(MAX_LINES).collect()
            } else {
                let cut: Vec<String> = parts.map(|part| ellipsis(part, 150.0, width)).collect();
                if side { cut } else { vec![cut.join(" · ")] }
            };
            out.lines = rows.len();
            out.tw = rows.iter().map(|row| width(row)).fold(f64::MIN, f64::max);
            out.text = rows.join("\n");
        }
        let worded = !out.text.is_empty();
        if side {
            out.w = SHORT + if worded { even(out.tw + 14.0) } else { 0.0 };
            out.h = if hands || beside || !worded { long } else if muted { SHORT } else { 40.0 };
            out.glyph = if muted { Glyph::Micoff } else if worded && !hands && !beside { Glyph::Stack } else { Glyph::Column };
            out.gx = if mirror { out.w - 16.0 } else { 16.0 };
            out.gy = if beside { VOICE / 2.0 } else { out.h / 2.0 };
            out.tx = if mirror { 14.0 } else { SHORT };
            out.ty = (out.h - out.lines as f64 * LINE) / 2.0;
            let (x, h) = (out.gx - 12.0, out.h);
            if hands {
                out.button(Button::Cancel, x, 4.0);
                out.button(Button::Confirm, x, h - 28.0);
            }
            if beside {
                out.button(Button::Sign, x, h - 32.0);
            }
        } else {
            let row = if worded { out.lines as f64 * LINE + 2.0 } else { 0.0 };
            out.w = long.max(even(out.tw + 32.0));
            out.h = SHORT + row;
            out.glyph = if muted { Glyph::Micoff } else { Glyph::Row };
            out.gx = out.w / 2.0 - if beside { BUTTON / 2.0 } else { 0.0 };
            out.gy = if edge == PillEdge::Top { 16.0 } else { out.h - 16.0 };
            out.tx = (out.w - out.tw) / 2.0;
            out.ty = if edge == PillEdge::Top { SHORT - 5.0 } else { 7.0 };
            let (y, middle) = (out.gy - 12.0, out.w / 2.0);
            if hands {
                out.button(Button::Cancel, middle - HANDS / 2.0 + 4.0, y);
                out.button(Button::Confirm, middle + HANDS / 2.0 - 28.0, y);
            }
            if beside {
                out.button(Button::Sign, middle + long / 2.0 - 32.0, y);
            }
        }
        return out;
    }

    if let Some(said) = input.notice {
        notice(&mut out, edge, said, width);
        return out;
    }

    if state.is_about_muting() {
        speaker(&mut out, edge, state == State::Muted, input.label, width);
        return out;
    }

    match state {
        State::LoadingModel => out.glyph = Glyph::Dial,
        State::Transcribing => out.glyph = Glyph::Spokes,
        State::Cleaning | State::Pasting => out.glyph = Glyph::Ring,
        _ => {}
    }
    if open {
        card(&mut out, edge, input.rows, if side { VOICE } else { 0.0 });
        if input.more {
            let at = if side { (out.gx - 12.0, out.gy + 15.0) } else { (out.w - 28.0, out.gy - 12.0) };
            out.button(Button::More, at.0, at.1);
        }
        return out;
    }
    if input.label.is_empty() || state == State::Done {
        return out;
    }
    out.text = input.label.to_string();
    out.tw = width(&out.text);
    out.w = even(SHORT + out.tw + PAD);
    out.gx = if mirror { out.w - 16.0 } else { 16.0 };
    out.tx = if mirror { PAD } else { SHORT };
    out
}

fn speaker(out: &mut Layout, edge: PillEdge, silent: bool, label: &str, width: Measure) {
    out.glyph = if silent { Glyph::Silent } else { Glyph::Sound };
    if !label.is_empty() {
        out.text = ellipsis(label, MUTED_W, width);
        out.tw = width(&out.text);
        if is_side(edge) {
            let mirror = edge == PillEdge::Right;
            out.w = even((SHORT + out.tw + PAD).ceil());
            out.gx = if mirror { out.w - 16.0 } else { 16.0 };
            out.tx = if mirror { PAD } else { SHORT };
        } else {
            let top = edge == PillEdge::Top;
            out.w = even((out.tw + 32.0).ceil());
            out.h = SHORT + LINE + 4.0;
            out.gx = out.w / 2.0;
            out.gy = if top { 16.0 } else { out.h - 16.0 };
            out.tx = (out.w - out.tw) / 2.0;
            out.ty = if top { SHORT - 3.0 } else { 7.0 };
        }
    }
    if silent {
        let (x, y) = (out.gx - BUTTON / 2.0, out.gy - BUTTON / 2.0);
        out.button(Button::Unmute, x, y);
    }
}

fn notice(out: &mut Layout, edge: PillEdge, said: &Notice, width: Measure) {
    let side = is_side(edge);
    let mid = (SHORT - BUTTON) / 2.0;
    let action = said.action.map(|action| match action {
        Action::Retry => Button::Retry,
        Action::Resume => Button::Resume,
        Action::Copy => Button::Copy,
    });
    let mut buttons: Vec<(Button, f64)> = Vec::with_capacity(2);
    let mut x = END;
    let mut button = |name: Option<Button>, x: &mut f64, gap: f64| {
        if let Some(name) = name {
            buttons.push((name, *x));
            *x += BUTTON + gap;
        }
    };
    let tw = width(&said.text);
    let mut words = |x: &mut f64| {
        out.gx = *x + 9.0;
        out.tx = out.gx + 12.0;
        out.tw = tw;
        *x = out.tx + tw;
    };
    match edge {
        PillEdge::Left => {
            button(Some(Button::Dismiss), &mut x, 2.0);
            button(action, &mut x, 6.0);
            words(&mut x);
            x += PAD;
        }
        PillEdge::Right => {
            x = PAD - 2.0;
            words(&mut x);
            x += 8.0;
            button(Some(Button::Dismiss), &mut x, if action.is_some() { 2.0 } else { 0.0 });
            button(action, &mut x, 0.0);
            x += END;
        }
        PillEdge::Bottom | PillEdge::Top => {
            button(Some(Button::Dismiss), &mut x, 2.0);
            words(&mut x);
            x += if action.is_some() { 8.0 } else { PAD };
            button(action, &mut x, END);
        }
    }
    out.glyph = said.sign;
    out.text = said.text.clone();
    out.w = even(x.ceil());
    let last = out.w - x;
    let words_at = out.tx;
    let place = |out: &mut Layout, dx: f64, dy: f64| {
        for (name, at) in &buttons {
            out.button(*name, at + dx + if *at > words_at { last } else { 0.0 }, mid + dy);
        }
    };
    if said.detail.is_empty() {
        place(out, 0.0, 0.0);
        return;
    }

    out.detail = paragraph(&said.detail, if side { DETAIL_SIDE_W } else { DETAIL_W }, width);
    let n = out.detail.len();
    let block = out.detail.iter().map(|line| width(line)).fold(f64::MIN, f64::max);
    let closed = out.w;
    if side {
        out.w = even(closed + (block - out.tw).max(0.0));
        out.h = even((n + 1) as f64 * ROW + 20.0);
        let top = (out.h - (n + 1) as f64 * ROW) / 2.0;
        out.gy = top + ROW / 2.0;
        out.ty = top + (ROW - LINE) / 2.0;
        out.rows = Some(Rows { x: out.tx, y: top + ROW, w: block, n });
        let (dx, dy) = (if edge == PillEdge::Left { 0.0 } else { out.w - closed }, (out.h - SHORT) / 2.0);
        place(out, dx, dy);
    } else {
        out.w = even(closed.max(block + PAD * 2.0));
        out.h = SHORT + n as f64 * ROW + 10.0;
        let dx = (out.w - closed) / 2.0;
        let dy = if edge == PillEdge::Top { 0.0 } else { out.h - SHORT };
        out.gx += dx;
        out.tx += dx;
        out.gy += dy;
        out.ty += dy;
        out.rows = Some(Rows { x: PAD, y: if edge == PillEdge::Top { SHORT - 1.0 } else { 10.0 }, w: out.w - PAD * 2.0, n });
        place(out, dx, dy);
    }
}

fn card(out: &mut Layout, edge: PillEdge, n: usize, least: f64) {
    let rows = n as f64 * ROW;
    let right = edge == PillEdge::Right;
    if is_side(edge) {
        out.w = CARD_W + SHORT - PAD;
        out.h = even(least.max(rows + 22.0));
        out.gx = if right { out.w - 16.0 } else { 16.0 };
        out.gy = out.h / 2.0;
        out.rows = Some(Rows { x: if right { PAD } else { SHORT + 2.0 }, y: (out.h - rows) / 2.0, w: out.w - SHORT - PAD - 2.0, n });
    } else {
        out.w = CARD_W;
        out.h = rows + 12.0 + SHORT;
        out.gx = out.w / 2.0;
        out.gy = if edge == PillEdge::Top { 16.0 } else { out.h - 16.0 };
        out.rows = Some(Rows { x: PAD, y: if edge == PillEdge::Top { SHORT } else { 11.0 }, w: out.w - PAD * 2.0, n });
    }
}

pub(super) fn resized(mut l: Layout, edge: PillEdge, w: f64, h: f64) -> Layout {
    let [ax, ay] = anchors(edge);
    let (dx, dy) = ((w - l.w) * ax, (h - l.h) * ay);
    l.w = w;
    l.h = h;
    l.gx += dx;
    l.gy += dy;
    l.tx += dx;
    l.ty += dy;
    if let Some(rows) = &mut l.rows {
        rows.x += dx;
        rows.y += dy;
    }
    for (x, y) in l.buttons.iter_mut().flatten() {
        *x += dx;
        *y += dy;
    }
    l
}

pub(super) fn anchors(edge: PillEdge) -> [f64; 2] {
    match edge {
        PillEdge::Bottom => [0.5, 1.0],
        PillEdge::Top => [0.5, 0.0],
        PillEdge::Left => [0.0, 0.5],
        PillEdge::Right => [1.0, 0.5],
    }
}

pub(super) fn held(anchor: f64, room: f64, size: f64, gap: f64) -> f64 {
    gap + anchor * (room - gap * 2.0 - size)
}

pub(super) fn bar_sizing(scale: f64, raster: f64) -> (f64, f64) {
    let snap = |px: f64| round(px * scale) / scale;
    if (raster - scale).abs() > 0.001 {
        let mut best = 0.0_f64;
        for backing in 1..=128 {
            let pitch = f64::from(backing) / raster;
            let shown = pitch * scale;
            if (shown - round(shown)).abs() > 0.0001 || shown < 2.0 {
                continue;
            }
            if best == 0.0 || (pitch - 5.0).abs() < (best - 5.0).abs() {
                best = pitch;
            }
        }
        if best != 0.0 && (best - 5.0).abs() <= 1.0 {
            let shown = round(best * scale);
            let width = (shown - 1.0).min(round(shown * 0.6).max(1.0)) / scale;
            return (width, best - width);
        }
    }
    let width = snap(3.0);
    (width, snap(5.0) - width)
}
