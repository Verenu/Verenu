//! Keeps one [`link`] running for every paired device that can be reached.

use std::collections::VecDeque;

use futures_util::stream::{FuturesUnordered, StreamExt};
use socket2::{SockRef, Socket};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{oneshot, watch, Notify, Semaphore};

use super::*;
use crate::sync::engine::ApplySummary;
use crate::sync::link::{self, Event};
use crate::sync::path;

/// The reason for a new connection while a stuck one still exists.
pub(super) const REPLACE: &str = "replace";
/// How long two devices that dial each other at once still count as doing so.
const SAME_MOMENT: Duration = Duration::from_secs(10);
/// Lets the writes of one action, such as a dictation, go out together.
const QUIET: Duration = Duration::from_millis(20);
const ANNOUNCE_EVERY: Duration = Duration::from_millis(300);
const GREETING_TIMEOUT: Duration = Duration::from_secs(45);
/// How long the system may pause before it sends lost bytes again.
pub(super) const RETRY: Duration = Duration::from_secs(2);
/// A lost packet delays one attempt to connect by seconds, so another starts meanwhile.
const NEXT_ROUND: Duration = Duration::from_millis(1500);
const NEXT_ADDRESS: Duration = Duration::from_millis(250);
/// How long to keep starting attempts: when someone is watching or nothing waits, and when
/// changes wait for the signal to come back.
pub(super) const BRIEFLY: Duration = Duration::from_secs(5);
pub(super) const PATIENTLY: Duration = Duration::from_secs(60);
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
/// A second connection that also got through waits this long for the first one.
const TURN: Duration = Duration::from_secs(5);
/// Longest pause between two rounds of [`PATIENTLY`] dialing.
pub(super) const URGENT_RETRY: Duration = Duration::from_secs(4);

type Dialed = tokio_rustls::client::TlsStream<TcpStream>;

struct Running {
    id: u64, dialed: bool, since: Instant, handle: link::Handle,
    /// The same connection, to ask the system about it.
    socket: Socket,
    /// The last sign of life, or the last time nothing was waiting for one.
    heard: (u64, Instant),
    retry: Duration,
}

impl Running {
    /// Ends a connection that another one replaces, without trying to deliver what is left.
    fn cut(&self) {
        let _ = self.socket.set_linger(Some(Duration::ZERO));
        self.handle.close();
    }

    /// Whether sent bytes have gone unanswered for so long that a new connection is likely
    /// to get through sooner.
    fn is_stuck(&mut self, addresses: Option<&HashSet<IpAddr>>) -> bool {
        let Some(path) = path::look(&self.socket) else { return false };
        if path.waiting == 0 || path.heard != self.heard.0 {
            self.heard = (path.heard, Instant::now());
            return false;
        }
        let retry = (path.round_trip * 3).max(RETRY);
        if retry > self.retry * 3 / 2 || retry < self.retry / 2 {
            path::retry_within(&self.socket, retry);
            self.retry = retry;
        }
        let moved = addresses.is_some_and(|addresses| self.socket.local_addr().ok().and_then(|address| address.as_socket())
            .is_some_and(|address| !addresses.contains(&address.ip())));
        let shortest = Duration::from_secs(if path::retries_fast() { 10 } else { 3 });
        moved || self.heard.1.elapsed() > (path.round_trip * 4).max(shortest)
    }
}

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
    /// The address that worked last for each device.
    reached: Mutex<HashMap<String, SocketAddr>>,
    /// This device's network addresses.
    addresses: Mutex<HashSet<IpAddr>>,
}

impl Default for Links {
    fn default() -> Self {
        Self { running: Mutex::default(), next_id: AtomicU64::new(1), changed: watch::channel(0).0, committed: Arc::default(), client: Mutex::default(), news: Mutex::default(), reached: Mutex::default(), addresses: Mutex::default() }
    }
}

impl Links {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Running>> { self.running.lock().expect("links lock") }
    pub fn is_empty(&self) -> bool { self.lock().is_empty() }
    pub fn has(&self, peer: &str) -> bool { self.lock().contains_key(peer) }
    pub fn handle(&self, peer: &str) -> Option<link::Handle> { self.lock().get(peer).map(|link| link.handle.clone()) }
    pub fn close(&self, peer: &str) { if let Some(link) = self.lock().remove(peer) { link.handle.close(); } }
    pub fn close_all(&self) { for link in self.lock().values() { link.handle.close(); } }
    /// Devices whose connection has gone quiet with something still to deliver.
    fn stuck(&self) -> Vec<String> {
        let addresses = self.addresses.lock().expect("addresses lock").clone();
        let known = (!addresses.is_empty()).then_some(&addresses);
        self.lock().iter_mut().filter_map(|(peer, link)| link.is_stuck(known).then(|| peer.clone())).collect()
    }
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

    /// Notices lost and changed networks, so that a waiting change does not sit out the
    /// growing pauses of a connection that is already dead.
    pub(super) fn watch_links(&self) {
        let addresses: HashSet<IpAddr> = if_addrs::get_if_addrs().unwrap_or_default().iter().map(|interface| interface.ip()).collect();
        let moved = {
            let mut known = self.inner.links.addresses.lock().expect("addresses lock");
            let moved = !known.is_empty() && !addresses.is_subset(&known);
            *known = addresses;
            moved
        };
        if moved {
            if let Ok(mut backoff) = self.inner.backoff.lock() { for entry in backoff.values_mut() { if entry.failures > 0 { *entry = Backoff { failures: 0, next_attempt: Instant::now() }; } } }
        }
        for uuid in self.inner.links.stuck() {
            if self.inner.sessions.lock().expect("sessions lock").contains(&uuid) { continue; }
            let manager = self.clone();
            tauri::async_runtime::spawn(async move { let _ = manager.sync_to_peer(&uuid, REPLACE).await; });
        }
    }

    /// Whether a device that cannot be reached has changes waiting for it.
    pub(super) fn has_changes_for(&self, peer: &str) -> bool {
        self.lock_db().is_ok_and(|conn| sync_store::peer_send_position(&conn, peer)
            .and_then(|(sent, _)| crate::sync::ledger::waiting_for(&conn, peer, sent, 1)).is_ok_and(|waiting| waiting > 0))
    }

    /// Returns once a stuck connection has come back to life or ended.
    pub(super) async fn unstuck(&self, peer: &str) {
        let heard = || self.inner.links.lock().get(peer).and_then(|link| path::look(&link.socket)).map(|path| path.heard);
        let before = heard();
        while before.is_some() && heard() == before { tokio::time::sleep(Duration::from_millis(250)).await; }
    }

    /// Connects to whichever address answers first and checks who it is. Starts new attempts
    /// for as long as `patience`.
    pub(super) async fn dial(&self, peer: &SyncPeer, addresses: &[SocketAddr], patience: Duration) -> Result<Dialed> {
        let connector = self.link_connector()?;
        let consent = crate::legal_consent::network_permit().await?;
        let mut order = addresses.to_vec();
        if let Some(reached) = self.inner.links.reached.lock().expect("reached lock").get(&peer.device_uuid) {
            if let Some(index) = order.iter().position(|address| address == reached) { order[..=index].rotate_right(1); }
        }
        let turn = Arc::new(Semaphore::new(1));
        let attempt = |address: SocketAddr| {
            let (connector, turn) = (connector.clone(), turn.clone());
            async move {
                let tcp = tokio::time::timeout(ATTEMPT_TIMEOUT, TcpStream::connect(address)).await
                    .map_err(|_| connection_error(&peer.name, address, "connection timed out"))?
                    .map_err(|error| connection_error(&peer.name, address, &error.to_string()))?;
                let _turn = tokio::time::timeout(TURN, turn.acquire()).await;
                transport::keep_open(&tcp);
                path::retry_within(&SockRef::from(&tcp), RETRY);
                let tls = tokio::time::timeout(TLS_HANDSHAKE_TIMEOUT, connector.connect(transport::server_name_for(&peer.device_uuid), tcp)).await
                    .map_err(|_| connection_error(&peer.name, address, "TLS handshake timed out"))?
                    .map_err(|error| connection_error(&peer.name, address, &format!("TLS handshake failed: {error}")))?;
                Ok((tls, address))
            }
        };
        let round = NEXT_ROUND.max(NEXT_ADDRESS * order.len() as u32);
        let mut starts = VecDeque::new();
        let mut start = Duration::ZERO;
        while start < patience {
            for (at, address) in order.iter().enumerate() { starts.push_back((start + NEXT_ADDRESS * at as u32, *address)); }
            start += round;
        }
        let started = tokio::time::Instant::now();
        let mut attempts = FuturesUnordered::new();
        let mut launched = 0;
        let racing = async {
            loop {
                let next = starts.front().map(|(after, _)| started + *after).filter(|_| turn.available_permits() > 0);
                tokio::select! {
                    Some(result) = attempts.next(), if !attempts.is_empty() => match result {
                        Ok(connected) => return Ok(connected),
                        Err(error) => {
                            // Nothing is left to wait for once every address has turned this device away.
                            if !should_try_next_address(&error) || (attempts.is_empty() && (launched == order.len() || starts.is_empty())) { return Err(error); }
                        }
                    },
                    () = tokio::time::sleep_until(next.unwrap_or(started)), if next.is_some() => {
                        if let Some((_, address)) = starts.pop_front() { attempts.push(attempt(address)); launched += 1; }
                    }
                }
            }
        };
        let (tls, address) = crate::legal_consent::while_network_allowed(racing).await??;
        drop(consent);
        let presented = transport::peer_fingerprint(tls.get_ref().1.peer_certificates().ok_or_else(|| anyhow!("peer presented no certificate"))?)?;
        if presented != peer.cert_fp {
            return Err(anyhow!("{}'s identity changed since pairing - remove and re-pair the device", peer.name));
        }
        self.inner.links.reached.lock().expect("reached lock").insert(peer.device_uuid.clone(), address);
        Ok(tls)
    }

    /// Runs a link over an authenticated connection. The receiver resolves once both
    /// devices have greeted each other, or with the reason why they could not. `None`
    /// means that another connection to the same device is kept instead.
    pub(super) fn start_link<S>(&self, peer: SyncPeer, stream: S, socket: Socket, dialed: bool) -> Option<oneshot::Receiver<Result<()>>>
    where S: AsyncRead + AsyncWrite + Unpin + Send + 'static {
        let links = &self.inner.links;
        let id = links.next_id.fetch_add(1, Ordering::Relaxed);
        let own = socket.try_clone().ok();
        let (handle, control) = link::control(Box::new(move || own.as_ref().and_then(path::look).map(|path| path.round_trip)));
        {
            let mut running = links.lock();
            if let Some(other) = running.get(&peer.device_uuid) {
                // A new connection normally replaces one that may be dead. When both devices
                // dialed at once, both keep the one the device with the smaller name opened.
                let crossed = other.dialed != dialed && other.since.elapsed() < SAME_MOMENT;
                if crossed && dialed != should_auto_initiate(&self.device_uuid(), &peer.device_uuid) { return None; }
                other.cut();
            }
            running.insert(peer.device_uuid.clone(), Running { id, dialed, since: Instant::now(), handle, socket, heard: (0, Instant::now()), retry: RETRY });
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
pub(super) async fn accept(inner: Arc<Inner>, mut tls: TlsStream<TcpStream>, fingerprint: String) {
    let peer = inner.db.lock().ok().and_then(|conn| sync_store::list_peers(&conn).ok())
        .and_then(|peers| peers.into_iter().find(|peer| peer.cert_fp == fingerprint));
    let Some(peer) = peer else {
        let _ = tokio::time::timeout(CONNECT_TIMEOUT, link::refuse(&mut tls)).await;
        return;
    };
    let Ok(socket) = SockRef::from(tls.get_ref().0).try_clone() else { return };
    let _ = SyncManager { inner }.start_link(peer, tls, socket, false);
}
