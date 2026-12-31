//! Holds this port to the page's pill. `src/lib/pill/nativeParity.test.ts` played
//! dictations through the page and kept every value; the same ones have to come out here.
use super::card::Step;
use super::controller::{Command, Update};
use super::engine::{Rest, Tones, STALE};
use super::layout::{Button, Tone, BUTTONS};
use super::notices::notice_of;
use super::pill::{Effect, Memory, Pill};
use crate::pipeline::pill_position::PillEdge;
use crate::pipeline::steps::{StepKind, StepState};
use serde_json::{json, Value};

const FRAME_MS: f64 = 16.0;
const BUTTON_NAMES: [&str; BUTTONS.len()] = ["dismiss", "cancel", "confirm", "retry", "resume", "copy", "more", "sign", "unmute"];
/// The page's text has been cut to four decimals.
const CLOSE: f64 = 0.0006;

fn recorded() -> Vec<Value> {
    let text = match std::env::var("PILL_GOLDEN") {
        Ok(path) => std::fs::read_to_string(path).unwrap(),
        Err(_) => include_str!("golden.json").to_string(),
    };
    serde_json::from_str(&text).unwrap()
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn step(value: &Value, now: f64) -> Step {
    let kind = match value["kind"].as_str().unwrap() {
        "record" => StepKind::Record,
        "check" => StepKind::Check,
        "load" => StepKind::Load,
        "transcribe" => StepKind::Transcribe,
        "clean" => StepKind::Clean,
        _ => StepKind::Paste,
    };
    let state = match value["state"].as_str().unwrap() {
        "running" => StepState::Running,
        "done" => StepState::Done,
        "failed" => StepState::Failed,
        "skipped" => StepState::Skipped,
        _ => StepState::Dropped,
    };
    Step {
        id: value["id"].as_u64().unwrap() as u32,
        kind,
        service: text(&value["service"]),
        local: value["local"] == true,
        state,
        reason: text(&value["reason"]),
        started_at: now - value["age"].as_f64().unwrap(),
        took: value["took"].as_f64(),
    }
}

fn update(value: &Value, now: f64) -> Update {
    let count = |key: &str| value[key].as_u64().unwrap();
    Update {
        state: text(&value["state"]).unwrap(),
        context: text(&value["context"]),
        context_is_app: value["context_is_app"] == true,
        cleanup: text(&value["cleanup"]),
        monitor_scale: value["monitor_scale"].as_f64(),
        edge: PillEdge::from_setting(value["edge"].as_str().unwrap()),
        message: text(&value["message"]),
        stage: text(&value["stage"]),
        carried_ms: value["carried_ms"].as_f64().unwrap(),
        steps: value["steps"].as_array().unwrap().iter().map(|item| step(item, now)).collect(),
        revision: count("revision"),
        state_revision: count("state_revision"),
        context_revision: count("context_revision"),
        message_revision: count("message_revision"),
        stage_revision: count("stage_revision"),
    }
}

/// The same widths the recording was made with. They need no font.
fn ruler(text: &str) -> f64 {
    text.chars()
        .map(|letter| match letter {
            'i' | 'l' | '.' | ',' | '’' | ' ' => 3.25,
            _ if letter.to_lowercase().eq([letter]) => 6.5,
            _ => 8.25,
        })
        .sum()
}

const TONES: Tones = Tones { ink: [17.0, 17.0, 16.0], voice: [79.0, 127.0, 216.0], danger: [185.0, 28.0, 28.0], warning: [168.0, 90.0, 8.0] };

fn name(command: &Command) -> &'static str {
    match command {
        Command::Hide { .. } => "hide_dictation_pill",
        Command::Move { .. } => "move_pill",
        Command::Confirm => "stop_handless_mode",
        Command::Cancel => "stop_recording",
        Command::Retry => "retry_transcription",
        Command::Resume => "resume_cancelled_capture",
        Command::DismissCancelled => "dismiss_cancelled_capture",
        Command::Copy => "copy_paste_failure_to_clipboard",
        Command::Unmute => "overrule_mutes",
    }
}

fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| close(a, b)),
        _ => a.as_f64().zip(b.as_f64()).map_or(a == b, |(a, b)| (a - b).abs() < CLOSE),
    }
}

/// Everything that is on screen, in the order the page's recorder wrote it.
fn look(pill: &Pill) -> Vec<Value> {
    let engine = pill.engine();
    let tone = |tone: Tone| match tone {
        Tone::Ink => "ink",
        Tone::Voice => "voice",
        Tone::Danger => "danger",
        Tone::Warning => "warning",
        Tone::Muted => "muted",
    };
    let words = engine.words.iter().map(|word| json!(word.text.trim_start_matches(STALE)));
    let rows = engine.slots.iter().flat_map(|slot| [json!(slot.text), json!(slot.time), json!(tone(slot.shown_tone))]);
    engine.springs.position.iter().map(|value| json!(value)).chain(words).chain(rows).collect()
}

struct Play<'a> {
    pill: Pill,
    script: &'a Value,
    said: Vec<Value>,
}

impl Play<'_> {
    fn collect(&mut self, now: f64) {
        for effect in self.pill.take_effects() {
            match effect {
                Effect::Rest(Rest { rect, interactive, text }) => self.said.push(json!([now, "rest", rect, interactive, text])),
                Effect::Hidden => self.said.push(json!([now, "hidden"])),
                Effect::Remember => {}
                Effect::Command(command) => {
                    let mut entry = vec![json!(now), json!(name(&command))];
                    match &command {
                        Command::Hide { expected } => entry.push(json!(expected)),
                        Command::Move { animate } => entry.push(json!(animate)),
                        _ => {}
                    }
                    self.said.push(Value::Array(entry));
                    let fails = self.script["fails"].as_array().unwrap().iter().any(|one| one == name(&command));
                    self.pill.finished(now, &command, !fails);
                    self.collect(now);
                }
            }
        }
    }

    fn happen(&mut self, now: f64, event: &[Value]) {
        let pill = &mut self.pill;
        match event[0].as_str().unwrap() {
            "snapshot" => pill.receive(now, update(&event[1], now)),
            "voice" => {
                let levels: Vec<f32> = event[1].as_array().unwrap().iter().map(|level| level.as_f64().unwrap() as f32).collect();
                pill.hear(now, &levels, event[2].as_bool(), event[3].as_f64().unwrap() as f32);
            }
            "hover" => pill.point(now, event[1] == true),
            "speech" => pill.speech_detected(now),
            "cleared" => pill.capture_cleared(now),
            "reduced" => pill.set_reduced(now, event[1] == true),
            _ => {
                let button: Button = BUTTONS[BUTTON_NAMES.iter().position(|name| *name == event[1]).unwrap()];
                pill.press(now, button);
            }
        }
        self.collect(now);
    }
}

#[test]
fn the_native_pill_moves_exactly_like_the_page() {
    for script in recorded().iter().filter(|script| script["name"].is_string()) {
        let title = &script["name"];
        let memory = Memory { runs: script["runs"].as_u64().unwrap() as u32, ..Memory::default() };
        let mut play = Play { pill: Pill::new(memory, TONES, Box::new(ruler)), script, said: Vec::new() };
        play.pill.set_ratio(0.0, script["ratio"].as_f64().unwrap());
        play.pill.start(0.0);
        play.collect(0.0);
        let events = script["events"].as_array().unwrap();
        let frames = script["frames"].as_array().unwrap();
        let (mut event, mut frame) = (0, 0);
        let mut page: Vec<Value> = Vec::new();
        for now in 1..=script["end"].as_u64().unwrap() {
            let now = now as f64;
            // A frame that was asked for in this very moment is the next one.
            let framed = now % FRAME_MS == 0.0 && play.pill.engine().wants_frame();
            play.pill.run_timers(now);
            play.collect(now);
            // Windows announces every setting this way. What stays the same changes nothing.
            if now % 70.0 == 0.0 {
                play.pill.set_reduced(now, play.pill.engine().is_reduced());
            }
            // The card of the "reduced motion" session, as a screen reader finds it.
            if now == 1168.0 && *title == "reduced motion" {
                assert_eq!(super::speech::describe(&play.pill), "Dictation. Notes. Listening for speech, Listening, Notes");
            }
            // A sentence that takes several lines is still one sentence.
            if now == 1400.0 && *title == "a retry that fails at once" {
                assert!(super::speech::describe(&play.pill).contains("The service is temporarily unavailable. Wait a moment, then try again"));
            }
            if framed {
                play.pill.tick(now);
                play.collect(now);
            }
            while events.get(event).is_some_and(|event| event[0].as_f64() == Some(now)) {
                play.happen(now, &events[event].as_array().unwrap()[1..]);
                event += 1;
            }
            if frames.get(frame).is_some_and(|frame| frame[0].as_f64() == Some(now)) {
                for change in frames[frame][1].as_array().unwrap() {
                    let i = change[0].as_u64().unwrap() as usize;
                    page.resize(page.len().max(i + 1), Value::Null);
                    page[i] = change[1].clone();
                }
                let native = look(&play.pill);
                assert_eq!(native.len(), page.len());
                let differs: Vec<String> = (0..page.len())
                    .filter(|i| !close(&native[*i], &page[*i]))
                    .map(|i| format!("{i}: native {} page {}", native[i], page[i]))
                    .collect();
                assert!(differs.is_empty(), "{title} at {now} ms:\n{}", differs.join("\n"));
                frame += 1;
            }
        }
        assert_eq!(frame, frames.len());
        let said = script["said"].as_array().unwrap();
        for (native, page) in play.said.iter().zip(said) {
            assert!(close(native, page), "{title}:\nnative {native}\npage   {page}");
        }
        assert_eq!(play.said.len(), said.len(), "{title}: {:?}", play.said);
    }
}

#[test]
fn the_native_pill_says_the_same_about_every_problem() {
    use super::controller::{Controller, State};
    let recorded = recorded();
    let notices = recorded.last().unwrap()["notices"].as_array().unwrap();
    assert!(notices.len() > 100);
    for notice in notices {
        let mut view = Controller::new(false).view;
        view.state = match notice[0].as_str().unwrap() {
            "error" => State::Error,
            "copied" => State::Copied,
            _ => State::ClipboardWarning,
        };
        view.message = text(&notice[1]).unwrap();
        assert_eq!(serde_json::to_value(notice_of(&view)).unwrap(), notice[2], "{notice}");
    }
}

/// Paints sessions for a look at them beside the page. `PILL_GALLERY` names a file with a
/// list of them, and `PILL_GALLERY_OUT` the folder that gets one picture for each moment.
#[test]
#[ignore = "only for scripts/compare-pills.mjs"]
fn gallery() {
    use super::raster::Canvas;
    use super::scene::{button_box, Scene, Touch};
    use super::text::{Style, Writer};
    use super::theme::{Choice, Look, Palette};
    use std::cell::RefCell;
    use std::io::Write;
    use std::rc::Rc;

    let scripts: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(std::env::var("PILL_GALLERY").unwrap()).unwrap()).unwrap();
    let out = std::path::PathBuf::from(std::env::var("PILL_GALLERY_OUT").unwrap());
    let (mut spent, mut painted) = (std::time::Duration::ZERO, 0_u32);
    for script in &scripts {
        let ratio = script["ratio"].as_f64().unwrap();
        let theme = &script["theme"];
        let omarchy = theme["omarchy"].as_object().map(|theme| Palette {
            dark: theme["mode"] == "dark",
            colors: serde_json::from_value(theme["colors"].clone()).unwrap(),
            typed: false,
        });
        let look = Look::of(&Choice {
            mode: text(&theme["mode"]).unwrap(),
            accent: text(&theme["accent"]),
            custom: theme.get("custom").filter(|custom| custom.is_object()).cloned(),
            omarchy,
            system_dark: false,
        });
        let writer = Rc::new(RefCell::new(Writer::new(super::foreign::write)));
        writer.borrow_mut().set_ratio(ratio);
        let measure = writer.clone();
        let ruler = Box::new(move |text: &str| measure.borrow_mut().line(Style::Word, text).width);
        let memory = Memory { runs: script["runs"].as_u64().unwrap() as u32, ..Memory::default() };
        let mut play = Play { pill: Pill::new(memory, look.tones(), ruler), script, said: Vec::new() };
        play.pill.set_ratio(0.0, ratio);
        play.pill.start(0.0);
        play.collect(0.0);
        let (mut touch, mut pointer) = (Touch::default(), None);
        let mut canvas = Canvas::new((400.0 * ratio).round() as usize, (200.0 * ratio).round() as usize);
        let events = script["events"].as_array().unwrap();
        let shots: Vec<u64> = script["shots"].as_array().unwrap().iter().map(|at| at.as_u64().unwrap()).collect();
        let mut event = 0;
        for at in 1..=shots.iter().copied().max().unwrap() {
            let now = at as f64;
            let framed = now % FRAME_MS == 0.0 && play.pill.engine().wants_frame();
            play.pill.run_timers(now);
            play.collect(now);
            if framed {
                play.pill.tick(now);
                play.collect(now);
            }
            while events.get(event).is_some_and(|event| event[0].as_f64() == Some(now)) {
                let what = &events[event].as_array().unwrap()[1..];
                match what[0].as_str().unwrap() {
                    // These two only exist here: the pointer rests on a button, and holds it down.
                    "over" => pointer = BUTTON_NAMES.iter().position(|name| *name == what[1]).map(|i| BUTTONS[i]),
                    "down" => touch.press(now, play.pill.engine()),
                    _ => play.happen(now, what),
                }
                event += 1;
            }
            let spot = pointer.map(|button| button_box(play.pill.engine(), button)).map(|[x, y, w, h]| [x + w / 2.0, y + h / 2.0]);
            touch.point(now, play.pill.engine(), spot);
            if shots.contains(&at) {
                let start = std::time::Instant::now();
                let scene = Scene { engine: play.pill.engine(), look: &look, touch: &touch, now };
                scene.paint(&mut canvas, &mut writer.borrow_mut(), ratio);
                spent += start.elapsed();
                painted += 1;
                let name = format!("{}-{at:05}.pam", script["name"].as_str().unwrap());
                let mut file = std::io::BufWriter::new(std::fs::File::create(out.join(name)).unwrap());
                write!(file, "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", canvas.width, canvas.height).unwrap();
                for pixel in canvas.pixels.as_chunks::<4>().0 {
                    file.write_all(&[pixel[2], pixel[1], pixel[0], pixel[3]]).unwrap();
                }
            }
        }
    }
    println!("{painted} pictures, {:?} each", spent / painted.max(1));
}
