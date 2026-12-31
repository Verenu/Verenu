//! The app's side of a sync that is much bigger than normal (see `catch_up`): what the Sync page
//! shows of it, and the one notification.

use super::*;
use crate::sync::catch_up::{self, View};

/// Whatever is over sooner shows neither a bar nor a notification.
const WORTH_SHOWING_MS: i64 = 2000;
/// How long the page says that it is done.
const DONE_FOR: Duration = Duration::from_secs(6);

pub(crate) struct Shown { started: i64, view: View }

impl Shown {
    /// A new link starts from what was last saved, which can be a moment older than what is on screen.
    fn update(&mut self, started: i64, mut view: View) {
        if started == self.started && !view.done { view.percent = view.percent.map(|percent| percent.max(self.view.percent.unwrap_or(0))); }
        *self = Self { started, view };
    }
}

impl SyncManager {
    pub(super) fn catch_up_of(&self, peer: &str) -> Option<View> {
        self.inner.catching_up.lock().expect("catching up lock").get(peer).map(|shown| shown.view)
    }

    /// A sync that is much bigger than normal is running. Starting over would only make it longer.
    #[cfg(lean_tray)]
    pub(crate) fn is_catching_up(&self) -> bool {
        self.inner.catching_up.lock().expect("catching up lock").iter().any(|(peer, shown)| !shown.view.done && self.inner.links.has(peer))
    }

    pub(super) fn show_catch_up(&self, peer: &str, started: i64, view: View) {
        let now = sync_store::now_ms();
        let busy: Vec<String> = {
            let mut all = self.inner.catching_up.lock().expect("catching up lock");
            if view.done {
                // It never got as far as the page.
                if all.remove(peer).is_none() { return; }
                all.insert(peer.to_string(), Shown { started, view });
            } else {
                // A clock that was set back must not hide it for hours.
                if (0..WORTH_SHOWING_MS).contains(&(now - started)) { return; }
                all.entry(peer.to_string()).or_insert(Shown { started, view }).update(started, view);
            }
            all.iter().filter(|(_, shown)| !shown.view.done).map(|(peer, _)| peer.clone()).collect()
        };
        self.emit_catch_up(peer);
        if view.done { self.end_catch_up(peer, started, now); } else { self.tell_of_catch_up(peer, started, &busy, now); }
    }

    fn emit_catch_up(&self, peer: &str) {
        let _ = self.inner.app.emit("verenu:sync-catch-up", serde_json::json!({ "uuid": peer, "catch_up": self.catch_up_of(peer) }));
    }

    fn end_catch_up(&self, peer: &str, started: i64, now: i64) {
        if let Ok(conn) = self.lock_db() { let _ = catch_up::note_end(&conn, peer, now); }
        let (manager, peer) = (self.clone(), peer.to_string());
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(DONE_FOR).await;
            {
                let mut all = manager.inner.catching_up.lock().expect("catching up lock");
                if !all.get(&peer).is_some_and(|shown| shown.view.done && shown.started == started) { return; }
                all.remove(&peer);
            }
            manager.emit_catch_up(&peer);
        });
    }

    fn tell_of_catch_up(&self, peer: &str, started: i64, busy: &[String], now: i64) {
        {
            let mut told = self.inner.catch_ups_told.lock().expect("catch-ups told lock");
            if told.insert(peer.to_string(), started) == Some(started) { return; }
        }
        let name = {
            let Ok(conn) = self.lock_db() else { return };
            match catch_up::should_tell(&conn, peer, started, busy, now) {
                Ok(true) => sync_store::get_peer(&conn, peer).ok().flatten().map(|peer| peer.name).unwrap_or_default(),
                Ok(false) => return,
                Err(error) => { log::warn!("sync: could not note a notification: {error:#}"); return; }
            }
        };
        // Android asks its own window, which this one cannot see.
        let seen = cfg!(desktop) && self.inner.app.get_webview_window("main").is_some_and(|window| window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false));
        log::info!("sync: catching up with {peer}, much more than normal{}", if seen { "" } else { ", sending a notification" });
        if !seen { crate::system::notify::notify_catch_up(&self.inner.app, &name); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_link_does_not_move_it_back() {
        let view = |percent| View { percent, records: 10, done: false };
        let mut shown = Shown { started: 7, view: view(Some(40)) };
        shown.update(7, view(Some(38)));
        assert_eq!(shown.view.percent, Some(40));
        shown.update(7, view(None));
        assert_eq!(shown.view.percent, None);
        shown.update(9, view(Some(1)));
        assert_eq!(shown.view.percent, Some(1));
    }
}
