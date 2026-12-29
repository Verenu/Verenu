//! Decides how dictated text joins the text around the caret: the space before and after it, and the case of its
//! first word. Nothing else of the text is ever changed.
//!
//! What the app shows comes from `context_probe`. When it shows nothing, the engine falls back on what Verenu itself
//! inserted last in that window, as far as `input_activity` can vouch that the caret is still there. That memory
//! holds a few hundred bytes, only in RAM, and is never logged. `README.md` explains the rules and how to test them.
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use crate::core::context_probe::{ContextProbeSource, InjectionContextProbe, SelectionState};
use crate::core::input_activity::{self, SinceLastPaste};

#[cfg(test)]
mod corpus;
mod engine;
mod lang;
mod place;
mod shadow;
mod surface;
mod types;
mod words;

pub use types::Surface;
use types::{Ctx, InputSight, Seen, View};

/// What the settings and the pipeline allow for this text.
#[derive(Clone, Copy, Debug)]
pub struct Options<'a> {
    pub contextual_caps: bool,
    pub auto_spacing: bool,
    pub very_casual: bool,
    pub language: &'a str,
    /// The first word is a dictionary term or a command, so its case is right as it is.
    pub protected_initial_case: bool,
}

/// Where the text goes.
#[derive(Clone, Debug)]
pub struct Place {
    window: String,
    surface: Surface,
}

impl Place {
    /// `window` names the window for as long as it exists. `app` is its process name or window class.
    pub fn new(window: impl ToString, app: &str, target_id: usize) -> Self {
        Self {
            window: window.to_string(),
            surface: surface::of(app, target_id),
        }
    }
}

pub struct Plan {
    pub text: String,
    /// "start", "inside" and so on would say something about the field's content, so these name only what was done.
    pub context_state: &'static str,
    pub case_decision: &'static str,
}

struct Memory {
    engine: engine::Engine,
    seen_at: SystemTime,
}

static MEMORY: LazyLock<Mutex<Memory>> = LazyLock::new(|| {
    Mutex::new(Memory {
        engine: engine::Engine::default(),
        seen_at: SystemTime::now(),
    })
});

/// How `text` is to be pasted at the caret that `probe` describes.
pub fn plan(text: &str, options: &Options, place: &Place, probe: &InjectionContextProbe) -> Plan {
    if !options.contextual_caps && !options.auto_spacing {
        return Plan {
            text: text.to_string(),
            context_state: "off",
            case_decision: "contextual_caps_disabled",
        };
    }
    let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    let now = SystemTime::now();
    let idle = now
        .duration_since(memory.seen_at)
        .unwrap_or_default()
        .as_secs();
    memory.seen_at = now;
    memory.engine.seen(&Seen::Elapsed(idle));
    let activity = input_activity::since_last_paste();
    if activity == SinceLastPaste::Touched {
        memory.engine.seen(&Seen::Input);
    }
    memory.engine.seen(&Seen::Window(&place.window));
    let sight = if activity == SinceLastPaste::Unknown {
        InputSight::Nothing
    } else {
        InputSight::Activity
    };
    let view = view_of(probe);
    let written = memory
        .engine
        .decide(text, &view, &context(options, place, probe, sight));
    let saw = memory.engine.saw;
    drop(memory);
    allowed(text, written, options, saw)
}

/// Like `plan`, for a platform that reads the field at the moment of the paste and keeps no memory.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn plan_once(
    text: &str,
    options: &Options,
    place: &Place,
    probe: &InjectionContextProbe,
) -> String {
    if !options.contextual_caps && !options.auto_spacing {
        return text.to_string();
    }
    let view = view_of(probe);
    let ctx = context(options, place, probe, InputSight::Nothing);
    let written = engine::Engine::default().decide(text, &view, &ctx);
    allowed(text, written, options, view.left.is_some()).text
}

/// Call right after `text` arrived in the field, before anything else is awaited.
pub fn pasted(text: &str, options: &Options, place: &Place, probe: &InjectionContextProbe) {
    let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
    if options.contextual_caps || options.auto_spacing {
        memory.seen_at = SystemTime::now();
        memory
            .engine
            .inserted(text, &context(options, place, probe, InputSight::Activity));
    } else {
        memory.engine.forget(&place.window);
    }
    drop(memory);
    input_activity::paste_finished();
}

/// Call when a paste broke off and nobody knows how much of it arrived.
pub fn paste_uncertain(place: &Place) {
    MEMORY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .engine
        .forget(&place.window);
}

fn context<'a>(
    options: &Options<'a>,
    place: &'a Place,
    probe: &InjectionContextProbe,
    sight: InputSight,
) -> Ctx<'a> {
    let password = probe.source == ContextProbeSource::PasswordField;
    Ctx {
        window: &place.window,
        surface: if password {
            Surface::Password
        } else {
            place.surface
        },
        lang: options.language,
        very_casual: options.very_casual,
        sight,
    }
}

fn view_of(probe: &InjectionContextProbe) -> View<'_> {
    let shown = probe.source == ContextProbeSource::EmptyField
        || probe.source == ContextProbeSource::CaretLocal
            && probe.selection_state != SelectionState::Unknown;
    if !shown {
        return View::default();
    }
    View {
        left: probe.left_reliable.then_some(probe.context_tail.as_str()),
        right: probe.right_reliable.then_some(probe.context_head.as_str()),
        selected: probe.selected.as_deref(),
    }
}

/// Keeps from `written` only what the settings allow, and names it for the log.
fn allowed(text: &str, written: String, options: &Options, left_seen: bool) -> Plan {
    let (core, body) = (text.trim(), written.trim());
    let lead = &written[..written.len() - written.trim_start().len()];
    let trail = if core.is_empty() {
        ""
    } else {
        &written[written.trim_end().len()..]
    };
    let recased = core != body;
    let keep_case = !options.contextual_caps || options.protected_initial_case;
    let case_decision = match () {
        _ if !options.contextual_caps => "contextual_caps_disabled",
        _ if options.protected_initial_case => "protected",
        _ if !recased => "preserved",
        _ if body
            .chars()
            .zip(core.chars())
            .any(|(new, old)| new != old && new.is_uppercase()) =>
        {
            "capitalized"
        }
        _ => "lowercased",
    };
    let final_text = match (options.auto_spacing, recased && keep_case) {
        (true, false) => written.clone(),
        (true, true) => format!("{lead}{core}{trail}"),
        (false, true) => text.to_string(),
        (false, false) => {
            let start = text.len() - text.trim_start().len();
            format!(
                "{}{body}{}",
                &text[..start],
                &text[text.trim_end().len().max(start)..]
            )
        }
    };
    log::debug!(
        "injection: join left_seen={left_seen} case={case_decision} leading_space={} trailing_space={}",
        !lead.is_empty(),
        !trail.is_empty(),
    );
    Plan {
        text: final_text,
        context_state: if left_seen { "seen" } else { "remembered" },
        case_decision,
    }
}
