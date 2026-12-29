//! What the running dictation is doing, one step at a time, for the pill's hover
//! card. Every entry comes from the pipeline itself. A step holds names, times,
//! and a reason from a fixed list. It never holds text, keys, or a provider's
//! error message.
use crate::analytics::{FailureCategory, Stage};
use crate::api::custom::CustomProvider;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::AppHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StepKind {
    Record,
    Check,
    Load,
    Transcribe,
    Clean,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StepState {
    Running,
    Done,
    Failed,
    /// Passed over without being tried.
    Skipped,
    /// Its answer was no longer needed.
    Dropped,
}

#[derive(Clone, Debug)]
pub(super) struct Step {
    id: u32,
    kind: StepKind,
    /// Matches a step to later events. Never leaves the backend.
    provider: String,
    service: Option<String>,
    state: StepState,
    reason: Option<&'static str>,
    started: Instant,
    took: Option<Duration>,
}

impl serde::Serialize for Step {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let ms = |time: Duration| time.as_millis().min(u128::from(u32::MAX)) as u64;
        let mut out = serializer.serialize_struct("Step", 8)?;
        out.serialize_field("id", &self.id)?;
        out.serialize_field("kind", &self.kind)?;
        out.serialize_field("service", &self.service)?;
        out.serialize_field("local", &(self.provider == crate::data::store::LOCAL))?;
        out.serialize_field("state", &self.state)?;
        out.serialize_field("reason", &self.reason)?;
        // The page has its own clock, so it gets the age instead of a time.
        out.serialize_field("age", &ms(self.started.elapsed()))?;
        out.serialize_field("took", &self.took.map(ms))?;
        out.end()
    }
}

/// Lives inside the pill snapshot. `run` tells late events of an earlier
/// dictation from those of the current one. 0 means nobody may write.
#[derive(Clone, Debug, Default)]
pub(super) struct Steps {
    run: u64,
    next: u32,
    list: Vec<Step>,
}

impl serde::Serialize for Steps {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.list.serialize(serializer)
    }
}

#[cfg(target_os = "linux")]
impl Steps {
    pub(super) fn for_native(&self) -> Vec<super::native_pill::Step> {
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        self.list
            .iter()
            .map(|step| super::native_pill::Step {
                id: step.id,
                kind: step.kind,
                service: step.service.as_deref().map(str::trim).filter(|service| !service.is_empty()).map(str::to_string),
                local: step.provider == crate::data::store::LOCAL,
                state: step.state,
                reason: step.reason.map(str::to_string),
                started_at: super::native_pill::now() - ms(step.started.elapsed()),
                took: step.took.map(ms),
            })
            .collect()
    }
}

/// Enough for every provider in a long chain to fail twice.
const MOST: usize = 40;

impl Steps {
    pub(super) const fn new() -> Self {
        Self { run: 0, next: 0, list: Vec::new() }
    }

    pub(super) fn close(&mut self) {
        self.run = 0;
        self.list.clear();
    }

    pub(super) fn open(&mut self, run: u64) {
        self.run = run;
        self.list.clear();
    }

    fn push(&mut self, kind: StepKind, provider: &str, service: Option<String>) -> Option<&mut Step> {
        if self.list.len() >= MOST {
            return None;
        }
        self.next += 1;
        self.list.push(Step {
            id: self.next,
            kind,
            provider: provider.to_owned(),
            service,
            state: StepState::Running,
            reason: None,
            started: Instant::now(),
            took: None,
        });
        self.list.last_mut()
    }

    fn latest(&mut self, kind: StepKind, provider: &str) -> Option<&mut Step> {
        self.list.iter_mut().rfind(|step| step.kind == kind && step.provider == provider)
    }

    /// Ends every running step of a kind. Only `winner` was used, when there is one.
    fn finish(&mut self, kind: StepKind, winner: Option<&str>, took: Option<Duration>) {
        for step in self.list.iter_mut().filter(|step| step.kind == kind && step.state == StepState::Running) {
            let used = winner.is_none_or(|winner| step.provider == winner);
            step.end(if used { StepState::Done } else { StepState::Dropped }, None, took);
        }
    }

    /// A local model has to load before the step that needs it can begin.
    pub(super) fn loading(&mut self) {
        if self.run == 0 || self.list.iter().any(|step| step.kind == StepKind::Load && step.state == StepState::Running) {
            return;
        }
        self.push(StepKind::Load, crate::data::store::LOCAL, None);
    }

    pub(super) fn loaded(&mut self) {
        self.finish(StepKind::Load, None, None);
        // The wait has its own row, so the work that waited starts counting now.
        if let Some(step) = self.list.iter_mut().rfind(|step| {
            step.state == StepState::Running && step.provider == crate::data::store::LOCAL
        }) {
            step.started = Instant::now();
        }
    }
}

impl Step {
    fn end(&mut self, state: StepState, reason: Option<&'static str>, took: Option<Duration>) {
        self.state = state;
        self.reason = reason;
        // A step that is judged again later keeps the time it really took.
        if self.took.is_none() {
            self.took = Some(took.unwrap_or_else(|| self.started.elapsed()));
        }
    }
}

fn kind_of(stage: Stage) -> Option<StepKind> {
    match stage {
        Stage::Vad => Some(StepKind::Check),
        Stage::Transcription => Some(StepKind::Transcribe),
        Stage::Cleanup => Some(StepKind::Clean),
        Stage::Insertion => Some(StepKind::Paste),
        _ => None,
    }
}

static RUNS: AtomicU64 = AtomicU64::new(0);

/// Reports one dictation's steps to the pill.
pub(super) struct StepFeed {
    app: AppHandle,
    run: u64,
    customs: Mutex<Vec<(String, String)>>,
    target: std::sync::Arc<Mutex<Option<String>>>,
}

impl StepFeed {
    pub(super) fn start(app: &AppHandle) -> Self {
        let feed = Self {
            app: app.clone(),
            run: RUNS.fetch_add(1, Ordering::Relaxed) + 1,
            customs: Mutex::default(),
            target: Default::default(),
        };
        let run = feed.run;
        super::pill::change_steps(app, |steps| {
            steps.open(run);
            true
        });
        feed
    }

    fn change(&self, change: impl FnOnce(&mut Steps)) {
        super::pill::change_steps(&self.app, |steps| {
            let ours = steps.run == self.run;
            if ours {
                change(steps);
            }
            ours
        });
    }

    pub(super) fn know_services(&self, customs: &[CustomProvider]) {
        if let Ok(mut names) = self.customs.lock() {
            *names = customs.iter().map(|custom| (custom.id.clone(), custom.name.clone())).collect();
        }
    }

    /// Looks up what the app calls itself while there is time, not during the paste.
    pub(super) fn aim_at(&self, process: &str) {
        let target = std::sync::Arc::clone(&self.target);
        let process = process.to_owned();
        std::thread::spawn(move || {
            let name = crate::system::app_names::friendly(&process);
            if let Ok(mut target) = target.lock() {
                target.get_or_insert(name);
            }
        });
    }

    /// Another app asked for this text, under this name.
    pub(super) fn hand_to(&self, label: String) {
        if let Ok(mut target) = self.target.lock() {
            *target = Some(label);
        }
    }

    fn service(&self, provider: &str) -> Option<String> {
        if provider == crate::data::store::LOCAL {
            return None;
        }
        if crate::api::custom::is_custom_id(provider) {
            return self.customs.lock().ok()?.iter().find(|(id, _)| id == provider).map(|(_, name)| name.clone());
        }
        Some(crate::api::ProviderId::from_str(provider).label().to_owned())
    }

    pub(super) fn recorded(&self, ms: u64) {
        let length = Duration::from_millis(ms);
        self.change(|steps| {
            if let Some(step) = steps.push(StepKind::Record, "", None) {
                step.started = step.started.checked_sub(length).unwrap_or(step.started);
                step.end(StepState::Done, None, Some(length));
            }
        });
    }

    pub(super) fn attempt(&self, stage: Stage, provider: &str) {
        let Some(kind) = kind_of(stage) else { return };
        let service = self.service(provider);
        self.change(|steps| {
            steps.push(kind, provider, service);
        });
    }

    pub(super) fn started(&self, stage: Stage) {
        match stage {
            Stage::Vad => self.attempt(stage, crate::data::store::LOCAL),
            Stage::Insertion => {
                // Also for an older dictation, which must not paste into the pill either.
                super::pill_pointer::close_for_paste(super::pill_window::PillWindow::find(&self.app));
                let target = self.target.lock().ok().and_then(|target| target.clone());
                self.change(|steps| {
                    steps.push(StepKind::Paste, "", target);
                });
            }
            _ => {}
        }
    }

    pub(super) fn answered(&self, stage: Stage, provider: &str) {
        let Some(kind) = kind_of(stage) else { return };
        self.change(|steps| {
            if let Some(step) = steps.latest(kind, provider) {
                step.end(StepState::Done, None, None);
            }
        });
    }

    /// `provider_model` starts with the provider whose answer was used.
    pub(super) fn completed(&self, stage: Stage, provider_model: Option<&str>, took: Option<Duration>) {
        let Some(kind) = kind_of(stage) else { return };
        let winner = provider_model.and_then(|used| used.split('/').next()).filter(|id| !id.is_empty());
        self.change(|steps| steps.finish(kind, winner, took));
    }

    pub(super) fn failed(&self, stage: Stage, provider: &str, category: FailureCategory) {
        let Some(kind) = kind_of(stage) else { return };
        self.change(|steps| {
            if let Some(step) = steps.latest(kind, provider) {
                step.end(StepState::Failed, Some(category.as_str()), None);
            }
        });
    }

    /// Services without a key are skipped in every dictation, so only news is listed.
    pub(super) fn skipped(&self, stage: Stage, provider: &str, category: FailureCategory) {
        let Some(kind) = kind_of(stage).filter(|_| matches!(category, FailureCategory::Network)) else { return };
        let service = self.service(provider);
        self.change(|steps| {
            if let Some(step) = steps.push(kind, provider, service) {
                step.end(StepState::Skipped, Some(category.as_str()), Some(Duration::ZERO));
            }
        });
    }

    /// The last answer of this kind was turned down and is being asked for again.
    pub(super) fn turned_down(&self, stage: Stage, reason: &'static str) {
        let Some(kind) = kind_of(stage) else { return };
        self.change(|steps| {
            if let Some(step) = steps.list.iter_mut().rfind(|step| step.kind == kind) {
                step.end(StepState::Failed, Some(reason), None);
            }
        });
    }

    pub(super) fn reused(&self, stage: Stage) {
        let Some(kind) = kind_of(stage) else { return };
        self.change(|steps| {
            if let Some(step) = steps.push(kind, "", None) {
                step.end(StepState::Done, Some("cached"), Some(Duration::ZERO));
            }
        });
    }
}

impl Drop for StepFeed {
    fn drop(&mut self) {
        super::pill_pointer::paste_is_over();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn states(steps: &Steps) -> Vec<(StepKind, StepState, Option<&'static str>)> {
        steps.list.iter().map(|step| (step.kind, step.state, step.reason)).collect()
    }

    #[test]
    fn the_answer_that_was_used_is_told_from_the_one_that_was_not() {
        let mut steps = Steps::new();
        steps.open(1);
        steps.push(StepKind::Transcribe, "groq", Some("Groq".into()));
        steps.push(StepKind::Transcribe, "openai", Some("OpenAI".into()));
        steps.finish(StepKind::Transcribe, Some("openai"), None);
        assert_eq!(
            states(&steps),
            [(StepKind::Transcribe, StepState::Dropped, None), (StepKind::Transcribe, StepState::Done, None)]
        );
    }

    #[test]
    fn waiting_for_a_model_is_not_counted_as_work() {
        let mut steps = Steps::new();
        steps.open(1);
        steps.push(StepKind::Transcribe, crate::data::store::LOCAL, None);
        let began = steps.list[0].started;
        steps.loading();
        steps.loading();
        assert_eq!(steps.list.len(), 2, "one load is one row");
        std::thread::sleep(Duration::from_millis(15));
        steps.loaded();
        assert!(steps.list[0].started > began);
        assert!(steps.list[1].took.is_some_and(|took| took >= Duration::from_millis(15)));
        assert_eq!(steps.list[0].state, StepState::Running);
    }

    #[test]
    fn an_answer_judged_later_keeps_the_time_it_took() {
        let mut steps = Steps::new();
        steps.open(1);
        let step = steps.push(StepKind::Clean, "groq", None).unwrap();
        step.end(StepState::Done, None, Some(Duration::from_millis(900)));
        step.end(StepState::Failed, Some("output_rejected"), None);
        assert_eq!(steps.list[0].took, Some(Duration::from_millis(900)));
    }

    #[test]
    fn nothing_is_listed_between_dictations_and_the_list_has_an_end() {
        let mut steps = Steps::new();
        steps.loading();
        assert!(steps.list.is_empty());
        steps.open(1);
        for _ in 0..MOST * 2 {
            steps.push(StepKind::Transcribe, "groq", None);
        }
        assert_eq!(steps.list.len(), MOST);
        steps.close();
        assert!(steps.list.is_empty());
    }

    #[test]
    fn the_page_gets_names_and_times_and_nothing_else() {
        let mut steps = Steps::new();
        steps.open(1);
        steps.push(StepKind::Transcribe, "custom:secret-id", Some("My server".into()));
        let sent = serde_json::to_value(&steps.list).unwrap();
        let mut keys: Vec<_> = sent[0].as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["age", "id", "kind", "local", "reason", "service", "state", "took"]);
        assert!(!sent.to_string().contains("secret-id"));
    }
}
