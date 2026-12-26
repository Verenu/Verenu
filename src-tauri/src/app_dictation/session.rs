//! The life of one app dictation, from the app's point of view.
use crate::analytics::FailureCategory;
use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

const CLIENT_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const RESULT_LIFETIME: Duration = Duration::from_secs(60);
const MAX_LABEL_NAME_CHARS: usize = 20;
const MAX_LABEL_SITE_CHARS: usize = 26;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CancelReason {
    ByApp,
    ByUser,
    ClientGone,
    Revoked,
}

impl CancelReason {
    fn code(self) -> &'static str {
        match self {
            Self::ByApp => "cancelled_by_app",
            Self::ByUser => "cancelled_by_user",
            Self::ClientGone => "client_gone",
            Self::Revoked => "revoked",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    TooShort,
    TooQuiet,
    NoSpeech,
    TranscriptionFailed,
    CaptureFailed,
    Internal,
}

impl Failure {
    fn code(self) -> &'static str {
        match self {
            Self::TooShort => "too_short",
            Self::TooQuiet => "too_quiet",
            Self::NoSpeech => "no_speech",
            Self::TranscriptionFailed => "transcription_failed",
            Self::CaptureFailed => "capture_failed",
            Self::Internal => "internal",
        }
    }
}

impl From<FailureCategory> for Failure {
    fn from(category: FailureCategory) -> Self {
        use FailureCategory as Category;
        match category {
            Category::AudioTooShort => Self::TooShort,
            Category::AudioTooQuiet | Category::AudioEmpty => Self::TooQuiet,
            Category::VadRejected | Category::EmptyResponse => Self::NoSpeech,
            Category::CaptureFailed | Category::AudioTooLong => Self::CaptureFailed,
            Category::Network
            | Category::Timeout
            | Category::ProviderUnavailable
            | Category::AuthFailed
            | Category::RateLimited
            | Category::RequestRejected
            | Category::NotConfigured
            | Category::ModelUnavailable
            | Category::LocalModelFailure
            | Category::OutputRejected => Self::TranscriptionFailed,
            _ => Self::Internal,
        }
    }
}

enum Phase {
    Recording,
    Processing,
    Done(String),
    Failed(Failure),
    Cancelled(CancelReason),
}

struct Progress {
    phase: Phase,
    /// Held by a status call that is still waiting.
    waiting: usize,
    last_seen: Instant,
    finished_at: Option<Instant>,
    capture: Option<Capture>,
}

struct Capture {
    level: Arc<AtomicU32>,
    ended_early: Arc<AtomicBool>,
}

struct Shared {
    id: uuid::Uuid,
    owner: String,
    name: String,
    site: Option<String>,
    progress: Mutex<Progress>,
    /// Counts state changes.
    seq: tokio::sync::watch::Sender<u64>,
}

#[derive(Serialize, Debug, PartialEq)]
pub(crate) struct Status {
    version: u8,
    session: String,
    seq: u64,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'static str>,
}

impl Status {
    pub(crate) fn state(&self) -> &'static str {
        self.state
    }
}

#[derive(Clone)]
pub(crate) struct AppSession(Arc<Shared>);

/// Keeps the session alive while a status call waits. Dropped with the connection.
struct Waiting(AppSession);

impl Waiting {
    fn new(session: &AppSession) -> Self {
        session.lock().waiting += 1;
        Self(session.clone())
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut progress = self.0.lock();
        progress.waiting -= 1;
        progress.last_seen = Instant::now();
    }
}

impl AppSession {
    pub(super) fn new(owner: String, name: String, site: Option<String>) -> Self {
        Self(Arc::new(Shared {
            id: uuid::Uuid::new_v4(),
            owner,
            name,
            site,
            progress: Mutex::new(Progress {
                phase: Phase::Recording,
                waiting: 0,
                last_seen: Instant::now(),
                finished_at: None,
                capture: None,
            }),
            seq: tokio::sync::watch::Sender::new(1),
        }))
    }

    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self::new("owner".into(), "Notes".into(), None)
    }

    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.0
            .progress
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn id(&self) -> uuid::Uuid {
        self.0.id
    }

    pub(super) fn owner(&self) -> &str {
        &self.0.owner
    }

    pub(super) fn name(&self) -> &str {
        &self.0.name
    }

    pub(super) fn site(&self) -> Option<&str> {
        self.0.site.as_deref()
    }

    /// What the pill shows. A long site loses its start, because its end names the domain.
    pub(crate) fn label(&self) -> String {
        let Some(site) = self.site() else {
            return self.name().to_owned();
        };
        let mut name: String = self.name().chars().take(MAX_LABEL_NAME_CHARS).collect();
        if name.len() < self.name().len() {
            name = format!("{}…", name.trim_end());
        }
        match site.len().checked_sub(MAX_LABEL_SITE_CHARS) {
            None | Some(0) => format!("{name} · {site}"),
            Some(cut) => format!("{name} · …{}", &site[cut..]),
        }
    }

    pub(crate) fn begin_recording(&self, level: Arc<AtomicU32>, ended_early: Arc<AtomicBool>) {
        let mut progress = self.lock();
        progress.capture = Some(Capture { level, ended_early });
        progress.last_seen = Instant::now();
    }

    /// Marks the recording as stopping, whoever stopped it.
    pub(crate) fn begin_processing(&self) {
        let _ = self.stop_capture();
    }

    /// Returns the capture to finish, once.
    pub(super) fn stop_capture(&self) -> Option<Arc<AtomicBool>> {
        let mut progress = self.lock();
        if !matches!(progress.phase, Phase::Recording) {
            return None;
        }
        let capture = progress.capture.take()?;
        progress.phase = Phase::Processing;
        self.0.seq.send_modify(|seq| *seq += 1);
        Some(capture.ended_early)
    }

    /// The first outcome wins.
    fn finish(&self, outcome: Phase) -> bool {
        let mut progress = self.lock();
        if progress.finished_at.is_some() {
            return false;
        }
        progress.phase = outcome;
        progress.finished_at = Some(Instant::now());
        self.0.seq.send_modify(|seq| *seq += 1);
        true
    }

    pub(crate) fn done(&self, text: String) -> bool {
        self.finish(Phase::Done(text))
    }

    pub(crate) fn fail(&self, failure: Failure) -> bool {
        self.finish(Phase::Failed(failure))
    }

    pub(crate) fn cancel(&self, reason: CancelReason) -> bool {
        self.finish(Phase::Cancelled(reason))
    }

    /// Forgets the text. The pipeline state can hold the session until the next dictation.
    pub(super) fn erase(&self) {
        if let Phase::Done(text) = &mut self.lock().phase {
            *text = String::new();
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.lock().finished_at.is_some()
    }

    pub(super) fn is_recording(&self) -> bool {
        matches!(self.lock().phase, Phase::Recording)
    }

    pub(super) fn client_gone(&self, now: Instant) -> bool {
        let progress = self.lock();
        matches!(progress.phase, Phase::Recording)
            && progress.waiting == 0
            && now.saturating_duration_since(progress.last_seen) >= CLIENT_TIMEOUT
    }

    pub(super) fn expired(&self, now: Instant) -> bool {
        self.lock()
            .finished_at
            .is_some_and(|at| now.saturating_duration_since(at) >= RESULT_LIFETIME)
    }

    pub(super) fn seq(&self) -> u64 {
        *self.0.seq.borrow()
    }

    pub(super) async fn wait_past(&self, seq: u64, limit: Duration) {
        let mut changes = self.0.seq.subscribe();
        let _ = tokio::time::timeout(limit, changes.wait_for(|current| *current > seq)).await;
    }

    pub(crate) fn status(&self) -> Status {
        let progress = self.lock();
        let (state, text, code) = match &progress.phase {
            Phase::Recording => ("recording", None, None),
            Phase::Processing => ("processing", None, None),
            Phase::Done(text) => ("done", Some(text.clone()), None),
            Phase::Failed(failure) => ("failed", None, Some(failure.code())),
            Phase::Cancelled(reason) => ("cancelled", None, Some(reason.code())),
        };
        let level = matches!(progress.phase, Phase::Recording).then(|| {
            let level = progress.capture.as_ref().map_or(0.0, |capture| {
                f32::from_bits(capture.level.load(Ordering::Relaxed))
            });
            if level.is_finite() {
                level.clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
        Status {
            version: 1,
            session: self.0.id.to_string(),
            seq: self.seq(),
            state,
            level,
            text,
            code,
        }
    }

    /// Answers a poll from the app, which also proves that the app is still there.
    pub(crate) async fn poll(&self, since: Option<u64>, wait: Duration) -> Status {
        let _waiting = Waiting::new(self);
        if !wait.is_zero() {
            self.wait_past(since.unwrap_or(0), wait).await;
        }
        self.status()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> AppSession {
        let session = AppSession::fixture();
        session.begin_recording(Arc::new(AtomicU32::new(4f32.to_bits())), Arc::default());
        session
    }

    fn json(session: &AppSession) -> serde_json::Value {
        serde_json::to_value(session.status()).unwrap()
    }

    #[test]
    fn a_session_ends_once_and_shows_text_only_when_done() {
        let session = recording();
        let status = json(&session);
        assert_eq!(
            (&status["seq"], &status["state"], &status["level"]),
            (&1.into(), &"recording".into(), &1.0.into())
        );
        assert!(session.stop_capture().is_some());
        assert!(session.stop_capture().is_none());
        let status = json(&session);
        assert_eq!(
            (&status["seq"], &status["state"]),
            (&2.into(), &"processing".into())
        );
        assert!(
            status.get("level").is_none()
                && status.get("text").is_none()
                && status.get("code").is_none()
        );
        assert!(session.done("Synthetic text".into()));
        assert!(!session.cancel(CancelReason::ByApp) && !session.fail(Failure::Internal));
        let status = json(&session);
        assert_eq!(
            (&status["seq"], &status["state"], &status["text"]),
            (&3.into(), &"done".into(), &"Synthetic text".into())
        );
        session.erase();
        assert_eq!(json(&session)["text"], "");

        let cancelled = recording();
        assert!(cancelled.cancel(CancelReason::Revoked) && !cancelled.done("Late text".into()));
        assert_eq!(json(&cancelled)["code"], "revoked");
        assert!(json(&cancelled).get("text").is_none());
        assert!(cancelled.stop_capture().is_none());
    }

    #[test]
    fn a_silent_client_loses_the_microphone_but_not_its_result() {
        let session = recording();
        let start = Instant::now();
        assert!(!session.client_gone(start + CLIENT_TIMEOUT - Duration::from_secs(1)));
        assert!(session.client_gone(start + CLIENT_TIMEOUT));
        let waiting = Waiting::new(&session);
        assert!(!session.client_gone(start + CLIENT_TIMEOUT * 10));
        drop(waiting);
        assert!(session.client_gone(Instant::now() + CLIENT_TIMEOUT));
        session.begin_processing();
        assert!(!session.client_gone(start + CLIENT_TIMEOUT * 10));
    }

    #[tokio::test]
    async fn a_dropped_poll_no_longer_counts_as_alive() {
        let session = recording();
        let poll = tokio::spawn({
            let session = session.clone();
            async move { session.poll(Some(1), Duration::from_secs(25)).await }
        });
        while session.lock().waiting == 0 {
            tokio::task::yield_now().await;
        }
        assert!(!session.client_gone(Instant::now() + CLIENT_TIMEOUT));
        poll.abort();
        let _ = poll.await;
        assert!(session.client_gone(Instant::now() + CLIENT_TIMEOUT));
    }

    #[tokio::test]
    async fn a_waiting_poll_does_not_block_stop_and_returns_on_the_change() {
        let session = recording();
        let poll = tokio::spawn({
            let session = session.clone();
            async move { session.poll(Some(1), Duration::from_secs(25)).await }
        });
        while session.lock().waiting == 0 {
            tokio::task::yield_now().await;
        }
        assert!(session.stop_capture().is_some());
        let status = tokio::time::timeout(Duration::from_secs(1), poll)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((status.state, status.seq), ("processing", 2));
        assert_eq!(session.poll(Some(1), Duration::from_secs(25)).await.seq, 2);
        assert_eq!(session.poll(Some(2), Duration::ZERO).await.seq, 2);
    }

    #[test]
    fn labels_keep_the_end_of_a_long_site() {
        let label = |name: &str, site: Option<&str>| {
            AppSession::new("owner".into(), name.into(), site.map(Into::into)).label()
        };
        assert_eq!(
            label("Verenu for Chrome", Some("chatgpt.com")),
            "Verenu for Chrome · chatgpt.com"
        );
        assert_eq!(label("Notes", None), "Notes");
        let long = label(
            "Notes",
            Some("chatgpt.com.a-very-long-subdomain.evil.example"),
        );
        assert!(
            long.starts_with("Notes · …") && long.ends_with("subdomain.evil.example"),
            "{long}"
        );
        assert!(label(&"n".repeat(40), Some("chatgpt.com")).ends_with("… · chatgpt.com"));
    }

    #[test]
    fn failure_categories_map_to_contract_codes() {
        for (category, code) in [
            (FailureCategory::AudioTooShort, "too_short"),
            (FailureCategory::AudioEmpty, "too_quiet"),
            (FailureCategory::VadRejected, "no_speech"),
            (FailureCategory::LocalModelFailure, "transcription_failed"),
            (FailureCategory::CaptureFailed, "capture_failed"),
            (FailureCategory::StorageFailed, "internal"),
        ] {
            assert_eq!(Failure::from(category).code(), code);
        }
    }
}
