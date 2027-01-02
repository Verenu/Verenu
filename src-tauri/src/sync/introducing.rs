use super::*;
use crate::sync::introductions::News;

const CHECK_EVERY: Duration = Duration::from_secs(60);

impl SyncManager {
    pub(super) fn introductions(&self, peers: &[SyncPeer]) -> (Vec<Introduction>, HashMap<String, String>) {
        let Ok(conn) = self.lock_db() else { return Default::default() };
        let found = introductions::list(&conn, &self.device_uuid(), sync_store::now_ms(), |via| self.inner.links.has(via))
            .unwrap_or_else(|error| { log::warn!("sync: could not list introductions: {error:#}"); Vec::new() });
        let introduced = peers.iter().filter_map(|peer| Some((peer.device_uuid.clone(), introductions::introduced_by(&conn, &peer.device_uuid)?))).collect();
        (found, introduced)
    }

    pub fn link_through(&self, device: &str) -> Result<()> {
        let via = {
            let conn = self.lock_db()?;
            let tx = conn.unchecked_transaction()?;
            let via = introductions::agree(&tx, device, sync_store::now_ms(), |via| self.inner.links.has(via))?;
            tx.commit()?;
            via
        };
        if !self.inner.links.has(&via) { self.inner.pending_changes.lock().expect("pending changes lock").insert(via); }
        self.letters_wait();
        Ok(())
    }

    pub fn decline_link(&self, device: &str) -> Result<()> {
        {
            let conn = self.lock_db()?;
            let tx = conn.unchecked_transaction()?;
            introductions::decline(&tx, device)?;
            tx.commit()?;
        }
        self.letters_wait();
        Ok(())
    }

    fn letters_wait(&self) {
        self.inner.links.look();
        self.inner.emit_devices_changed();
    }

    pub(super) fn hear_letters(&self, news: News) {
        for (device, places) in news.linked {
            log::info!("sync: linked with {device} through another device");
            self.remember_routes(&device, &places, false);
            crate::analytics::with(&self.inner.app, |analytics| analytics.sync_event("sync_flow", "pairing_completed", "manual"));
            let manager = self.clone();
            tauri::async_runtime::spawn(async move {
                manager.update_nearby(false).await;
                let _ = manager.sync_to_peer(&device, "automatic").await;
            });
        }
        if let Some((name, via)) = news.asked {
            let seen = self.inner.app.get_webview_window("main").is_some_and(|window| window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false));
            if !seen { crate::system::notify::notify_link_request(&self.inner.app, &name, &via); }
        }
        self.letters_wait();
    }

    pub(super) fn note_meeting(&self, peer: &str) {
        let _ = self.lock_db().and_then(|conn| introductions::met(&conn, peer)).inspect_err(|error| log::warn!("sync: could not note a first meeting: {error:#}"));
        self.inner.links.look();
    }

    pub(super) fn end_old_introductions(&self) {
        {
            let mut checked = self.inner.introductions_checked.lock().expect("introductions lock");
            if checked.is_some_and(|last| last.elapsed() < CHECK_EVERY) { return; }
            *checked = Some(Instant::now());
        }
        let ended = self.lock_db().and_then(|conn| {
            let tx = conn.unchecked_transaction()?;
            let ended = introductions::expire(&tx, sync_store::now_ms())?;
            tx.commit()?;
            Ok(ended)
        });
        match ended {
            Ok((never_met, changed)) => {
                for device in &never_met {
                    self.inner.links.close(device);
                    forget_routes(&self.inner.app, device);
                }
                if changed { self.letters_wait(); }
            }
            Err(error) => log::warn!("sync: could not end old requests to link: {error:#}"),
        }
    }
}
