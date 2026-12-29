//! Replays the scenarios in `corpus/*.jsonl` and gives the engine only what a real app and platform would reveal.
//!
//! Each line is one scenario: steps that move the caret, type, wait, switch windows or dictate (`say`), and for each
//! dictation every acceptable result (`want`, best first; `blind` where the text is hidden, empty when nobody could
//! know). `README.md` has the format. To see the score, or one scenario:
//!
//! ```text
//! cargo test --lib insertion::corpus -- --nocapture
//! VERENU_CORPUS_SHOW=a-0050 cargo test --lib insertion::corpus -- --nocapture
//! ```
use super::engine::Engine;
use super::types::*;
use serde_json::Value;
use std::collections::BTreeMap;

const FILES: &[(&str, &str)] = &[
    ("prose", include_str!("corpus/prose.jsonl")),
    ("sessions", include_str!("corpus/sessions.jsonl")),
    ("technical", include_str!("corpus/technical.jsonl")),
    ("attacks", include_str!("corpus/attacks.jsonl")),
    ("unseen", include_str!("corpus/unseen.jsonl")),
];
/// Dictations the engine gets wrong, with the reason. The test fails when one of them starts to pass, too.
const KNOWN_MISSES: &str = include_str!("corpus/known_misses.txt");

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
enum Mode {
    /// The app reveals everything around the caret.
    Full,
    /// The app reveals one paragraph (contenteditable editors, Electron chat boxes).
    Paragraph,
    /// The app is late: right after our paste it still shows the text from before it.
    Lagging,
    /// The app hides its text. The system tells that there was some input.
    Hidden,
    /// The app hides its text and the system tells nothing but time and window switches.
    Dark,
}
const MODES: [Mode; 5] = [
    Mode::Full,
    Mode::Paragraph,
    Mode::Lagging,
    Mode::Hidden,
    Mode::Dark,
];

impl Mode {
    fn hides(self) -> bool {
        matches!(self, Mode::Hidden | Mode::Dark)
    }
}

#[derive(Clone, Debug, Default)]
struct Field {
    left: String,
    selected: String,
    right: String,
}

struct Outcome {
    id: String,
    step: usize,
    ok: bool,
    /// The engine changed more than the edges, or touched a password.
    harmful: bool,
    report: String,
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn texts(value: &Value) -> Option<Vec<String>> {
    Some(
        value
            .as_array()?
            .iter()
            .map(|x| x.as_str().unwrap_or("").to_string())
            .collect(),
    )
}

fn fold(t: &str) -> String {
    t.trim()
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| *c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect()
}

/// Only the whitespace at the edges and the case of the first word may change.
pub(super) fn only_allowed_edits(payload: &str, got: &str) -> bool {
    let after_first_word = |t: &str| -> String {
        let t = t.trim();
        let start = t.find(char::is_alphabetic).unwrap_or(0);
        // Dutch 's and 't: the case belongs to the next word.
        let article = t[..start].ends_with(['\'', '’'])
            && (t[start..].starts_with("s ") || t[start..].starts_with("t "));
        let start = if article { start + 2 } else { start };
        let word = t[start..]
            .find(char::is_whitespace)
            .unwrap_or(t.len() - start);
        t[start + word..].to_string()
    };
    fold(payload) == fold(got) && after_first_word(payload) == after_first_word(got)
}

fn play(line: &str, mode: Mode, out: &mut Vec<Outcome>) {
    let scenario: Value = serde_json::from_str(line).expect("a scenario per line");
    let (id, lang, app) = (
        text(&scenario, "id"),
        text(&scenario, "lang"),
        text(&scenario, "app"),
    );
    let very_casual = text(&scenario, "profile") == "very_casual";
    let steps = scenario["steps"]
        .as_array()
        .unwrap_or_else(|| panic!("{id}: steps"));
    // Hidden and late text only test what Verenu remembers, so they need an earlier dictation.
    if mode >= Mode::Lagging
        && steps
            .iter()
            .filter(|step| step.get("say").is_some())
            .count()
            < 2
    {
        return;
    }
    let sight = if mode == Mode::Dark {
        InputSight::Nothing
    } else {
        InputSight::Activity
    };
    let surface = match app.as_str() {
        "chat" => Surface::Chat,
        "browser" => Surface::Browser,
        "code" => Surface::Code,
        "terminal" => Surface::Terminal,
        // An app that hides its text usually hides the field's role too.
        "password" if mode.hides() => Surface::Browser,
        "password" => Surface::Password,
        _ => Surface::Unknown,
    };
    let mut engine = Engine::default();
    let mut fields: BTreeMap<String, Field> = BTreeMap::new();
    let mut before_paste: BTreeMap<String, Field> = BTreeMap::new();
    let mut window = "A".to_string();
    let mut said = false;
    engine.seen(&Seen::Window("A"));
    for (at, step) in steps.iter().enumerate() {
        let field = fields.entry(window.clone()).or_default();
        let mut touched = false;
        if let Some(sides) = step.get("at").and_then(Value::as_array) {
            let side = |n: usize| sides[n].as_str().unwrap_or("").to_string();
            *field = Field {
                left: side(0),
                right: side(1),
                selected: text(step, "sel"),
            };
            touched = true;
        } else if let Some(name) = step.get("win").and_then(Value::as_str) {
            window = name.to_string();
            engine.seen(&Seen::Window(name));
        } else if let Some(typed) = step.get("type").and_then(Value::as_str) {
            field.selected.clear();
            field.left.push_str(typed);
            touched = true;
        } else if let Some(key) = step.get("key").and_then(Value::as_str) {
            for _ in 0..step.get("n").and_then(Value::as_u64).unwrap_or(1) {
                field.press(key);
            }
            touched = true;
        } else if step.get("clear").is_some() {
            *field = Field::default();
            touched = true;
        } else if let Some(seconds) = step.get("wait").and_then(Value::as_u64) {
            engine.seen(&Seen::Elapsed(seconds));
            if seconds >= 3 {
                before_paste.clear();
            }
        } else if let Some(payload) = step.get("say").and_then(Value::as_str) {
            let want = texts(&step["want"]).unwrap_or_else(|| panic!("{id}: want"));
            let accepted = texts(&step["blind"])
                .filter(|_| mode.hides())
                .unwrap_or_else(|| want.clone());
            let shown = before_paste
                .get(&window)
                .filter(|_| mode == Mode::Lagging)
                .unwrap_or(field);
            let misread = texts(&step["shown"]);
            let (mut left, mut right) = match &misread {
                Some(sides) => (sides[0].as_str(), sides[1].as_str()),
                None => (shown.left.as_str(), shown.right.as_str()),
            };
            if mode == Mode::Paragraph {
                left = &left[left.rfind('\n').map_or(0, |i| i + 1)..];
                right = &right[..right.find('\n').unwrap_or(right.len())];
            }
            let view = if mode.hides() {
                View::default()
            } else {
                let selected = Some(shown.selected.as_str()).filter(|t| !t.is_empty());
                View {
                    left: Some(left),
                    right: Some(right),
                    selected,
                }
            };
            let ctx = Ctx {
                window: &window,
                surface,
                lang: &lang,
                very_casual,
                sight,
            };
            let got = engine.decide(payload, &view, &ctx);
            // Hidden text before the first dictation cannot be known, so it does not count.
            if (said || mode < Mode::Lagging) && !accepted.is_empty() {
                out.push(Outcome {
                    id: id.clone(),
                    step: at,
                    ok: accepted.contains(&got),
                    harmful: !only_allowed_edits(payload, &got) || app == "password" && got != payload,
                    report: format!(
                        "{id} #{at} {mode:?} [{lang} {app}] {:?} | {:?} | {:?}\n    say  {payload:?}\n    got  {got:?}\n    want {accepted:?}",
                        field.left, field.selected, field.right
                    ),
                });
            }
            said = true;
            before_paste.insert(window.clone(), field.clone());
            field.selected.clear();
            field.left.push_str(&want[0]);
            engine.inserted(&want[0], &ctx);
        } else {
            panic!("{id}: unknown step {step}");
        }
        if touched {
            before_paste.remove(&window);
            if sight == InputSight::Activity {
                engine.seen(&Seen::Input);
            }
        }
    }
}

impl Field {
    fn press(&mut self, key: &str) {
        match key {
            "backspace" | "delete" if !self.selected.is_empty() => self.selected.clear(),
            "backspace" => drop(self.left.pop()),
            "delete" if !self.right.is_empty() => drop(self.right.remove(0)),
            "left" => {
                if let Some(c) = self.left.pop() {
                    self.right.insert(0, c);
                }
            }
            "right" if !self.right.is_empty() => {
                let c = self.right.remove(0);
                self.left.push(c);
            }
            "home" => {
                let line = self
                    .left
                    .split_off(self.left.rfind('\n').map_or(0, |i| i + 1));
                self.right.insert_str(0, &line);
            }
            "end" => {
                let rest = self
                    .right
                    .split_off(self.right.find('\n').unwrap_or(self.right.len()));
                self.left.push_str(&self.right);
                self.right = rest;
            }
            _ => {}
        }
    }
}

#[test]
fn every_scenario_reads_as_a_careful_person_would_have_typed_it() {
    let show = std::env::var("VERENU_CORPUS_SHOW").unwrap_or_default();
    let known: Vec<&str> = KNOWN_MISSES
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| line.split(char::is_whitespace).next().unwrap_or(""))
        .collect();
    let mut wrong = Vec::new();
    let mut missed = std::collections::BTreeSet::new();
    let mut total = (0, 0);
    for (name, lines) in FILES {
        for mode in MODES {
            let mut out = Vec::new();
            lines
                .lines()
                .filter(|line| !line.trim().is_empty())
                .for_each(|line| play(line, mode, &mut out));
            let passed = out.iter().filter(|o| o.ok).count();
            println!(
                "{name:<10} {:<10} {passed:>5} of {:>5}",
                format!("{mode:?}"),
                out.len()
            );
            total = (total.0 + passed, total.1 + out.len());
            for o in out {
                let key = format!("{}#{}{mode:?}", o.id, o.step);
                if o.id == show {
                    println!("{}", o.report);
                }
                assert!(!o.harmful, "changed more than the edges:\n{}", o.report);
                if !o.ok {
                    if !known.contains(&key.as_str()) {
                        wrong.push(format!("{key}\n{}", o.report));
                    }
                    missed.insert(key);
                }
            }
        }
    }
    println!("total {} of {}", total.0, total.1);
    let fixed: Vec<_> = known.iter().filter(|key| !missed.contains(**key)).collect();
    assert!(
        wrong.is_empty(),
        "{} new misses:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    assert!(
        fixed.is_empty(),
        "these pass now, take them out of known_misses.txt: {fixed:?}"
    );
}

/// Text that is hard on code which counts bytes or changes case.
const ODD: &[&str] = &[
    "a",
    "Will ",
    "I'm",
    "\u{a0}",
    "\u{202f}",
    "\u{2028}",
    "\u{200b}",
    "\u{fffc}",
    "\u{301}",
    "\r\n",
    "\n",
    " ",
    ".",
    "...",
    ":",
    ",",
    "?",
    "\"",
    "'",
    "’",
    "«",
    "“",
    "(",
    ")",
    "[",
    "](",
    "`",
    "```",
    "**",
    "_",
    "~",
    "#",
    "@",
    "$ ",
    "> ",
    "/",
    "\\",
    "</p>",
    "--",
    "—",
    "👍",
    "👨‍👩‍👧",
    "🇫🇷",
    "1️⃣",
    "今天",
    "坝",
    "も",
    "。",
    "안녕",
    "مرحبا",
    "ไทย",
    "Σ",
    "ς",
    "ſ",
    "ß",
    "ﬁ",
    "ǆ",
    "İ",
    "ı",
    "IJ",
    "'t ",
    "Straße",
    "12.5",
    "𐐨",
    "\u{0}",
    "\u{10ffff}",
];

/// A panic would close the app, and any other change would damage what was said.
#[test]
fn odd_characters_neither_panic_nor_change_anything_but_the_edges() {
    let mut random = 0x2545_f491_4f6c_dd1d_u64;
    let mut pick = |below: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        (random % below as u64) as usize
    };
    let surfaces = [
        Surface::Unknown,
        Surface::Chat,
        Surface::Browser,
        Surface::Code,
        Surface::Terminal,
        Surface::Password,
    ];
    let languages = [
        "auto", "en", "de", "fr", "tr", "nl", "zh", "ja", "ko", "ar", "th", "",
    ];
    let mut engine = Engine::default();
    for round in 0..20_000 {
        let mut some =
            |most: usize| -> String { (0..pick(most + 1)).map(|_| ODD[pick(ODD.len())]).collect() };
        let (left, right, payload, selected) = (some(10), some(6), some(5), some(1));
        let ctx = Ctx {
            window: ["A", "B"][pick(2)],
            surface: surfaces[pick(surfaces.len())],
            lang: languages[pick(languages.len())],
            very_casual: pick(4) == 0,
            sight: if pick(2) == 0 {
                InputSight::Activity
            } else {
                InputSight::Nothing
            },
        };
        let view = View {
            left: (pick(4) > 0).then_some(left.as_str()),
            right: (pick(4) > 0).then_some(right.as_str()),
            selected: (!selected.is_empty()).then_some(selected.as_str()),
        };
        let got = engine.decide(&payload, &view, &ctx);
        let kept = if ctx.surface == Surface::Password {
            got == payload
        } else {
            only_allowed_edits(&payload, &got)
        };
        assert!(
            kept,
            "round {round}: {payload:?} became {got:?} for {ctx:?} in {view:?}"
        );
        engine.inserted(&got, &ctx);
    }
}
