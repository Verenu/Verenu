#[cfg(any(test, windows, target_os = "linux"))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MediaPlaybackState {
    Closed,
    Opened,
    Changing,
    Stopped,
    Playing,
    Paused,
}

#[cfg(any(test, windows))]
pub(crate) fn should_pause_for_dictation(state: MediaPlaybackState) -> bool {
    matches!(state, MediaPlaybackState::Playing)
}

#[cfg(any(test, windows))]
pub(crate) fn should_resume_after_dictation(state: MediaPlaybackState) -> bool {
    !matches!(
        state,
        MediaPlaybackState::Stopped | MediaPlaybackState::Closed
    )
}

/// What happened to a player since Verenu paused it. Whoever started or stopped it since then
/// decides what it does next, not Verenu.
#[cfg(any(test, windows, target_os = "linux"))]
#[derive(Default)]
pub(crate) struct PausedMedia {
    paused: bool,
    touched: bool,
}

#[cfg(any(test, windows, target_os = "linux"))]
impl PausedMedia {
    /// Players may still report that they play until the pause arrives, so that does not count.
    pub(crate) fn now(&mut self, state: MediaPlaybackState) {
        match state {
            MediaPlaybackState::Paused => self.paused = true,
            MediaPlaybackState::Opened | MediaPlaybackState::Changing => {}
            _ => self.touched |= self.paused,
        }
    }

    pub(crate) fn may_resume(&self) -> bool {
        !self.touched
    }
}

pub struct DictationMediaPauseGuard {
    generation: Option<u64>,
}

impl DictationMediaPauseGuard {
    pub fn new() -> Self {
        Self {
            generation: platform::active_generation(),
        }
    }
}

impl Drop for DictationMediaPauseGuard {
    fn drop(&mut self) {
        if let Some(generation) = self.generation.take() {
            end_dictation_media_pause_if_current(generation);
        }
    }
}

#[cfg(any(test, windows))]
fn guard_owns_active_pause(is_active: bool, active_generation: u64, guard_generation: u64) -> bool {
    is_active && active_generation == guard_generation
}

#[cfg(windows)]
mod platform {
    use super::{should_pause_for_dictation, should_resume_after_dictation, MediaPlaybackState, PausedMedia};
    use std::sync::{Arc, Mutex, MutexGuard};
    use windows::core::Interface;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    struct PauseState {
        generation: u64,
        paused_sessions: Vec<PausedSession>,
        is_active: bool,
        /// Another device asked this one to be quiet.
        others: bool,
    }

    impl PauseState {
        fn wants_silence(&self) -> bool {
            self.is_active || self.others
        }

        /// What to resume now that one reason for silence is gone.
        fn released(&mut self) -> Vec<PausedSession> {
            if self.wants_silence() { Vec::new() } else { std::mem::take(&mut self.paused_sessions) }
        }
    }

    struct PausedSession {
        source_app_id: String,
        session: GlobalSystemMediaTransportControlsSession,
        seen: Arc<Mutex<PausedMedia>>,
        watch: Option<i64>,
    }

    impl PausedSession {
        fn may_resume(&self) -> bool {
            self.seen.lock().unwrap_or_else(|err| err.into_inner()).may_resume()
        }
    }

    impl Drop for PausedSession {
        fn drop(&mut self) {
            if let Some(watch) = self.watch.take() {
                let _ = self.session.RemovePlaybackInfoChanged(watch);
            }
        }
    }

    static PAUSE_STATE: Mutex<PauseState> = Mutex::new(PauseState {
        generation: 0,
        paused_sessions: Vec::new(),
        is_active: false,
        others: false,
    });

    /// WinRT session APIs require the calling thread to be in a COM apartment.
    /// `spawn_blocking` hands these closures a fresh thread-pool thread, which
    /// has no apartment by default, so each closure must init its own.
    struct ComGuard(bool);

    impl ComGuard {
        fn new() -> Self {
            let initialized = unsafe {
                windows::Win32::System::Com::CoInitializeEx(
                    None,
                    windows::Win32::System::Com::COINIT_MULTITHREADED,
                )
            }
            .is_ok();
            ComGuard(initialized)
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    windows::Win32::System::Com::CoUninitialize();
                }
            }
        }
    }

    fn pause_state() -> MutexGuard<'static, PauseState> {
        PAUSE_STATE.lock().unwrap_or_else(|poisoned| {
            log::warn!("media pause state lock was poisoned; recovering");
            poisoned.into_inner()
        })
    }

    pub fn begin() {
        {
            let mut state = pause_state();
            state.generation = state.generation.wrapping_add(1);
            state.is_active = true;
        }
        pause_soon();
    }

    fn pause_soon() {
        tauri::async_runtime::spawn_blocking(move || {
            let _com_guard = ComGuard::new();
            if let Err(err) = pause_playing_sessions() {
                log::warn!("media pause: failed to inspect or pause sessions: {err}");
            }
        });
    }

    fn restore_soon(sessions: Vec<PausedSession>) {
        if sessions.is_empty() {
            return;
        }
        tauri::async_runtime::spawn_blocking(move || {
            let _com_guard = ComGuard::new();
            restore_sessions(sessions)
        });
    }

    pub fn end() {
        let sessions = {
            let mut state = pause_state();
            state.generation = state.generation.wrapping_add(1);
            state.is_active = false;
            state.released()
        };
        restore_soon(sessions);
    }

    pub fn active_generation() -> Option<u64> {
        let state = pause_state();
        state.is_active.then_some(state.generation)
    }

    pub fn end_if_current(generation: u64) {
        let sessions = {
            let mut state = pause_state();
            if !super::guard_owns_active_pause(state.is_active, state.generation, generation) {
                return;
            }
            state.generation = state.generation.wrapping_add(1);
            state.is_active = false;
            state.released()
        };
        restore_soon(sessions);
    }

    pub fn hold_for_others(quiet: bool) {
        let sessions = {
            let mut state = pause_state();
            state.others = quiet;
            state.released()
        };
        if quiet { pause_soon() } else { restore_soon(sessions) }
    }

    pub fn release_on_exit() {
        let sessions = {
            let mut state = pause_state();
            (state.is_active, state.others) = (false, false);
            state.released()
        };
        if sessions.is_empty() {
            return;
        }
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _com_guard = ComGuard::new();
            restore_sessions(sessions);
            let _ = done.send(());
        });
        let _ = finished.recv_timeout(std::time::Duration::from_secs(1));
    }

    /// Windows does not say which program a media session belongs to in a way that can be matched
    /// to who records, so any other program that uses a microphone counts as a call.
    fn another_app_records() -> windows::core::Result<bool> {
        use windows::Win32::Media::Audio::{
            eCapture, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
            IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
        };
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let devices = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
            for index in 0..devices.GetCount()? {
                let sessions = devices.Item(index)?.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
                for index in 0..sessions.GetCount()? {
                    let session = sessions.GetSession(index)?;
                    if session.GetState()? == AudioSessionStateActive
                        && session.cast::<IAudioSessionControl2>()?.GetProcessId()? != std::process::id()
                    {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn pause_playing_sessions() -> windows::core::Result<()> {
        // Only what another device asked for looks for calls. A dictation here keeps its own rules.
        if !pause_state().is_active && another_app_records().unwrap_or(true) {
            log::debug!("media pause: another app may be in a call, so sound is only muted");
            return Ok(());
        }
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.get()?;
        let sessions = manager.GetSessions()?;
        let total = sessions.Size()?;
        let mut inspected = 0_u32;
        let mut paused = 0_u32;

        for index in 0..total {
            if !pause_state().wants_silence() {
                break;
            }

            let session = match sessions.GetAt(index) {
                Ok(session) => session,
                Err(err) => {
                    log::debug!("media pause: failed to read session index={index}: {err}");
                    continue;
                }
            };
            inspected += 1;

            let state = match playback_state(&session) {
                Ok(state) => state,
                Err(err) => {
                    log::debug!("media pause: failed to read playback state: {err}");
                    continue;
                }
            };
            if !should_pause_for_dictation(state) {
                continue;
            }

            let source_app_id = session
                .SourceAppUserModelId()
                .map(|value| value.to_string_lossy())
                .unwrap_or_else(|_| "unknown".to_string());

            // Watched from before the pause, so nothing the person does after it is missed.
            let seen = Arc::new(Mutex::new(PausedMedia::default()));
            let watch = session.PlaybackInfoChanged(&TypedEventHandler::new({
                let seen = seen.clone();
                move |session: windows::core::Ref<'_, GlobalSystemMediaTransportControlsSession>, _| {
                    if let Some(state) = session.as_ref().and_then(|session| playback_state(session).ok()) {
                        seen.lock().unwrap_or_else(|err| err.into_inner()).now(state);
                    }
                    Ok(())
                }
            })).ok();
            let held = PausedSession { source_app_id: source_app_id.clone(), session: session.clone(), seen, watch };

            match session.TryPauseAsync() {
                Ok(operation) => match operation.get() {
                    Ok(true) => {
                        paused += 1;
                        log::debug!("media pause: paused source_app_id={source_app_id}");
                        if let Some(late) = store_paused_session(held) {
                            restore_session(late, true);
                        }
                    }
                    Ok(false) => {
                        log::debug!(
                            "media pause: session rejected pause source_app_id={source_app_id}"
                        );
                    }
                    Err(err) => {
                        log::debug!(
                                "media pause: pause command failed source_app_id={source_app_id}: {err}"
                            );
                    }
                },
                Err(err) => {
                    log::debug!(
                        "media pause: failed to create pause command source_app_id={source_app_id}: {err}"
                    );
                }
            }
        }

        log::debug!("media pause: inspected={inspected} paused={paused}");
        Ok(())
    }

    /// Hands the session back when silence is no longer wanted.
    fn store_paused_session(session: PausedSession) -> Option<PausedSession> {
        let mut state = pause_state();
        if !state.wants_silence() {
            return Some(session);
        }
        // Once someone plays it again and the next dictation pauses it, only the last pause counts.
        state.paused_sessions.retain(|earlier| earlier.session != session.session && earlier.may_resume());
        state.paused_sessions.push(session);
        None
    }

    fn restore_sessions(sessions: Vec<PausedSession>) {
        let total = sessions.len();
        let mut resumed = 0_usize;

        for session in sessions {
            if restore_session(session, false) {
                resumed += 1;
            }
        }

        log::debug!("media pause: restore attempted={total} resumed={resumed}");
    }

    fn restore_session(session: PausedSession, force: bool) -> bool {
        if !force {
            if !session.may_resume() {
                return false;
            }
            match playback_state(&session.session) {
                Ok(state) if should_resume_after_dictation(state) => {}
                Ok(_) => return false,
                Err(err) => {
                    log::debug!(
                        "media pause: failed to read restore state source_app_id={}: {err}",
                        session.source_app_id
                    );
                    return false;
                }
            }
        }

        match session.session.TryPlayAsync() {
            Ok(operation) => match operation.get() {
                Ok(true) => {
                    log::debug!(
                        "media pause: resumed source_app_id={}",
                        session.source_app_id
                    );
                    true
                }
                Ok(false) => {
                    log::debug!(
                        "media pause: session rejected resume source_app_id={}",
                        session.source_app_id
                    );
                    false
                }
                Err(err) => {
                    log::debug!(
                        "media pause: resume command failed source_app_id={}: {err}",
                        session.source_app_id
                    );
                    false
                }
            },
            Err(err) => {
                log::debug!(
                    "media pause: failed to create resume command source_app_id={}: {err}",
                    session.source_app_id
                );
                false
            }
        }
    }

    fn playback_state(
        session: &GlobalSystemMediaTransportControlsSession,
    ) -> windows::core::Result<MediaPlaybackState> {
        let status = session.GetPlaybackInfo()?.PlaybackStatus()?;
        Ok(match status {
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed => {
                MediaPlaybackState::Closed
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Opened => {
                MediaPlaybackState::Opened
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Changing => {
                MediaPlaybackState::Changing
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped => {
                MediaPlaybackState::Stopped
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing => {
                MediaPlaybackState::Playing
            }
            GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused => {
                MediaPlaybackState::Paused
            }
            _ => MediaPlaybackState::Stopped,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};
        use windows::Media::Playback::MediaPlayer;
        use windows::Media::{
            MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
            SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
        };

        fn soon(what: &str, check: impl Fn() -> bool) {
            let started = Instant::now();
            while !check() {
                assert!(started.elapsed() < Duration::from_secs(10), "{what}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }

        fn listed(state: MediaPlaybackState) -> bool {
            let sessions = || -> windows::core::Result<bool> {
                let sessions = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.get()?.GetSessions()?;
                Ok((0..sessions.Size()?).any(|index| sessions.GetAt(index).and_then(|session| playback_state(&session)).is_ok_and(|now| now == state)))
            };
            sessions().unwrap()
        }

        /// Registers a player with Windows. Only in CI, because it would also pause what plays on a real desktop.
        #[test]
        fn a_real_media_session_is_paused_and_only_resumed_when_nobody_touched_it() {
            if std::env::var_os("CI").is_none() {
                return;
            }
            let _com = ComGuard::new();
            let player = MediaPlayer::new().unwrap();
            player.CommandManager().unwrap().SetIsEnabled(false).unwrap();
            let controls = player.SystemMediaTransportControls().unwrap();
            let show = |status| controls.SetPlaybackStatus(status).unwrap();
            controls.SetIsEnabled(true).unwrap();
            controls.SetIsPlayEnabled(true).unwrap();
            controls.SetIsPauseEnabled(true).unwrap();
            let display = controls.DisplayUpdater().unwrap();
            display.SetType(MediaPlaybackType::Music).unwrap();
            display.MusicProperties().unwrap().SetTitle(&"Fixture".into()).unwrap();
            display.Update().unwrap();
            let plays = Arc::new(AtomicUsize::new(0));
            controls.ButtonPressed(&TypedEventHandler::new({
                let plays = plays.clone();
                move |controls: windows::core::Ref<'_, SystemMediaTransportControls>, pressed: windows::core::Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                    let controls = controls.ok()?;
                    match pressed.ok()?.Button()? {
                        SystemMediaTransportControlsButton::Play => {
                            plays.fetch_add(1, Ordering::SeqCst);
                            controls.SetPlaybackStatus(MediaPlaybackStatus::Playing)
                        }
                        SystemMediaTransportControlsButton::Pause => controls.SetPlaybackStatus(MediaPlaybackStatus::Paused),
                        _ => Ok(()),
                    }
                }
            })).unwrap();
            show(MediaPlaybackStatus::Playing);
            soon("Windows lists the player", || listed(MediaPlaybackState::Playing));
            assert!(!another_app_records().unwrap());

            let quiet = |on: bool| {
                let sessions = {
                    let mut state = pause_state();
                    state.others = on;
                    state.released()
                };
                if on { pause_playing_sessions().unwrap() } else { restore_sessions(sessions) }
            };
            quiet(true);
            soon("it pauses", || listed(MediaPlaybackState::Paused));
            quiet(false);
            soon("it plays on", || listed(MediaPlaybackState::Playing));
            assert_eq!(plays.load(Ordering::SeqCst), 1);

            quiet(true);
            for (by_hand, state) in [(MediaPlaybackStatus::Playing, MediaPlaybackState::Playing), (MediaPlaybackStatus::Paused, MediaPlaybackState::Paused)] {
                soon("it is paused or played", || !listed(state));
                show(by_hand);
                soon("Windows passes that on", || listed(state));
            }
            std::thread::sleep(Duration::from_millis(500));
            quiet(false);
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(plays.load(Ordering::SeqCst), 1, "played and paused by hand");
            assert!(listed(MediaPlaybackState::Paused));
        }
    }
}

#[cfg(target_os = "linux")]
#[path = "media_control_linux.rs"]
mod platform;

#[cfg(target_os = "android")]
mod platform {
    pub fn begin() {}
    pub fn end() {}
    pub fn active_generation() -> Option<u64> {
        None
    }
    pub fn end_if_current(_generation: u64) {}
    pub fn hold_for_others(quiet: bool) {
        crate::system::volume::update_android_media_pause(quiet);
    }
    pub fn release_on_exit() {
        hold_for_others(false);
    }
}

// macOS lets no app see or pause what another one plays. The media key only toggles, so it would
// also start what someone paused.
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
mod platform {
    pub fn begin() {}
    pub fn end() {}
    pub fn active_generation() -> Option<u64> {
        None
    }
    pub fn end_if_current(_generation: u64) {}
    pub fn hold_for_others(_quiet: bool) {}
    pub fn release_on_exit() {}
}

pub fn begin_dictation_media_pause() {
    platform::begin();
}

pub fn end_dictation_media_pause() {
    platform::end();
}

/// Pauses what plays here while another device wants silence, then resumes only that.
pub(crate) fn pause_for_others(quiet: bool) {
    platform::hold_for_others(quiet);
}

pub(crate) fn resume_on_exit() {
    platform::release_on_exit();
}

fn end_dictation_media_pause_if_current(generation: u64) {
    platform::end_if_current(generation);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_playing_sessions_are_paused() {
        assert!(should_pause_for_dictation(MediaPlaybackState::Playing));
        assert!(!should_pause_for_dictation(MediaPlaybackState::Paused));
        assert!(!should_pause_for_dictation(MediaPlaybackState::Stopped));
        assert!(!should_pause_for_dictation(MediaPlaybackState::Closed));
    }

    #[test]
    fn what_someone_starts_or_stops_after_the_pause_stays_theirs() {
        use MediaPlaybackState::*;
        let resumes = |seen: &[MediaPlaybackState]| {
            let mut media = PausedMedia::default();
            seen.iter().for_each(|state| media.now(*state));
            media.may_resume()
        };
        assert!(resumes(&[]), "some players report nothing");
        assert!(resumes(&[Playing, Changing, Paused, Paused]), "the pause took a moment");
        assert!(!resumes(&[Paused, Playing]));
        assert!(!resumes(&[Paused, Playing, Paused]), "played and paused by hand");
        assert!(!resumes(&[Paused, Stopped]));
        assert!(!resumes(&[Paused, Closed]));
    }

    #[test]
    fn older_guard_cannot_end_a_newer_media_pause() {
        assert!(guard_owns_active_pause(true, 7, 7));
        assert!(!guard_owns_active_pause(true, 8, 7));
        assert!(!guard_owns_active_pause(false, 7, 7));
    }

    #[test]
    fn resume_is_skipped_only_for_terminal_sessions() {
        assert!(should_resume_after_dictation(MediaPlaybackState::Paused));
        assert!(should_resume_after_dictation(MediaPlaybackState::Playing));
        assert!(should_resume_after_dictation(MediaPlaybackState::Changing));
        assert!(should_resume_after_dictation(MediaPlaybackState::Opened));
        assert!(!should_resume_after_dictation(MediaPlaybackState::Stopped));
        assert!(!should_resume_after_dictation(MediaPlaybackState::Closed));
    }
}
