//! Keeps one [`link`] running for every paired device that can be reached.

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{oneshot, watch, Notify};

use super::*;
use crate::sync::engine::ApplySummary;
use crate::sync::link::{self, Event};

/// How long two devices that dial each other at once still count as doing so.
const SAME_MOMENT: Duration = Duration::from_secs(10);
/// Lets the writes of one action, such as a dictation, go out together.
const QUIET: Duration = Duration::from_millis(20);
const ANNOUNCE_EVERY: Duration = Duration::from_millis(300);
const GREETING_TIMEOUT: Duration = Duration::from_secs(45);

struct Running { id: u64, dialed: bool, since: Instant, handle: link::Handle }

#[derive(Default)]
struct News { waiting: ApplySummary, last: Option<Instant>, scheduled: bool }

pub(crate) struct Links {
    running: Mutex<HashMap<String, Running>>,
    next_id: AtomicU64,
    /// Moves when local data changed. Every link listens to it.
    changed: watch::Sender<u64>,
    committed: Arc<Notify>,
    /// Kept so that a reconnect can resume the last TLS session.
    client: Mutex<Option<Arc<rustls::ClientConfig>>>,
    news: Mutex<News>,
}

impl Default for Links {
    fn default() -> Self {
        Self { running: Mutex::default(), next_id: AtomicU64::new(1), changed: watch::channel(0).0, committed: Arc::default(), client: Mutex::default(), news: Mutex::default() }
    }
}

impl Links {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Running>> { self.running.lock().expect("links lock") }
    pub fn is_empty(&self) -> bool { self.lock().is_empty() }
    pub fn has(&self, peer: &str) -> bool { self.lock().contains_key(peer) }
    pub fn handle(&self, peer: &str) -> Option<link::Handle> { self.lock().get(peer).map(|link| link.handle.clone()) }
    pub fn close(&self, peer: &str) { if let Some(link) = self.lock().remove(peer) { link.handle.close(); } }
    pub fn close_all(&self) { for link in self.lock().values() { link.handle.close(); } }
    pub fn look(&self) { self.changed.send_modify(|count| *count += 1); }
    /// Something was saved that the database does not announce, such as a setting.
    pub fn check_soon(&self) { self.committed.notify_one(); }
}

impl SyncManager {
    /// Watches for commits, so that a change leaves within milliseconds and an idle app
    /// does nothing. The regular check stays as a safety net.
    pub(super) fn watch_commits(&self) -> Result<()> {
        let committed = self.inner.links.committed.clone();
        self.lock_db()?.commit_hook(Some(move || { committed.notify_one(); false }))?;
        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                manager.inner.links.committed.notified().await;
                tokio::time::sleep(QUIET).await;
                manager.check_for_changes();
            }
        });
        Ok(())
    }

    pub(super) fn link_connector(&self) -> Result<tokio_rustls::TlsConnector> {
        let mut saved = self.inner.links.client.lock().expect("link client lock");
        if saved.is_none() {
            let guard = self.inner.identity.read().expect("identity lock");
            let identity = guard.as_ref().ok_or_else(|| anyhow!("sync unavailable"))?;
            *saved = Some(transport::link_client_config(identity.cert_der().clone(), identity.tls_key())?);
        }
        Ok(transport::tls_connector(saved.clone().expect("set above")))
    }

    /// Runs a link over an authenticated connection. The receiver resolves once both
    /// devices have greeted each other, or with the reason why they could not. `None`
    /// means that another connection to the same device is kept instead.
    pub(super) fn start_link<S>(&self, peer: SyncPeer, stream: S, dialed: bool) -> Option<oneshot::Receiver<Result<()>>>
    where S: AsyncRead + AsyncWrite + Unpin + Send + 'static {
        let links = &self.inner.links;
        let id = links.next_id.fetch_add(1, Ordering::Relaxed);
        let (handle, control) = link::control();
        {
            let mut running = links.lock();
            if let Some(other) = running.get(&peer.device_uuid) {
                // A new connection normally replaces one that may be dead. When both devices
                // dialed at once, both keep the one the device with the smaller name opened.
                let crossed = other.dialed != dialed && other.since.elapsed() < SAME_MOMENT;
                if crossed && dialed != should_auto_initiate(&self.device_uuid(), &peer.device_uuid) { return None; }
                other.handle.close();
            }
            running.insert(peer.device_uuid.clone(), Running { id, dialed, since: Instant::now(), handle });
        }
        let changed = links.changed.subscribe();
        let (tell, told) = oneshot::channel();
        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            let host = ManagerHost::new(&manager.inner);
            let uuid = peer.device_uuid.as_str();
            let mut tell = Some(tell);
            let mut settled = false;
            let result = link::run(&manager.inner.db, &host, stream, uuid, dialed, changed, control, |event| match event {
                Event::Ready => {
                    manager.reset_backoff(uuid);
                    manager.set_status(uuid, PeerState::Syncing, None);
                    manager.inner.emit_devices_changed();
                    if let Some(tell) = tell.take() { let _ = tell.send(Ok(())); }
                }
                Event::Settled => {
                    settled = true;
                    if let Ok(conn) = manager.lock_db() { let _ = sync_store::mark_peer_synced(&conn, uuid, 0); }
                    manager.set_status(uuid, PeerState::Synced, None);
                }
                Event::Busy => { settled = false; manager.set_status(uuid, PeerState::Syncing, None); }
                Event::Applied(summary) => manager.announce(summary),
            }).await;
            manager.end_link(&peer, id, result, tell, settled);
        });
        Some(told)
    }

    fn end_link(&self, peer: &SyncPeer, id: u64, result: Result<()>, tell: Option<oneshot::Sender<Result<()>>>, settled: bool) {
        let uuid = peer.device_uuid.as_str();
        {
            let mut running = self.inner.links.lock();
            if running.get(uuid).is_some_and(|link| link.id != id) {
                // Another connection took over.
                if let Some(tell) = tell { let _ = tell.send(Ok(())); }
                return;
            }
            running.remove(uuid);
        }
        let greeted = tell.is_none();
        match result {
            Err(error) if !greeted => {
                log::warn!("sync: could not start a link with {}: {error:#}", peer.name);
                let message = format!("{error:#}");
                if let Ok(conn) = self.lock_db() { let _ = sync_store::mark_peer_error(&conn, uuid, &message); }
                self.set_status(uuid, PeerState::Error, Some(&message));
                if let Some(tell) = tell { let _ = tell.send(Err(error)); }
            }
            Err(error) => {
                log::info!("sync: the link with {} ended: {error:#}", peer.name);
                if !settled {
                    self.set_status(uuid, PeerState::Offline, None);
                    self.inner.pending_changes.lock().expect("pending changes lock").insert(uuid.to_string());
                }
                // Try again right away. Backoff starts if that fails.
                if let Ok(mut backoff) = self.inner.backoff.lock() { backoff.insert(uuid.to_string(), Backoff { failures: 0, next_attempt: Instant::now() }); }
            }
            Ok(()) => { if let Some(tell) = tell { let _ = tell.send(Err(anyhow!("the other device closed the connection"))); } }
        }
        self.inner.emit_devices_changed();
    }

    /// Waits for a new link to greet and, for **Sync now**, until both devices match.
    pub(super) async fn await_link(&self, peer: &str, told: Option<oneshot::Receiver<Result<()>>>, finish: bool) -> Result<()> {
        if let Some(told) = told {
            tokio::time::timeout(GREETING_TIMEOUT, told).await
                .map_err(|_| { self.inner.links.close(peer); anyhow!("the other device did not answer") })?
                .map_err(|_| anyhow!("the connection ended"))??;
        }
        if finish {
            if let Some(handle) = self.inner.links.handle(peer) { handle.flush().await?; }
        }
        Ok(())
    }

    /// Tells the pages which data changed, a few times a second at most.
    fn announce(&self, summary: &ApplySummary) {
        let mut news = self.inner.links.news.lock().expect("news lock");
        news.waiting.merge(summary.clone());
        if news.scheduled { return; }
        let due = news.last.map_or(Duration::ZERO, |last| ANNOUNCE_EVERY.saturating_sub(last.elapsed()));
        if due.is_zero() { return self.announce_now(&mut news); }
        news.scheduled = true;
        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(due).await;
            let mut news = manager.inner.links.news.lock().expect("news lock");
            news.scheduled = false;
            manager.announce_now(&mut news);
        });
    }

    fn announce_now(&self, news: &mut News) {
        let tables = std::mem::take(&mut news.waiting).touched_tables();
        news.last = Some(Instant::now());
        let _ = self.inner.app.emit("verenu:sync-data-changed", serde_json::json!({ "tables": tables }));
    }
}

/// An incoming connection that chose the link protocol. The certificate says who it is.
pub(super) async fn accept(inner: Arc<Inner>, mut tls: TlsStream<tokio::net::TcpStream>, fingerprint: String) {
    let peer = inner.db.lock().ok().and_then(|conn| sync_store::list_peers(&conn).ok())
        .and_then(|peers| peers.into_iter().find(|peer| peer.cert_fp == fingerprint));
    let Some(peer) = peer else {
        let _ = tokio::time::timeout(CONNECT_TIMEOUT, link::refuse(&mut tls)).await;
        return;
    };
    let _ = SyncManager { inner }.start_link(peer, tls, false);
}
