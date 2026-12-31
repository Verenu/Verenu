//! Dictation for another app. The text goes to that app and never into a window.
#![cfg_attr(target_os = "android", allow(dead_code))]
#[cfg(desktop)]
pub(crate) mod http;
mod session;

use crate::{
    app_access::{self, Grant},
    pipeline::{self, AppTake, SharedState},
};
use serde::Serialize;
pub(crate) use session::{AppSession, CancelReason, Failure};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

const SUPERVISE_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotReady {
    NotConfigured,
    ConsentRequired,
    MicUnavailable,
}

impl NotReady {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::ConsentRequired => "consent_required",
            Self::MicUnavailable => "mic_unavailable",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartError {
    Busy,
    NotReady(NotReady),
    Revoked,
    Internal,
}

/// Every session whose result can still be read.
#[derive(Clone, Default)]
pub(crate) struct AppDictations(Arc<Mutex<Vec<AppSession>>>);

impl AppDictations {
    fn lock(&self) -> MutexGuard<'_, Vec<AppSession>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Another app's session looks the same as one that does not exist.
    fn find(&self, owner: &str, id: uuid::Uuid, now: Instant) -> Option<AppSession> {
        self.lock()
            .iter()
            .find(|session| session.id() == id && session.owner() == owner && !session.expired(now))
            .cloned()
    }

    fn insert(&self, session: AppSession) {
        self.lock().push(session);
    }

    fn paused_by_user(&self, owner: &str, now: Instant) -> bool {
        self.lock()
            .iter()
            .any(|session| session.owner() == owner && session.cancelled_by_user_recently(now))
    }

    fn remove(&self, session: &AppSession) {
        self.lock().retain(|other| other.id() != session.id());
    }

    fn owned_by(&self, owner: &str) -> Vec<AppSession> {
        self.lock()
            .iter()
            .filter(|session| session.owner() == owner)
            .cloned()
            .collect()
    }

    fn take_owned_by(&self, owner: Option<&str>) -> Vec<AppSession> {
        self.lock()
            .extract_if(.., |session| {
                owner.is_none_or(|owner| session.owner() == owner)
            })
            .collect()
    }
}

#[derive(Clone, Serialize)]
struct AppDictationEvent<'a> {
    active: bool,
    id: &'a str,
    name: &'a str,
    site: Option<&'a str>,
}

pub(crate) fn manage(app: &AppHandle) {
    app.manage(AppDictations::default());
}

#[cfg(lean_tray)]
pub(crate) fn has_sessions(app: &AppHandle) -> bool {
    app.try_state::<AppDictations>().is_some_and(|sessions| sessions.lock().iter().any(|session| !session.expired(Instant::now())))
}

pub(crate) fn find(app: &AppHandle, owner: &str, id: uuid::Uuid) -> Option<AppSession> {
    app.state::<AppDictations>().find(owner, id, Instant::now())
}

pub(crate) fn is_busy(app: &AppHandle) -> bool {
    app.state::<SharedState>()
        .lock()
        .is_ok_and(|state| !state.lifecycle.is_idle())
}

/// Whether a dictation could start now. Never opens the microphone.
pub(crate) fn readiness(app: &AppHandle) -> Result<(), NotReady> {
    if !matches!(
        crate::legal_deletion::marker_path(&crate::app_data_dir()).try_exists(),
        Ok(false)
    ) {
        return Err(NotReady::ConsentRequired);
    }
    pipeline::transcription_readiness(app)?;
    #[cfg(target_os = "macos")]
    {
        use crate::system::mac_app::{
            is_accessibility_verified, microphone_permission_status, MicrophonePermission,
        };
        if !is_accessibility_verified() && !crate::commands::check_accessibility_permission(false) {
            return Err(NotReady::NotConfigured);
        }
        if matches!(
            microphone_permission_status(),
            MicrophonePermission::Denied | MicrophonePermission::Restricted
        ) {
            return Err(NotReady::MicUnavailable);
        }
    }
    if !crate::media::audio::has_input_device() {
        return Err(NotReady::MicUnavailable);
    }
    Ok(())
}

/// Starts recording for the app that holds `grant`. The returned session is already
/// cancelled if the user or a revocation stopped it while the microphone was opening.
pub(crate) async fn start(
    app: AppHandle,
    grant: Grant,
    site: Option<String>,
) -> Result<AppSession, StartError> {
    let session = AppSession::new(
        grant.id,
        grant.name,
        grant.kind == app_access::KIND_BROWSER_APP,
        site,
    );
    let opened = {
        let (app, session) = (app.clone(), session.clone());
        tokio::task::spawn_blocking(move || {
            let opened = open(&app, &session);
            if opened.is_err() {
                session.fail(Failure::Internal);
            }
            opened
        })
        .await
    };
    match opened {
        Ok(Ok(())) => Ok(session),
        Ok(Err(error)) => {
            app.state::<AppDictations>().remove(&session);
            Err(error)
        }
        Err(_) => {
            cancel(&app, &session, CancelReason::ByApp);
            app.state::<AppDictations>().remove(&session);
            Err(StartError::Internal)
        }
    }
}

fn open(app: &AppHandle, session: &AppSession) -> Result<(), StartError> {
    #[cfg(target_os = "macos")]
    let _urgent = crate::system::mac_app::Urgent::begin();
    if is_busy(app)
        || app
            .state::<AppDictations>()
            .paused_by_user(session.owner(), Instant::now())
    {
        return Err(StartError::Busy);
    }
    readiness(app).map_err(StartError::NotReady)?;
    let state = app.state::<SharedState>().inner().clone();
    pipeline::reserve_starting_for_app(&state, session).map_err(|_| StartError::Busy)?;
    // Listed before the grant is checked again, so a revocation from here on finds it.
    app.state::<AppDictations>().insert(session.clone());
    // Supervised before the microphone opens, so a client that is gone by then loses it.
    tauri::async_runtime::spawn(supervise(app.clone(), session.clone()));
    if !app_access::store(app).is_ok_and(|access| access.contains(session.owner())) {
        cancel(app, session, CancelReason::Revoked);
        return Err(StartError::Revoked);
    }
    let target = crate::core::window_geometry::WindowTarget::capture_foreground();
    if let Ok(mut state) = state.lock() {
        state.target = target;
        state.pill_placement_stale = true;
    }
    crate::core::hotkey::set_handless_active(true);
    let started = pipeline::start_recording_session_ex(
        app,
        &state,
        "handsfree",
        true,
        pipeline::RecordingStartOptions {
            show_recording_pill: true,
            emit_globally: false,
            start_cue_delay_ms: pipeline::start_stop_sounds_enabled(app)
                .then_some(crate::media::sound::START_CUE_HANDSFREE_DELAY_MS),
            durable: false,
            on_capture_end: pipeline::CaptureEnd::EventOnly,
            app_session: Some(session.id()),
        },
    );
    if started.is_err() {
        if pipeline::clear_handless_if_idle(&state) {
            pipeline::hide_pill(app);
        }
        if !session.is_finished() {
            log::warn!("app dictation: the microphone did not open");
            return Err(StartError::NotReady(NotReady::MicUnavailable));
        }
    }
    #[cfg(desktop)]
    if started.is_ok() && !crate::is_dev_session() && !pipeline::has_pill(app) {
        log::error!("app dictation: stopped because the pill cannot be shown");
        cancel(app, session, CancelReason::ByApp);
        return Err(StartError::Internal);
    }
    Ok(())
}

/// Stops recording. The text follows through the session.
pub(crate) fn stop(app: &AppHandle, session: &AppSession) {
    let Some(ended_early) = session.stop_capture() else {
        return;
    };
    let state = app.state::<SharedState>().inner().clone();
    tauri::async_runtime::spawn(pipeline::run_pipeline_for_ended_capture(
        app.clone(),
        state,
        true,
        ended_early,
    ));
}

pub(crate) fn cancel(app: &AppHandle, session: &AppSession, reason: CancelReason) {
    if !session.cancel(reason) {
        return;
    }
    let state = app.state::<SharedState>().inner().clone();
    // Nothing to take means the pipeline is closing the microphone or saving the text.
    // It finds the session cancelled.
    let Some(taken) = pipeline::take_for_app_cancel(&state, session) else {
        return;
    };
    crate::core::hotkey::set_handless_active(false);
    crate::media::sound::cancel_pending_start();
    match taken {
        AppTake::Starting => {}
        AppTake::Recording(recording, mic) => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                pipeline::discard_recording(&app, &state, recording, mic).await;
            });
        }
        AppTake::Processing(active) => {
            let _ = active.cancel_tx.send(true);
            pipeline::hide_pill(app);
        }
    }
}

/// For a caller that never learned the id of the session it started.
#[cfg_attr(desktop, allow(dead_code))]
pub(crate) fn cancel_owned_by(app: &AppHandle, owner: &str, reason: CancelReason) {
    for session in app.state::<AppDictations>().owned_by(owner) {
        cancel(app, &session, reason);
    }
}

/// Ends the sessions of a revoked app and erases their results. `None` means every app.
pub(crate) fn owner_revoked(app: &AppHandle, owner: Option<&str>) {
    for session in app.state::<AppDictations>().take_owned_by(owner) {
        cancel(app, &session, CancelReason::Revoked);
        session.erase();
    }
}

async fn supervise(app: AppHandle, session: AppSession) {
    let quiet = crate::system::logger::withhold_debug();
    let announce = |active: bool| {
        let _ = app.emit(
            "verenu:app-dictation",
            AppDictationEvent {
                active,
                id: session.owner(),
                name: session.name(),
                site: session.site(),
            },
        );
    };
    let mark_recording = |recording: bool| {
        if let Ok(access) = app_access::store(&app) {
            access.set_recording(session.owner(), recording);
            app_access::emit_changed(&app);
        }
    };
    announce(true);
    mark_recording(true);
    while session.is_recording() {
        session.wait_past(session.seq(), SUPERVISE_INTERVAL).await;
        if session.client_gone(Instant::now()) {
            log::warn!("app dictation: cancelled because the app stopped answering");
            cancel(&app, &session, CancelReason::ClientGone);
        }
        pipeline::keep_app_pill(&app);
    }
    mark_recording(false);
    while !session.is_finished() {
        session.wait_past(session.seq(), SUPERVISE_INTERVAL).await;
    }
    announce(false);
    let finished = Instant::now();
    while pipeline::is_running_for(&app, session.id()) {
        tokio::time::sleep(SUPERVISE_INTERVAL).await;
    }
    drop(quiet);
    tokio::time::sleep(session::RESULT_LIFETIME.saturating_sub(finished.elapsed())).await;
    app.state::<AppDictations>().remove(&session);
    session.erase();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(owner: &str) -> AppSession {
        AppSession::new(owner.into(), "Notes".into(), false, None)
    }

    #[test]
    fn only_the_owner_finds_a_session() {
        let sessions = AppDictations::default();
        let mine = session("mine");
        sessions.insert(mine.clone());
        let now = Instant::now();
        assert!(sessions.find("mine", mine.id(), now).is_some());
        assert!(sessions.find("other", mine.id(), now).is_none());
        assert!(sessions.find("mine", uuid::Uuid::new_v4(), now).is_none());
        assert_eq!(sessions.owned_by("mine").len(), 1);
        assert!(sessions.owned_by("other").is_empty());
    }

    #[test]
    fn a_result_disappears_after_a_minute() {
        let sessions = AppDictations::default();
        let done = session("mine");
        sessions.insert(done.clone());
        assert!(done.done("Synthetic text".into()));
        let now = Instant::now();
        assert!(sessions.find("mine", done.id(), now).is_some());
        assert!(sessions
            .find("mine", done.id(), now + session::RESULT_LIFETIME)
            .is_none());
    }

    #[test]
    fn a_user_cancel_pauses_only_that_app() {
        let sessions = AppDictations::default();
        let mine = session("mine");
        sessions.insert(mine.clone());
        assert!(mine.cancel(CancelReason::ByUser));
        let now = Instant::now();
        assert!(sessions.paused_by_user("mine", now) && !sessions.paused_by_user("other", now));
    }

    #[test]
    fn revoking_one_app_leaves_the_others() {
        let sessions = AppDictations::default();
        let (mine, other) = (session("mine"), session("other"));
        sessions.insert(mine.clone());
        sessions.insert(other.clone());
        assert_eq!(
            sessions
                .take_owned_by(Some("mine"))
                .iter()
                .map(AppSession::id)
                .collect::<Vec<_>>(),
            [mine.id()]
        );
        let now = Instant::now();
        assert!(sessions.find("mine", mine.id(), now).is_none());
        assert!(sessions.find("other", other.id(), now).is_some());
        assert_eq!(sessions.take_owned_by(None).len(), 1);
    }
}
