//! Answers one question: has the user touched the keyboard or mouse since
//! Verenu's last paste?
//!
//! Some apps, terminals above all, never show the text around the caret. If
//! nothing was touched since the last paste, the caret is still right after it
//! and Verenu can rely on what it inserted. This module knows only *when* input
//! happened. It never learns which key or where the pointer was, and it watches
//! only between a paste and the next one, for at most ten minutes. After a window
//! closed or a dictation ended, `lean_tray` also asks once for the next pause.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Input closer together than this counts as one burst.
const BURST_GAP: Duration = Duration::from_millis(100);
/// The dictation shortcut is input too. Bursts this close to it are the
/// shortcut itself: its modifiers go down first and its keys come up after.
const SHORTCUT_BEFORE: Duration = Duration::from_millis(600);
const SHORTCUT_AFTER: Duration = Duration::from_millis(400);
const WATCH_LIMIT: Duration = Duration::from_secs(600);
const MAX_BURSTS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinceLastPaste {
    /// No input except the dictation shortcut.
    Quiet,
    Touched,
    /// This system cannot tell.
    Unknown,
}

#[derive(Debug, Default)]
struct Watch {
    armed_at: Option<Instant>,
    /// The system has reported "no input" at least once since the paste, so its
    /// silence can be believed.
    heard: bool,
    /// Start and end of each burst. The last one is open while input goes on.
    bursts: Vec<(Instant, Option<Instant>)>,
    shortcuts: Vec<Instant>,
}

impl Watch {
    fn arm(&mut self, now: Instant) {
        *self = Watch {
            armed_at: Some(now),
            ..Watch::default()
        };
    }

    fn expired(&self, now: Instant) -> bool {
        self.armed_at
            .is_none_or(|at| now.saturating_duration_since(at) > WATCH_LIMIT)
    }

    fn input_started(&mut self, at: Instant) {
        let Some(armed) = self.armed_at else { return };
        if let Some(last) = self.bursts.last_mut() {
            if last
                .1
                .is_none_or(|end| at.saturating_duration_since(end) <= BURST_GAP)
            {
                last.1 = None;
                return;
            }
        }
        if self.bursts.len() < MAX_BURSTS {
            self.bursts.push((at.max(armed), None));
        }
    }

    fn input_ended(&mut self, at: Instant) {
        if let Some(last) = self.bursts.last_mut() {
            if last.1.is_none() {
                last.1 = Some(at.max(last.0));
            }
        }
    }

    fn shortcut(&mut self, at: Instant) {
        if self.armed_at.is_some() && self.shortcuts.len() < MAX_BURSTS {
            self.shortcuts.push(at);
        }
    }

    fn answer(&self, now: Instant) -> SinceLastPaste {
        if self.armed_at.is_none() {
            return SinceLastPaste::Unknown;
        }
        let unheard = !self.heard
            && now.saturating_duration_since(self.armed_at.unwrap_or(now)) > BURST_GAP * 3;
        if unheard || self.expired(now) || self.bursts.len() >= MAX_BURSTS {
            return SinceLastPaste::Touched;
        }
        let own = |(start, end): &(Instant, Option<Instant>)| {
            let end = end.unwrap_or(now);
            self.shortcuts
                .iter()
                .any(|at| *start + SHORTCUT_BEFORE >= *at && end <= *at + SHORTCUT_AFTER)
        };
        if self.bursts.iter().all(own) {
            SinceLastPaste::Quiet
        } else {
            SinceLastPaste::Touched
        }
    }
}

fn watch() -> &'static Mutex<Watch> {
    static WATCH: OnceLock<Mutex<Watch>> = OnceLock::new();
    WATCH.get_or_init(Mutex::default)
}

fn with_watch<T>(f: impl FnOnce(&mut Watch) -> T) -> T {
    f(&mut watch().lock().unwrap_or_else(|e| e.into_inner()))
}

/// Call right after a paste. Starts watching for input.
pub fn paste_finished() {
    if system::start() {
        with_watch(|w| w.arm(Instant::now()));
        system::armed();
    }
}

/// Call for every event of the dictation shortcut, so it is not mistaken for
/// the user typing.
pub fn own_shortcut() {
    with_watch(|w| w.shortcut(Instant::now()));
}

pub fn since_last_paste() -> SinceLastPaste {
    with_watch(|w| w.answer(Instant::now()))
}

/// Returns once nobody has used the keyboard or mouse for `pause`. False when this system
/// cannot tell, or soon after `goes_on` says no. Blocks, and learns nothing but that moment.
#[cfg(lean_tray)]
pub fn wait_for_pause(pause: Duration, goes_on: impl Fn() -> bool) -> bool {
    system::wait_for_pause(pause, goes_on).unwrap_or(false)
}

/// Hyprland and other compositors tell clients when the seat goes idle and when
/// it is used again (ext-idle-notify-v1). No key or pointer data is included.
#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use std::os::fd::AsRawFd;
    use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
    use wayland_client::{
        globals::{registry_queue_init, GlobalListContents},
        Connection, Dispatch, Proxy, QueueHandle,
    };
    use wayland_protocols::ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::{self, ExtIdleNotifierV1},
    };

    struct State;

    struct Client {
        conn: Connection,
        queue: QueueHandle<State>,
        seat: WlSeat,
        notifier: ExtIdleNotifierV1,
        current: Option<ExtIdleNotificationV1>,
    }

    static CLIENT: Mutex<Option<Client>> = Mutex::new(None);

    impl Dispatch<ExtIdleNotificationV1, Instant> for State {
        fn event(
            _: &mut Self,
            _: &ExtIdleNotificationV1,
            event: ext_idle_notification_v1::Event,
            created: &Instant,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            let now = Instant::now();
            with_watch(|w| {
                // An event of an older notification says nothing about this paste.
                if w.armed_at.is_none_or(|at| at > *created) {
                    return;
                }
                match event {
                    ext_idle_notification_v1::Event::Idled => {
                        // The seat went quiet one gap ago. If that is later than
                        // the paste, something was still being used after it.
                        let quiet_from = now.checked_sub(BURST_GAP).unwrap_or(now);
                        if w.bursts.is_empty()
                            && quiet_from.saturating_duration_since(*created) > BURST_GAP / 2
                        {
                            w.input_started(*created);
                        }
                        w.input_ended(quiet_from);
                        w.heard = true;
                    }
                    ext_idle_notification_v1::Event::Resumed => w.input_started(now),
                    _ => {}
                }
            });
        }
    }
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    wayland_client::delegate_noop!(State: ignore WlSeat);
    wayland_client::delegate_noop!(State: ignore ExtIdleNotifierV1);

    /// How soon a wait that nobody needs any more ends.
    const ASK_EVERY: Duration = Duration::from_secs(1);

    struct Pause(bool);

    impl Dispatch<ExtIdleNotificationV1, ()> for Pause {
        fn event(
            state: &mut Self,
            _: &ExtIdleNotificationV1,
            event: ext_idle_notification_v1::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            state.0 = matches!(event, ext_idle_notification_v1::Event::Idled);
        }
    }
    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Pause {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    wayland_client::delegate_noop!(Pause: ignore WlSeat);
    wayland_client::delegate_noop!(Pause: ignore ExtIdleNotifierV1);

    /// A connection of its own, which ends with the answer.
    pub(super) fn wait_for_pause(pause: Duration, goes_on: impl Fn() -> bool) -> Option<bool> {
        let conn = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<Pause>(&conn).ok()?;
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
        // Older versions count a playing video as use, and would wait for its end.
        let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 2..=2, ()).ok()?;
        notifier.get_input_idle_notification(pause.as_millis() as u32, &seat, &handle, ());
        let mut state = Pause(false);
        loop {
            queue.dispatch_pending(&mut state).ok()?;
            if state.0 || !goes_on() {
                return Some(state.0);
            }
            queue.flush().ok()?;
            let Some(guard) = queue.prepare_read() else { continue };
            let mut ready = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid entry, and its descriptor lives as long as `guard`.
            if unsafe { libc::poll(&mut ready, 1, ASK_EVERY.as_millis() as i32) } > 0 {
                match guard.read() {
                    Err(wayland_client::backend::WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                    read => drop(read.ok()?),
                }
            }
        }
    }

    fn connect() -> Option<Client> {
        let conn = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let handle = queue.handle();
        let seat: WlSeat = globals.bind(&handle, 1..=1, ()).ok()?;
        let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 1..=2, ()).ok()?;
        std::thread::Builder::new()
            .name("verenu-input-activity".into())
            .spawn(move || {
                while queue.blocking_dispatch(&mut State).is_ok() {}
                // The compositor went away. The next paste connects again.
                with_watch(|w| *w = Watch::default());
                *CLIENT.lock().unwrap_or_else(|e| e.into_inner()) = None;
            })
            .ok()?;
        Some(Client {
            conn,
            queue: handle,
            seat,
            notifier,
            current: None,
        })
    }

    pub(super) fn start() -> bool {
        let mut client = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
        if client.is_none() {
            *client = connect();
        }
        client.is_some()
    }

    pub(super) fn armed() {
        let mut slot = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
        let Some(client) = slot.as_mut() else { return };
        if let Some(old) = client.current.take() {
            old.destroy();
        }
        let (gap, created) = (BURST_GAP.as_millis() as u32, Instant::now());
        // Version 2 ignores idle inhibitors, so a playing video does not hide input.
        client.current = Some(
            if client.notifier.version()
                >= ext_idle_notifier_v1::REQ_GET_INPUT_IDLE_NOTIFICATION_SINCE
            {
                client.notifier.get_input_idle_notification(
                    gap,
                    &client.seat,
                    &client.queue,
                    created,
                )
            } else {
                client
                    .notifier
                    .get_idle_notification(gap, &client.seat, &client.queue, created)
            },
        );
        let _ = client.conn.flush();
    }
}

/// Windows and macOS both answer "how long ago was the last input" in well
/// under a microsecond, so a thread asks ten times a second while watching.
#[cfg(any(windows, target_os = "macos"))]
mod system {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    static RUNNING: AtomicBool = AtomicBool::new(false);

    pub(super) fn start() -> bool {
        last_input_age().is_some()
    }

    pub(super) fn armed() {
        if RUNNING.swap(true, Ordering::AcqRel) {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("verenu-input-activity".into())
            .spawn(|| loop {
                std::thread::sleep(BURST_GAP);
                let now = Instant::now();
                let age = last_input_age();
                let done = with_watch(|w| {
                    if let (Some(age), Some(armed)) = (age, w.armed_at) {
                        w.heard = true;
                        if let Some(at) = now.checked_sub(age).filter(|at| *at > armed) {
                            if w.bursts.last().is_none_or(|b| {
                                b.1.is_none_or(|end| at > end + Duration::from_millis(20))
                            }) {
                                w.input_started(at);
                                w.input_ended(at);
                            }
                        }
                    }
                    w.expired(now)
                });
                if done {
                    RUNNING.store(false, Ordering::Release);
                    return;
                }
            });
        if spawned.is_err() {
            RUNNING.store(false, Ordering::Release);
        }
    }

    /// Asks again as soon as the pause could be over, and looks at `goes_on` in between.
    #[cfg(lean_tray)]
    pub(super) fn wait_for_pause(pause: Duration, goes_on: impl Fn() -> bool) -> Option<bool> {
        loop {
            let left = pause.saturating_sub(last_input_age()?);
            if left.is_zero() || !goes_on() {
                return Some(left.is_zero());
            }
            std::thread::sleep(left.min(Duration::from_secs(1)));
        }
    }

    #[cfg(windows)]
    fn last_input_age() -> Option<Duration> {
        use windows::Win32::System::SystemInformation::GetTickCount;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: `info` is a valid, correctly sized structure for the call.
        unsafe {
            GetLastInputInfo(&mut info)
                .as_bool()
                .then(|| Duration::from_millis(u64::from(GetTickCount().wrapping_sub(info.dwTime))))
        }
    }

    /// Key presses and mouse clicks only. Moving the pointer changes nothing.
    #[cfg(target_os = "macos")]
    fn last_input_age() -> Option<Duration> {
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
        }
        const HID_SYSTEM_STATE: i32 = 1;
        // Left, right and other mouse button down, key down.
        const EVENTS: [u32; 4] = [1, 3, 25, 10];
        EVENTS
            .iter()
            // SAFETY: a plain query with constant arguments.
            .map(|event| unsafe {
                CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, *event)
            })
            .filter(|age| age.is_finite() && *age >= 0.0)
            .min_by(f64::total_cmp)
            .map(|age| Duration::from_secs_f64(age.min(86_400.0)))
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod system {
    pub(super) fn start() -> bool {
        false
    }
    pub(super) fn armed() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn nothing_known_before_the_first_paste() {
        assert_eq!(
            Watch::default().answer(Instant::now()),
            SinceLastPaste::Unknown
        );
    }

    #[test]
    fn only_the_shortcut_counts_as_quiet() {
        let t = Instant::now();
        let mut w = Watch::default();
        w.arm(t);
        w.heard = true;
        assert_eq!(w.answer(t + ms(50)), SinceLastPaste::Quiet);
        w.input_started(t + ms(5_000));
        w.shortcut(t + ms(5_150));
        w.input_ended(t + ms(5_200));
        // Released after speaking.
        w.input_started(t + ms(9_000));
        w.shortcut(t + ms(9_010));
        w.input_ended(t + ms(9_020));
        assert_eq!(w.answer(t + ms(10_000)), SinceLastPaste::Quiet);
    }

    #[test]
    fn typing_or_clicking_is_noticed_before_and_during_a_dictation() {
        let t = Instant::now();
        for at in [1_000, 7_000] {
            let mut w = Watch::default();
            w.arm(t);
            w.heard = true;
            if at < 5_000 {
                w.input_started(t + ms(at));
                w.input_ended(t + ms(at + 40));
            }
            w.input_started(t + ms(5_000));
            w.shortcut(t + ms(5_020));
            w.input_ended(t + ms(5_050));
            if at > 5_000 {
                w.input_started(t + ms(at));
                w.input_ended(t + ms(at + 40));
            }
            assert_eq!(w.answer(t + ms(9_000)), SinceLastPaste::Touched);
        }
    }

    #[test]
    fn typing_that_runs_into_the_shortcut_is_not_hidden_by_it() {
        let t = Instant::now();
        let mut w = Watch::default();
        w.arm(t);
        w.heard = true;
        w.input_started(t + ms(2_000));
        w.shortcut(t + ms(5_000));
        w.input_ended(t + ms(5_100));
        assert_eq!(w.answer(t + ms(6_000)), SinceLastPaste::Touched);
    }

    #[test]
    fn long_watch_and_new_paste() {
        let t = Instant::now();
        let mut w = Watch::default();
        w.arm(t);
        w.heard = true;
        assert_eq!(w.answer(t + ms(601_000)), SinceLastPaste::Touched);
        w.input_started(t + ms(1));
        w.arm(t + ms(700_000));
        w.heard = true;
        assert_eq!(w.answer(t + ms(700_100)), SinceLastPaste::Quiet);
    }

    #[test]
    fn silence_from_a_system_that_never_answered_is_not_quiet() {
        let t = Instant::now();
        let mut w = Watch::default();
        w.arm(t);
        assert_eq!(w.answer(t + ms(5_000)), SinceLastPaste::Touched);
    }

    /// Watches the seat of the session it runs in and prints only whether input
    /// happened. It sends nothing.
    #[test]
    #[ignore = "needs a Wayland session"]
    fn input_activity_live() {
        #[cfg(target_os = "linux")]
        {
            let begun = Instant::now();
            assert!(!wait_for_pause(Duration::from_secs(3600), || begun.elapsed() < Duration::from_millis(1500)));
            assert!((ms(1500)..ms(4000)).contains(&begun.elapsed()), "{:?}", begun.elapsed());
        }
        paste_finished();
        for _ in 0..std::env::var("VERENU_ACTIVITY_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(5)
        {
            std::thread::sleep(Duration::from_secs(1));
            println!(
                "VERENU_ACTIVITY:{:?}:{}",
                since_last_paste(),
                with_watch(|w| w.bursts.len())
            );
        }
    }
}
