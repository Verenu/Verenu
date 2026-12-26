//! Why setup stops, and whether the first dictation after it worked.
use super::*;

/// Progress towards the one `first_dictation` event of an installation. Only
/// installations whose first launch was reported are tracked, so updating an
/// app that has been in use for months never looks like a first dictation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FirstDictation {
    #[default]
    NotTracked,
    /// Setup is open. Dictations are practice until it is done.
    SettingUp,
    Waiting,
    Reported,
}

impl FirstDictation {
    fn as_str(self) -> &'static str {
        match self {
            Self::NotTracked => "",
            Self::SettingUp => "setting_up",
            Self::Waiting => "waiting",
            Self::Reported => "reported",
        }
    }

    fn read(path: &std::path::Path) -> Self {
        let contents = std::fs::read_to_string(path).unwrap_or_default();
        [Self::SettingUp, Self::Waiting, Self::Reported]
            .into_iter()
            .find(|state| state.as_str() == contents.trim())
            .unwrap_or_default()
    }
}

/// Why a recording could not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum StartRefusal {
    AccessibilityPermission,
    MicrophonePermission,
    NoMicrophone,
    CaptureFailed,
    /// Android refused the foreground service that recording needs.
    ServiceDenied,
}

impl StartRefusal {
    fn block_reason(self) -> &'static str {
        match self {
            Self::AccessibilityPermission => "accessibility_permission",
            Self::MicrophonePermission => "microphone_permission",
            Self::NoMicrophone => "no_microphone",
            Self::CaptureFailed | Self::ServiceDenied => "microphone_failed",
        }
    }

    fn failure(self) -> (Stage, FailureCategory) {
        match self {
            Self::AccessibilityPermission | Self::MicrophonePermission => {
                (Stage::Permission, FailureCategory::PermissionMissing)
            }
            Self::NoMicrophone => (Stage::Capture, FailureCategory::NoInputDevice),
            Self::CaptureFailed => (Stage::Capture, FailureCategory::CaptureFailed),
            Self::ServiceDenied => (Stage::Capture, FailureCategory::PermissionDenied),
        }
    }
}

/// Whether setup still has to be finished on this device.
pub(crate) fn during_setup(app: &tauri::AppHandle) -> bool {
    !crate::data::store::settings_snapshot(app)
        .ok()
        .and_then(|settings| settings.get(crate::data::store::SETUP_COMPLETE).and_then(|value| value.as_bool()))
        .unwrap_or(false)
}

/// Reports a recording that never started, which has no run of its own.
pub(crate) fn recording_refused(app: &tauri::AppHandle, refusal: StartRefusal) {
    let in_setup = during_setup(app);
    with(app, |analytics| analytics.recording_refused(refusal, in_setup));
}

/// Reports that the window or app was closed while setup was unfinished.
pub(crate) fn setup_closed(app: &tauri::AppHandle, kind: &'static str) {
    if during_setup(app) {
        with(app, |analytics| analytics.setup_closed(kind));
    }
}

impl Analytics {
    pub(super) fn load_first_dictation(&self, enabled: bool) {
        if let Ok(mut state) = self.first_dictation.lock() {
            *state = if enabled { FirstDictation::read(&self.first_dictation_path) } else { FirstDictation::NotTracked };
        }
    }

    /// Starts tracking at the first launch, and waits for a dictation once
    /// setup is done.
    pub(super) fn track_first_dictation(&self, first_launch: bool, setup_complete: bool) {
        let Ok(mut state) = self.first_dictation.lock() else { return };
        let next = match *state {
            FirstDictation::NotTracked if first_launch => FirstDictation::SettingUp,
            FirstDictation::SettingUp if setup_complete => FirstDictation::Waiting,
            _ => return,
        };
        self.store_first_dictation(&mut state, next);
    }

    fn store_first_dictation(&self, state: &mut FirstDictation, next: FirstDictation) {
        if self.enabled() {
            *state = next;
            let _ = std::fs::write(&*self.first_dictation_path, next.as_str());
        }
    }

    pub(super) fn awaits_first_dictation(&self) -> bool {
        self.first_dictation.lock().is_ok_and(|state| *state == FirstDictation::Waiting)
    }

    /// Reports the first outcome after setup that the user did not cancel.
    pub(super) fn report_first_dictation(&self, outcome: &Value) {
        if !matches!(outcome["status"].as_str(), Some("success" | "rejected" | "failure")) {
            return;
        }
        {
            let Ok(mut state) = self.first_dictation.lock() else { return };
            if *state != FirstDictation::Waiting || !self.enabled() {
                return;
            }
            self.store_first_dictation(&mut state, FirstDictation::Reported);
        }
        self.capture("first_dictation", outcome.clone());
    }

    pub(super) fn recording_refused(&self, refusal: StartRefusal, in_setup: bool) {
        if in_setup {
            let step = self.setup_step.lock().ok().and_then(|step| *step);
            self.setup_blocked(step.unwrap_or("unknown"), refusal.block_reason());
            return;
        }
        let (stage, category) = refusal.failure();
        self.report_first_dictation(&json!({
            "status": "failure",
            "reason": category.as_str(),
            "failure_stage": stage.as_str(),
        }));
    }

    /// Each cause is sent once per step and launch, however often it is hit.
    pub fn setup_blocked(&self, step: &str, reason: &str) {
        let (step, reason) = (normalize_setup_step(step), normalize_block_reason(reason));
        self.capture_once(
            "setup_blocked",
            &format!("setup_blocked:{step}:{reason}"),
            json!({ "setup_step": step, "block_reason": reason }),
        );
    }

    /// Closing the window and then quitting on the same step is one exit.
    pub(super) fn setup_closed(&self, kind: &'static str) {
        let Some(step) = self.setup_step.lock().ok().and_then(|step| *step) else { return };
        self.capture_once(
            "setup_closed",
            &format!("setup_closed:{step}"),
            json!({ "setup_step": step, "close_kind": kind }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::tests::{events_named, settings, test_dir};

    fn finish(analytics: &Analytics, outcome: &'static str) {
        let run = analytics.new_run_id();
        analytics.dictation_started(&run, false, false);
        analytics.delivery_outcome(&run, outcome);
    }

    fn new_install(name: &str) -> (Analytics, std::path::PathBuf) {
        let path = test_dir(name);
        let analytics = Analytics::new(true, path.clone());
        analytics.app_launched(&settings(&[]), 0);
        (analytics, path)
    }

    #[test]
    fn the_first_dictation_after_setup_is_reported_once() {
        let (analytics, path) = new_install("first-dictation");
        finish(&analytics, "success_clean");
        assert!(events_named(&analytics, "first_dictation").is_empty(), "practice in setup is not real");
        // Setup is finished while the last practice is still being transcribed.
        let practice = analytics.new_run_id();
        analytics.dictation_started(&practice, false, false);
        analytics.setup_event("setup_completed", None, None);
        analytics.delivery_outcome(&practice, "success_clean");
        finish(&analytics, "cancelled_user");
        finish(&analytics, "interrupted");
        assert!(events_named(&analytics, "first_dictation").is_empty());

        // The wait survives a restart.
        let next = Analytics::new(true, path.clone());
        let run = next.new_run_id();
        next.dictation_started(&run, false, false);
        next.pipeline_failed(&run, Stage::Preprocessing, FailureCategory::ModelNotDownloaded);
        next.delivery_outcome(&run, "failure_terminal");
        finish(&next, "success_clean");
        assert_eq!(
            events_named(&next, "first_dictation"),
            [json!({
                "run_id": run,
                "status": "failure",
                "reason": "model_not_downloaded",
                "failure_stage": "preprocessing",
            })]
        );
        let later = Analytics::new(true, path.clone());
        finish(&later, "success_clean");
        assert!(events_named(&later, "first_dictation").is_empty());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn another_apps_dictation_is_not_the_first_one() {
        let (analytics, path) = new_install("first-other-app");
        analytics.setup_event("setup_completed", None, None);
        let run = analytics.new_run_id();
        analytics.dictation_started(&run, true, false);
        analytics.started_by_app(&run);
        analytics.delivery_outcome(&run, "success_clean");
        assert!(events_named(&analytics, "first_dictation").is_empty());
        finish(&analytics, "success_clean");
        assert_eq!(events_named(&analytics, "first_dictation").len(), 1);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_recording_that_cannot_start_counts_as_the_first_dictation() {
        let (analytics, path) = new_install("first-refused");
        analytics.setup_event("setup_step_viewed", Some("try_it"), None);
        analytics.recording_refused(StartRefusal::NoMicrophone, true);
        analytics.recording_refused(StartRefusal::NoMicrophone, true);
        assert_eq!(
            events_named(&analytics, "setup_blocked"),
            [json!({ "setup_step": "try_it", "block_reason": "no_microphone" })]
        );
        analytics.setup_event("setup_completed", None, None);
        analytics.recording_refused(StartRefusal::MicrophonePermission, false);
        analytics.recording_refused(StartRefusal::MicrophonePermission, false);
        assert_eq!(
            events_named(&analytics, "first_dictation"),
            [json!({ "status": "failure", "reason": "permission_missing", "failure_stage": "permission" })]
        );
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn an_installation_that_was_already_set_up_has_no_first_dictation() {
        let path = test_dir("first-upgrade");
        let analytics = Analytics::new(true, path.clone());
        analytics.app_launched(&settings(&[(crate::data::store::SETUP_COMPLETE, json!(true))]), 0);
        // Running setup again does not start the wait either.
        analytics.setup_event("setup_completed", None, None);
        finish(&analytics, "success_clean");
        assert!(events_named(&analytics, "first_dictation").is_empty());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn opting_out_forgets_the_first_dictation_and_a_pause_keeps_it() {
        let (analytics, path) = new_install("first-consent");
        analytics.setup_event("setup_completed", None, None);
        analytics.set_state(AnalyticsState::Paused);
        finish(&analytics, "success_clean");
        assert!(events_named(&analytics, "first_dictation").is_empty());
        analytics.set_state(AnalyticsState::Enabled);
        assert_eq!(*analytics.first_dictation.lock().unwrap(), FirstDictation::Waiting);
        analytics.set_state(AnalyticsState::OptedOut);
        assert!(!analytics.first_dictation_path.exists());
        finish(&analytics, "success_clean");
        analytics.recording_refused(StartRefusal::CaptureFailed, false);
        assert!(events_named(&analytics, "first_dictation").is_empty());
        assert!(!analytics.first_dictation_path.exists());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn closing_setup_names_the_step_once() {
        let (analytics, path) = new_install("setup-closed");
        analytics.setup_closed("window_closed");
        assert!(events_named(&analytics, "setup_closed").is_empty(), "no step was on screen");
        analytics.setup_event("setup_step_viewed", Some("api_key"), None);
        analytics.setup_closed("window_closed");
        analytics.setup_closed("app_quit");
        analytics.setup_event("setup_step_viewed", Some("models"), None);
        analytics.setup_closed("app_quit");
        assert_eq!(
            events_named(&analytics, "setup_closed"),
            [
                json!({ "setup_step": "api_key", "close_kind": "window_closed" }),
                json!({ "setup_step": "models", "close_kind": "app_quit" }),
            ]
        );
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_block_reason_is_never_free_text() {
        let analytics = Analytics::new(false, test_dir("blocked"));
        analytics.setup_blocked("/home/someone", "sk-secret");
        assert_eq!(
            events_named(&analytics, "setup_blocked"),
            [json!({ "setup_step": "unknown", "block_reason": "unknown" })]
        );
    }
}
