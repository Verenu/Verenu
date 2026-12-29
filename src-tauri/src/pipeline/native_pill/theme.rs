//! The colors the pill wears. They follow Settings > Appearance by the same rules as
//! `src/lib/omarchyTheme.ts`, `customTheme.ts`, `colorMath.ts` and `pill/voiceTone.ts`,
//! and `theme.golden.json` holds the two together.
use super::engine::Tones;
use super::raster::Rgb;
use serde_json::Value;
use std::collections::BTreeMap;

const WHITE: Rgb = [255.0; 3];
const BLACK: Rgb = [0.0; 3];
const READABLE: f64 = 4.5;
const COMFORTABLE: f64 = 7.0;
const VISIBLE: f64 = 3.0;
const MIN_STATUS_CHROMA: f64 = 48.0;
const STATUS_WASH: f64 = 0.12;

/// Everything Settings says about colors.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Choice {
    pub(super) mode: String,
    pub(super) accent: Option<String>,
    pub(super) custom: Option<Value>,
    pub(super) omarchy: Option<Palette>,
    pub(super) system_dark: bool,
}

/// A theme's own colors, by name.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Palette {
    pub(super) dark: bool,
    pub(super) colors: BTreeMap<String, String>,
    /// Someone typed these, so they are kept wherever they can be read.
    pub(super) typed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub(super) body: Rgb,
    /// Words, and the buttons that are filled.
    pub(super) ink: Rgb,
    pub(super) voice: Rgb,
    pub(super) danger: Rgb,
    pub(super) warning: Rgb,
    /// How much of `ink` is behind a button under the pointer.
    pub(super) hover: f64,
}

/// How much of the ink a quiet button and the hairline around the pill take.
pub(super) const QUIET: f64 = 0.85;
pub(super) const HAIRLINE: f64 = 0.24;

impl Look {
    pub(super) fn tones(&self) -> Tones {
        Tones { ink: self.ink, voice: self.voice, danger: self.danger, warning: self.warning }
    }

    pub(super) fn of(choice: &Choice) -> Self {
        let palette = match choice.mode.as_str() {
            "light" | "dark" => None,
            "custom" => choice.custom.as_ref().and_then(custom_palette),
            _ => choice.omarchy.clone(),
        };
        let palette = palette.filter(|palette| palette.color("background").is_some() && palette.color("foreground").is_some());
        let accent = choice.accent.as_deref().and_then(hex);
        let Some(palette) = palette else {
            let dark = match choice.mode.as_str() {
                "light" => false,
                "dark" => true,
                _ => choice.system_dark,
            };
            let look = if dark { DARK } else { LIGHT };
            return Self { voice: accent.map_or(look.voice, |accent| voice_tone(accent, look.body)), ..look };
        };
        let look = palette.look();
        // Plain black and white stand for no choice, which a theme fills with its own.
        let chosen = accent.filter(|accent| *accent != BLACK && *accent != WHITE);
        let accent = chosen.or_else(|| palette.accent()).or(accent);
        // Without any of these the page's own accent stays, which is not adjusted.
        let voice = accent.map_or(if palette.dark { WHITE } else { BLACK }, |accent| voice_tone(accent, look.body));
        Self { voice, ..look }
    }
}

const LIGHT: Look =
    Look { body: WHITE, ink: [17.0, 17.0, 16.0], voice: BLACK, danger: [185.0, 28.0, 28.0], warning: [168.0, 90.0, 8.0], hover: 0.10 };
const DARK: Look =
    Look { body: [15.0, 14.0, 14.0], ink: WHITE, voice: WHITE, danger: [255.0, 143.0, 128.0], warning: [242.0, 170.0, 99.0], hover: 0.14 };

impl Palette {
    pub(super) fn omarchy(theme: crate::system::omarchy_theme::OmarchyTheme) -> Self {
        Self { dark: theme.mode == "dark", colors: theme.colors, typed: false }
    }

    fn color(&self, name: &str) -> Option<Rgb> {
        self.colors.get(name).and_then(|value| hex(value))
    }

    /// The most colorful of these that is a color at all.
    fn vivid(&self, names: &[&str]) -> Option<Rgb> {
        let mut best: Option<Rgb> = None;
        for color in names.iter().filter_map(|name| self.color(name)).filter(|color| chroma(*color) >= MIN_STATUS_CHROMA) {
            if best.is_none_or(|best| chroma(color) > chroma(best)) {
                best = Some(color);
            }
        }
        best
    }

    /// A custom theme without an accent uses its text color, made readable like the text itself.
    fn accent(&self) -> Option<Rgb> {
        if let Some(accent) = self.color("accent") {
            return Some(accent);
        }
        let (text, background) = (self.color("foreground")?, self.color("background")?);
        self.typed.then(|| readable_on(text, &[background], READABLE, if self.dark { WHITE } else { BLACK }))
    }

    fn look(&self) -> Look {
        let bg = self.color("background").unwrap_or(BLACK);
        let fg = self.color("foreground").unwrap_or(WHITE);
        let edge = if self.dark { WHITE } else { BLACK };
        let own = |name: &str, fits: fn(f64, f64) -> bool| {
            self.color(name).filter(|color| *color != bg && (self.typed || fits(luminance(*color), luminance(bg))))
        };
        let sidebar = own("dark_background", |value, page| value < page)
            .unwrap_or_else(|| if self.dark { mix(bg, BLACK, 0.24) } else { mix(bg, fg, 0.035) });
        let elevated = own("lighter_background", |value, page| value > page)
            .unwrap_or_else(|| mix(bg, WHITE, if self.dark { 0.045 } else { 0.7 }));
        let text = match (self.typed, self.dark) {
            (true, _) => fg,
            (_, true) => [244.0; 3],
            _ => [20.0; 3],
        };
        let status = |names: &[&str], stock: Rgb| readable_on_wash(self.vivid(names).unwrap_or(stock), bg, edge);
        let stock = if self.dark { DARK } else { LIGHT };
        Look {
            body: sidebar,
            ink: readable_on(text, &[bg, sidebar, elevated], COMFORTABLE, edge),
            voice: stock.voice,
            danger: status(&["bright_red", "red"], stock.danger),
            warning: status(&["bright_yellow", "yellow", "orange"], stock.warning),
            hover: 0.14,
        }
    }
}

fn custom_palette(theme: &Value) -> Option<Palette> {
    let field = |name: &str| theme.get(name).and_then(Value::as_str).filter(|value| hex(value).is_some()).map(|value| value.trim().to_ascii_lowercase());
    let (background, foreground) = (field("background")?, field("foreground")?);
    let dark = luminance(hex(&background)?) <= 0.4;
    let mut colors = BTreeMap::from([("background".to_string(), background), ("foreground".to_string(), foreground)]);
    for (from, to) in [("sidebar", "dark_background"), ("surface", "lighter_background")] {
        if let Some(color) = field(from) {
            colors.insert(to.to_string(), color);
        }
    }
    Some(Palette { dark, colors, typed: true })
}

/// A color as people write it in Settings, like #4F7FD8.
fn hex(value: &str) -> Option<Rgb> {
    let digits = value.trim().strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok().map(f64::from);
    Some([part(0)?, part(2)?, part(4)?])
}

fn chroma(color: Rgb) -> f64 {
    color.into_iter().fold(0.0, f64::max) - color.into_iter().fold(255.0, f64::min)
}

/// Rounds to whole steps like the page, which mixes colors that it can write down.
fn mix(from: Rgb, to: Rgb, amount: f64) -> Rgb {
    std::array::from_fn(|i| super::springs::round(from[i] + (to[i] - from[i]) * amount))
}

fn luminance(color: Rgb) -> f64 {
    let [r, g, b] = color.map(|value| {
        let value = value / 255.0;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    });
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The first step from `color` toward `toward` that `works`, or `toward` itself.
fn step(color: Rgb, toward: Rgb, works: impl Fn(Rgb) -> bool) -> Rgb {
    (0..20).map(|step| if step == 0 { color } else { mix(color, toward, f64::from(step) * 0.05) }).find(|color| works(*color)).unwrap_or(toward)
}

fn readable_on(color: Rgb, surfaces: &[Rgb], minimum: f64, toward: Rgb) -> Rgb {
    step(color, toward, |color| surfaces.iter().all(|surface| contrast(color, *surface) >= minimum))
}

fn readable_on_wash(color: Rgb, paper: Rgb, toward: Rgb) -> Rgb {
    step(color, toward, |color| contrast(color, mix(paper, color, STATUS_WASH)) >= READABLE)
}

/// The accent as the pill's bars wear it: moved only as far as it takes to see it.
fn voice_tone(accent: Rgb, body: Rgb) -> Rgb {
    readable_on(accent, &[body], VISIBLE, if luminance(body) <= 0.4 { WHITE } else { BLACK })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        mode: String,
        accent: Option<String>,
        custom: Option<Value>,
        omarchy: Option<Theme>,
        dark: bool,
        body: String,
        ink: String,
        voice: String,
        danger: String,
        warning: String,
        hover: f64,
    }

    #[derive(serde::Deserialize)]
    struct Theme {
        mode: String,
        colors: BTreeMap<String, String>,
    }

    /// Written by `src/lib/pill/nativeTheme.test.ts` from what the page would show.
    #[test]
    fn the_pill_has_the_colors_of_the_page() {
        let cases: Vec<Case> = serde_json::from_str(include_str!("theme.golden.json")).unwrap();
        assert!(cases.len() > 40, "{}", cases.len());
        for case in cases {
            let omarchy = case.omarchy.map(|theme| Palette { dark: theme.mode == "dark", colors: theme.colors, typed: false });
            let choice = Choice { mode: case.mode, accent: case.accent, custom: case.custom, omarchy, system_dark: case.dark };
            let look = Look::of(&choice);
            let wanted = [case.body, case.ink, case.voice, case.danger, case.warning].map(|color| hex(&color).unwrap());
            assert_eq!([look.body, look.ink, look.voice, look.danger, look.warning], wanted, "{choice:?}");
            assert_eq!(look.hover, case.hover, "{choice:?}");
        }
    }

    #[test]
    fn broken_colors_are_no_colors() {
        for value in ["", "#fff", "4F7FD8", "#4F7FDG", "#4F7FD8FF", "#é12345"] {
            assert_eq!(hex(value), None, "{value}");
        }
        assert_eq!(hex(" #4F7fd8 "), Some([79.0, 127.0, 216.0]));
        let choice = Choice { mode: "custom".into(), custom: Some(serde_json::json!({"background": "red"})), ..Choice::default() };
        assert_eq!(Look::of(&choice), LIGHT);
    }
}
