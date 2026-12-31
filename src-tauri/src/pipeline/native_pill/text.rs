//! The pill's words. They are written with the cuts of Inter that the web pill
//! loads. A character Inter does not have, like an emoji or Chinese in the name of
//! a Context, is drawn by the system.
use super::raster::{Canvas, Paint, Place, Rgb};
use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder, Tag};
use rustybuzz::{Face, Feature, UnicodeBuffer};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

/// The same files, in the same order of preference, as `@fontsource-variable/inter/opsz.css`.
/// Made by `scripts/pill-fonts.py`.
static FILES: [&[u8]; 5] = [
    include_bytes!("fonts/inter-latin.ttf"),
    include_bytes!("fonts/inter-latin-ext.ttf"),
    include_bytes!("fonts/inter-vietnamese.ttf"),
    include_bytes!("fonts/inter-cyrillic.ttf"),
    include_bytes!("fonts/inter-greek.ttf"),
];
const ASCENT: f64 = 1984.0 / 2048.0;
const DESCENT: f64 = 494.0 / 2048.0;

fn face(at: usize) -> Option<&'static Face<'static>> {
    static FACES: [OnceLock<Option<Face<'static>>>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    FACES[at].get_or_init(|| Face::from_slice(FILES[at], 0)).as_ref()
}

/// Something the system wrote, in the canvas's format and in its pixels.
#[derive(Clone, Default)]
pub(super) struct Picture {
    /// Where the next letter starts.
    pub(super) advance: f64,
    /// The top left corner, from the start of the baseline.
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) width: usize,
    pub(super) pixels: Vec<u8>,
}

/// Writes one line of text in any font that has it. Gets its size in units, and how many
/// pixels a unit has.
pub(super) type Foreign = fn(&str, f64, f64, Rgb) -> Option<Picture>;

type Side = [[f32; 2]; 2];

enum Part {
    /// In units of the canvas, from the start of the baseline.
    Letters(Vec<Side>),
    Foreign { x: f64, text: String },
}

pub(super) struct Line {
    pub(super) width: f64,
    parts: Vec<Part>,
}

/// What a line is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Style {
    Word,
    Row,
    /// Every digit is as wide as the others, so a time does not shake while it counts.
    Time,
}

impl Style {
    pub(super) fn size(self) -> f64 {
        if self == Self::Word { 12.5 } else { 12.0 }
    }

    /// From the top of a line this high to where its letters stand. Browsers round
    /// the font's height above and below the baseline before they centre it.
    fn baseline(self, height: f64) -> f64 {
        // Edge leaves one more unit below the line, on every scale.
        let more = if cfg!(target_os = "windows") { 1.0 } else { 0.0 };
        let (up, down) = ((ASCENT * self.size()).round(), (DESCENT * self.size()).round() + more);
        up + (height - up - down) / 2.0
    }
}

/// Heights that letters share, in font units, and how far round ones reach past them:
/// tails, the line they stand on, small letters, capitals and tall letters.
const HEIGHTS: [(f32, f32); 5] = [(-420.0, 24.0), (0.0, 24.0), (1118.0, 24.0), (1490.0, 24.0), (1550.0, 24.0)];

/// Fits heights to whole pixels, which FreeType does for every other text on Linux.
/// Without it, small letters look soft next to it. The other systems leave them alone.
#[derive(Clone, Copy)]
struct Fit([(f32, f32); HEIGHTS.len()]);

impl Fit {
    /// `scale` is how many pixels a font unit has.
    fn new(scale: f32) -> Self {
        Self(HEIGHTS.map(|(height, _)| {
            let pixels = height * scale;
            // Small letters rather grow than shrink.
            let up = if height == 1118.0 { 0.625 } else { 0.5 };
            (height, (pixels + up).floor() / scale)
        }))
    }

    fn map(&self, y: f32) -> f32 {
        // A round letter ends where a flat one does.
        let flat = HEIGHTS.iter().find(|(height, past)| {
            let over = if *height > 0.0 { y - height } else { height - y };
            (0.0..=*past).contains(&over)
        });
        let y = flat.map_or(y, |(height, _)| *height);
        let above = self.0.iter().position(|(height, _)| y <= *height).unwrap_or(self.0.len() - 1).max(1);
        let ((y0, to0), (y1, to1)) = (self.0[above - 1], self.0[above]);
        if y < y0 || y > y1 {
            return if y > y1 { y + to1 - y1 } else { y + to0 - y0 };
        }
        to0 + (y - y0) * (to1 - to0) / (y1 - y0)
    }
}

/// The Mac makes letters a little heavier than their outlines, and WebKit goes along with it.
/// This is how far each side of a letter moves out, in sizes of the font.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const HEAVIER: f64 = 0.009;

/// Moves the sides of one closed outline outwards by this much.
fn thicken(sides: &mut [Side], by: f32) {
    let ways: Vec<[f32; 2]> = sides
        .iter()
        .map(|[from, to]| {
            let [x, y] = [to[0] - from[0], to[1] - from[1]];
            let long = x.hypot(y);
            if long > 1e-6 { [x / long, y / long] } else { [0.0; 2] }
        })
        .collect();
    let real = |way: &[f32; 2]| *way != [0.0; 2];
    let many = sides.len();
    let corner = |i: usize| {
        // Sides without a length have no direction, so the next one that has counts.
        let before = (1..=many).map(|k| ways[(i + many - k) % many]).find(real).unwrap_or_default();
        let after = (0..many).map(|k| ways[(i + k) % many]).find(real).unwrap_or_default();
        let sum = [before[0] + after[0], before[1] + after[1]];
        // A sharp corner would otherwise become a spike.
        let share = by * 2.0 / (sum[0] * sum[0] + sum[1] * sum[1]).max(0.8);
        [sum[1] * share, -sum[0] * share]
    };
    let moves: Vec<[f32; 2]> = (0..many).map(corner).collect();
    for (i, side) in sides.iter_mut().enumerate() {
        let next = moves[(i + 1) % many];
        *side = [[side[0][0] + moves[i][0], side[0][1] + moves[i][1]], [side[1][0] + next[0], side[1][1] + next[1]]];
    }
}

/// Windows makes light letters heavier and dark ones lighter, and Edge goes along with it.
/// This is how Skia does it, with the contrast and the gamma that Windows starts with.
/// Takes the share of a pixel that a letter covers, and says how much ink it gets.
fn on_windows(color: Rgb) -> impl Fn(f32) -> f32 {
    const GAMMA: f32 = 2.2;
    let [r, g, b] = color.map(|value| (value / 255.0) as f32);
    let ink = (0.2126 * r.powf(GAMMA) + 0.7152 * g.powf(GAMMA) + 0.0722 * b.powf(GAMMA)).powf(1.0 / GAMMA);
    // It takes the opposite for what is behind the letters.
    let back = 1.0 - ink;
    let (light, dark) = (ink.powf(GAMMA), back.powf(GAMMA));
    move |covered| {
        let covered = covered + (1.0 - covered) * dark * covered;
        if (ink - back).abs() < 1.0 / 256.0 {
            return covered;
        }
        (((light * covered + dark * (1.0 - covered)).powf(1.0 / GAMMA) - back) / (ink - back)).clamp(0.0, 1.0)
    }
}

const MANY: usize = 200;

pub(super) struct Writer {
    foreign: Foreign,
    ratio: f64,
    lines: HashMap<(Style, String), Rc<Line>>,
    pictures: HashMap<(Style, String, [u8; 3]), Rc<Picture>>,
}

impl Writer {
    pub(super) fn new(foreign: Foreign) -> Self {
        Self { foreign, ratio: 1.0, lines: HashMap::new(), pictures: HashMap::new() }
    }

    pub(super) fn set_ratio(&mut self, ratio: f64) {
        if self.ratio != ratio {
            self.ratio = ratio;
            self.lines.clear();
            self.pictures.clear();
        }
    }

    pub(super) fn line(&mut self, style: Style, text: &str) -> Rc<Line> {
        // Looked up in every frame, so this has to stay cheap.
        let key = (style, text.to_string());
        if let Some(line) = self.lines.get(&key) {
            return line.clone();
        }
        if self.lines.len() >= MANY {
            self.lines.clear();
        }
        let line = Rc::new(self.set(style, text));
        self.lines.insert(key, line.clone());
        line
    }

    fn picture(&mut self, style: Style, text: &str, color: Rgb) -> Rc<Picture> {
        let key = (style, text.to_string(), color.map(|value| value.round() as u8));
        if let Some(picture) = self.pictures.get(&key) {
            return picture.clone();
        }
        if self.pictures.len() >= MANY {
            self.pictures.clear();
        }
        let picture = Rc::new((self.foreign)(text, style.size(), self.ratio, color).unwrap_or_default());
        self.pictures.insert(key, picture.clone());
        picture
    }

    fn set(&mut self, style: Style, text: &str) -> Line {
        let mut line = Line { width: 0.0, parts: Vec::new() };
        for (font, run) in runs(text) {
            match font.and_then(face) {
                Some(face) => {
                    let (letters, width) = shape(face, style, run, line.width, self.ratio);
                    line.parts.push(Part::Letters(letters));
                    line.width += width;
                }
                None => {
                    let width = self.picture(style, run, [0.0; 3]).advance / self.ratio;
                    line.parts.push(Part::Foreign { x: line.width, text: run.to_string() });
                    line.width += width;
                }
            }
        }
        line
    }

    /// How far below the top of a line this high its letters stand, on a whole pixel.
    pub(super) fn baseline(&self, style: Style, height: f64) -> f64 {
        super::springs::round(style.baseline(height) * self.ratio) / self.ratio
    }

    /// Writes a line whose letters stand on `x`, `y`.
    pub(super) fn write(&mut self, canvas: &mut Canvas, place: Place, style: Style, text: &str, [x, y]: [f64; 2], paint: Paint) {
        if text.is_empty() || paint.alpha <= 0.0 {
            return;
        }
        let line = self.line(style, text);
        let start = place.then(Place::at(x, y));
        for part in &line.parts {
            match part {
                Part::Letters(sides) if cfg!(target_os = "windows") => canvas.letters(start, sides, paint, on_windows(paint.color)),
                Part::Letters(sides) => canvas.letters(start, sides, paint, |covered| covered),
                Part::Foreign { x, text } => {
                    let picture = self.picture(style, text, paint.color);
                    let [left, top] = start.map([*x, 0.0]).map(|at| at.round() as i32);
                    canvas.picture([left + picture.left, top + picture.top], picture.width, &picture.pixels, paint.alpha);
                }
            }
        }
    }
}

/// Characters that belong to the one before them.
fn joins(c: char) -> bool {
    matches!(c, '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}')
}

fn right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// Splits text into pieces that one font can write. `None` is up to the system.
fn runs(text: &str) -> Vec<(Option<usize>, &str)> {
    // Words that run the other way have to be put in order together.
    if text.chars().any(right_to_left) {
        return vec![(None, text)];
    }
    let mut out: Vec<(Option<usize>, &str)> = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        let last = out.last().map(|(font, _)| *font);
        // A sign that is only an emoji because of what follows it is one from the start.
        let emoji = text[i..].chars().nth(1) == Some('\u{fe0f}');
        let has = |at: usize| face(at).is_some_and(|face| face.glyph_index(c).is_some());
        let font = match last {
            Some(last) if joins(c) => last,
            // A space goes with the words around it.
            Some(None) if c == ' ' => None,
            _ if emoji => None,
            _ => (0..FILES.len()).find(|at| has(*at)),
        };
        if last == Some(font) {
            let end = i + c.len_utf8();
            if let Some(run) = out.last_mut() {
                run.1 = &text[start..end];
            }
        } else {
            start = i;
            out.push((font, &text[i..i + c.len_utf8()]));
        }
    }
    out
}

fn shape(face: &Face, style: Style, text: &str, from: f64, ratio: f64) -> (Vec<Side>, f64) {
    let scale = style.size() / f64::from(face.units_per_em());
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    let features: &[Feature] = if style == Style::Time { &[Feature::new(Tag::from_bytes(b"tnum"), 1, ..)] } else { &[] };
    let glyphs = rustybuzz::shape(face, features, buffer);
    let fit = cfg!(target_os = "linux").then(|| Fit::new((scale * ratio) as f32));
    let heavier = if cfg!(target_os = "macos") { (HEAVIER * style.size()) as f32 } else { 0.0 };
    let mut pen = Pen { scale: scale as f32, fit, heavier, ..Pen::default() };
    let mut x = 0;
    for (glyph, at) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
        pen.origin = [
            (from + f64::from(x + at.x_offset) * scale) as f32,
            (-f64::from(at.y_offset) * scale) as f32,
        ];
        face.outline_glyph(GlyphId(glyph.glyph_id as u16), &mut pen);
        x += at.x_advance;
    }
    (pen.sides, f64::from(x) * scale)
}

/// Turns a letter's outline into straight sides. Letters are 12 pixels high, so four per curve do.
#[derive(Default)]
struct Pen {
    fit: Option<Fit>,
    origin: [f32; 2],
    scale: f32,
    heavier: f32,
    /// Where the outline that is being drawn starts, as a place and in `sides`.
    start: [f32; 2],
    first: usize,
    at: [f32; 2],
    sides: Vec<Side>,
}

impl Pen {
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        let y = self.fit.map_or(y, |fit| fit.map(y));
        [self.origin[0] + x * self.scale, self.origin[1] - y * self.scale]
    }

    fn to(&mut self, to: [f32; 2]) {
        self.sides.push([self.at, to]);
        self.at = to;
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.start = self.at;
        self.first = self.sides.len();
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.to(self.point(x, y));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, by, to) = (self.at, self.point(x1, y1), self.point(x, y));
        for i in 1..=4 {
            let t = i as f32 / 4.0;
            let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
            self.to([a * from[0] + b * by[0] + c * to[0], a * from[1] + b * by[1] + c * to[1]]);
        }
    }

    /// Inter has no cubic curves.
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        self.line_to(x, y);
    }

    fn close(&mut self) {
        self.to(self.start);
        if self.heavier > 0.0 {
            thicken(&mut self.sides[self.first..], self.heavier);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_for_everything(text: &str, size: f64, ratio: f64, _: Rgb) -> Option<Picture> {
        let size = size * ratio;
        let width = size.round() as usize;
        Some(Picture { advance: size * text.chars().count() as f64, left: 0, top: -(width as i32), width, pixels: vec![255; width * width * 4] })
    }

    #[test]
    fn a_time_is_as_wide_as_every_other_time() {
        let mut writer = Writer::new(box_for_everything);
        let width = writer.line(Style::Time, "1.1 s").width;
        assert!((width - writer.line(Style::Time, "0.8 s").width).abs() < 1e-9);
        assert!((writer.line(Style::Row, "1.1 s").width - writer.line(Style::Row, "0.8 s").width).abs() > 0.5);
    }

    #[test]
    fn letters_are_set_like_a_browser_sets_them() {
        let mut writer = Writer::new(box_for_everything);
        // "To" is closer together than its letters alone, as Inter asks for.
        let pair = writer.line(Style::Word, "To").width;
        assert!(pair < writer.line(Style::Word, "T").width + writer.line(Style::Word, "o").width - 0.3);
        // Measured in Edge, Windows has them a little higher.
        let expected = if cfg!(target_os = "windows") { (12.0, 13.0) } else { (12.5, 13.5) };
        assert_eq!((Style::Word.baseline(16.0), Style::Row.baseline(18.0)), expected);
    }

    #[test]
    fn what_inter_lacks_goes_to_the_system_in_whole_pieces() {
        let fonts = |text| runs(text).into_iter().map(|(font, run)| (font, run.to_string())).collect::<Vec<_>>();
        assert_eq!(fonts("Mail"), [(Some(0), "Mail".into())]);
        assert_eq!(fonts("Почта"), [(Some(3), "Почта".into())]);
        assert_eq!(fonts("a 👩‍💻 b"), [(Some(0), "a ".into()), (None, "👩‍💻 ".into()), (Some(0), "b".into())]);
        assert_eq!(fonts("日本 語"), [(None, "日本 語".into())]);
        assert_eq!(fonts("דואר Mail"), [(None, "דואר Mail".into())]);
        assert_eq!(fonts(""), []);
        let mut writer = Writer::new(box_for_everything);
        writer.set_ratio(2.0);
        assert!((writer.line(Style::Word, "日本").width - 25.0).abs() < 1e-9);
    }

    #[test]
    fn a_heavier_letter_grows_on_every_side() {
        let around = |points: &[[f32; 2]]| (0..points.len()).map(|i| [points[i], points[(i + 1) % points.len()]]).collect::<Vec<Side>>();
        // Like the outside of a letter, and like the hole in an "o", which runs the other way.
        let mut square = around(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
        let mut hole = around(&[[2.0, 2.0], [2.0, 8.0], [8.0, 8.0], [8.0, 2.0]]);
        thicken(&mut square, 0.5);
        thicken(&mut hole, 0.5);
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        assert!(near(square[0][0], [-0.5, -0.5]) && near(square[2][0], [10.5, 10.5]), "{square:?}");
        assert!(near(hole[0][0], [2.5, 2.5]) && near(hole[2][0], [7.5, 7.5]), "{hole:?}");
    }

    #[test]
    fn windows_changes_the_weight_of_letters_like_edge() {
        // Measured in Edge at half cover: 0.72 for white letters, 0.45 for black ones.
        for (color, half) in [([255.0; 3], 0.73), ([17.0; 3], 0.47)] {
            let weight = on_windows(color);
            assert!((weight(0.5) - half).abs() < 0.01, "{}", weight(0.5));
            assert!(weight(0.0).abs() < 1e-3 && (weight(1.0) - 1.0).abs() < 1e-3);
        }
        assert!(on_windows([127.5; 3])(0.5) > 0.5);
    }

    #[test]
    fn every_letter_is_filled() {
        let mut writer = Writer::new(box_for_everything);
        let mut canvas = Canvas::new(300, 40);
        writer.write(&mut canvas, Place::sized(2.0), Style::Word, "Transcribing 日", [4.0, 14.0], Paint::solid([255.0; 3]));
        let covered: f64 = canvas.pixels.chunks(4).map(|pixel| f64::from(pixel[3]) / 255.0).sum();
        assert!((800.0..1400.0).contains(&covered), "{covered}");
        let area = canvas.painted();
        assert!(area.left >= 6 && area.right < 260, "{area:?}");
    }
}
