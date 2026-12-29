//! Port of `src/lib/pill/card.ts`: the words in the hover card, what is happening
//! right now and the steps that led there. Every row is something the pipeline
//! reported. Pure.
use super::audio_status::Status;
use super::controller::{State, View};
use super::layout::{Tone, Trouble};
use super::springs::round;
use crate::pipeline::steps::{StepKind, StepState};
use std::fmt::Write;

/// One entry of the pipeline's steps, on the pill's clock.
#[derive(Clone, Debug)]
pub(in crate::pipeline) struct Step {
    pub(in crate::pipeline) id: u32,
    pub(in crate::pipeline) kind: StepKind,
    /// The service, or the app that gets the text.
    pub(in crate::pipeline) service: Option<String>,
    pub(in crate::pipeline) local: bool,
    pub(in crate::pipeline) state: StepState,
    pub(in crate::pipeline) reason: Option<String>,
    pub(in crate::pipeline) started_at: f64,
    pub(in crate::pipeline) took: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Listening, Sub, Ready, Total, Earlier, Step(u32), Detail(usize),
}

#[derive(Clone, Debug)]
pub(super) struct Row {
    /// The same row keeps its key while its words change.
    pub(super) key: Key,
    pub(super) text: String,
    /// Milliseconds, or the time it began if it is still going.
    pub(super) took: Option<f64>,
    pub(super) since: Option<f64>,
    /// Too short to read most of the time, so it only shows if it is still there by then.
    pub(super) not_before: f64,
    /// Counts in whole seconds, like a recording.
    pub(super) clock: bool,
    pub(super) tone: Tone,
}

impl Row {
    pub(super) fn new(key: Key, text: impl Into<String>, tone: Tone) -> Self {
        Self { key, text: text.into(), took: None, since: None, not_before: 0.0, clock: false, tone }
    }
}

/// What fits above the voice in the pill's window.
pub(super) const MAX_ROWS: usize = 7;

/// 0.9 s, 12 s, 1:04.
fn format_took(ms: f64) -> String {
    if ms < 50.0 {
        "<0.1 s".into()
    } else if ms < 9950.0 {
        // `toFixed` rounds the exact binary value, and a tie goes up.
        let tenths = ms.max(0.0) / 1000.0;
        format!("{tenths:.1} s")
    } else if ms < 60_000.0 {
        format!("{} s", round(ms / 1000.0).min(59.0))
    } else {
        format_clock(ms)
    }
}

fn format_clock(ms: f64) -> String {
    let seconds = (ms.max(0.0) / 1000.0).floor() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub(super) fn row_time(row: &Row, now: f64) -> String {
    let Some(ms) = row.since.map(|since| now - since).or(row.took) else {
        return String::new();
    };
    if row.clock { format_clock(ms) } else { format_took(ms) }
}

fn cleanup_label(level: Option<&str>) -> String {
    match level {
        None => String::new(),
        Some("none") => "No cleanup".into(),
        Some("rules") => "Basic cleanup".into(),
        Some(level) => {
            let mut letters = level.chars();
            let first = letters.next().map(|letter| letter.to_uppercase().to_string()).unwrap_or_default();
            format!("{first}{} cleanup", letters.as_str())
        }
    }
}

fn who(step: &Step) -> &str {
    step.service.as_deref().unwrap_or(if step.local { "The local model" } else { "The service" })
}

/// Whether an attempt follows one that failed, and if so, whether at the same service.
fn follows(steps: &[Step], index: usize) -> Option<bool> {
    let step = &steps[index];
    let before = steps[..index]
        .iter()
        .rfind(|other| other.kind == step.kind && matches!(other.state, StepState::Failed | StepState::Skipped))?;
    Some(before.service == step.service && before.local == step.local)
}

fn what_failed(step: &Step) -> String {
    let name = who(step);
    let listening = step.kind == StepKind::Transcribe;
    match step.reason.as_deref() {
        Some("timeout") => format!("{name} took too long"),
        Some("network") => format!("{name} could not be reached"),
        Some("provider_unavailable") => format!("{name} is having problems"),
        Some("auth_failed") => format!("{name} did not accept the key"),
        Some("rate_limited") => format!("{name} is over its limit"),
        Some("request_rejected") => format!("{name} refused the request"),
        Some("model_not_downloaded") => "The local model is not downloaded".into(),
        Some("empty_response") if listening => format!("{name} heard no words"),
        Some("empty_response") => format!("{name} sent nothing back"),
        Some("output_rejected") => format!("{name} gave an unusable answer"),
        _ => format!("{name} failed"),
    }
}

/// Who failed and why, when more than one service was asked for the text and none gave it.
pub(super) fn why_no_text(steps: &[Step]) -> String {
    let asked = || steps.iter().filter(|step| step.kind == StepKind::Transcribe);
    if asked().any(|step| step.state == StepState::Done) {
        return String::new();
    }
    let mut last: Vec<&Step> = Vec::new();
    for step in asked().filter(|step| step.state == StepState::Failed) {
        match last.iter_mut().find(|other| other.service == step.service) {
            Some(other) => *other = step,
            None => last.push(step),
        }
    }
    if last.len() < 2 {
        return String::new();
    }
    let mut out = String::new();
    for step in last {
        let _ = write!(out, "{}{}", if out.is_empty() { "" } else { ". " }, what_failed(step));
    }
    out + "."
}

fn sentence(steps: &[Step], index: usize, app: bool) -> String {
    let step = &steps[index];
    let service = step.service.as_deref();
    match step.state {
        StepState::Failed if step.kind == StepKind::Paste => return "Could not paste".into(),
        StepState::Failed => return what_failed(step),
        StepState::Skipped => return format!("Skipped {}, no connection", service.unwrap_or("the local model")),
        StepState::Dropped => return format!("{} was not needed", who(step)),
        StepState::Running | StepState::Done => {}
    }
    let done = step.state == StepState::Done;
    let again = if done { None } else { follows(steps, index) };
    let named = service.unwrap_or("the service");
    match step.kind {
        StepKind::Record => "Recorded".into(),
        StepKind::Check => if done { "Checked for speech" } else { "Checking for speech" }.into(),
        StepKind::Load => {
            // A local model loads for the step that was already waiting for it.
            let asked = steps[..index].iter().rfind(|other| matches!(other.kind, StepKind::Transcribe | StepKind::Clean));
            let what = if asked.is_some_and(|other| other.kind == StepKind::Clean) { "cleanup" } else { "speech" };
            format!("{} the {what} model", if done { "Loaded" } else { "Loading" })
        }
        StepKind::Transcribe => match (step.local, done, again) {
            (true, true, _) => "Transcribed on this computer".into(),
            (true, false, _) => "Transcribing on this computer".into(),
            (_, true, _) => format!("Text from {named}"),
            (_, _, Some(true)) => format!("Asked {} again, waiting for text", service.unwrap_or("null")),
            (_, _, Some(false)) => format!("Sent to {} instead", service.unwrap_or("null")),
            _ => format!("Sent to {named}, waiting for text"),
        },
        StepKind::Clean if step.reason.as_deref() == Some("cached") => "Reused an earlier cleanup".into(),
        StepKind::Clean => match (step.local, done, again) {
            (true, true, _) => "Cleaned up on this computer".into(),
            (true, false, _) => "Cleaning up on this computer".into(),
            (_, true, _) => format!("Cleaned up with {named}"),
            (_, _, Some(true)) => format!("Asking {} again", service.unwrap_or("null")),
            (_, _, Some(false)) => format!("Cleaning up with {} instead", service.unwrap_or("null")),
            _ => format!("Cleaning up with {named}"),
        },
        StepKind::Paste => {
            let place = service.unwrap_or("the app");
            match (app, done) {
                (true, true) => format!("Sent to {place}"),
                (true, false) => format!("Sending to {place}"),
                (false, true) => format!("Pasted into {place}"),
                (false, false) => format!("Pasting into {place}"),
            }
        }
    }
}

fn row(steps: &[Step], index: usize, app: bool) -> Row {
    let step = &steps[index];
    let tone = match step.state {
        StepState::Failed => Tone::Warning,
        StepState::Running => Tone::Ink,
        _ => Tone::Muted,
    };
    let mut row = Row::new(Key::Step(step.id), sentence(steps, index, app), tone);
    if step.state == StepState::Running {
        row.since = Some(step.started_at);
    } else if step.state != StepState::Skipped && step.reason.as_deref() != Some("cached") {
        row.took = Some(step.took.unwrap_or(0.0));
    }
    row
}

/// How long the user has waited since they stopped talking.
fn waited(steps: &[Step]) -> f64 {
    let end = |step: &Step| step.started_at + step.took.unwrap_or(0.0);
    let mut work = steps.iter().filter(|step| step.kind != StepKind::Record).peekable();
    let Some(first) = work.peek().map(|step| step.started_at) else {
        return 0.0;
    };
    let last = work.map(end).fold(f64::MIN, f64::max);
    last - steps.iter().find(|step| step.kind == StepKind::Record).map_or(first, end)
}

/// Finished work in one short line, with failed tries counted in.
fn so_far(steps: &[Step], current: Option<&Step>) -> String {
    let mut parts = Vec::new();
    for (kind, name) in [(StepKind::Load, "Model"), (StepKind::Transcribe, "Text"), (StepKind::Clean, "Cleanup")] {
        if current.is_some_and(|step| step.kind == kind && step.state == StepState::Running) {
            continue;
        }
        let own = steps
            .iter()
            .filter(|step| step.kind == kind && step.state != StepState::Dropped)
            .filter_map(|step| step.took.filter(|took| *took != 0.0));
        if let Some(sum) = own.reduce(|sum, took| sum + took) {
            parts.push(format!("{name} {}", format_took(sum)));
        }
    }
    if !parts.is_empty() {
        return parts.join(" · ");
    }
    steps
        .iter()
        .find(|step| step.kind == StepKind::Record)
        .map(|step| format!("Recorded {}", format_took(step.took.unwrap_or(0.0))))
        .unwrap_or_default()
}

/// What is wrong with the microphone, once it has been wrong long enough to say so.
pub(super) fn trouble_of(view: &View) -> Option<Trouble> {
    if !view.state.is_listening() || view.demo {
        return None;
    }
    match view.audio {
        Status::Muted => Some(Trouble::Muted),
        Status::Unheard if view.trouble => Some(Trouble::Unheard),
        Status::Weak if view.trouble => Some(Trouble::Weak),
        _ => None,
    }
}

pub(super) fn trouble_text(trouble: Option<Trouble>) -> &'static str {
    match trouble {
        None => "",
        Some(Trouble::Muted) => "No mic input",
        Some(Trouble::Unheard) => "Can’t hear you",
        Some(Trouble::Weak) => "Too quiet",
    }
}

/// Rows for the open card, or none if there is nothing to add, and whether it can show
/// more or less. `all` lists every step.
pub(super) fn card_rows(view: &View, all: bool) -> (Vec<Row>, bool) {
    if view.state.is_listening() {
        let trouble = trouble_of(view);
        let (head, tone) = match trouble {
            None => ("Listening", Tone::Ink),
            Some(Trouble::Muted) => (trouble_text(trouble), Tone::Danger),
            Some(_) => (trouble_text(trouble), Tone::Warning),
        };
        let sub = match trouble {
            Some(Trouble::Muted) => "No sound from the microphone".to_string(),
            Some(Trouble::Unheard) => "Check that the right mic is on".to_string(),
            Some(Trouble::Weak) => "Move closer or turn the mic up".to_string(),
            None => {
                let parts = [view.context.clone().unwrap_or_default(), cleanup_label(view.cleanup.as_deref())];
                parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
            }
        };
        let mut rows = vec![Row { since: Some(view.listening_since), clock: true, ..Row::new(Key::Listening, head, tone) }];
        if !sub.is_empty() {
            rows.push(Row::new(Key::Sub, sub, Tone::Muted));
        }
        return (rows, false);
    }
    let steps = &view.steps[..];
    let done = view.state == State::Done;
    if !(view.state.is_working() || (done && !steps.is_empty())) {
        return (Vec::new(), false);
    }
    if all && !steps.is_empty() {
        let mut rows: Vec<Row> = (0..steps.len()).map(|index| row(steps, index, view.app)).collect();
        if done {
            rows.push(Row { took: Some(waited(steps)), ..Row::new(Key::Total, "Waited in total", Tone::Ink) });
        }
        if rows.len() > MAX_ROWS {
            let hidden = rows.len() - MAX_ROWS + 1;
            rows.splice(..hidden, [Row::new(Key::Earlier, format!("{hidden} earlier steps"), Tone::Muted)]);
        }
        return (rows, true);
    }
    let sub = |text: String| Row::new(Key::Sub, text, Tone::Muted);
    // Getting the recording ready takes a moment. The card waits for real news instead of folding up.
    if steps.iter().all(|step| matches!(step.kind, StepKind::Record | StepKind::Check)) {
        let checking = steps.iter().any(|step| step.kind == StepKind::Check);
        let since = view.working_since;
        let text = if checking { "Checking for speech" } else { "Preparing the recording" };
        let head = Row { since: Some(since), not_before: since + 400.0, ..Row::new(Key::Ready, text, Tone::Ink) };
        return (vec![head, sub(so_far(steps, None))], !steps.is_empty());
    }
    // Two services can be asked at once. The one that is still going is the news.
    let running: Vec<usize> = (0..steps.len()).filter(|index| steps[*index].state == StepState::Running).collect();
    let index = running.last().copied().unwrap_or(steps.len() - 1);
    let current = &steps[index];
    let mut head = row(steps, index, view.app);
    if running.len() > 1 && running.iter().all(|index| steps[*index].kind == StepKind::Transcribe) {
        let names: Vec<&str> = running.iter().map(|index| steps[*index].service.as_deref().unwrap_or("this computer")).collect();
        head.text = format!("Sent to {}", names.join(" and "));
        head.since = running.iter().map(|index| steps[*index].started_at).reduce(f64::min);
    }
    if current.state == StepState::Done {
        head.tone = Tone::Ink;
    }
    let failed = follows(steps, index)
        .and_then(|_| steps.iter().rfind(|step| step.kind == current.kind && step.state == StepState::Failed))
        .filter(|_| current.state == StepState::Running);
    (vec![head, sub(failed.map_or_else(|| so_far(steps, Some(current)), what_failed))], true)
}
