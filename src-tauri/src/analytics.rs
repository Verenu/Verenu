use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

mod crash_location;
#[cfg(test)]
mod crash_tests;
mod downloads;
mod environment;
mod onboarding;
mod transport;

pub(crate) use downloads::{DownloadKind, ModelDownload};
pub(crate) use onboarding::{during_setup, recording_refused, setup_closed, StartRefusal};

#[cfg(test)]
pub(crate) use transport::deliver_analytics;
use transport::{event_body, Transport};

pub use crash_location::{BundlePosition, CrashLocation};

pub const SCHEMA_VERSION: u8 = 5;
pub const IDENTITY_SCHEMA_VERSION: u8 = 2;

const SESSION_IDLE_LIMIT: Duration = Duration::from_secs(30 * 60);
const SESSION_LENGTH_LIMIT: Duration = Duration::from_secs(24 * 60 * 60);
const EXIT_FLUSH_LIMIT: Duration = Duration::from_secs(2);
const MAX_PROVIDER_FAILURES: usize = 16;

static PANIC_ANALYTICS: OnceLock<Analytics> = OnceLock::new();
static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();

/// One session-log line for a panic: the thread and the source location.
/// The payload is deliberately absent, because it can carry user text.
pub(crate) fn panic_log_line(thread: Option<&str>, location: Option<&std::panic::Location<'_>>) -> String {
    let thread = thread.unwrap_or("unnamed");
    let place = location
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_else(|| "unknown location".to_owned());
    format!("thread '{thread}' panicked at {place}")
}

/// Whether analytics may run, and what happens to the local identity if not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalyticsState {
    /// Current terms are accepted and analytics is on.
    Enabled,
    /// Terms still need an answer. Nothing is sent, but an existing identity is
    /// kept so accepting new terms does not turn a known install into a new one.
    Paused,
    /// The user turned analytics off or skipped the terms. Local identity,
    /// milestones, and unsent events are deleted.
    OptedOut,
}

impl From<bool> for AnalyticsState {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::OptedOut
        }
    }
}

#[derive(Clone)]
pub struct Analytics {
    #[cfg(test)]
    captured_events: Arc<Mutex<Vec<(&'static str, Value)>>>,
    state: Arc<Mutex<AnalyticsState>>,
    enabled: Arc<AtomicBool>,
    identity_is_new: Arc<AtomicBool>,
    install_id: Arc<Mutex<Option<String>>>,
    first_seen_version: Arc<Mutex<Option<String>>>,
    session_id: Arc<Mutex<String>>,
    event_session: Arc<Mutex<EventSession>>,
    install_id_path: Arc<std::path::PathBuf>,
    first_seen_version_path: Arc<std::path::PathBuf>,
    last_version_path: Arc<std::path::PathBuf>,
    milestones_path: Arc<std::path::PathBuf>,
    milestone_state: Arc<Mutex<MilestoneState>>,
    first_dictation_path: Arc<std::path::PathBuf>,
    first_dictation: Arc<Mutex<onboarding::FirstDictation>>,
    /// The setup step on screen. Kept in memory only.
    setup_step: Arc<Mutex<Option<&'static str>>>,
    sent_failures: Arc<Mutex<HashSet<String>>>,
    sent_once: Arc<Mutex<HashSet<String>>>,
    dictation_runs: Arc<Mutex<HashMap<String, DictationRunState>>>,
    transport: Transport,
}

#[derive(Default)]
struct MilestoneState {
    successful_dictations: u32,
    reached: HashSet<String>,
}

const MILESTONES: [(u32, &str); 7] = [
    (5, "dictations_5"),
    (10, "dictations_10"),
    (25, "dictations_25"),
    (50, "dictations_50"),
    (100, "dictations_100"),
    (250, "dictations_250"),
    (1_000, "dictations_1000"),
];

/// PostHog's own session: a time-ordered UUID that rotates after 30 idle
/// minutes or 24 hours. `analytics_session_id` stays fixed for one app launch.
struct EventSession {
    id: String,
    started: SystemTime,
    last_event: SystemTime,
}

impl EventSession {
    fn new(now: SystemTime) -> Self {
        let millis = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        let mut random = [0u8; 10];
        random[..6].copy_from_slice(&first.as_bytes()[..6]);
        random[6..].copy_from_slice(&second.as_bytes()[..4]);
        Self {
            id: uuid::Builder::from_unix_timestamp_millis(millis, &random)
                .into_uuid()
                .to_string(),
            started: now,
            last_event: now,
        }
    }

    fn id_at(&mut self, now: SystemTime) -> String {
        let idle = now.duration_since(self.last_event).unwrap_or_default();
        let length = now.duration_since(self.started).unwrap_or_default();
        if idle >= SESSION_IDLE_LIMIT || length >= SESSION_LENGTH_LIMIT {
            *self = Self::new(now);
        }
        self.last_event = now;
        self.id.clone()
    }
}

/// One provider that did not produce a result for a run.
#[derive(Clone, Copy)]
struct ProviderFailure {
    stage: &'static str,
    provider: &'static str,
    model: &'static str,
    category: FailureCategory,
    attempted: bool,
}

type ModelLabel = (&'static str, &'static str);

struct DictationRunState {
    /// Setup was already done when it started, so it is not practice.
    after_setup: bool,
    for_app: bool,
    started_at: Instant,
    processing_started_at: Option<Instant>,
    recording_duration_ms: Option<u64>,
    word_count: Option<i64>,
    handsfree: bool,
    context_result: &'static str,
    transcription: Option<ModelLabel>,
    secondary_transcription: Option<ModelLabel>,
    cleanup: Option<ModelLabel>,
    retry_count: u8,
    transcription_fallback: bool,
    cleanup_fallback: bool,
    clipboard_fallback: bool,
    cleanup_unavailable: Option<&'static str>,
    last_failure: &'static str,
    failure_stage: Option<&'static str>,
    provider_failures: Vec<ProviderFailure>,
}

impl DictationRunState {
    fn new(handsfree: bool, after_setup: bool) -> Self {
        Self {
            after_setup,
            for_app: false,
            started_at: Instant::now(),
            processing_started_at: None,
            recording_duration_ms: None,
            word_count: None,
            handsfree,
            context_result: "unknown",
            transcription: None,
            secondary_transcription: None,
            cleanup: None,
            retry_count: 0,
            transcription_fallback: false,
            cleanup_fallback: false,
            clipboard_fallback: false,
            cleanup_unavailable: None,
            last_failure: "unknown",
            failure_stage: None,
            provider_failures: Vec::new(),
        }
    }

    /// The first provider that failed, which is the one a fallback replaced.
    fn first_failure(&self, stage: &str) -> Option<ProviderFailure> {
        self.provider_failures.iter().find(|failure| failure.stage == stage).copied()
    }

    /// The failure that ended a stage: the last provider that was really tried.
    fn final_failure(&self, stage: &str) -> Option<ProviderFailure> {
        let mut failures = self.provider_failures.iter().rev().filter(|failure| failure.stage == stage);
        failures.clone().find(|failure| failure.attempted).or_else(|| failures.next()).copied()
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum Stage {
    Permission,
    Capture,
    Vad,
    Preprocessing,
    Transcription,
    DualTranscription,
    Cleanup,
    Formatting,
    Insertion,
    Clipboard,
    LocalModel,
    Sync,
    Unknown,
}

impl Stage {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Capture => "capture",
            Self::Vad => "vad",
            Self::Preprocessing => "preprocessing",
            Self::Transcription => "transcription",
            Self::DualTranscription => "dual_transcription",
            Self::Cleanup => "cleanup",
            Self::Formatting => "formatting",
            Self::Insertion => "insertion",
            Self::Clipboard => "clipboard",
            Self::LocalModel => "local_model",
            Self::Sync => "sync",
            Self::Unknown => "unknown",
        }
    }

    fn error_source(self) -> (ErrorDomain, &'static str, &'static str) {
        match self {
            Self::Transcription | Self::DualTranscription => {
                (ErrorDomain::Transcription, "transcription_failed", "pipeline_transcription")
            }
            Self::Cleanup | Self::Formatting => (ErrorDomain::Cleanup, "cleanup_failed", "pipeline_cleanup"),
            Self::Insertion | Self::Clipboard => (ErrorDomain::Insertion, "insertion_failed", "pipeline_insertion"),
            Self::LocalModel => (ErrorDomain::LocalModel, "local_model_failed", "local_model"),
            Self::Sync => (ErrorDomain::Sync, "sync_transport_failed", "sync_command"),
            Self::Permission | Self::Capture | Self::Vad | Self::Preprocessing | Self::Unknown => {
                (ErrorDomain::Capture, "capture_failed", "pipeline_capture")
            }
        }
    }
}

/// How a pipeline stage ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageResult {
    Completed,
    /// The stage had nothing to do, such as cleanup when it is turned off.
    Skipped,
    Cached,
    Failed,
}

impl StageResult {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Skipped => "skipped",
            Self::Cached => "cached",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum FailureCategory {
    PermissionMissing,
    PermissionDenied,
    Network,
    Timeout,
    ProviderUnavailable,
    AuthFailed,
    RateLimited,
    RequestRejected,
    NotConfigured,
    /// A local model is selected, but its files are not on this device.
    ModelNotDownloaded,
    EmptyResponse,
    AudioEmpty,
    AudioTooShort,
    AudioTooLong,
    AudioTooQuiet,
    VadRejected,
    NoInputDevice,
    CaptureFailed,
    Interrupted,
    ModelUnavailable,
    LocalModelFailure,
    InsertionUnavailable,
    InsertionFailed,
    OutputRejected,
    StorageFailed,
    Cancelled,
    Internal,
    Unknown,
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
pub enum ErrorDomain {
    Frontend,
    Backend,
    Capture,
    Transcription,
    Cleanup,
    Insertion,
    Sync,
    Updater,
    Setup,
    Permission,
    LocalModel,
    Database,
}

impl ErrorDomain {
    fn as_str(self) -> &'static str {
        match self {
            Self::Frontend => "frontend",
            Self::Backend => "backend",
            Self::Capture => "capture",
            Self::Transcription => "transcription",
            Self::Cleanup => "cleanup",
            Self::Insertion => "insertion",
            Self::Sync => "sync",
            Self::Updater => "updater",
            Self::Setup => "setup",
            Self::Permission => "permission",
            Self::LocalModel => "local_model",
            Self::Database => "database",
        }
    }
}

#[derive(Clone, Copy)]
pub enum ErrorSeverity {
    Warning,
    Error,
    Fatal,
}

impl ErrorSeverity {
    fn as_str(self) -> &'static str {
        match self {
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Fatal => "fatal",
        }
    }
}

pub struct ErrorReport {
    pub domain: ErrorDomain,
    pub code: &'static str,
    /// A bounded cause, such as `timeout` or a JavaScript error class.
    pub category: Option<&'static str>,
    pub stage: Option<Stage>,
    pub severity: ErrorSeverity,
    pub handled: bool,
    pub recovered: bool,
    pub recovery_method: Option<&'static str>,
    pub run_id: Option<String>,
    pub callsite: &'static str,
    /// Only crashes have one. Handled failures are named by their callsite.
    pub location: Option<CrashLocation>,
}

impl FailureCategory {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::PermissionMissing => "permission_missing",
            Self::PermissionDenied => "permission_denied",
            Self::Network => "network",
            Self::Timeout => "timeout",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::AuthFailed => "auth_failed",
            Self::RateLimited => "rate_limited",
            Self::RequestRejected => "request_rejected",
            Self::NotConfigured => "not_configured",
            Self::ModelNotDownloaded => "model_not_downloaded",
            Self::EmptyResponse => "empty_response",
            Self::AudioEmpty => "audio_empty",
            Self::AudioTooShort => "audio_too_short",
            Self::AudioTooLong => "audio_too_long",
            Self::AudioTooQuiet => "audio_too_quiet",
            Self::VadRejected => "vad_rejected",
            Self::NoInputDevice => "no_input_device",
            Self::CaptureFailed => "capture_failed",
            Self::Interrupted => "interrupted",
            Self::ModelUnavailable => "model_unavailable",
            Self::LocalModelFailure => "local_model_failure",
            Self::InsertionUnavailable => "insertion_unavailable",
            Self::InsertionFailed => "insertion_failed",
            Self::OutputRejected => "output_rejected",
            Self::StorageFailed => "storage_failed",
            Self::Cancelled => "cancelled",
            Self::Internal => "internal",
            Self::Unknown => "unknown",
        }
    }

    /// Classifies a provider error without keeping any of its text.
    pub(crate) fn from_provider_error(provider: &str, error: &anyhow::Error) -> Self {
        let message = error.to_string();
        if provider == crate::data::store::LOCAL && message.contains(crate::local_stt::MODEL_NOT_DOWNLOADED) {
            return Self::ModelNotDownloaded;
        }
        if crate::api::is_quota_error(error) || error.is::<crate::api::github_access::Limited>() {
            return Self::RateLimited;
        }
        if crate::api::parse_auth_401_error(&message).is_some() {
            return Self::AuthFailed;
        }
        for cause in error.chain() {
            let Some(request) = cause.downcast_ref::<reqwest::Error>() else { continue };
            if request.is_timeout() {
                return Self::Timeout;
            }
            if let Some(status) = request.status() {
                return Self::from_status(status.as_u16());
            }
            if request.is_connect() || request.is_request() {
                return Self::Network;
            }
        }
        if crate::api::is_connectivity_error(error) {
            return Self::Network;
        }
        let lower = message.to_ascii_lowercase();
        if let Some(status) = crate::api::extract_http_status_code(&message)
            .filter(|status| (400..600).contains(status))
        {
            return Self::from_status(status);
        }
        if lower.contains("timeout") || lower.contains("timed out") {
            return Self::Timeout;
        }
        if lower.contains("api key") || lower.contains("consent_required") {
            return Self::NotConfigured;
        }
        if matches!(provider, crate::data::store::LOCAL | crate::data::store::APPLE_INTELLIGENCE) {
            return Self::LocalModelFailure;
        }
        Self::ProviderUnavailable
    }

    fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => Self::AuthFailed,
            404 => Self::ModelUnavailable,
            408 | 504 => Self::Timeout,
            413 => Self::AudioTooLong,
            429 => Self::RateLimited,
            400..=499 => Self::RequestRejected,
            _ => Self::ProviderUnavailable,
        }
    }

    /// Causes the app cannot fix, so they are reported below error level.
    fn is_environmental(self) -> bool {
        matches!(
            self,
            Self::Network
                | Self::RateLimited
                | Self::AuthFailed
                | Self::NotConfigured
                | Self::ModelNotDownloaded
                | Self::NoInputDevice
                | Self::PermissionMissing
                | Self::PermissionDenied
                | Self::InsertionUnavailable
        )
    }
}

/// The release channel and the coarse operating system version.
pub(crate) fn environment_facts() -> (&'static str, &'static str) {
    (environment::release_channel(), environment::os_version())
}

/// Reads consent and the analytics setting, applies them, and reports the launch
/// if analytics just became allowed.
pub(crate) fn refresh(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(analytics) = app.try_state::<Analytics>() else { return };
    let Ok(settings) = crate::data::store::settings_handle(app) else { return };
    let Ok(snapshot) = settings.snapshot() else { return };
    if analytics.set_state(crate::legal_consent::analytics_state(&snapshot)) && analytics.enabled() {
        announce_launch(app);
    }
}

/// Reports this launch and the settings in effect. Safe to call more than once.
pub(crate) fn announce_launch(app: &tauri::AppHandle) {
    use tauri::Manager;
    #[cfg(lean_tray)]
    if crate::lean_tray::is_continuation() {
        return;
    }
    let Some(analytics) = app.try_state::<Analytics>() else { return };
    let Ok(snapshot) = crate::data::store::settings_snapshot(app) else { return };
    analytics.app_launched(&snapshot, user_context_count(app));
    if crate::data::db::REPLACED_CORRUPT_DATABASE.load(Ordering::Acquire) {
        analytics.capture_failure(
            ErrorDomain::Database,
            "database_operation_failed",
            FailureCategory::StorageFailed,
            "database_open",
        );
    }
}

/// Reports the settings again once setup is done, because the launch snapshot
/// of a new install only holds defaults.
pub(crate) fn report_setup_settings(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(analytics) = app.try_state::<Analytics>() else { return };
    let Ok(snapshot) = crate::data::store::settings_snapshot(app) else { return };
    analytics.settings_snapshot(&snapshot, user_context_count(app), "setup_completed");
}

/// Reports tracked settings that now differ from `before`. Choices made during
/// setup are not changes; the setup snapshot covers them.
pub(crate) fn settings_changed(app: &tauri::AppHandle, before: Option<crate::data::store::SettingsSnapshot>) {
    let Some(before) = before else { return };
    let set_up = before
        .get(crate::data::store::SETUP_COMPLETE)
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    if let (true, Ok(after)) = (set_up, crate::data::store::settings_snapshot(app)) {
        with(app, |analytics| analytics.settings_changed(&before, &after));
    }
}

/// Runs `report` if analytics is registered. Every method checks consent itself.
pub(crate) fn with(app: &tauri::AppHandle, report: impl FnOnce(&Analytics)) {
    use tauri::Manager;
    if let Some(analytics) = app.try_state::<Analytics>() {
        report(&analytics);
    }
}

/// Turns positions in the built interface into a source file and line, using the
/// map that ships with it.
pub(crate) fn locate_in_interface(app: &tauri::AppHandle, frames: &[BundlePosition]) -> CrashLocation {
    if frames.is_empty() {
        return CrashLocation::Unknown;
    }
    app.asset_resolver()
        .get(crash_location::CRASH_MAP_FILE.to_owned())
        .and_then(|asset| crash_location::CrashMap::parse(&asset.bytes))
        .map_or(CrashLocation::Unknown, |map| map.locate(frames))
}

/// Reports a model that could not be downloaded or loaded.
pub(crate) fn local_model_failed(app: &tauri::AppHandle, error: &anyhow::Error) {
    let category = FailureCategory::from_provider_error(crate::data::store::LOCAL, error);
    with(app, |analytics| {
        analytics.capture_failure(ErrorDomain::LocalModel, "local_model_failed", category, "local_model");
    });
}

fn user_context_count(app: &tauri::AppHandle) -> i64 {
    use tauri::Manager;
    app.try_state::<crate::DbHandle>()
        .and_then(|db| crate::data::db::count_user_contexts(db.inner()).ok())
        .unwrap_or(0)
}

impl Analytics {
    pub fn new(state: impl Into<AnalyticsState>, data_dir: std::path::PathBuf) -> Self {
        Self::with_transport(
            state.into(),
            data_dir,
            option_env!("VERENU_POSTHOG_HOST").unwrap_or("https://us.i.posthog.com"),
            option_env!("VERENU_POSTHOG_PROJECT_TOKEN").unwrap_or(""),
        )
    }

    fn with_transport(
        state: AnalyticsState,
        data_dir: std::path::PathBuf,
        host: &str,
        token: &str,
    ) -> Self {
        let enabled = Arc::new(AtomicBool::new(false));
        let transport = Transport::new(
            host,
            token,
            data_dir.join("analytics_queue.jsonl"),
            enabled.clone(),
        );
        let analytics = Self {
            #[cfg(test)]
            captured_events: Arc::new(Mutex::new(Vec::new())),
            state: Arc::new(Mutex::new(AnalyticsState::Paused)),
            enabled,
            identity_is_new: Arc::new(AtomicBool::new(false)),
            install_id: Arc::new(Mutex::new(None)),
            first_seen_version: Arc::new(Mutex::new(None)),
            session_id: Arc::new(Mutex::new(Uuid::new_v4().to_string())),
            event_session: Arc::new(Mutex::new(EventSession::new(SystemTime::now()))),
            install_id_path: Arc::new(data_dir.join("analytics_install_id")),
            first_seen_version_path: Arc::new(data_dir.join("analytics_first_seen_version")),
            last_version_path: Arc::new(data_dir.join("analytics_last_version")),
            milestones_path: Arc::new(data_dir.join("analytics_usage_milestones")),
            milestone_state: Arc::new(Mutex::new(MilestoneState::default())),
            first_dictation_path: Arc::new(data_dir.join("analytics_first_dictation")),
            first_dictation: Arc::new(Mutex::new(Default::default())),
            setup_step: Arc::new(Mutex::new(None)),
            sent_failures: Arc::new(Mutex::new(HashSet::new())),
            sent_once: Arc::new(Mutex::new(HashSet::new())),
            dictation_runs: Arc::new(Mutex::new(HashMap::new())),
            transport,
        };
        analytics.set_state(state);
        log::info!(
            "posthog: initialized state={state:?} transport_configured={} identity_mode=pseudonymous_install",
            analytics.transport.configured()
        );
        analytics
    }

    pub fn capture_sanitized_exception(&self, report: ErrorReport) {
        let properties = exception_properties(report);
        let key = format!(
            "exception:{}",
            json!([
                properties["$exception_fingerprint"],
                properties["error_stage"],
                properties["error_severity"],
                properties["handled"],
                properties["recovered"],
                properties["recovery_method"],
            ])
        );
        if self.first_in_session(&key) {
            self.dispatch("$exception", properties);
        }
    }

    /// Reports a handled failure outside a dictation run.
    pub fn capture_failure(
        &self,
        domain: ErrorDomain,
        code: &'static str,
        category: FailureCategory,
        callsite: &'static str,
    ) {
        self.capture_sanitized_exception(ErrorReport {
            domain,
            code,
            category: Some(category.as_str()),
            stage: None,
            severity: if category.is_environmental() { ErrorSeverity::Warning } else { ErrorSeverity::Error },
            handled: true,
            recovered: false,
            recovery_method: None,
            run_id: None,
            callsite,
            location: None,
        });
    }

    /// Reports why sync does not work, by a fixed code and nothing else. A device that is only
    /// away is no failure.
    pub fn sync_problem(&self, reason: crate::sync::failure::Reason, callsite: &'static str) {
        use crate::sync::failure::Reason;
        if !reason.is_failure() { return; }
        let ours = matches!(reason, Reason::Other | Reason::KeyChanged | Reason::KeyMissing | Reason::KeyUnreadable);
        self.capture_sanitized_exception(ErrorReport {
            domain: ErrorDomain::Sync,
            code: "sync_transport_failed",
            category: Some(reason.as_str()),
            stage: None,
            severity: if ours { ErrorSeverity::Error } else { ErrorSeverity::Warning },
            handled: true,
            recovered: false,
            recovery_method: None,
            run_id: None,
            callsite,
            location: None,
        });
    }

    /// `class` is a JavaScript error class name; anything off the allowlist becomes `other`.
    pub fn capture_frontend_exception(&self, code: &'static str, handled: bool, class: &str, location: CrashLocation) {
        self.capture_sanitized_exception(ErrorReport {
            domain: ErrorDomain::Frontend,
            code,
            category: Some(normalize_error_class(class)),
            stage: None,
            severity: if handled {
                ErrorSeverity::Error
            } else {
                ErrorSeverity::Fatal
            },
            handled,
            recovered: false,
            recovery_method: None,
            run_id: None,
            callsite: if handled {
                "frontend_boundary"
            } else {
                "frontend_window"
            },
            location: Some(location),
        });
    }

    /// Reports a Rust panic. The payload never reaches this function.
    fn capture_panic(&self, location: CrashLocation) {
        self.capture_sanitized_exception(ErrorReport {
            domain: ErrorDomain::Backend,
            code: "backend_panic",
            category: None,
            stage: None,
            severity: ErrorSeverity::Fatal,
            handled: false,
            recovered: false,
            recovery_method: None,
            run_id: None,
            callsite: "panic_hook",
            location: Some(location),
        });
    }

    pub fn install_panic_hook(&self) {
        let _ = PANIC_ANALYTICS.set(self.clone());
        if PANIC_HOOK_INSTALLED.set(()).is_err() {
            return;
        }
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // The session log keeps where the panic happened, so triage can find
            // it without a terminal. The payload is left out: it can carry user text.
            crate::system::logger::record_panic_line(&panic_log_line(
                std::thread::current().name(),
                info.location(),
            ));
            if let Some(analytics) = PANIC_ANALYTICS.get() {
                analytics.capture_panic(CrashLocation::from_panic(info.location()));
                // Release builds abort on panic, so the report has to be on disk
                // before the hook returns.
                if analytics.enabled() {
                    analytics.transport.save();
                }
            }
            previous(info);
        }));
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    /// Applies a new state and returns whether it changed.
    pub fn set_state(&self, state: impl Into<AnalyticsState>) -> bool {
        let next = state.into();
        let Ok(mut current) = self.state.lock() else { return false };
        let has_identity = self.install_id.lock().is_ok_and(|id| id.is_some());
        if *current == next && (next != AnalyticsState::Enabled || has_identity) {
            return false;
        }
        *current = next;
        self.enabled.store(false, Ordering::Release);
        self.transport.stop();
        if next == AnalyticsState::OptedOut {
            self.transport.clear();
            for path in [
                &self.install_id_path,
                &self.first_seen_version_path,
                &self.last_version_path,
                &self.milestones_path,
                &self.first_dictation_path,
            ] {
                let _ = std::fs::remove_file(&***path);
            }
        }
        let mut identity = None;
        let mut first_seen = None;
        let mut milestones = MilestoneState::default();
        if next == AnalyticsState::Enabled {
            let existing = read_install_id(&self.install_id_path);
            self.identity_is_new.store(existing.is_none(), Ordering::Release);
            identity = existing.or_else(|| read_or_create_install_id(&self.install_id_path));
            first_seen = read_or_create_first_seen_version(&self.first_seen_version_path);
            milestones = read_milestone_state(&self.milestones_path);
        }
        if let Ok(mut install_id) = self.install_id.lock() {
            *install_id = identity;
        }
        if let Ok(mut version) = self.first_seen_version.lock() {
            *version = first_seen;
        }
        if let Ok(mut state) = self.milestone_state.lock() {
            *state = milestones;
        }
        self.load_first_dictation(next == AnalyticsState::Enabled);
        if let Ok(mut session_id) = self.session_id.lock() {
            *session_id = Uuid::new_v4().to_string();
        }
        if let Ok(mut session) = self.event_session.lock() {
            *session = EventSession::new(SystemTime::now());
        }
        if let Ok(mut failures) = self.sent_failures.lock() {
            failures.clear();
        }
        if let Ok(mut once) = self.sent_once.lock() {
            once.clear();
        }
        // A run that began before this change is never reported in part.
        if let Ok(mut runs) = self.dictation_runs.lock() {
            runs.clear();
        }
        if next == AnalyticsState::Enabled {
            self.enabled.store(true, Ordering::Release);
            self.transport.resume();
        }
        true
    }

    /// Closes open runs and gives unsent events a short chance to leave.
    pub fn finish_on_exit(&self) {
        let open: Vec<String> = self
            .dictation_runs
            .lock()
            .map(|runs| runs.keys().cloned().collect())
            .unwrap_or_default();
        for run_id in open {
            self.delivery_outcome(&run_id, "interrupted");
        }
        self.transport.flush(EXIT_FLUSH_LIMIT);
    }

    pub fn new_run_id(&self) -> String {
        Uuid::new_v4().to_string()
    }

    pub fn app_launched(&self, settings: &crate::data::store::SettingsSnapshot, context_group_count: i64) {
        let setup_complete = settings
            .get(crate::data::store::SETUP_COMPLETE)
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let first_launch = !setup_complete && self.identity_is_new.load(Ordering::Acquire);
        self.capture_once(
            "app_launched",
            "app_launched",
            json!({ "first_launch": first_launch }),
        );
        self.track_first_dictation(first_launch, setup_complete);
        self.report_version_change();
        self.settings_snapshot(settings, context_group_count, "app_launched");
        if !setup_complete {
            self.setup_event("setup_started", None, None);
        }
    }

    fn report_version_change(&self) {
        if !self.enabled() {
            return;
        }
        let current = env!("CARGO_PKG_VERSION");
        let previous = std::fs::read_to_string(&*self.last_version_path).unwrap_or_default();
        let previous = previous.trim();
        if previous == current {
            return;
        }
        if is_official_version(previous) {
            self.updater_event("first_launch_after_update", Some(previous), Some(current));
        }
        let _ = std::fs::write(&*self.last_version_path, current);
    }

    pub fn setup_event(&self, event: &'static str, step: Option<&'static str>, result: Option<&'static str>) {
        let mut properties = json!({});
        if let Some(step) = step {
            properties["setup_step"] = json!(step);
        }
        if let Some(result) = result {
            properties["step_result"] = json!(result);
        }
        match event {
            "setup_step_viewed" => {
                if let Ok(mut current) = self.setup_step.lock() {
                    *current = step;
                }
            }
            "setup_completed" => self.track_first_dictation(false, true),
            _ => {}
        }
        if matches!(event, "setup_started" | "setup_completed") {
            self.capture_once(event, event, properties);
        } else {
            self.capture(event, properties);
        }
    }

    pub fn setup_step_duration(&self, step: &'static str, duration_ms: u64) {
        self.capture(
            "setup_step_duration",
            json!({
                "setup_step": step,
                "duration_bucket": duration_bucket(duration_ms),
            }),
        );
    }

    pub fn setup_provider_selected(&self, provider: &str) {
        self.capture(
            "setup_provider_selected",
            json!({ "provider": normalize_provider(provider) }),
        );
    }

    /// `result` is a category from the key check, never the provider's message.
    pub fn api_key_checked(&self, provider: &str, result: &'static str, during_setup: bool) {
        self.capture(
            "api_key_checked",
            json!({
                "provider": normalize_provider(provider),
                "key_result": result,
                "during_setup": during_setup,
            }),
        );
    }

    pub fn settings_snapshot(
        &self,
        settings: &crate::data::store::SettingsSnapshot,
        context_group_count: i64,
        reason: &'static str,
    ) {
        let context_group_count = context_group_count.clamp(0, 200);
        let mut properties = setting_facts(settings);
        properties.insert("snapshot_reason".into(), json!(reason));
        properties.insert("context_group_count".into(), json!(context_group_count));
        properties.insert(
            "feature_breadth".into(),
            json!(crate::data::store::analytics_feature_breadth(settings, context_group_count)),
        );
        self.capture_once(
            "settings_snapshot",
            &format!("settings_snapshot:{reason}"),
            Value::Object(properties),
        );
    }

    /// Reports every tracked setting whose effective value differs.
    pub fn settings_changed(
        &self,
        before: &crate::data::store::SettingsSnapshot,
        after: &crate::data::store::SettingsSnapshot,
    ) {
        let before = setting_facts(before);
        for (setting, value) in setting_facts(after) {
            if before.get(&setting) != Some(&value) {
                self.capture("setting_changed", json!({ "setting": setting, "value": value }));
            }
        }
    }

    fn capture_once(&self, event: &'static str, key: &str, properties: Value) {
        if self.first_in_session(key) {
            self.capture(event, properties);
        }
    }

    fn first_in_session(&self, key: &str) -> bool {
        self.sent_once
            .lock()
            .map(|mut seen| seen.insert(key.to_owned()))
            .unwrap_or(false)
    }

    pub fn dictation_started(&self, run_id: &str, handsfree: bool, noise_reduction: bool) {
        let after_setup = self.awaits_first_dictation();
        if let Ok(mut runs) = self.dictation_runs.lock() {
            runs.insert(run_id.to_owned(), DictationRunState::new(handsfree, after_setup));
        }
        self.capture(
            "dictation_started",
            json!({ "run_id": run_id, "handsfree": handsfree, "noise_reduction": noise_reduction }),
        );
    }

    /// Another app's dictation is neither the user's first one nor a milestone.
    pub fn started_by_app(&self, run_id: &str) {
        self.update_run(run_id, |run| {
            run.for_app = true;
            run.after_setup = false;
        });
    }

    /// Records that a held recording was switched to hands-free.
    pub fn handsfree_started(&self, run_id: &str) {
        if self.update_run(run_id, |run| run.handsfree = true).is_some() {
            self.feature_used(run_id, "hands_free");
        }
    }

    pub fn recording_finished(&self, run_id: &str, duration_ms: u64) {
        self.update_run(run_id, |run| {
            run.recording_duration_ms = Some(duration_ms.min(900_000));
            run.processing_started_at = Some(Instant::now());
        });
        self.capture(
            "recording_finished",
            json!({ "run_id": run_id, "recording_duration_bucket": duration_bucket(duration_ms) }),
        );
    }

    /// Keeps the word count for runs that fail or are cancelled after transcription.
    pub fn words_recognized(&self, run_id: &str, words: i64) {
        self.update_run(run_id, |run| run.word_count = Some(words.clamp(0, 10_000)));
    }

    pub fn dictation_cancelled(&self, run_id: &str, resumable: bool) {
        if !self.run_is_open(run_id) {
            return;
        }
        self.capture(
            "dictation_cancelled",
            json!({ "run_id": run_id, "resumable": resumable }),
        );
        self.delivery_outcome(run_id, "cancelled_user");
    }

    pub fn feature_used(&self, run_id: &str, feature: &'static str) {
        let feature = normalize_feature(feature);
        self.capture_once(
            "feature_used",
            &format!("feature_used:{feature}"),
            json!({ "run_id": run_id, "feature": feature }),
        );
    }

    /// `attempt` is the attempt that is starting, so the first retry is 2.
    pub fn retry_attempted(&self, run_id: &str, attempt: u8, reason: &'static str) {
        self.update_run(run_id, |run| {
            run.retry_count = run.retry_count.saturating_add(1);
        });
        self.capture(
            "retry_attempted",
            json!({
                "run_id": run_id,
                "attempt_bucket": count_bucket(attempt),
                "retry_reason": normalize_failure_reason(reason),
            }),
        );
        self.feature_used(run_id, "retry");
    }

    /// Remembers why a provider gave no result, for the fallback or failure event.
    pub fn provider_failed(
        &self,
        run_id: &str,
        stage: Stage,
        provider: &str,
        model: &str,
        category: FailureCategory,
        attempted: bool,
    ) {
        let (provider, model) = model_label(provider, model);
        self.update_run(run_id, |run| {
            if run.provider_failures.len() < MAX_PROVIDER_FAILURES {
                run.provider_failures.push(ProviderFailure {
                    stage: stage.as_str(),
                    provider,
                    model,
                    category,
                    attempted,
                });
            }
        });
    }

    /// The category that ended a stage, or `None` if no provider reported an error.
    pub fn stage_failure(&self, run_id: &str, stage: Stage) -> Option<FailureCategory> {
        self.update_run(run_id, |run| run.final_failure(stage.as_str()).map(|failure| failure.category))
            .flatten()
    }

    pub fn fallback_used(&self, run_id: &str, fallback: &'static str) {
        let fallback = normalize_fallback(fallback);
        let replaced = self
            .update_run(run_id, |run| {
                match fallback {
                    "transcription" => run.transcription_fallback = true,
                    "cleanup" => run.cleanup_fallback = true,
                    "clipboard" => run.clipboard_fallback = true,
                    _ => {}
                }
                run.first_failure(fallback)
            })
            .flatten();
        let mut properties = json!({ "run_id": run_id, "fallback": fallback });
        if let Some(failure) = replaced {
            properties["failed_provider"] = json!(failure.provider);
            properties["failed_model"] = json!(failure.model);
            properties["fallback_reason"] = json!(failure.category.as_str());
        }
        self.capture("fallback_used", properties);
        match fallback {
            "transcription" => self.feature_used(run_id, "transcription_fallback"),
            "cleanup" => self.feature_used(run_id, "cleanup_fallback"),
            "clipboard" => self.feature_used(run_id, "clipboard_fallback"),
            _ => {}
        }
    }

    /// Cleanup was wanted but gave nothing usable, so the raw transcript is used.
    pub fn cleanup_unavailable(&self, run_id: &str) {
        let category = self
            .stage_failure(run_id, Stage::Cleanup)
            .unwrap_or(FailureCategory::EmptyResponse);
        self.update_run(run_id, |run| run.cleanup_unavailable = Some(category.as_str()));
        self.capture_sanitized_exception(ErrorReport {
            domain: ErrorDomain::Cleanup,
            code: "cleanup_failed",
            category: Some(category.as_str()),
            stage: Some(Stage::Cleanup),
            severity: ErrorSeverity::Warning,
            handled: true,
            recovered: true,
            recovery_method: Some("fallback"),
            run_id: Some(run_id.to_owned()),
            callsite: "pipeline_cleanup",
            location: None,
        });
    }

    pub fn permission_event(&self, permission_type: &'static str, status: &'static str) {
        self.capture(
            "permission_event",
            json!({
                "permission_type": normalize_permission(permission_type),
                "permission_status": normalize_permission_status(status),
            }),
        );
    }

    pub fn input_health(&self, outcome: &'static str) {
        let outcome = normalize_input_outcome(outcome);
        let properties = json!({ "input_outcome": outcome });
        if matches!(outcome, "capture_initialized" | "vad_passed") {
            self.capture_once(
                "input_health",
                &format!("input_health:{outcome}"),
                properties,
            );
        } else {
            self.capture("input_health", properties);
        }
    }

    /// Automatic syncs repeat all day, so each automatic result is sent once per launch.
    pub fn sync_event(&self, event: &'static str, status: &'static str, trigger: &'static str) {
        let properties = json!({
            "sync_status": normalize_sync_status(status),
            "sync_trigger": normalize_sync_trigger(trigger),
        });
        if trigger == "automatic" {
            self.capture_once(event, &format!("{event}:{status}:automatic"), properties);
        } else {
            self.capture(event, properties);
        }
    }

    pub fn updater_event(
        &self,
        event: &'static str,
        from_version: Option<&str>,
        to_version: Option<&str>,
    ) {
        let mut properties = json!({});
        if let Value::Object(map) = &mut properties {
            if let Some(from) = from_version.filter(|v| is_official_version(v)) {
                map.insert("from_version".into(), json!(from));
            }
            if let Some(to) = to_version.filter(|v| is_official_version(v)) {
                map.insert("to_version".into(), json!(to));
            }
        }
        if matches!(event, "update_available" | "first_launch_after_update") {
            self.capture_once(event, &format!("{event}:{}", to_version.unwrap_or_default()), properties);
        } else {
            self.capture(event, properties);
        }
    }

    pub fn pipeline_stage_started(&self, run_id: &str, stage: Stage) {
        self.capture(
            "pipeline_stage_started",
            json!({ "run_id": run_id, "pipeline_stage": stage.as_str() }),
        );
    }

    /// Ends a stage. Duration is only sent for work that really ran.
    pub fn pipeline_stage_finished(
        &self,
        run_id: &str,
        stage: Stage,
        result: StageResult,
        duration_ms: u128,
        provider_model: Option<&str>,
    ) {
        let primary = provider_model.and_then(parse_safe_provider_model);
        let secondary = provider_model.and_then(parse_secondary_provider_model);
        if let Some(label) = primary {
            self.update_run(run_id, |run| match stage {
                Stage::Transcription | Stage::DualTranscription => {
                    run.transcription = Some(label);
                    run.secondary_transcription = secondary;
                }
                Stage::Cleanup => run.cleanup = Some(label),
                _ => {}
            });
        }
        let mut properties = json!({
            "run_id": run_id,
            "pipeline_stage": stage.as_str(),
            "stage_result": result.as_str(),
        });
        if matches!(result, StageResult::Completed | StageResult::Failed) {
            let duration_ms = duration_ms.min(300_000) as u64;
            properties["duration_bucket"] = json!(duration_bucket(duration_ms));
            properties["duration_ms"] = json!(duration_ms);
        }
        add_model_properties(&mut properties, "provider", "model", primary);
        add_model_properties(&mut properties, "secondary_provider", "secondary_model", secondary);
        self.capture("pipeline_stage_completed", properties);
        match (stage, primary) {
            (Stage::Transcription | Stage::DualTranscription, Some(("local", _))) => {
                self.feature_used(run_id, "local_transcription");
            }
            (Stage::Cleanup, Some(("local" | "apple-intelligence", _))) => {
                self.feature_used(run_id, "local_cleanup");
            }
            _ => {}
        }
    }

    /// Ends a run that had nothing to insert, such as a short, quiet, or silent
    /// recording. This is a normal result, so it is never a failure event.
    pub fn recording_discarded(&self, run_id: &str, category: FailureCategory) {
        if self.update_run(run_id, |run| run.last_failure = category.as_str()).is_none() {
            return;
        }
        match category {
            FailureCategory::AudioEmpty => self.input_health("zero_audio_detected"),
            FailureCategory::AudioTooShort => self.input_health("too_short"),
            FailureCategory::AudioTooQuiet => self.input_health("too_quiet"),
            FailureCategory::VadRejected => self.input_health("vad_rejected"),
            _ => {}
        }
        self.delivery_outcome(run_id, "rejected_expected");
    }

    /// Reports why a run failed, as a product event and to error tracking.
    pub fn pipeline_failed(&self, run_id: &str, stage: Stage, category: FailureCategory) {
        let failure = self
            .update_run(run_id, |run| {
                run.last_failure = category.as_str();
                run.failure_stage = Some(stage.as_str());
                run.final_failure(stage.as_str())
            })
            .flatten();
        let key = format!("{run_id}:{}:{}", stage.as_str(), category.as_str());
        let fresh = self
            .sent_failures
            .lock()
            .map(|mut seen| seen.insert(key))
            .unwrap_or(true);
        if !fresh {
            return;
        }
        let mut properties = json!({
            "run_id": run_id,
            "stage": stage.as_str(),
            "category": category.as_str(),
        });
        add_model_properties(
            &mut properties,
            "provider",
            "model",
            failure.map(|failure| (failure.provider, failure.model)),
        );
        self.capture("pipeline_failed", properties);
        let (domain, code, callsite) = match category {
            FailureCategory::LocalModelFailure => Stage::LocalModel.error_source(),
            FailureCategory::StorageFailed => {
                (ErrorDomain::Database, "database_operation_failed", "pipeline_finalize")
            }
            _ => stage.error_source(),
        };
        self.capture_sanitized_exception(ErrorReport {
            domain,
            code,
            category: Some(category.as_str()),
            stage: Some(stage),
            severity: if category.is_environmental() { ErrorSeverity::Warning } else { ErrorSeverity::Error },
            handled: true,
            recovered: false,
            recovery_method: None,
            run_id: Some(run_id.to_owned()),
            callsite,
            location: None,
        });
    }

    pub fn insertion_attempted(&self, run_id: &str) {
        self.capture("insertion_attempted", json!({ "run_id": run_id }));
    }

    /// Sends the one final outcome of a known run. Later calls do nothing.
    pub fn delivery_outcome(&self, run_id: &str, outcome: &'static str) {
        let Some(run) = self
            .dictation_runs
            .lock()
            .ok()
            .and_then(|mut runs| runs.remove(run_id))
        else {
            return;
        };
        let outcome = resolved_outcome(&run, outcome);
        let reason = match (outcome, run.cleanup_unavailable) {
            ("success_cleanup_unavailable", Some(reason)) => reason,
            _ => outcome_reason(outcome, run.last_failure),
        };
        let mut properties = json!({
            "run_id": run_id,
            "outcome": outcome,
            "status": outcome_status(outcome),
            "reason": reason,
            "handsfree": run.handsfree,
            "total_duration_ms": run.started_at.elapsed().as_millis().min(900_000) as u64,
            "context_result": run.context_result,
            "retry_attempt_bucket": count_bucket(run.retry_count),
            "transcription_fallback_used": run.transcription_fallback,
            "cleanup_fallback_used": run.cleanup_fallback,
            "clipboard_fallback_used": run.clipboard_fallback,
            "cleanup_unavailable": run.cleanup_unavailable.is_some(),
            "recovered": outcome.starts_with("success_after_"),
        });
        if let Some(started) = run.processing_started_at {
            properties["processing_duration_ms"] = json!(started.elapsed().as_millis().min(900_000) as u64);
        }
        if let Some(duration) = run.recording_duration_ms {
            properties["recording_duration_ms"] = json!(duration);
            properties["recording_duration_bucket"] = json!(duration_bucket(duration));
        }
        if let Some(words) = run.word_count {
            properties["word_count"] = json!(words);
        }
        if let Some(stage) = run.failure_stage {
            properties["failure_stage"] = json!(stage);
        }
        for (provider, model, label) in [
            ("transcription_provider", "transcription_model", run.transcription),
            ("secondary_transcription_provider", "secondary_transcription_model", run.secondary_transcription),
            ("cleanup_provider", "cleanup_model", run.cleanup),
        ] {
            add_model_properties(&mut properties, provider, model, label);
        }
        if run.after_setup {
            self.report_first_dictation(&properties);
        }
        self.capture("dictation_outcome", properties);
    }

    /// Whether a run has started and not yet been given its final outcome.
    pub(crate) fn run_is_open(&self, run_id: &str) -> bool {
        self.dictation_runs.lock().is_ok_and(|runs| runs.contains_key(run_id))
    }

    fn update_run<T>(&self, run_id: &str, update: impl FnOnce(&mut DictationRunState) -> T) -> Option<T> {
        let mut runs = self.dictation_runs.lock().ok()?;
        runs.get_mut(run_id).map(update)
    }

    pub fn context_outcome(&self, run_id: &str, matched: bool, source: &'static str) {
        self.update_run(run_id, |run| {
            run.context_result = if source == "manual" {
                "manual"
            } else if matched {
                "matched"
            } else {
                "no_match"
            };
        });
        self.capture(
            "context_match",
            json!({
                "run_id": run_id,
                "match_result": if matched { "matched" } else { "no_match" },
                "match_source": normalize_match_source(source),
            }),
        );
        if matched {
            self.feature_used(run_id, "context_match");
        }
    }

    pub fn dictation_inserted(&self, run_id: &str, method: &'static str, word_count: i64) {
        self.words_recognized(run_id, word_count);
        self.capture(
            "dictation_inserted",
            json!({
                "run_id": run_id,
                "delivery_method": method,
                "word_count": word_count.clamp(0, 10_000),
            }),
        );
        if self.update_run(run_id, |run| run.for_app) != Some(true) {
            self.record_success_milestones();
        }
    }

    fn record_success_milestones(&self) {
        if !self.enabled() {
            return;
        }
        let Ok(mut state) = self.milestone_state.lock() else {
            return;
        };
        state.successful_dictations = state.successful_dictations.saturating_add(1).min(100_000);
        let reached: Vec<&'static str> = MILESTONES
            .into_iter()
            .filter(|(threshold, name)| {
                state.successful_dictations >= *threshold && !state.reached.contains(*name)
            })
            .map(|(_, name)| name)
            .collect();
        for milestone in &reached {
            state.reached.insert((*milestone).to_owned());
        }
        persist_milestone_state(&self.milestones_path, &state);
        drop(state);
        for milestone in reached {
            self.capture("usage_milestone_reached", json!({ "milestone": milestone }));
        }
    }

    fn capture(&self, event: &'static str, properties: Value) {
        let safe = safe_properties(event, properties);
        self.dispatch(event, safe);
    }

    #[cfg(test)]
    pub(crate) fn captured_events(&self) -> Vec<(&'static str, Value)> {
        self.captured_events.lock().unwrap().clone()
    }

    fn dispatch(&self, event: &'static str, properties: Value) {
        #[cfg(test)]
        self.captured_events
            .lock()
            .unwrap()
            .push((event, properties.clone()));
        if !self.enabled() || !self.transport.configured() {
            return;
        }
        let Some(distinct_id) = self.install_id.lock().ok().and_then(|id| id.clone()) else {
            return;
        };
        let session_id = self
            .session_id
            .lock()
            .map(|id| id.clone())
            .unwrap_or_default();
        let first_seen_version = self
            .first_seen_version
            .lock()
            .ok()
            .and_then(|version| version.clone());
        let mut safe = match properties {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        if let Ok(mut session) = self.event_session.lock() {
            safe.insert("$session_id".into(), json!(session.id_at(SystemTime::now())));
        }
        let body = event_body(
            event,
            &distinct_id,
            add_common_properties(safe, &session_id, first_seen_version.as_deref()),
        );
        log::debug!("analytics: event queued name={event} schema={SCHEMA_VERSION}");
        self.transport.enqueue(body);
    }
}

/// The settings that analytics tracks, with the values the app really uses.
fn setting_facts(settings: &crate::data::store::SettingsSnapshot) -> serde_json::Map<String, Value> {
    use crate::data::store;
    let pipeline = store::load_pipeline_config(settings);
    let audio = store::load_audio_config(settings);
    let provider = |model: &str| {
        store::parse_model_id(model).map_or("unknown", |(provider, _)| normalize_provider(&provider))
    };
    let retention = settings
        .get(store::HISTORY_RETENTION)
        .and_then(|value| value.as_str().map(normalize_category))
        .unwrap_or("30_days");
    let facts = json!({
        "cleanup_enabled": pipeline.cleanup_enabled,
        "voice_commands_enabled": pipeline.voice_commands_enabled,
        "dual_transcription_enabled": pipeline.dual_transcription_enabled,
        "noise_reduction": audio.noise_reduction,
        "auto_learn_enabled": pipeline.auto_learn_enabled,
        "contextual_formatting": pipeline.contextual_formatting_enabled,
        "pause_media": audio.pause_media_during_dictation,
        "transcription_provider": provider(&pipeline.transcription_default_model),
        "cleanup_provider": provider(&pipeline.cleanup_default_model),
        "cleanup_intensity": normalize_category(&pipeline.cleanup_intensity),
        "history_retention": retention,
        "local_model_memory_policy": normalize_category(&pipeline.local_model_memory_policy),
        "mic_mute_button_dictation": settings
            .get(store::MIC_MUTE_BUTTON_DICTATION)
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
    });
    match facts {
        Value::Object(facts) => facts,
        _ => serde_json::Map::new(),
    }
}

fn resolved_outcome(run: &DictationRunState, requested: &str) -> &'static str {
    let requested = normalize_outcome(requested);
    if requested != "success_clean" {
        requested
    } else if run.clipboard_fallback {
        "success_after_clipboard_fallback"
    } else if run.cleanup_unavailable.is_some() {
        "success_cleanup_unavailable"
    } else if run.cleanup_fallback {
        "success_after_cleanup_fallback"
    } else if run.transcription_fallback {
        "success_after_transcription_fallback"
    } else if run.retry_count > 0 {
        "success_after_retry"
    } else {
        requested
    }
}

fn add_common_properties(
    mut safe: serde_json::Map<String, Value>,
    session_id: &str,
    first_seen_version: Option<&str>,
) -> Value {
    safe.insert("analytics_schema_version".into(), json!(SCHEMA_VERSION));
    safe.insert(
        "identity_schema_version".into(),
        json!(IDENTITY_SCHEMA_VERSION),
    );
    safe.insert("platform".into(), json!(std::env::consts::OS));
    safe.insert("os_version".into(), json!(environment::os_version()));
    safe.insert("arch".into(), json!(std::env::consts::ARCH));
    safe.insert("app_version".into(), json!(env!("CARGO_PKG_VERSION")));
    safe.insert(
        "build_channel".into(),
        json!(if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }),
    );
    safe.insert("release_channel".into(), json!(environment::release_channel()));
    safe.insert("analytics_session_id".into(), json!(session_id));
    if let Some(version) = first_seen_version.filter(|version| is_official_version(version)) {
        safe.insert("first_seen_version".into(), json!(version));
    }
    safe.insert("$ip".into(), json!("0.0.0.0"));
    safe.insert("$geoip_disable".into(), json!(true));
    safe.insert("$process_person_profile".into(), json!(false));
    Value::Object(safe)
}

fn exception_properties(report: ErrorReport) -> Value {
    let domain = report.domain.as_str();
    let code = normalize_error_code(report.code);
    let callsite = normalize_error_callsite(report.callsite);
    let category = report.category.map(normalize_error_category);
    // Codes such as `cleanup_failed` already name their domain.
    let name = if code.starts_with(domain) { code.to_owned() } else { format!("{domain}_{code}") };
    let (mut fingerprint, mut summary) = match category {
        Some(category) => (
            format!("verenu:{domain}:{code}:{callsite}:{category}"),
            format!("{name}: {category}"),
        ),
        None => (format!("verenu:{domain}:{code}:{callsite}"), name.clone()),
    };
    let location = report.location.as_ref().map(CrashLocation::parts);
    // Crashes in different places are different issues.
    if let Some((file, line)) = location {
        fingerprint = format!("{fingerprint}:{file}:{line}");
        summary = if line > 0 { format!("{summary} ({file}:{line})") } else { format!("{summary} ({file})") };
    }
    let stage = report.stage.map(Stage::as_str).unwrap_or("unknown");
    let mut properties = json!({
        "$exception_fingerprint": fingerprint,
        "$issue_name": summary,
        "$issue_description": format!("Verenu {domain} error: {summary}"),
        "$exception_level": report.severity.as_str(),
        "$exception_list": [{
            "type": format!("Verenu.{name}"),
            "value": summary,
            "mechanism": { "handled": report.handled, "synthetic": false },
            "stacktrace": {
                "type": "raw",
                "frames": [{
                    "platform": "custom",
                    "lang": if domain == "frontend" { "javascript" } else { "rust" },
                    "filename": location.map_or("verenu", |(file, _)| file),
                    "function": callsite,
                    "lineno": location.map_or(0, |(_, line)| line),
                    "in_app": true
                }]
            }
        }],
        "error_domain": domain,
        "error_code": code,
        "error_category": category.unwrap_or("none"),
        "error_stage": stage,
        "error_severity": report.severity.as_str(),
        "handled": report.handled,
        "recovered": report.recovered,
        "recovery_method": report.recovery_method.map(normalize_recovery_method).unwrap_or("none"),
        "run_id": safe_run_id(report.run_id),
        "error_callsite": callsite,
    });
    if let Some((file, line)) = location {
        properties["error_file"] = json!(file);
        properties["error_line"] = json!(line);
    }
    properties
}

fn safe_properties(event: &str, properties: Value) -> Value {
    let allowed: &[&str] = match event {
        "app_launched" => &["first_launch"],
        "setup_started" | "setup_completed" => &[],
        "setup_step_viewed" => &["setup_step"],
        "setup_step_completed" => &["setup_step", "step_result"],
        "setup_provider_selected" => &["provider"],
        "api_key_checked" => &["provider", "key_result", "during_setup"],
        "setup_step_duration" => &["setup_step", "duration_bucket"],
        "setup_blocked" => &["setup_step", "block_reason"],
        "setup_closed" => &["setup_step", "close_kind"],
        "model_download_started" => &["download_kind", "during_setup"],
        "model_download_finished" | "model_download_cancelled" => {
            &["download_kind", "during_setup"]
        }
        "model_download_failed" => {
            &["download_kind", "during_setup", "download_failure"]
        }
        "first_dictation" => &["run_id", "status", "reason", "failure_stage", "transcription_provider"],
        "settings_snapshot" => &[
            "snapshot_reason",
            "cleanup_enabled",
            "voice_commands_enabled",
            "dual_transcription_enabled",
            "noise_reduction",
            "auto_learn_enabled",
            "contextual_formatting",
            "pause_media",
            "transcription_provider",
            "cleanup_provider",
            "cleanup_intensity",
            "history_retention",
            "local_model_memory_policy",
            "context_group_count",
            "feature_breadth",
            "mic_mute_button_dictation",
        ],
        "setting_changed" => &["setting", "value"],
        "dictation_started" => &["run_id", "handsfree", "noise_reduction"],
        "recording_finished" => &["run_id", "recording_duration_bucket"],
        "dictation_cancelled" => &["run_id", "resumable"],
        "feature_used" => &["run_id", "feature"],
        "retry_attempted" => &["run_id", "attempt_bucket", "retry_reason"],
        "fallback_used" => &["run_id", "fallback", "failed_provider", "failed_model", "fallback_reason"],
        "permission_event" => &["permission_type", "permission_status"],
        "input_health" => &["input_outcome"],
        "sync_flow" | "sync_started" | "sync_completed" | "sync_failed" => {
            &["sync_status", "sync_trigger"]
        }
        "update_available"
        | "install_requested"
        | "install_failed"
        | "first_launch_after_update" => &["from_version", "to_version"],
        "pipeline_stage_started" => &["run_id", "pipeline_stage"],
        "pipeline_stage_completed" => &[
            "run_id",
            "pipeline_stage",
            "stage_result",
            "duration_bucket",
            "duration_ms",
            "provider",
            "model",
            "secondary_provider",
            "secondary_model",
        ],
        "pipeline_failed" => &["run_id", "stage", "category", "provider", "model"],
        "context_match" => &["run_id", "match_result", "match_source"],
        "insertion_attempted" => &["run_id"],
        "dictation_outcome" => &[
            "run_id",
            "outcome",
            "status",
            "reason",
            "failure_stage",
            "handsfree",
            "total_duration_ms",
            "processing_duration_ms",
            "recording_duration_ms",
            "recording_duration_bucket",
            "word_count",
            "transcription_provider",
            "transcription_model",
            "secondary_transcription_provider",
            "secondary_transcription_model",
            "cleanup_provider",
            "cleanup_model",
            "context_result",
            "retry_attempt_bucket",
            "transcription_fallback_used",
            "cleanup_fallback_used",
            "clipboard_fallback_used",
            "cleanup_unavailable",
            "recovered",
        ],
        "dictation_inserted" => &["run_id", "delivery_method", "word_count"],
        "usage_milestone_reached" => &["milestone"],
        _ => &[],
    };
    let Value::Object(mut map) = properties else {
        return Value::Object(serde_json::Map::new());
    };
    map.retain(|key, _| allowed.contains(&key.as_str()));
    map.retain(|key, value| {
        key != "run_id"
            || value
                .as_str()
                .is_some_and(|run_id| Uuid::parse_str(run_id).is_ok())
    });
    for (key, value) in map.iter_mut() {
        *value = safe_value(key, value);
    }
    Value::Object(map)
}

/// Bounds one property. Text is always replaced by an allowlisted literal.
fn safe_value(key: &str, value: &Value) -> Value {
    let text = value.as_str().unwrap_or_default();
    let label = match key {
        "run_id" => return value.clone(),
        "from_version" | "to_version" if is_official_version(text) => return value.clone(),
        "duration_ms" => return json!(value.as_u64().unwrap_or(0).min(300_000)),
        "total_duration_ms" | "processing_duration_ms" | "recording_duration_ms" => {
            return json!(value.as_u64().unwrap_or(0).min(900_000));
        }
        "word_count" => return json!(value.as_i64().unwrap_or(0).clamp(0, 10_000)),
        "context_group_count" => return json!(value.as_i64().unwrap_or(0).clamp(0, 200)),
        "feature_breadth" => return json!(value.as_i64().unwrap_or(0).clamp(0, 20)),
        "provider" | "failed_provider" | "secondary_provider" | "transcription_provider"
        | "secondary_transcription_provider" | "cleanup_provider" => normalize_provider(text),
        "model" | "failed_model" | "secondary_model" | "transcription_model"
        | "secondary_transcription_model" | "cleanup_model" => normalize_model_label(text),
        "setup_step" => normalize_setup_step(text),
        "step_result" => normalize_step_result(text),
        "key_result" => normalize_key_result(text),
        "block_reason" => normalize_block_reason(text),
        "close_kind" => normalize_close_kind(text),
        "download_kind" => normalize_download_kind(text),
        "download_failure" => normalize_download_failure(text),
        "snapshot_reason" => normalize_snapshot_reason(text),
        "cleanup_intensity" | "history_retention" | "local_model_memory_policy" => normalize_category(text),
        "setting" => normalize_setting(text),
        "value" => match value {
            Value::Bool(value) => return json!(value),
            _ if normalize_provider(text) != "unknown" => normalize_provider(text),
            _ => normalize_category(text),
        },
        "feature" => normalize_feature(text),
        "attempt_bucket" | "retry_attempt_bucket" => normalize_attempt_bucket(text),
        "retry_reason" => normalize_failure_reason(text),
        "fallback" => normalize_fallback(text),
        "permission_type" => normalize_permission(text),
        "permission_status" => normalize_permission_status(text),
        "input_outcome" => normalize_input_outcome(text),
        "sync_status" => normalize_sync_status(text),
        "sync_trigger" => normalize_sync_trigger(text),
        "pipeline_stage" | "stage" | "failure_stage" => normalize_stage(text),
        "stage_result" => normalize_stage_result(text),
        "category" | "fallback_reason" => normalize_failure_category(text),
        "outcome" => normalize_outcome(text),
        "status" => normalize_outcome_status(text),
        "reason" => normalize_outcome_reason(text),
        "context_result" => normalize_context_result(text),
        "match_result" => normalize_match_result(text),
        "match_source" => normalize_match_source(text),
        "delivery_method" => normalize_delivery_method(text),
        "milestone" => normalize_milestone(text),
        "duration_bucket" | "recording_duration_bucket" => normalize_duration_bucket(text),
        // Every other allowed property is a flag.
        _ => return json!(value.as_bool().unwrap_or(false)),
    };
    json!(label)
}

fn read_install_id(path: &std::path::Path) -> Option<String> {
    let contents = std::fs::read_to_string(path).ok()?;
    let id = contents.trim();
    Uuid::parse_str(id).ok().map(|_| id.to_owned())
}

fn read_or_create_install_id(path: &std::path::Path) -> Option<String> {
    if let Some(id) = read_install_id(path) {
        return Some(id);
    }
    // A damaged file would block `create_new` below.
    let _ = std::fs::remove_file(path);
    let id = Uuid::new_v4().to_string();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(id.as_bytes()).ok()?;
            Some(id)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            read_install_id(path)
        }
        Err(_) => None,
    }
}

fn read_or_create_first_seen_version(path: &std::path::Path) -> Option<String> {
    if let Ok(contents) = std::fs::read_to_string(path) {
        let version = contents.trim();
        if is_official_version(version) {
            return Some(version.to_owned());
        }
    }
    let version = env!("CARGO_PKG_VERSION").to_owned();
    persist_first_seen_version(path, &version);
    Some(version)
}

fn persist_first_seen_version(path: &std::path::Path, version: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, version);
}

fn read_milestone_state(path: &std::path::Path) -> MilestoneState {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return MilestoneState::default();
    };
    let mut lines = contents.lines();
    let successful_dictations = lines
        .next()
        .and_then(|line| line.parse::<u32>().ok())
        .unwrap_or(0)
        .min(100_000);
    let reached = lines
        .filter(|line| MILESTONES.iter().any(|(_, name)| name == line))
        .map(str::to_owned)
        .collect();
    MilestoneState {
        successful_dictations,
        reached,
    }
}

fn persist_milestone_state(path: &std::path::Path, state: &MilestoneState) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut contents = state.successful_dictations.to_string();
    for (_, milestone) in MILESTONES {
        if state.reached.contains(milestone) {
            contents.push('\n');
            contents.push_str(milestone);
        }
    }
    let _ = std::fs::write(path, contents);
}

fn add_model_properties(
    properties: &mut Value,
    provider_key: &str,
    model_key: &str,
    label: Option<ModelLabel>,
) {
    if let Some((provider, model)) = label {
        properties[provider_key] = json!(provider);
        properties[model_key] = json!(model);
    }
}

/// Reads `provider/model[/task]` or `primary=provider/model;secondary=provider/model`.
fn parse_safe_provider_model(value: &str) -> Option<ModelLabel> {
    let first = value.split(';').next()?.trim();
    parse_model_entry(first.strip_prefix("primary=").unwrap_or(first))
}

fn parse_secondary_provider_model(value: &str) -> Option<ModelLabel> {
    parse_model_entry(value.split(';').find_map(|part| part.trim().strip_prefix("secondary="))?)
}

fn parse_model_entry(entry: &str) -> Option<ModelLabel> {
    let (provider, model) = entry.trim().split_once('/')?;
    let label = model_label(provider, model);
    (label.0 != "unknown").then_some(label)
}

/// Maps a provider and model to public family names. Custom endpoints and their
/// model names are the user's own, so only `custom` is kept.
fn model_label(provider: &str, model: &str) -> ModelLabel {
    let provider = normalize_provider(provider);
    let model = model.to_ascii_lowercase();
    let label = match provider {
        "apple-intelligence" if model == "system" => "apple_system",
        "apple-intelligence" | "unknown" => "unknown",
        "local" => "local_catalog",
        "custom" => "custom_model",
        _ if model.contains("whisper") => "transcription_whisper",
        _ if model.contains("gpt-oss") => "openai_gpt_oss",
        _ if model.contains("transcribe") && model.contains("gpt") => "openai_transcribe",
        _ if model.contains("gemini") => "google_gemini",
        _ if model.contains("gemma") => "google_gemma",
        _ if model.contains("claude") => "anthropic_claude",
        "groq" if model.contains("qwen") => "groq_qwen",
        _ if model.contains("qwen") => "qwen",
        _ if model.contains("llama") => "meta_llama",
        _ if model.contains("mistral") || model.contains("mixtral") || model.contains("voxtral") => "mistral",
        _ if model.contains("deepseek") => "deepseek",
        _ if model.contains("kimi") => "moonshot_kimi",
        "xai" => "xai_grok",
        _ if model.contains("grok") => "xai_grok",
        "assemblyai" => "assemblyai_universal",
        "openai" => "chat_model",
        _ if model.contains("gpt") => "chat_model",
        _ => "other",
    };
    (provider, label)
}

macro_rules! category_allowlist {
    ($name:ident, $fallback:literal; $($allowed:literal)|+) => {
        fn $name(value: &str) -> &'static str {
            match value {
                $($allowed => $allowed,)+
                _ => $fallback,
            }
        }

        #[cfg(test)]
        mod $name {
            #[test]
            fn accepts_exact_literals_and_rejects_private_values() {
                $(assert_eq!(super::$name($allowed), $allowed);)+
                for rejected in ["", "private endpoint/token", "UNKNOWN", " groq"] {
                    assert_eq!(super::$name(rejected), $fallback);
                }
            }
        }
    };
}

category_allowlist! { normalize_known_provider, "unknown";
    "groq" | "openai" | "google" | "assemblyai" | "openrouter" | "xai" | "local" |
    "apple-intelligence" | "custom"
}

fn normalize_provider(value: &str) -> &'static str {
    if crate::api::custom::is_custom_id(value) {
        "custom"
    } else {
        normalize_known_provider(value)
    }
}

category_allowlist! { normalize_model_label, "unknown";
    "apple_system" | "local_catalog" | "custom_model" | "transcription_whisper" |
    "openai_transcribe" | "openai_gpt_oss" | "chat_model" | "google_gemini" | "google_gemma" |
    "anthropic_claude" | "groq_qwen" | "qwen" | "meta_llama" | "mistral" | "deepseek" |
    "moonshot_kimi" | "xai_grok" | "assemblyai_universal" | "other"
}

fn outcome_status(outcome: &str) -> &'static str {
    match outcome {
        "success_clean"
        | "success_after_retry"
        | "success_after_transcription_fallback"
        | "success_after_cleanup_fallback"
        | "success_after_clipboard_fallback"
        | "success_cleanup_unavailable" => "success",
        "rejected_expected" => "rejected",
        "cancelled_user" => "cancelled",
        "failure_terminal" => "failure",
        "interrupted" => "interrupted",
        _ => "unknown",
    }
}

fn outcome_reason(outcome: &str, last_failure: &str) -> &'static str {
    match outcome {
        "success_clean" => "clean",
        "success_after_retry" => "retry_recovered",
        "success_after_transcription_fallback" => "transcription_fallback_recovered",
        "success_after_cleanup_fallback" => "cleanup_fallback_recovered",
        "success_after_clipboard_fallback" => "clipboard_fallback_recovered",
        "rejected_expected" => normalize_failure_category(last_failure),
        "cancelled_user" => "user_cancelled",
        "failure_terminal" => normalize_failure_category(last_failure),
        "interrupted" => "interrupted",
        _ => "unknown",
    }
}

category_allowlist! { normalize_outcome_status, "unknown";
    "success" | "rejected" | "cancelled" | "failure" | "interrupted"
}

fn normalize_outcome_reason(value: &str) -> &'static str {
    match value {
        "clean" => "clean",
        "retry_recovered" => "retry_recovered",
        "transcription_fallback_recovered" => "transcription_fallback_recovered",
        "cleanup_fallback_recovered" => "cleanup_fallback_recovered",
        "clipboard_fallback_recovered" => "clipboard_fallback_recovered",
        "user_cancelled" => "user_cancelled",
        _ => normalize_failure_category(value),
    }
}

category_allowlist! { normalize_context_result, "unknown";
    "matched" | "no_match" | "manual"
}

fn normalize_category(value: &str) -> &'static str {
    match value {
        "none" => "none",
        "rules" => "rules",
        "light" => "light",
        "medium" => "medium",
        "high" => "high",
        "7 days" | "7_days" => "7_days",
        "30 days" | "30_days" => "30_days",
        "90 days" | "90_days" => "90_days",
        "Forever" | "forever" => "forever",
        "keep_loaded" => "keep_loaded",
        "unload_after_5m" => "unload_after_5m",
        "unload_after_15m" => "unload_after_15m",
        "unload_immediately" => "unload_immediately",
        _ => "unknown",
    }
}

fn duration_bucket(ms: u64) -> &'static str {
    match ms {
        0..=999 => "<1s",
        1000..=4999 => "1-5s",
        5000..=14999 => "5-15s",
        15000..=59999 => "15-60s",
        _ => "60s+",
    }
}

category_allowlist! { normalize_feature, "unknown";
    "dual_transcription" | "cleanup" | "transcription_fallback" | "cleanup_fallback" |
    "local_transcription" | "local_cleanup" | "noise_reduction" | "contextual_formatting" |
    "auto_learn" | "media_pause" | "hands_free" | "context_match" | "retry" | "clipboard_fallback"
}

category_allowlist! { normalize_fallback, "unknown";
    "transcription" | "cleanup" | "clipboard"
}
category_allowlist! { normalize_failure_reason, "unknown";
    "provider_failure" | "timeout" | "network" | "empty_response" | "output_rejected" |
    "user_requested"
}
category_allowlist! { normalize_permission, "unknown";
    "microphone" | "accessibility" | "notifications" | "battery"
}
category_allowlist! { normalize_permission_status, "unknown";
    "missing" | "request_shown" | "granted" | "denied" | "settings_opened" | "recovered" |
    "still_missing" | "abandoned"
}
category_allowlist! { normalize_input_outcome, "unknown";
    "no_input_device" | "microphone_permission_missing" |
    "capture_initialized" | "capture_initialization_failed" | "zero_audio_detected" | "too_quiet" |
    "too_short" | "vad_passed" | "vad_rejected" | "vad_internal_failure" | "capture_stream_failed"
}

category_allowlist! { normalize_stage, "unknown";
    "permission" | "capture" | "vad" | "preprocessing" | "transcription" | "dual_transcription" |
    "cleanup" | "formatting" | "insertion" | "clipboard" | "local_model" | "sync"
}

category_allowlist! { normalize_failure_category, "unknown";
    "permission_missing" | "permission_denied" | "network" | "timeout" | "provider_unavailable" |
    "empty_response" | "audio_empty" | "audio_too_short" | "audio_too_quiet" | "vad_rejected" |
    "model_unavailable" | "local_model_failure" | "insertion_unavailable" | "insertion_failed" |
    "auth_failed" | "rate_limited" | "request_rejected" | "not_configured" | "model_not_downloaded" |
    "audio_too_long" | "no_input_device" | "capture_failed" | "interrupted" | "output_rejected" | "storage_failed" | "cancelled" | "internal"
}

category_allowlist! { normalize_outcome, "unknown";
    "success_clean" | "success_after_retry" | "success_after_transcription_fallback" |
    "success_after_cleanup_fallback" | "success_after_clipboard_fallback" |
    "success_cleanup_unavailable" | "rejected_expected" | "cancelled_user" | "failure_terminal" |
    "interrupted"
}

category_allowlist! { normalize_delivery_method, "unknown";
    "direct_insertion" | "clipboard_fallback" | "event_only"
}

category_allowlist! { normalize_match_result, "unknown";
    "matched" | "no_match"
}

category_allowlist! { normalize_match_source, "unknown";
    "automatic" | "manual"
}

category_allowlist! { normalize_milestone, "unknown";
    "dictations_5" | "dictations_10" | "dictations_25" | "dictations_50" | "dictations_100" |
    "dictations_250" | "dictations_1000"
}

category_allowlist! { normalize_attempt_bucket, "unknown";
    "0" | "1" | "2" | "3" | "4+"
}

category_allowlist! { normalize_setup_step, "unknown";
    "intro" | "analytics" | "provider" | "api_key" | "permissions" | "models" | "writing_style" |
    "language" | "audio_environment" | "audio" | "try_it" | "complete" | "done"
}

category_allowlist! { normalize_duration_bucket, "unknown";
    "<1s" | "1-5s" | "5-15s" | "15-60s" | "60s+"
}

category_allowlist! { normalize_setting, "unknown";
    "cleanup_enabled" | "voice_commands_enabled" | "dual_transcription_enabled" | "noise_reduction" | "auto_learn_enabled" |
    "contextual_formatting" | "pause_media" | "transcription_provider" | "cleanup_provider" |
    "cleanup_intensity" | "history_retention" | "local_model_memory_policy" |
    "mic_mute_button_dictation"
}

category_allowlist! { normalize_step_result, "unknown";
    "completed" | "skipped" | "jumped"
}
category_allowlist! { normalize_key_result, "unknown";
    "valid" | "invalid" | "unverified" | "saved" | "storage_failed"
}
category_allowlist! { normalize_block_reason, "unknown";
    "no_key" | "invalid_key" | "key_not_saved" | "model_not_selected" | "model_not_downloaded" |
    "model_downloading" | "model_download_failed" | "language_not_supported" | "microphone_permission" |
    "accessibility_permission" | "no_microphone" | "microphone_failed" |
    "shortcut_unavailable" | "settings_not_saved"
}
category_allowlist! { normalize_close_kind, "unknown";
    "window_closed" | "app_quit"
}
category_allowlist! { normalize_download_kind, "unknown";
    "speech_model" | "cleanup_model" | "cleanup_engine"
}
category_allowlist! { normalize_download_failure, "unknown";
    "network" | "timeout" | "source_unavailable" | "disk_full" | "integrity_failed" |
    "downloads_off" | "storage_failed" | "internal"
}
category_allowlist! { normalize_snapshot_reason, "unknown";
    "app_launched" | "setup_completed"
}
category_allowlist! { normalize_stage_result, "unknown";
    "completed" | "skipped" | "cached" | "failed"
}
category_allowlist! { normalize_sync_trigger, "unknown";
    "manual" | "automatic"
}
category_allowlist! { normalize_sync_status, "unknown";
    "started" | "completed" | "failed" | "pairing_started" | "pairing_completed" | "pairing_failed"
}

category_allowlist! { normalize_error_code, "unknown_error";
    "frontend_unhandled" | "frontend_handled" | "backend_panic" | "transcription_failed" |
    "cleanup_failed" | "insertion_failed" | "sync_transport_failed" | "update_check_failed" |
    "local_model_failed" | "capture_failed" | "database_operation_failed" | "update_install_failed"
}

category_allowlist! { normalize_error_callsite, "unknown_callsite";
    "frontend_window" | "frontend_boundary" | "panic_hook" | "pipeline_transcription" |
    "pipeline_cleanup" | "pipeline_insertion" | "pipeline_capture" | "pipeline_finalize" |
    "sync_command" | "sync_session" | "sync_start" | "updater" | "local_model" | "database_open"
}

category_allowlist! { normalize_error_class, "other";
    "Error" | "TypeError" | "RangeError" | "ReferenceError" | "SyntaxError" | "URIError" |
    "EvalError" | "AggregateError" | "DOMException" | "string"
}

fn normalize_error_category(value: &str) -> &'static str {
    match normalize_failure_category(value) {
        "unknown" => match normalize_sync_reason(value) {
            "unknown" => normalize_error_class(value),
            reason => reason,
        },
        category => category,
    }
}

// Those of `sync::failure::Reason` that are failures.
category_allowlist! { normalize_sync_reason, "unknown";
    "blocked" | "local_network" | "interrupted" | "not_recognized" | "key_changed" |
    "key_unreadable" | "key_missing" | "update_here" | "update_there" | "update_both" |
    "storage_full" | "other"
}

category_allowlist! { normalize_recovery_method, "unknown";
    "retry" | "fallback" | "clipboard" | "none"
}

fn safe_run_id(run_id: Option<String>) -> Option<String> {
    run_id.filter(|value| Uuid::parse_str(value).is_ok())
}
fn count_bucket(count: u8) -> &'static str {
    match count {
        0 => "0",
        1 => "1",
        2 => "2",
        3 => "3",
        _ => "4+",
    }
}
fn is_official_version(value: &str) -> bool {
    let (core, suffix) = value.split_once('-').unwrap_or((value, ""));
    let valid_suffix = suffix.is_empty()
        || suffix == "beta"
        || suffix.strip_prefix("beta.").is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
        || suffix.strip_prefix("nightly.").is_some_and(|nightly| {
            let (date, sequence) = nightly.split_once('.').unwrap_or((nightly, ""));
            date.len() == 8
                && date.bytes().all(|byte| byte.is_ascii_digit())
                && (sequence.is_empty() && !nightly.ends_with('.')
                    || !sequence.is_empty() && sequence.bytes().all(|byte| byte.is_ascii_digit()))
        });
    let mut parts = core.split('.');
    valid_suffix
        && !value.ends_with('-')
        && parts.clone().count() == 3
        && parts.all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn panic_log_line_names_thread_and_location_without_payload() {
        let location = std::panic::Location::caller();
        let line = super::panic_log_line(Some("pipeline-worker"), Some(location));
        assert!(line.starts_with("thread 'pipeline-worker' panicked at "));
        assert!(line.contains("analytics.rs:"));
        assert_eq!(
            super::panic_log_line(None, None),
            "thread 'unnamed' panicked at unknown location"
        );
    }

    use super::*;

    #[test]
    fn adoption_and_healthy_input_are_once_per_session_but_failures_are_not() {
        let path = std::env::temp_dir().join(format!("verenu-adoption-{}", Uuid::new_v4()));
        let analytics = Analytics::new(false, path.clone());
        for _ in 0..3 {
            let run = analytics.new_run_id();
            analytics.feature_used(&run, "noise_reduction");
            analytics.feature_used(&run, "media_pause");
            analytics.input_health("vad_passed");
            analytics.input_health("capture_stream_failed");
        }
        let events = analytics.captured_events();
        assert_eq!(events.iter().filter(|e| e.0 == "feature_used").count(), 2);
        assert_eq!(
            events
                .iter()
                .filter(|e| e.1["input_outcome"] == "vad_passed")
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| e.1["input_outcome"] == "capture_stream_failed")
                .count(),
            3
        );
        // An opt-out boundary clears the policy along with identity state.
        analytics.set_state(true);
        analytics.set_state(false);
        analytics.feature_used(&analytics.new_run_id(), "noise_reduction");
        assert_eq!(
            analytics
                .captured_events()
                .iter()
                .filter(|e| e.0 == "feature_used")
                .count(),
            3
        );
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn exception_loops_are_deduplicated_without_hiding_escalation_or_recovery() {
        let path = std::env::temp_dir().join(format!("verenu-errors-{}", Uuid::new_v4()));
        let analytics = Analytics::new(false, path.clone());
        for variant in 0..7 {
            for _ in 0..3 {
                let run = analytics.new_run_id();
                analytics.capture_sanitized_exception(ErrorReport {
                    domain: ErrorDomain::Frontend,
                    code: if variant == 6 {
                        "frontend_unhandled"
                    } else {
                        "frontend_handled"
                    },
                    category: None,
                    stage: Some(if variant == 1 {
                        Stage::Cleanup
                    } else {
                        Stage::Transcription
                    }),
                    severity: if variant == 2 {
                        ErrorSeverity::Fatal
                    } else {
                        ErrorSeverity::Error
                    },
                    handled: variant != 3,
                    recovered: variant == 4,
                    recovery_method: if variant == 5 { Some("retry") } else { None },
                    run_id: Some(run),
                    callsite: "frontend_boundary",
                    location: None,
                });
            }
        }
        assert_eq!(analytics.captured_events().len(), 7);
        analytics.set_state(true);
        analytics.set_state(false);
        analytics.capture_frontend_exception("frontend_handled", true, "TypeError", CrashLocation::Unknown);
        analytics.capture_frontend_exception("frontend_handled", true, "TypeError", CrashLocation::Unknown);
        assert_eq!(analytics.captured_events().len(), 8);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn telemetry_volume_workload() {
        let path = std::env::temp_dir().join(format!("verenu-volume-{}", Uuid::new_v4()));
        let analytics = Analytics::new(false, path.clone());
        for _ in 0..100 {
            let run = analytics.new_run_id();
            analytics.dictation_started(&run, false, true);
            analytics.feature_used(&run, "noise_reduction");
            analytics.feature_used(&run, "media_pause");
            analytics.recording_finished(&run, 4_000);
            analytics.pipeline_stage_started(&run, Stage::Transcription);
            analytics.pipeline_stage_finished(
                &run,
                Stage::Transcription,
                StageResult::Completed,
                500,
                Some("groq/whisper-large-v3/transcription"),
            );
            analytics.input_health("vad_passed");
            analytics.context_outcome(&run, true, "automatic");
            analytics.insertion_attempted(&run);
            analytics.dictation_inserted(&run, "direct_insertion", 42);
            analytics.delivery_outcome(&run, "success_clean");
        }
        for _ in 0..100 {
            analytics.capture_frontend_exception("frontend_handled", true, "TypeError", CrashLocation::Unknown);
        }
        let events = analytics.captured_events();
        let products = events
            .iter()
            .filter(|(event, _)| *event != "$exception")
            .count();
        let exceptions = events.len() - products;
        assert_eq!(products, 804);
        assert_eq!(exceptions, 1);
        assert_eq!(
            events
                .iter()
                .filter(|(event, _)| *event == "dictation_outcome")
                .count(),
            100
        );
        assert_eq!(
            events
                .iter()
                .filter(|(event, _)| *event == "dictation_inserted")
                .count(),
            100
        );
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn basic_and_voice_commands_remain_bounded_analytics_values() {
        assert_eq!(normalize_category("rules"), "rules");
        assert_eq!(normalize_category("private dictated text"), "unknown");
        let snapshot = safe_properties(
            "settings_snapshot",
            json!({
                "cleanup_intensity": "rules", "voice_commands_enabled": true, "raw_text": "private"
            }),
        );
        assert_eq!(snapshot["cleanup_intensity"], "rules");
        assert_eq!(snapshot["voice_commands_enabled"], true);
        assert!(snapshot.get("raw_text").is_none());
        let change = safe_properties(
            "setting_changed",
            json!({
                "setting": "voice_commands_enabled", "value": false
            }),
        );
        assert_eq!(change["setting"], "voice_commands_enabled");
        assert_eq!(change["value"], false);
        let untrusted = safe_properties(
            "settings_snapshot",
            json!({
                "voice_commands_enabled": "private dictated text", "cleanup_intensity": "private dictated text"
            }),
        );
        assert_eq!(untrusted["voice_commands_enabled"], false);
        assert_eq!(untrusted["cleanup_intensity"], "unknown");
    }

    #[test]
    fn buckets_are_bounded() {
        assert_eq!(duration_bucket(4_000), "1-5s");
        assert_eq!(duration_bucket(99_999), "60s+");
    }
    #[test]
    fn identity_is_opaque_and_changes_on_toggle() {
        let path = std::env::temp_dir().join(format!("verenu-analytics-test-{}", Uuid::new_v4()));
        let a = Analytics::new(true, path.clone());
        let first = a.install_id.lock().unwrap().clone();
        let first_seen = a.first_seen_version.lock().unwrap().clone();
        a.set_state(true);
        assert_eq!(first, a.install_id.lock().unwrap().clone());
        let reopened = Analytics::new(true, path.clone());
        assert_eq!(first, reopened.install_id.lock().unwrap().clone());
        assert_eq!(
            first_seen,
            reopened.first_seen_version.lock().unwrap().clone()
        );
        assert!(first
            .as_deref()
            .is_some_and(|value| Uuid::parse_str(value).is_ok()));
        assert!(first_seen.as_deref().is_some_and(is_official_version));
        a.set_state(false);
        assert!(!path.join("analytics_install_id").exists());
        assert!(!path.join("analytics_first_seen_version").exists());
        a.set_state(true);
        assert_ne!(first, a.install_id.lock().unwrap().clone());
        assert_eq!(
            a.first_seen_version.lock().unwrap().as_deref(),
            Some(env!("CARGO_PKG_VERSION"))
        );
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn identity_metadata_is_added_without_repeating_install_id() {
        let payload = add_common_properties(serde_json::Map::new(), "session", Some("0.18.1"));
        assert_eq!(payload["identity_schema_version"], IDENTITY_SCHEMA_VERSION);
        assert_eq!(payload["first_seen_version"], "0.18.1");
        assert!(payload.get("analytics_install_id").is_none());
    }

    #[test]
    fn identity_metadata_accepts_release_channels_without_arbitrary_suffixes() {
        for version in [
            "0.20.0",
            "0.18.1-beta",
            "0.21.0-beta.1",
            "0.20.0-nightly.20261005",
            "0.20.0-nightly.20261005.1",
        ] {
            let payload = add_common_properties(serde_json::Map::new(), "session", Some(version));
            assert_eq!(payload["first_seen_version"], version);
        }
        for version in [
            "private text",
            "0.21.0-",
            "0.21.0-beta.",
            "0.21.0-beta.private-text",
            "0.21.0-nightly.20261005-private-text",
            "0.21.0-nightly.2026100",
            "0.21.0-nightly.20261005.",
            "0.21.0-nightly.20261005.private",
        ] {
            let payload = add_common_properties(serde_json::Map::new(), "session", Some(version));
            assert!(payload.get("first_seen_version").is_none());
        }
    }
    #[test]
    fn unknown_values_collapse_to_bounded_categories() {
        assert_eq!(normalize_feature("private_feature"), "unknown");
        assert_eq!(normalize_fallback("custom-endpoint"), "unknown");
        assert_eq!(normalize_permission("camera"), "unknown");
        assert_eq!(normalize_sync_status("peer-name"), "unknown");
    }

    #[test]
    fn new_dimensions_are_bounded_and_content_free() {
        let run_id = Uuid::new_v4().to_string();
        let context = safe_properties(
            "context_match",
            json!({
                "run_id": run_id,
                "match_result": "matched",
                "match_source": "automatic",
                "context_name": "PRIVATE_CONTEXT_SENTINEL",
            }),
        );
        assert_eq!(context["match_result"], "matched");
        assert_eq!(context["match_source"], "automatic");
        assert!(context.get("context_name").is_none());

        let inserted = safe_properties(
            "dictation_inserted",
            json!({
                "run_id": Uuid::new_v4().to_string(),
                "delivery_method": "direct_insertion",
                "word_count": 99_999,
                "transcript": "PRIVATE_TRANSCRIPT_SENTINEL",
            }),
        );
        assert_eq!(inserted["word_count"], 10_000);
        assert!(inserted.get("transcript").is_none());

        let stage = safe_properties(
            "pipeline_stage_completed",
            json!({
                "run_id": Uuid::new_v4().to_string(),
                "pipeline_stage": "transcription",
                "provider": "private-provider",
                "model": "private-model",
            }),
        );
        assert_eq!(stage["provider"], "unknown");
        assert_eq!(stage["model"], "unknown");
    }

    #[test]
    fn terminal_outcome_is_rich_and_exactly_once() {
        let path =
            std::env::temp_dir().join(format!("verenu-analytics-outcome-{}", Uuid::new_v4()));
        let analytics = Analytics::new(false, path.clone());
        let run_id = analytics.new_run_id();
        analytics.dictation_started(&run_id, false, false);
        analytics.recording_finished(&run_id, 4_000);
        analytics.context_outcome(&run_id, true, "automatic");
        analytics.retry_attempted(&run_id, 2, "timeout");
        analytics.fallback_used(&run_id, "transcription");
        analytics.dictation_inserted(&run_id, "direct_insertion", 42);
        analytics.delivery_outcome(&run_id, "success_clean");
        analytics.delivery_outcome(&run_id, "failure_terminal");

        let properties = safe_properties(
            "dictation_outcome",
            json!({
                "run_id": run_id,
                "outcome": "success_after_transcription_fallback",
                "status": "success",
                "reason": "transcription_fallback_recovered",
                "total_duration_ms": 900_001_u64,
                "recording_duration_ms": 4_000_u64,
                "recording_duration_bucket": "1-5s",
                "word_count": 42,
                "transcription_provider": "groq",
                "transcription_model": "transcription_whisper",
                "cleanup_provider": "unknown",
                "cleanup_model": "unknown",
                "context_result": "matched",
                "retry_attempt_bucket": "2",
                "transcription_fallback_used": true,
                "cleanup_fallback_used": false,
                "clipboard_fallback_used": false,
                "recovered": true,
                "transcript": "PRIVATE_TRANSCRIPT_SENTINEL",
            }),
        );
        assert_eq!(properties["word_count"], 42);
        assert_eq!(properties["total_duration_ms"], 900_000);
        assert!(properties.get("transcript").is_none());
        let outcomes = events_named(&analytics, "dictation_outcome");
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0]["outcome"], "success_after_transcription_fallback");
        assert_eq!(outcomes[0]["recording_duration_ms"], 4_000);
        assert!(outcomes[0].get("cleanup_provider").is_none());
        assert!(analytics.dictation_runs.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn apple_cleanup_metadata_stays_bounded_through_sanitization() {
        assert_eq!(
            parse_safe_provider_model("apple-intelligence/system"),
            Some(("apple-intelligence", "apple_system"))
        );
        let mut properties =
            json!({"pipeline_stage": "cleanup", "private_text": "PRIVATE_SENTINEL"});
        add_model_properties(
            &mut properties,
            "provider",
            "model",
            parse_safe_provider_model("apple-intelligence/system"),
        );
        let safe = safe_properties("pipeline_stage_completed", properties);
        assert_eq!(safe["provider"], "apple-intelligence");
        assert_eq!(safe["model"], "apple_system");
        assert!(!safe.to_string().contains("PRIVATE_SENTINEL"));
        assert_eq!(
            safe_properties("pipeline_stage_completed", safe.clone()),
            safe
        );
        for model in ["system/private", "gemini-private"] {
            assert_eq!(
                parse_safe_provider_model(&format!("apple-intelligence/{model}")),
                Some(("apple-intelligence", "unknown"))
            );
        }
        assert_eq!(
            parse_safe_provider_model("apple-intelligence/system?token=PRIVATE_SENTINEL"),
            Some(("apple-intelligence", "unknown"))
        );
        for provider in [
            "apple-intelligence-private",
            "Apple-Intelligence",
            "apple-intelligence?token=PRIVATE_SENTINEL",
        ] {
            assert_eq!(
                parse_safe_provider_model(&format!("{provider}/system")),
                None
            );
            assert_eq!(normalize_category(provider), "unknown");
        }
        assert_eq!(normalize_model_label("system"), "unknown");
    }

    #[test]
    fn provider_model_metadata_is_reduced_to_fixed_families() {
        assert_eq!(
            parse_safe_provider_model("primary=groq/whisper-large-v3;secondary=openai/x"),
            Some(("groq", "transcription_whisper"))
        );
        assert_eq!(
            parse_safe_provider_model("google/gemini-2.0-flash"),
            Some(("google", "google_gemini"))
        );
        assert_eq!(
            parse_safe_provider_model("https://private.example/model"),
            None
        );
    }

    #[test]
    fn usage_milestones_persist_and_are_emitted_only_at_thresholds() {
        let path =
            std::env::temp_dir().join(format!("verenu-analytics-milestones-{}", Uuid::new_v4()));
        let analytics = Analytics::new(true, path.clone());
        let run_id = Uuid::new_v4().to_string();
        for _ in 0..5 {
            analytics.dictation_inserted(&run_id, "direct_insertion", 3);
        }
        let state = read_milestone_state(&path.join("analytics_usage_milestones"));
        assert_eq!(state.successful_dictations, 5);
        assert!(state.reached.contains("dictations_5"));
        let reopened = Analytics::new(true, path.clone());
        assert_eq!(
            reopened
                .milestone_state
                .lock()
                .unwrap()
                .successful_dictations,
            5
        );
        analytics.set_state(false);
        assert!(!path.join("analytics_usage_milestones").exists());
        let _ = std::fs::remove_dir_all(path);
    }
    #[test]
    fn property_allowlist_drops_content_and_identifiers() {
        let value = safe_properties(
            "feature_used",
            json!({
                "run_id": "opaque",
                "feature": "cleanup",
                "transcript": "secret dictated text",
                "api_key": "fake-key",
                "window_title": "private window",
                "file_path": "C:/private/file",
            }),
        );
        assert_eq!(value["feature"], "cleanup");
        assert!(value.get("transcript").is_none());
        assert!(value.get("api_key").is_none());
        assert!(value.get("window_title").is_none());
        assert!(value.get("file_path").is_none());
    }

    #[test]
    fn final_exception_payload_rejects_sensitive_sentinels() {
        let sentinels = [
            "DICTATED_TRANSCRIPT_SENTINEL",
            "Bearer API_KEY_SENTINEL",
            r"C:\\Users\\Private\\secret.wav",
            "/Users/private/secret.wav",
            "https://private.example/path?token=URL_SENTINEL",
            "Microphone Name Sentinel",
            "com.private.application",
            "Context Name Sentinel",
            "Clipboard Sentinel",
            "192.168.55.23",
            "PAIRING-UUID-SENTINEL",
        ];
        let properties = exception_properties(ErrorReport {
            domain: ErrorDomain::Transcription,
            code: "DICTATED_TRANSCRIPT_SENTINEL",
            category: Some("DICTATED_TRANSCRIPT_SENTINEL"),
            stage: Some(Stage::Transcription),
            severity: ErrorSeverity::Error,
            handled: true,
            recovered: false,
            recovery_method: Some("https://private.example/path?token=URL_SENTINEL"),
            run_id: Some("DICTATED_TRANSCRIPT_SENTINEL".to_owned()),
            callsite: r"C:\\Users\\Private\\secret.wav",
            location: Some(CrashLocation::Source { file: r"C:\\Users\\Private\\secret.wav".to_owned(), line: 7 }),
        });
        let payload = event_body(
            "$exception",
            "install-id",
            add_common_properties(
                properties.as_object().unwrap().clone(),
                "session-id",
                Some("0.18.1"),
            ),
        );
        let serialized = serde_json::to_string(&payload).unwrap();
        for sentinel in sentinels {
            assert!(
                !serialized.contains(sentinel),
                "sensitive sentinel escaped exception payload: {sentinel}"
            );
        }
        assert!(serialized.contains("unknown_error"));
        assert!(serialized.contains("unknown_callsite"));
    }

    #[test]
    fn generic_exception_capture_has_no_allowlisted_properties() {
        let value = safe_properties(
            "$exception",
            json!({
                "$exception_list": "DICTATED_TRANSCRIPT_SENTINEL",
                "error": "Bearer API_KEY_SENTINEL",
            }),
        );
        assert_eq!(value, json!({}));
    }

    #[test]
    fn boundary_normalizes_unknown_event_values() {
        let outcome = safe_properties(
            "dictation_outcome",
            json!({"run_id": Uuid::new_v4().to_string(), "outcome": "private transcript"}),
        );
        assert_eq!(outcome["outcome"], "unknown");

        let setting = safe_properties(
            "setting_changed",
            json!({"setting": "private_setting", "value": "secret text"}),
        );
        assert_eq!(setting["setting"], "unknown");
        assert_eq!(setting["value"], "unknown");

        let setup = safe_properties(
            "setup_step_viewed",
            json!({"setup_step": "private form contents"}),
        );
        assert_eq!(setup["setup_step"], "unknown");
    }

    pub(super) fn events_named(analytics: &Analytics, name: &str) -> Vec<Value> {
        analytics
            .captured_events()
            .into_iter()
            .filter(|(event, _)| *event == name)
            .map(|(_, properties)| properties)
            .collect()
    }

    pub(super) fn test_dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("verenu-{name}-{}", Uuid::new_v4()))
    }

    pub(super) fn settings(pairs: &[(&str, Value)]) -> crate::data::store::SettingsSnapshot {
        crate::data::store::SettingsSnapshot::from_pairs(
            pairs.iter().map(|(key, value)| ((*key).to_owned(), value.clone())),
        )
    }

    #[test]
    fn a_consent_pause_keeps_identity_and_milestones_but_an_opt_out_deletes_them() {
        let path = test_dir("pause");
        let analytics = Analytics::new(true, path.clone());
        let id = analytics.install_id.lock().unwrap().clone();
        for _ in 0..5 {
            analytics.dictation_inserted(&analytics.new_run_id(), "direct_insertion", 1);
        }
        assert!(analytics.set_state(AnalyticsState::Paused));
        assert!(!analytics.enabled());
        assert!(analytics.install_id.lock().unwrap().is_none());
        assert!(analytics.set_state(AnalyticsState::Enabled));
        assert_eq!(*analytics.install_id.lock().unwrap(), id);
        assert_eq!(analytics.milestone_state.lock().unwrap().successful_dictations, 5);
        assert!(analytics.set_state(AnalyticsState::OptedOut));
        assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_new_install_that_accepts_the_terms_reports_its_whole_first_session() {
        let path = test_dir("first");
        let analytics = Analytics::new(AnalyticsState::Paused, path.clone());
        analytics.set_state(AnalyticsState::Enabled);
        analytics.app_launched(&settings(&[]), 0);
        analytics.app_launched(&settings(&[]), 0);
        let names: Vec<_> = analytics.captured_events().into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["app_launched", "settings_snapshot", "setup_started"]);
        assert_eq!(events_named(&analytics, "app_launched")[0]["first_launch"], true);

        // The next launch, still in setup, is not a first launch.
        let again = Analytics::new(true, path.clone());
        again.app_launched(&settings(&[]), 0);
        assert_eq!(events_named(&again, "app_launched")[0]["first_launch"], false);
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn a_version_change_is_reported_once() {
        let path = test_dir("version");
        let analytics = Analytics::new(true, path.clone());
        std::fs::write(path.join("analytics_last_version"), "0.1.0").unwrap();
        let ready = settings(&[(crate::data::store::SETUP_COMPLETE, json!(true))]);
        analytics.app_launched(&ready, 0);
        let updates = events_named(&analytics, "first_launch_after_update");
        assert_eq!(updates, [json!({ "from_version": "0.1.0", "to_version": env!("CARGO_PKG_VERSION") })]);
        let next = Analytics::new(true, path.clone());
        next.app_launched(&ready, 0);
        assert!(events_named(&next, "first_launch_after_update").is_empty());
        let _ = std::fs::remove_dir_all(path);
    }

    #[test]
    fn settings_facts_use_effective_defaults_and_real_providers() {
        use crate::data::store;
        let analytics = Analytics::new(false, test_dir("facts"));
        analytics.settings_snapshot(&settings(&[]), 0, "app_launched");
        let snapshot = &events_named(&analytics, "settings_snapshot")[0];
        for key in ["cleanup_enabled", "noise_reduction", "contextual_formatting"] {
            assert_eq!(snapshot[key], true, "{key}");
        }
        assert_eq!(snapshot["history_retention"], "30_days");
        assert_ne!(snapshot["transcription_provider"], "unknown");

        let before = settings(&[(store::TRANSCRIPTION_DEFAULT_MODEL, json!("groq/whisper-large-v3"))]);
        let after = settings(&[
            (store::TRANSCRIPTION_DEFAULT_MODEL, json!("openai/gpt-4o-transcribe")),
            (store::CLEANUP_ENABLED, json!(true)),
        ]);
        analytics.settings_changed(&before, &after);
        assert_eq!(
            events_named(&analytics, "setting_changed"),
            [json!({ "setting": "transcription_provider", "value": "openai" })]
        );
    }

    #[test]
    fn posthog_session_rotates_after_idle_time_and_a_day() {
        let start = SystemTime::now();
        let mut session = EventSession::new(start);
        let first = session.id_at(start);
        assert_eq!(Uuid::parse_str(&first).unwrap().get_version_num(), 7);
        assert_eq!(session.id_at(start + Duration::from_secs(29 * 60)), first);
        let second = session.id_at(start + Duration::from_secs(60 * 60));
        assert_ne!(second, first);
        let mut now = start + Duration::from_secs(60 * 60);
        for _ in 0..(24 * 3) {
            now += Duration::from_secs(20 * 60);
            session.id_at(now);
        }
        assert_ne!(session.id_at(now), second);
    }

    #[test]
    fn counts_start_at_zero() {
        assert_eq!([0, 1, 2, 3, 4, 200].map(count_bucket), ["0", "1", "2", "3", "4+", "4+"]);
        let analytics = Analytics::new(false, test_dir("counts"));
        let run = analytics.new_run_id();
        analytics.dictation_started(&run, false, false);
        analytics.delivery_outcome(&run, "success_clean");
        assert_eq!(events_named(&analytics, "dictation_outcome")[0]["retry_attempt_bucket"], "0");
    }

    #[test]
    fn a_fallback_names_the_provider_it_replaced() {
        let analytics = Analytics::new(false, test_dir("fallback"));
        let run = analytics.new_run_id();
        analytics.dictation_started(&run, false, false);
        analytics.provider_failed(&run, Stage::Transcription, "groq", "whisper-large-v3", FailureCategory::RateLimited, true);
        analytics.fallback_used(&run, "transcription");
        let event = &events_named(&analytics, "fallback_used")[0];
        assert_eq!(event["failed_provider"], "groq");
        assert_eq!(event["failed_model"], "transcription_whisper");
        assert_eq!(event["fallback_reason"], "rate_limited");
    }

    #[test]
    fn a_terminal_provider_failure_keeps_its_cause_and_reaches_error_tracking() {
        let analytics = Analytics::new(false, test_dir("failure"));
        let run = analytics.new_run_id();
        analytics.dictation_started(&run, false, false);
        analytics.provider_failed(&run, Stage::Transcription, "groq", "whisper-large-v3", FailureCategory::Timeout, true);
        analytics.provider_failed(&run, Stage::Transcription, "openai", "gpt-4o-transcribe", FailureCategory::NotConfigured, false);
        assert_eq!(analytics.stage_failure(&run, Stage::Transcription), Some(FailureCategory::Timeout));
        analytics.pipeline_failed(&run, Stage::Transcription, FailureCategory::Timeout);
        analytics.delivery_outcome(&run, "failure_terminal");
        let failed = &events_named(&analytics, "pipeline_failed")[0];
        assert_eq!((&failed["provider"], &failed["category"]), (&json!("groq"), &json!("timeout")));
        let outcome = &events_named(&analytics, "dictation_outcome")[0];
        assert_eq!((&outcome["reason"], &outcome["failure_stage"]), (&json!("timeout"), &json!("transcription")));
        let exception = &events_named(&analytics, "$exception")[0];
        assert_eq!(exception["error_category"], "timeout");
        assert_eq!(exception["$exception_list"][0]["type"], "Verenu.transcription_failed");
    }

    #[test]
    fn failed_cleanup_is_not_a_clean_success() {
        let analytics = Analytics::new(false, test_dir("cleanup"));
        let run = analytics.new_run_id();
        analytics.dictation_started(&run, false, false);
        analytics.provider_failed(&run, Stage::Cleanup, "groq", "llama-3", FailureCategory::Network, true);
        analytics.cleanup_unavailable(&run);
        analytics.delivery_outcome(&run, "success_clean");
        let outcome = &events_named(&analytics, "dictation_outcome")[0];
        assert_eq!(outcome["outcome"], "success_cleanup_unavailable");
        assert_eq!((&outcome["status"], &outcome["reason"]), (&json!("success"), &json!("network")));
    }

    #[test]
    fn skipped_stages_send_no_duration() {
        let analytics = Analytics::new(false, test_dir("skipped"));
        let run = analytics.new_run_id();
        analytics.pipeline_stage_finished(&run, Stage::Cleanup, StageResult::Skipped, 1, None);
        let stage = &events_named(&analytics, "pipeline_stage_completed")[0];
        assert_eq!(stage["stage_result"], "skipped");
        assert!(stage.get("duration_ms").is_none() && stage.get("provider").is_none());
    }

    #[test]
    fn a_discarded_recording_has_one_outcome_and_no_failure() {
        for (category, health) in [
            (FailureCategory::AudioTooShort, Some("too_short")),
            (FailureCategory::AudioTooQuiet, Some("too_quiet")),
            (FailureCategory::AudioEmpty, Some("zero_audio_detected")),
            (FailureCategory::VadRejected, Some("vad_rejected")),
            (FailureCategory::EmptyResponse, None),
        ] {
            let analytics = Analytics::new(false, test_dir("discarded"));
            let run = analytics.new_run_id();
            analytics.dictation_started(&run, false, false);
            analytics.recording_discarded(&run, category);
            analytics.recording_discarded(&run, category);
            let outcomes = events_named(&analytics, "dictation_outcome");
            assert_eq!(outcomes.len(), 1);
            assert_eq!(outcomes[0]["outcome"], "rejected_expected");
            assert_eq!(outcomes[0]["status"], "rejected");
            assert_eq!(outcomes[0]["reason"], category.as_str());
            assert!(outcomes[0].get("failure_stage").is_none());
            let inputs = events_named(&analytics, "input_health");
            assert_eq!(inputs.first().map(|input| &input["input_outcome"]), health.map(|value| json!(value)).as_ref());
            assert!(events_named(&analytics, "pipeline_failed").is_empty());
            assert!(events_named(&analytics, "$exception").is_empty());
        }
    }

    #[test]
    fn exit_closes_a_run_that_is_still_open() {
        let analytics = Analytics::new(false, test_dir("exit"));
        analytics.dictation_started(&analytics.new_run_id(), false, false);
        analytics.finish_on_exit();
        assert_eq!(events_named(&analytics, "dictation_outcome")[0]["outcome"], "interrupted");
    }

    #[test]
    fn provider_errors_are_classified_without_their_text() {
        let cases = [
            ("groq", "HTTP 429 Too Many Requests", FailureCategory::RateLimited),
            ("openai", "request timed out", FailureCategory::Timeout),
            ("openai", "No API key configured", FailureCategory::NotConfigured),
            ("local", "model crashed", FailureCategory::LocalModelFailure),
            ("local", crate::local_stt::MODEL_NOT_DOWNLOADED, FailureCategory::ModelNotDownloaded),
        ];
        for (provider, message, expected) in cases {
            assert_eq!(
                FailureCategory::from_provider_error(provider, &anyhow::anyhow!(message)),
                expected,
                "{message}"
            );
        }
    }

    #[test]
    fn custom_providers_never_reveal_their_name() {
        assert_eq!(model_label(&crate::api::custom::new_custom_id(), "private-model"), ("custom", "custom_model"));
        for model in ["gpt-transcribe", "gpt-4o-transcribe"] {
            assert_eq!(model_label("openai", model), ("openai", "openai_transcribe"));
        }
        assert_eq!(model_label("openrouter", "some-new-model"), ("openrouter", "other"));
    }

    #[test]
    fn outbound_payload_carries_ip_and_person_profile_processing_controls() {
        let final_payload = event_body(
            "app_launched",
            "install",
            add_common_properties(serde_json::Map::new(), "session", None),
        );
        assert_eq!(final_payload["properties"]["$ip"], "0.0.0.0");
        assert_eq!(final_payload["properties"]["$geoip_disable"], true);
        assert_eq!(
            final_payload["properties"]["$process_person_profile"],
            false
        );
    }

    #[test]
    fn final_payload_cannot_carry_geoip_or_raw_ip_fields() {
        let safe = safe_properties(
            "app_launched",
            json!({
                "first_launch": true,
                "$ip": "203.0.113.42",
                "$geoip_city_name": "GeoIP city sentinel",
                "$geoip_postal_code": "SENTINEL-POSTAL",
                "$geoip_latitude": 49.0,
                "$geoip_longitude": -123.0,
                "$geoip_subdivision_1_name": "Sentinel subdivision",
                "$geoip_accuracy_radius": 5,
                "$geoip_time_zone": "America/Vancouver",
            }),
        );
        let payload = event_body(
            "app_launched",
            "install",
            add_common_properties(safe.as_object().unwrap().clone(), "session", None),
        );
        let properties = payload["properties"].as_object().unwrap();

        for key in [
            "$geoip_city_name",
            "$geoip_postal_code",
            "$geoip_latitude",
            "$geoip_longitude",
            "$geoip_subdivision_1_name",
            "$geoip_accuracy_radius",
            "$geoip_time_zone",
        ] {
            assert!(properties.get(key).is_none(), "unexpected field: {key}");
        }
        assert_eq!(properties.get("$ip"), Some(&json!("0.0.0.0")));
        assert_eq!(properties.get("$geoip_disable"), Some(&json!(true)));
        assert!(!serde_json::to_string(&payload)
            .unwrap()
            .contains("203.0.113.42"));
    }
}
