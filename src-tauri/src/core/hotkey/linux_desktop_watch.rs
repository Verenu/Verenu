//! Decides when the desktop's shortcut bindings need a full check.
//!
//! Hyprland announces config reloads on its event socket, but not bindings
//! that are added or removed at runtime. Those still need a periodic read, so
//! each period costs one socket request, and the full check runs only when the
//! answer differs from the last settled one.
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader, Split};
use tokio::net::UnixStream;
use tokio::sync::Notify;

const CHECK_PERIOD: Duration = Duration::from_secs(5);
/// Used only while a gesture, dictation, or overdue check is outstanding.
const BUSY_PERIOD: Duration = Duration::from_millis(100);

pub(super) struct DesktopWatch {
    socket: Option<PathBuf>,
    events: Option<Split<BufReader<UnixStream>>>,
    reloaded: bool,
    settled: Option<Vec<u8>>,
    checking: Option<Vec<u8>>,
    next_check: Instant,
}

impl DesktopWatch {
    pub(super) async fn new(socket: Option<PathBuf>) -> Self {
        let mut watch = Self {
            socket,
            events: None,
            reloaded: false,
            settled: None,
            checking: None,
            next_check: Instant::now() + CHECK_PERIOD,
        };
        watch.connect().await;
        watch
    }

    async fn connect(&mut self) {
        let Some(socket) = &self.socket else { return };
        self.events = UnixStream::connect(socket).await.ok()
            .map(|stream| BufReader::new(stream).split(b'\n'));
    }

    /// Returns when a check is due, `wake` fires, or, while `gesture_pending`,
    /// after a short delay. Safe to cancel: all progress lives in `self`.
    pub(super) async fn wait(&mut self, wake: &Notify, gesture_pending: bool) {
        let mut until = self.next_check;
        // An overdue check means a dictation is holding it back.
        if gesture_pending || self.due() { until = Instant::now() + BUSY_PERIOD; }
        loop {
            tokio::select! {
                _ = wake.notified() => return,
                _ = tokio::time::sleep_until(until.into()) => return,
                reloaded = next_event(&mut self.events) => match reloaded {
                    Some(true) => {
                        self.reloaded = true;
                        self.next_check = Instant::now();
                        return;
                    }
                    Some(false) => {}
                    // Events may be missed from here on. The next check reconnects.
                    None => self.events = None,
                },
            }
        }
    }

    pub(super) fn due(&self) -> bool {
        Instant::now() >= self.next_check
    }

    /// Schedules the next check and reports whether this one must be a full
    /// check. Without a settled answer or a live event stream it always is.
    pub(super) async fn needs_full_check(&mut self, read: impl FnOnce() -> Option<Vec<u8>>) -> bool {
        self.next_check = Instant::now() + CHECK_PERIOD;
        let desktop = read();
        let connected = self.events.is_some();
        if !connected { self.connect().await; }
        let reloaded = std::mem::take(&mut self.reloaded);
        if connected && !reloaded && desktop.is_some() && desktop == self.settled { return false; }
        self.settled = None;
        self.checking = desktop;
        true
    }

    /// Ends a full check that found nothing to change. The answer only counts
    /// as settled if the desktop reads the same before and after it, so a
    /// binding that changes during the check is not missed.
    pub(super) fn settle(&mut self, desktop: Option<Vec<u8>>) {
        let checking = self.checking.take();
        if desktop == checking { self.settled = desktop; }
    }
}

/// `Some(true)` for a config reload, `None` once the stream has ended.
async fn next_event(events: &mut Option<Split<BufReader<UnixStream>>>) -> Option<bool> {
    match events {
        // Window titles can hold invalid UTF-8, so events stay as bytes.
        Some(events) => events.next_segment().await.ok().flatten()
            .map(|event| event.starts_with(b"configreloaded>>")),
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use tokio::io::AsyncWriteExt;
    use tokio::net::UnixListener;

    fn socket(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("verenu-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    async fn settled_watch(name: &str) -> (DesktopWatch, UnixListener, UnixStream) {
        let path = socket(name);
        let listener = UnixListener::bind(&path).unwrap();
        let mut watch = DesktopWatch::new(Some(path)).await;
        let (desktop, _) = listener.accept().await.unwrap();
        assert!(watch.needs_full_check(|| Some(b"binds".to_vec())).await);
        watch.settle(Some(b"binds".to_vec()));
        (watch, listener, desktop)
    }

    #[tokio::test]
    async fn an_idle_period_costs_one_read_and_no_full_check() {
        let (mut watch, _listener, _desktop) = settled_watch("idle").await;
        let reads = Cell::new(0);
        for _ in 0..720 {
            let full = watch.needs_full_check(|| { reads.set(reads.get() + 1); Some(b"binds".to_vec()) }).await;
            assert!(!full);
        }
        assert_eq!(reads.get(), 720);
    }

    #[tokio::test]
    async fn added_removed_or_unreadable_bindings_need_a_full_check() {
        for answer in [Some(b"binds, one more".to_vec()), Some(b"bind".to_vec()), None] {
            let (mut watch, _listener, _desktop) = settled_watch("changed").await;
            assert!(watch.needs_full_check(|| answer).await);
            // Still unresolved, so the next period must look again.
            assert!(watch.needs_full_check(|| Some(b"binds".to_vec())).await);
        }
    }

    #[tokio::test]
    async fn a_reload_is_due_at_once_even_when_the_bindings_look_the_same() {
        let (mut watch, _listener, mut desktop) = settled_watch("reload").await;
        desktop.write_all(b"activewindow>>\xff,title\nconfigreloaded>>\n").await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), watch.wait(&Notify::new(), false)).await.unwrap();
        assert!(watch.due());
        assert!(watch.needs_full_check(|| Some(b"binds".to_vec())).await);
        assert!(!watch.due());
    }

    #[tokio::test]
    async fn other_desktop_events_do_not_trigger_a_check() {
        let (mut watch, _listener, mut desktop) = settled_watch("other").await;
        desktop.write_all(b"openwindow>>1,1,a,configreloaded>>\nworkspace>>2\n").await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(200), watch.wait(&Notify::new(), false)).await.is_err());
        assert!(!watch.due());
    }

    #[tokio::test]
    async fn a_dropped_event_stream_reconnects_and_forces_a_full_check() {
        let (mut watch, listener, desktop) = settled_watch("dropped").await;
        drop(desktop);
        let _ = tokio::time::timeout(Duration::from_millis(200), watch.wait(&Notify::new(), false)).await;
        assert!(watch.events.is_none());
        assert!(watch.needs_full_check(|| Some(b"binds".to_vec())).await);
        let (mut desktop, _) = listener.accept().await.unwrap();
        desktop.write_all(b"configreloaded>>\n").await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), watch.wait(&Notify::new(), false)).await.unwrap();
        assert!(watch.due());
    }

    #[tokio::test]
    async fn without_an_event_socket_every_period_is_a_full_check() {
        let mut watch = DesktopWatch::new(None).await;
        for _ in 0..3 {
            assert!(watch.needs_full_check(|| Some(b"binds".to_vec())).await);
            watch.settle(Some(b"binds".to_vec()));
        }
    }

    #[tokio::test]
    async fn a_binding_that_changes_during_a_check_is_checked_again() {
        let (mut watch, _listener, _desktop) = settled_watch("race").await;
        assert!(watch.needs_full_check(|| Some(b"changed".to_vec())).await);
        watch.settle(Some(b"changed twice".to_vec()));
        assert!(watch.needs_full_check(|| Some(b"changed twice".to_vec())).await);
        watch.settle(Some(b"changed twice".to_vec()));
        assert!(!watch.needs_full_check(|| Some(b"changed twice".to_vec())).await);
    }

    #[tokio::test]
    async fn a_wake_or_pending_gesture_returns_early() {
        let (mut watch, _listener, _desktop) = settled_watch("wake").await;
        let wake = Notify::new();
        wake.notify_one();
        tokio::time::timeout(Duration::from_secs(2), watch.wait(&wake, false)).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), watch.wait(&wake, true)).await.unwrap();
        assert!(!watch.due());
    }
}
