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

    /// Does the text go into a search box?
    pub fn is_search(&self, probe: &InjectionContextProbe) -> bool {
        probe.search.is_search(self.surface)
    }
}

/// `Plan::case_decision` for a text that was written as a search.
pub const SEARCH_BOX: &str = "search_box";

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

/// The language that `text` is in. `setting` is the dictation language and breaks ties.
pub fn language_of(text: &str, setting: &str) -> &'static str {
    lang::detect(setting, [start_of(text), ""], words::is_english).code
}

fn start_of(text: &str) -> &str {
    text.char_indices()
        .nth(160)
        .map_or(text, |(at, _)| &text[..at])
}

/// Writes `text` without the capital that only marks the start of a sentence. Names and acronyms keep theirs, and so
/// does a word that could be one.
pub fn without_sentence_capital(text: &str, language: &str) -> String {
    let Some(head) = words::head(text) else {
        return text.to_string();
    };
    let lang = lang::detect(language, [start_of(text), ""], words::is_english);
    let word = words::lower_simple(head.word);
    // On its own, "Apple" or "Lisbonne" has no neighbours that could say what it is.
    if head.rest.trim().is_empty() && !words::only_a_word(head.word) && !lang::has(lang.closed, &word) {
        return text.to_string();
    }
    let around = words::Around {
        lang,
        prev: String::new(),
        comma: false,
        left: "",
        replaces_small: false,
        compound_right: false,
    };
    if words::lower_in_sentence(&head, &around) {
        words::recase(text, &head, lang, false)
    } else {
        text.to_string()
    }
}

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

/// Like `plan`, for a search box. `query` comes from `search_text`. Only the space in front of it is decided here,
/// and the one behind it when more text follows.
#[cfg_attr(not(any(desktop, test)), allow(dead_code))]
pub fn plan_search(query: &str, options: &Options, place: &Place, probe: &InjectionContextProbe) -> Plan {
    let plan = plan(query, &without_case(options), place, probe);
    Plan {
        text: end_of_query(plan.text, probe),
        case_decision: SEARCH_BOX,
        ..plan
    }
}

fn without_case<'a>(options: &Options<'a>) -> Options<'a> {
    Options {
        contextual_caps: false,
        ..*options
    }
}

fn end_of_query(text: String, probe: &InjectionContextProbe) -> String {
    if probe.right_reliable && !probe.context_head.trim().is_empty() {
        text
    } else {
        text.trim_end().to_string()
    }
}

/// `plan_search` for a platform without memory.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn plan_search_once(query: &str, options: &Options, place: &Place, probe: &InjectionContextProbe) -> String {
    end_of_query(plan_once(query, &without_case(options), place, probe), probe)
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

#[cfg(test)]
mod search_tests {
    use super::*;
    use crate::core::search_field::Evidence;

    fn field(left: &str, right: &str) -> InjectionContextProbe {
        InjectionContextProbe {
            source: if left.is_empty() && right.is_empty() {
                ContextProbeSource::EmptyField
            } else {
                ContextProbeSource::CaretLocal
            },
            context_tail: left.into(),
            context_head: right.into(),
            left_reliable: true,
            right_reliable: true,
            selection_state: SelectionState::CollapsedCaret,
            search: Evidence::Kind,
            ..InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "entry")
        }
    }

    const ON: Options<'static> = Options {
        contextual_caps: true,
        auto_spacing: true,
        very_casual: false,
        language: "en",
        protected_initial_case: false,
    };

    #[test]
    fn a_query_gets_no_capital_and_no_space_behind_it() {
        let place = Place::new("search test", "firefox", 0);
        let write = |query, left, right| plan_search_once(query, &ON, &place, &field(left, right));
        assert_eq!(write("weather in Paris", "", ""), "weather in Paris");
        assert_eq!(write("in Paris", "weather", ""), " in Paris");
        assert_eq!(write("in Paris", "weather ", ""), "in Paris");
        assert_eq!(write("cheap", "", "hotels"), "cheap ");
        // With the setting off, the text goes in as it is.
        let off = Options { contextual_caps: false, auto_spacing: false, ..ON };
        assert_eq!(plan_search_once("in Paris", &off, &place, &field("weather", "")), "in Paris");
        let plan = plan_search("weather in Paris", &ON, &place, &field("", ""));
        assert_eq!((plan.text.as_str(), plan.case_decision), ("weather in Paris", SEARCH_BOX));
    }

    #[test]
    fn a_label_does_not_make_a_code_editor_a_search_box() {
        let labelled = InjectionContextProbe { search: Evidence::Label, ..field("", "") };
        assert!(Place::new("a", "firefox", 0).is_search(&labelled));
        assert!(!Place::new("b", "code", 0).is_search(&labelled));
        assert!(Place::new("b", "code", 0).is_search(&field("", "")));
        assert!(!Place::new("a", "firefox", 0).is_search(&InjectionContextProbe { search: Evidence::None, ..labelled }));
    }

    #[test]
    fn the_sentence_capital_goes_and_names_keep_theirs() {
        for (text, wanted) in [
            ("Open settings", "open settings"),
            ("Apple", "Apple"),
            ("NASA launch", "NASA launch"),
            ("GitHub", "GitHub"),
        ] {
            assert_eq!(without_sentence_capital(text, "en"), wanted);
        }
    }
}
