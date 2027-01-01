use super::*;

const HEARTBEAT: Duration = Duration::from_secs(1);
const LEASE_TIMEOUT: Duration = Duration::from_secs(4);
/// Heartbeats that may arrive within one second, for example after a stall. They come once a second.
const MOST_HEARTBEATS: u32 = 30;
const BUSY_RETRY_DELAY: Duration = Duration::from_secs(1);
const MAX_TRANSPORT_RETRY_EXPONENT: u32 = 3;
const STATE_CHECK: Duration = Duration::from_millis(100);
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// This device asks the others to be silent while it records.
fn enabled(app: &AppHandle) -> bool { turned_on(app, store::SYNC_MUTING_ENABLED) }

/// The others may silence this device.
fn allowed(app: &AppHandle) -> bool { turned_on(app, store::SYNC_MUTE_ALLOWED) }

/// Pauses what plays here instead of only muting it. On unless someone turned it off.
fn pauses(app: &AppHandle) -> bool {
    store::settings_snapshot(app).is_ok_and(|settings| settings.get(store::SYNC_PAUSE_MEDIA).and_then(|v| v.as_bool()) != Some(false))
}

fn turned_on(app: &AppHandle, key: &str) -> bool {
    if crate::legal_consent::require_network().is_err() { return false; }
    store::settings_snapshot(app).is_ok_and(|settings| settings.get(key).and_then(|v| v.as_bool()) == Some(true))
}

fn recording_session(app: &AppHandle) -> Option<Arc<AtomicBool>> {
    app.try_state::<crate::pipeline::SharedState>()
        .and_then(|state| {
            let state = state.lock().ok()?;
            match &state.lifecycle {
                crate::pipeline::DictationLifecycle::Recording { session, .. } => {
                    Some(session.active.clone())
                }
                _ => None,
            }
        })
}

/// What a recording is called in requests, so a device that connects again is not mistaken for
/// one that dictates again. Says nothing about the recording itself.
fn name_dictation(known: &mut Option<(Weak<AtomicBool>, String)>, active: &Arc<AtomicBool>) -> String {
    match known {
        Some((recording, id)) if Weak::ptr_eq(recording, &Arc::downgrade(active)) => id.clone(),
        _ => known.insert((Arc::downgrade(active), uuid::Uuid::new_v4().to_string())).1.clone(),
    }
}

fn trusted(inner: &Inner, uuid: &str, fingerprint: &str) -> bool {
    peer_trusted(&inner.db, uuid, fingerprint)
}

fn sender_is_authorized(
    recording_is_active: impl Fn() -> bool,
    peer_is_trusted: impl Fn() -> bool,
) -> bool {
    recording_is_active() && peer_is_trusted()
}

fn peer_trusted(db: &DbHandle, uuid: &str, fingerprint: &str) -> bool {
    db.lock()
        .ok()
        .and_then(|conn| sync_store::get_peer(&conn, uuid).ok().flatten())
        .is_some_and(|peer| peer.cert_fp == fingerprint)
}

fn same_recording(app: &AppHandle, active: &Arc<AtomicBool>) -> bool {
    active.load(Ordering::Relaxed)
        && recording_session(app).is_some_and(|current| same_session(active, &current))
}

fn same_session(active: &Arc<AtomicBool>, current: &Arc<AtomicBool>) -> bool {
    active.load(Ordering::Relaxed) && Arc::ptr_eq(active, current)
}

fn claim_mute_session(
    sessions: &mut std::collections::HashMap<String, Arc<AtomicBool>>,
    uuid: &str,
    active: &Arc<AtomicBool>,
) -> bool {
    if sessions
        .get(uuid)
        .is_some_and(|current| Arc::ptr_eq(current, active))
    {
        return false;
    }
    sessions.insert(uuid.to_string(), active.clone());
    true
}

fn release_mute_session(
    sessions: &mut std::collections::HashMap<String, Arc<AtomicBool>>,
    uuid: &str,
    active: &Arc<AtomicBool>,
) -> bool {
    if sessions
        .get(uuid)
        .is_some_and(|current| Arc::ptr_eq(current, active))
    {
        sessions.remove(uuid);
        return true;
    }
    false
}

async fn wait_for_recording_to_end(is_active: impl Fn() -> bool) {
    while is_active() {
        tokio::time::sleep(STATE_CHECK).await;
    }
}

fn mute_ack_enables(message: &Message) -> bool {
    matches!(message, Message::DictationMuteAck { enabled: true, .. })
}

fn mute_ack_busy(message: &Message) -> bool {
    matches!(
        message,
        Message::DictationMuteAck {
            enabled: false,
            busy: true
        }
    )
}

#[derive(Debug, PartialEq, Eq)]
enum MuteAckDisposition {
    Enabled,
    Busy,
    Declined,
    RetryTransport,
}

fn classify_mute_ack<E>(
    ack: &std::result::Result<std::result::Result<Message, E>, tokio::time::error::Elapsed>,
) -> MuteAckDisposition {
    match ack {
        Ok(Ok(message)) if mute_ack_enables(message) => MuteAckDisposition::Enabled,
        Ok(Ok(message)) if mute_ack_busy(message) => MuteAckDisposition::Busy,
        Ok(Ok(Message::DictationMuteAck {
            enabled: false,
            busy: false,
        })) => MuteAckDisposition::Declined,
        _ => MuteAckDisposition::RetryTransport,
    }
}

fn transport_retry_delay(consecutive_failures: u32) -> Duration {
    let exponent = consecutive_failures
        .saturating_sub(1)
        .min(MAX_TRANSPORT_RETRY_EXPONENT);
    Duration::from_secs(1u64 << exponent)
}

async fn wait_for_busy_retry(is_active: impl Fn() -> bool, retry_delay: Duration) -> bool {
    let deadline = Instant::now() + retry_delay;
    loop {
        if !is_active() {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        tokio::time::sleep(remaining.min(STATE_CHECK)).await;
    }
}

enum CandidateAttempt<T> {
    ConnectFailed,
    PinMismatch,
    Pinned(T),
}

struct CandidateScan<T, A> {
    pinned: Option<T>,
    pin_mismatches: Vec<A>,
    saw_connect_failed: bool,
    had_candidates: bool,
    attempted_candidate: bool,
}

async fn first_pinned_candidate<A, T, Candidates, Continue, Attempt, AttemptFuture>(
    candidates: Candidates,
    rejected: &std::collections::HashSet<A>,
    should_continue: Continue,
    mut attempt: Attempt,
) -> CandidateScan<T, A>
where
    Candidates: IntoIterator<Item = A>,
    A: Eq + std::hash::Hash + Clone,
    Continue: Fn() -> bool,
    Attempt: FnMut(A) -> AttemptFuture,
    AttemptFuture: std::future::Future<Output = CandidateAttempt<T>>,
{
    let mut scan = CandidateScan {
        pinned: None,
        pin_mismatches: Vec::new(),
        saw_connect_failed: false,
        had_candidates: false,
        attempted_candidate: false,
    };
    for candidate in candidates {
        scan.had_candidates = true;
        if rejected.contains(&candidate) {
            continue;
        }
        if !should_continue() {
            return scan;
        }
        scan.attempted_candidate = true;
        let address = candidate.clone();
        match attempt(candidate).await {
            CandidateAttempt::ConnectFailed => scan.saw_connect_failed = true,
            CandidateAttempt::PinMismatch => {
                log::debug!("sync: mute route did not match pinned peer certificate");
                scan.pin_mismatches.push(address);
            }
            CandidateAttempt::Pinned(connection) => {
                scan.pinned = Some(connection);
                return scan;
            }
        }
    }
    scan
}

fn handoff_to_mute_lease(
    incoming: impl Sized,
    lease_slots: &Arc<Semaphore>,
) -> Option<tokio::sync::OwnedSemaphorePermit> {
    let lease = lease_slots.clone().try_acquire_owned().ok()?;
    drop(incoming);
    Some(lease)
}

impl SyncManager {
    /// The user wants to hear something here, for the rest of the dictations that silenced this
    /// device when they clicked. The others are not told: they would only show it as a refusal.
    pub(crate) fn overrule_mutes(&self, clicked: Instant) {
        // At once: a connection that breaks off now has to find it when it comes back.
        let ended = self.inner.holders().overrule(clicked);
        if ended.is_empty() {
            return;
        }
        let app = self.inner.app.clone();
        // Reaches the sound system and the window, which can take a moment.
        tauri::async_runtime::spawn_blocking(move || {
            crate::pipeline::show_unmuted_pill(&app);
            for id in ended {
                crate::media::sound::release_remote_mute(id);
            }
        });
    }

    /// Who keeps this device silent. A phone's pill asks for it instead of being told.
    #[cfg_attr(all(desktop, not(test)), allow(dead_code))]
    pub(crate) fn muted_by(&self) -> Option<String> {
        self.inner.holders().who(Instant::now())
    }

    pub(crate) fn monitor_muting(&self) {
        let Some(active) = recording_session(&self.inner.app) else {
            return;
        };
        if !enabled(&self.inner.app) {
            return;
        }
        for peer in conn_peers(&self.inner.db) {
            let uuid = peer.device_uuid;
            let mut sessions = self.inner.mute_sessions.lock().expect("mute sessions lock");
            if !claim_mute_session(&mut sessions, &uuid, &active) {
                continue;
            }
            drop(sessions);
            let manager = self.clone();
            let active = active.clone();
            tauri::async_runtime::spawn(async move {
                let _ = manager.send_mute(&uuid, active.clone()).await;
                release_mute_session(
                    &mut manager
                        .inner
                        .mute_sessions
                        .lock()
                        .expect("mute sessions lock"),
                    &uuid,
                    &active,
                );
            });
        }
    }

    /// Remembers whether a device let this one mute it, for its row on the Sync page.
    fn note_mute_answer(&self, uuid: &str, refuses: bool) {
        let noted = self.lock_db().and_then(|conn| sync_store::note_mute_answer(&conn, uuid, refuses));
        match noted {
            Ok(true) => self.inner.emit_devices_changed(),
            Ok(false) => {}
            Err(error) => log::warn!("sync: could not save a mute answer: {error:#}"),
        }
    }

    /// A new pair mutes each other from the start. Someone confirmed it with a code on both devices.
    pub(super) fn turn_on_muting(&self) -> bool {
        let on = serde_json::Value::Bool(true);
        let saved = store::settings_handle(&self.inner.app)
            .and_then(|settings| settings.save_values([(store::SYNC_MUTING_ENABLED, on.clone()), (store::SYNC_MUTE_ALLOWED, on)]));
        if let Err(error) = &saved { log::warn!("sync: could not turn on muting after pairing: {error}"); }
        saved.is_ok()
    }

    async fn send_mute(&self, uuid: &str, active: Arc<AtomicBool>) -> Result<()> {
        let peer = {
            let conn = self.lock_db()?;
            sync_store::get_peer(&conn, uuid)?.ok_or_else(|| anyhow!("not paired"))?
        };
        let (cert, key) = {
            let guard = self.inner.identity.read().expect("identity lock");
            let identity = guard.as_ref().ok_or_else(|| anyhow!("sync unavailable"))?;
            (identity.cert_der().clone(), identity.tls_key())
        };
        let connector = transport::tls_connector(transport::client_config(cert, key)?);
        let mut rejected_routes = std::collections::HashSet::new();
        let mut transport_failures = 0u32;
        let dictation = name_dictation(&mut self.inner.mute_dictation.lock().expect("mute dictation lock"), &active);
        loop {
            if !self.inner.limits.allow(Kind::OwnMute, uuid) {
                let goes_on = || sender_is_authorized(|| enabled(&self.inner.app) && same_recording(&self.inner.app, &active), || trusted(&self.inner, uuid, &peer.cert_fp));
                if wait_for_busy_retry(goes_on, BUSY_RETRY_DELAY).await { continue; }
                return Ok(());
            }
            let addresses = self.addr_candidates_for_peer(uuid)?;
            let connector_for_candidates = connector.clone();
            let peer_uuid = uuid.to_string();
            let expected_fingerprint = peer.cert_fp.clone();
            let scan = first_pinned_candidate(
                addresses,
                &rejected_routes,
                || {
                    sender_is_authorized(
                        || enabled(&self.inner.app) && same_recording(&self.inner.app, &active),
                        || trusted(&self.inner, uuid, &peer.cert_fp),
                    )
                },
                move |addr| {
                    let connector = connector_for_candidates.clone();
                    let peer_uuid = peer_uuid.clone();
                    let expected_fingerprint = expected_fingerprint.clone();
                    async move {
                        let connect = async {
                            let _consent = crate::legal_consent::network_permit().await?;
                            let tcp = tokio::net::TcpStream::connect(addr).await?;
                            let tls = connector
                                .connect(transport::server_name_for(&peer_uuid), tcp)
                                .await?;
                            let Some(certs) = tls.get_ref().1.peer_certificates() else {
                                return Ok::<_, anyhow::Error>(CandidateAttempt::PinMismatch);
                            };
                            let Ok(fingerprint) = transport::peer_fingerprint(certs) else {
                                return Ok(CandidateAttempt::PinMismatch);
                            };
                            if fingerprint != expected_fingerprint {
                                return Ok(CandidateAttempt::PinMismatch);
                            }
                            Ok(CandidateAttempt::Pinned(tls))
                        };
                        match tokio::time::timeout(CONNECT_TIMEOUT, connect).await {
                            Ok(Ok(result)) => result,
                            _ => CandidateAttempt::ConnectFailed,
                        }
                    }
                },
            )
            .await;
            let saw_pin_mismatch = !scan.pin_mismatches.is_empty();
            rejected_routes.extend(scan.pin_mismatches);
            let Some(mut tls) = scan.pinned else {
                if scan.saw_connect_failed
                    || saw_pin_mismatch
                    || (scan.had_candidates
                        && !scan.attempted_candidate
                        && !rejected_routes.is_empty())
                {
                    if wait_for_busy_retry(
                        || {
                            sender_is_authorized(
                                || {
                                    enabled(&self.inner.app)
                                        && same_recording(&self.inner.app, &active)
                                },
                                || trusted(&self.inner, uuid, &peer.cert_fp),
                            )
                        },
                        BUSY_RETRY_DELAY,
                    )
                    .await
                    {
                        continue;
                    }
                    return Ok(());
                }
                return Ok(());
            };
            if !sender_is_authorized(
                || enabled(&self.inner.app) && same_recording(&self.inner.app, &active),
                || trusted(&self.inner, uuid, &peer.cert_fp),
            ) {
                return Ok(());
            }
            if send_message(
                &mut tls,
                Message::DictationMute {
                    device_uuid: self.device_uuid(),
                    dictation: Some(dictation.clone()),
                },
            )
            .await
            .is_err()
            {
                transport_failures = transport_failures.saturating_add(1);
                if wait_for_busy_retry(
                    || {
                        sender_is_authorized(
                            || enabled(&self.inner.app) && same_recording(&self.inner.app, &active),
                            || trusted(&self.inner, uuid, &peer.cert_fp),
                        )
                    },
                    transport_retry_delay(transport_failures),
                )
                .await
                {
                    continue;
                }
                return Ok(());
            }
            let ack = tokio::time::timeout(CONNECT_TIMEOUT, read_message(&mut tls)).await;
            match classify_mute_ack(&ack) {
                MuteAckDisposition::Enabled => self.note_mute_answer(uuid, false),
                MuteAckDisposition::Busy => {
                    transport_failures = 0;
                    if wait_for_busy_retry(
                        || {
                            sender_is_authorized(
                                || {
                                    enabled(&self.inner.app)
                                        && same_recording(&self.inner.app, &active)
                                },
                                || trusted(&self.inner, uuid, &peer.cert_fp),
                            )
                        },
                        BUSY_RETRY_DELAY,
                    )
                    .await
                    {
                        continue;
                    }
                    return Ok(());
                }
                MuteAckDisposition::Declined => {
                    self.note_mute_answer(uuid, true);
                    wait_for_recording_to_end(|| {
                        sender_is_authorized(
                            || enabled(&self.inner.app) && same_recording(&self.inner.app, &active),
                            || trusted(&self.inner, uuid, &peer.cert_fp),
                        )
                    })
                    .await;
                    return Ok(());
                }
                MuteAckDisposition::RetryTransport => {
                    transport_failures = transport_failures.saturating_add(1);
                    if wait_for_busy_retry(
                        || {
                            sender_is_authorized(
                                || {
                                    enabled(&self.inner.app)
                                        && same_recording(&self.inner.app, &active)
                                },
                                || trusted(&self.inner, uuid, &peer.cert_fp),
                            )
                        },
                        transport_retry_delay(transport_failures),
                    )
                    .await
                    {
                        continue;
                    }
                    return Ok(());
                }
            }
            let mut next_heartbeat = Instant::now();
            loop {
                if !enabled(&self.inner.app)
                    || !same_recording(&self.inner.app, &active)
                    || !trusted(&self.inner, uuid, &peer.cert_fp)
                {
                    let _ = send_message(&mut tls, Message::DictationMuteEnd).await;
                    return Ok(());
                }
                if Instant::now() >= next_heartbeat {
                    tokio::time::timeout(
                        HEARTBEAT,
                        send_message(&mut tls, Message::DictationMuteHeartbeat),
                    )
                    .await??;
                    next_heartbeat = Instant::now() + HEARTBEAT;
                }
                tokio::time::sleep(STATE_CHECK).await;
            }
        }
    }
}

impl Inner {
    fn holders(&self) -> std::sync::MutexGuard<'_, MuteHolders> {
        self.mute_holders.lock().unwrap_or_else(|error| error.into_inner())
    }
}

/// The paired device's name as the settings show it: two devices can have the same one.
fn shown_name(inner: &Inner, uuid: &str) -> String {
    let here = inner.identity.read().ok().and_then(|identity| identity.clone());
    let peers = conn_peers(&inner.db);
    let names = here.iter().map(|here| (here.uuid.as_str(), here.name.as_str()))
        .chain(peers.iter().map(|peer| (peer.device_uuid.as_str(), peer.name.as_str())));
    names::told_apart(names).remove(uuid)
        .or_else(|| peers.iter().find(|peer| peer.device_uuid == uuid).map(|peer| peer.name.clone()))
        .unwrap_or_default()
}

/// Shows who silences this device now, or that nobody does. Called often, because a dictation
/// on this device takes the pill for itself in between.
fn show_holders(inner: &Arc<Inner>) {
    let inner = inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if inner.holders().holds() {
            let heard = crate::media::sound::is_heard_despite_mute();
            inner.holders().is_heard(heard);
        }
        crate::pipeline::show_muted_pill(&inner.app, || inner.holders().describe(Instant::now()));
    });
}

/// One device that silences this one, for as long as its connection lasts.
struct Holding {
    inner: Arc<Inner>,
    id: u64,
    ended: bool,
}

impl Drop for Holding {
    fn drop(&mut self) {
        self.inner.holders().leave(self.id, self.ended, Instant::now());
        show_holders(&self.inner);
    }
}

struct RemoteMute(Option<tokio::sync::oneshot::Sender<()>>);

impl RemoteMute {
    fn start(
        apply: Arc<dyn Fn(bool) + Send + Sync>,
    ) -> (Self, tokio::sync::oneshot::Receiver<bool>) {
        let (release, released) = tokio::sync::oneshot::channel();
        let (ready, ready_rx) = tokio::sync::oneshot::channel();
        tauri::async_runtime::spawn(async move {
            let mute = apply.clone();
            let started = tokio::task::spawn_blocking(move || mute(true))
                .await
                .is_ok();
            let _ = ready.send(started);
            let _ = released.await;
            let _ = tokio::task::spawn_blocking(move || apply(false)).await;
        });
        (Self(Some(release)), ready_rx)
    }
}

impl Drop for RemoteMute {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            let _ = release.send(());
        }
    }
}

pub(super) async fn receive(
    inner: Arc<Inner>,
    mut tls: TlsStream<tokio::net::TcpStream>,
    uuid: String,
    dictation: Option<String>,
    fingerprint: String,
    incoming_permit: limits::Place,
) {
    if !trusted(&inner, &uuid, &fingerprint) {
        return;
    }
    let consent = allowed(&inner.app);
    if !consent {
        let _ = send_message(
            &mut tls,
            Message::DictationMuteAck {
                enabled: false,
                busy: false,
            },
        )
        .await;
        return;
    }
    // The other device asks again after a second.
    let seat = if inner.limits.allow(Kind::Mute, &uuid) { inner.limits.start_mute(&uuid) } else { None };
    let Some((_seat, _lease_permit)) = seat.and_then(|seat| Some((seat, handoff_to_mute_lease(incoming_permit, &inner.mute_lease_slots)?)))
    else {
        log::debug!("sync: active mute lease limit reached");
        let _ = send_message(
            &mut tls,
            Message::DictationMuteAck {
                enabled: false,
                busy: true,
            },
        )
        .await;
        return;
    };
    // Dropped last, after the mute itself has ended.
    let Some(_promise) = crate::media::sound::promise_remote_mute() else {
        let _ = send_message(&mut tls, Message::DictationMuteAck { enabled: false, busy: true }).await;
        return;
    };
    if !trusted(&inner, &uuid, &fingerprint) || !allowed(&inner.app) {
        let _ = send_message(
            &mut tls,
            Message::DictationMuteAck {
                enabled: false,
                busy: false,
            },
        )
        .await;
        return;
    }
    if send_message(
        &mut tls,
        Message::DictationMuteAck {
            enabled: true,
            busy: false,
        },
    )
    .await
    .is_err()
    {
        return;
    }
    let id = NEXT_OWNER.fetch_add(1, Ordering::Relaxed);
    let pause = pauses(&inner.app);
    let name = shown_name(&inner, &uuid);
    let dictation = dictation.filter(|id| id.len() <= MAX_MUTE_DICTATION_BYTES);
    let silences = inner.holders().arrive(id, &uuid, &name, dictation, Instant::now());
    let mut holding = Holding { inner: inner.clone(), id, ended: false };
    // Without a mute if the user has overruled this dictation. The connection stays, so the
    // other device sees nothing of it and does not ask again and again.
    let mut owner = None;
    if silences {
        let holders = inner.clone();
        let apply = Arc::new(move |muted| {
            if muted {
                let silent = crate::media::sound::remote_mute(id, pause, || holders.holders().wants_silence(id));
                holders.holders().silenced(id, silent, Instant::now());
            } else {
                crate::media::sound::release_remote_mute(id);
            }
        });
        let (mute, ready) = RemoteMute::start(apply);
        owner = Some(mute);
        if !matches!(ready.await, Ok(true)) {
            return;
        }
        let inner = inner.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(mute_holders::MENTIONED_AFTER).await;
            show_holders(&inner);
        });
    }
    let mut last_heartbeat = Instant::now();
    holding.ended = wait_for_release(
        &mut tls,
        || allowed(&inner.app) && trusted(&inner, &uuid, &fingerprint),
        || if inner.holders().holds() { show_holders(&inner) },
        &mut last_heartbeat,
        LEASE_TIMEOUT,
        STATE_CHECK,
    )
    .await;
    drop(owner);
}

/// Returns whether the other device said that its dictation is over.
async fn wait_for_release<R: tokio::io::AsyncRead + Unpin>(
    stream: &mut R,
    consent: impl Fn() -> bool,
    still_wanted: impl Fn(),
    last_heartbeat: &mut Instant,
    lease_timeout: Duration,
    state_check: Duration,
) -> bool {
    let mut checked: Option<Instant> = None;
    let mut heard = (Instant::now(), 0);
    loop {
        if last_heartbeat.elapsed() >= lease_timeout { return false; }
        // Costs a look into the database, so not for each of many messages.
        if checked.is_none_or(|at| at.elapsed() >= state_check) {
            if !consent() { return false; }
            checked = Some(Instant::now());
        }
        let read = super::super::protocol::read_mute_control(stream);
        tokio::pin!(read);
        loop {
            tokio::select! {
                message = &mut read => {
                    match message {
                        Ok(Message::DictationMuteHeartbeat) => {
                            *last_heartbeat = Instant::now();
                            if heard.0.elapsed() >= Duration::from_secs(1) { heard = (Instant::now(), 0); }
                            heard.1 += 1;
                            // Even reading one costs something, so whoever overdoes it is let go.
                            if heard.1 > MOST_HEARTBEATS { return false; }
                            still_wanted();
                        }
                        Ok(Message::DictationMuteEnd) => return true,
                        _ => return false,
                    }
                    break;
                }
                _ = tokio::time::sleep(state_check) => {
                    if last_heartbeat.elapsed() >= lease_timeout || !consent() {
                        return false;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn cancelled_remote_mute_finishes_unmute_after_pending_mute() {
        let (started, started_rx) = tokio::sync::oneshot::channel();
        let (unmuted, unmuted_rx) = tokio::sync::oneshot::channel();
        let started = std::sync::Mutex::new(Some(started));
        let unmuted = std::sync::Mutex::new(Some(unmuted));
        let (finish, finish_rx) = std::sync::mpsc::channel::<()>();
        let finish_rx = std::sync::Mutex::new(finish_rx);
        let apply = Arc::new(move |muted| {
            if muted {
                let _ = started.lock().unwrap().take().unwrap().send(());
                finish_rx.lock().unwrap().recv().unwrap();
            } else {
                let _ = unmuted.lock().unwrap().take().unwrap().send(());
            }
        });
        let (owner, _ready) = RemoteMute::start(apply);
        started_rx.await.unwrap();
        drop(owner);
        finish.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), unmuted_rx)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn mute_sender_deduplicates_only_the_same_recording_and_stale_cleanup_is_safe() {
        let mut sessions = std::collections::HashMap::new();
        let first = Arc::new(AtomicBool::new(true));
        let successor = Arc::new(AtomicBool::new(true));

        assert!(claim_mute_session(&mut sessions, "peer", &first));
        assert!(!claim_mute_session(&mut sessions, "peer", &first));
        assert!(claim_mute_session(&mut sessions, "peer", &successor));
        assert!(Arc::ptr_eq(sessions.get("peer").unwrap(), &successor));

        assert!(!release_mute_session(&mut sessions, "peer", &first));
        assert!(Arc::ptr_eq(sessions.get("peer").unwrap(), &successor));
        assert!(release_mute_session(&mut sessions, "peer", &successor));
        assert!(!sessions.contains_key("peer"));
    }

    #[test]
    fn only_currently_paired_pinned_certificates_can_mute() {
        let db = crate::data::db::open(":memory:").unwrap();
        let uuid = uuid::Uuid::new_v4().to_string();
        assert!(!peer_trusted(&db, &uuid, "pinned"));
        sync_store::upsert_peer(&db.lock().unwrap(), &uuid, "Fixture peer", "pinned").unwrap();
        assert!(peer_trusted(&db, &uuid, "pinned"));
        assert!(!peer_trusted(&db, &uuid, "impostor"));
        assert!(!peer_trusted(
            &db,
            &uuid::Uuid::new_v4().to_string(),
            "pinned"
        ));
        sync_store::remove_peer(&db.lock().unwrap(), &uuid).unwrap();
        assert!(!peer_trusted(&db, &uuid, "pinned"));
    }

    #[test]
    fn the_last_answer_of_each_device_is_kept_until_it_changes_or_the_pair_ends() {
        let db = crate::data::db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let refuses = |uuid: &str| sync_store::get_peer(&conn, uuid).unwrap().unwrap().refuses_mute;
        for uuid in ["one", "two"] { sync_store::upsert_peer(&conn, uuid, "Fixture peer", "pinned").unwrap(); }
        assert!(!refuses("one"));
        assert!(!sync_store::note_mute_answer(&conn, "one", false).unwrap(), "nothing new to show");
        assert!(sync_store::note_mute_answer(&conn, "one", true).unwrap());
        assert!(!sync_store::note_mute_answer(&conn, "one", true).unwrap());
        assert!(refuses("one") && !refuses("two"));
        assert!(sync_store::list_peers(&conn).unwrap().iter().any(|peer| peer.refuses_mute));
        assert!(sync_store::note_mute_answer(&conn, "one", false).unwrap());
        assert!(!refuses("one"));
        sync_store::note_mute_answer(&conn, "one", true).unwrap();
        sync_store::remove_peer(&conn, "one").unwrap();
        assert!(!sync_store::note_mute_answer(&conn, "one", true).unwrap(), "a late answer does not bring it back");
        sync_store::upsert_peer(&conn, "one", "Fixture peer", "pinned").unwrap();
        assert!(!refuses("one"));
    }

    #[tokio::test]
    async fn sender_stops_route_fallback_and_retry_after_peer_unpair() {
        let db = crate::data::db::open(":memory:").unwrap();
        let uuid = uuid::Uuid::new_v4().to_string();
        sync_store::upsert_peer(&db.lock().unwrap(), &uuid, "Fixture peer", "pinned").unwrap();
        let active = Arc::new(AtomicBool::new(true));
        let attempted = Arc::new(std::sync::Mutex::new(Vec::new()));

        let db_for_attempt = db.clone();
        let uuid_for_attempt = uuid.clone();
        let active_for_scan = active.clone();
        let db_for_scan = db.clone();
        let uuid_for_scan = uuid.clone();
        let scan = first_pinned_candidate(
            ["saved Tailscale", "discovered LAN"],
            &std::collections::HashSet::new(),
            move || {
                sender_is_authorized(
                    || active_for_scan.load(Ordering::Relaxed),
                    || peer_trusted(&db_for_scan, &uuid_for_scan, "pinned"),
                )
            },
            {
                let attempted = attempted.clone();
                move |route| {
                    let attempted = attempted.clone();
                    let db = db_for_attempt.clone();
                    let uuid = uuid_for_attempt.clone();
                    async move {
                        attempted.lock().unwrap().push(route);
                        sync_store::remove_peer(&db.lock().unwrap(), &uuid).unwrap();
                        CandidateAttempt::<()>::ConnectFailed
                    }
                }
            },
        )
        .await;

        assert!(scan.saw_connect_failed);
        assert_eq!(*attempted.lock().unwrap(), ["saved Tailscale"]);
        assert!(
            !wait_for_busy_retry(
                || sender_is_authorized(
                    || active.load(Ordering::Relaxed),
                    || peer_trusted(&db, &uuid, "pinned"),
                ),
                Duration::from_millis(20),
            )
            .await
        );
    }

    async fn lease<R: tokio::io::AsyncRead + Unpin>(stream: &mut R, consent: impl Fn() -> bool) {
        wait_for_release(
            stream,
            consent,
            || (),
            &mut Instant::now(),
            Duration::from_millis(80),
            Duration::from_millis(5),
        )
        .await;
    }

    #[tokio::test]
    async fn a_pile_of_heartbeats_does_not_hold_up_the_end() {
        crate::legal_consent::enable_test_consent();
        for (count, released) in [(20u32, true), (2000, false)] {
            let (mut near, mut far) = tokio::io::duplex(1 << 20);
            for _ in 0..count { send_message(&mut far, Message::DictationMuteHeartbeat).await.unwrap(); }
            send_message(&mut far, Message::SyncDone).await.unwrap();
            let asked = std::cell::Cell::new(0);
            let started = Instant::now();
            wait_for_release(&mut near, || { asked.set(asked.get() + 1); true }, || (), &mut Instant::now(), LEASE_TIMEOUT, STATE_CHECK).await;
            assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
            assert!(asked.get() < 12, "the database was asked {} times", asked.get());
            // Nothing is left of the short pile. Of the long one, most was never read.
            let left = tokio::time::timeout(Duration::from_millis(50), read_message(&mut near)).await;
            assert_eq!(left.is_err(), released);
        }
    }

    #[test]
    fn a_recording_keeps_its_name_and_the_next_one_gets_another() {
        let (first, second) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicBool::new(true)));
        let mut known = None;
        let name = name_dictation(&mut known, &first);
        assert_eq!(name_dictation(&mut known, &first), name);
        assert_ne!(name_dictation(&mut known, &second), name);
        assert!(name.len() <= MAX_MUTE_DICTATION_BYTES);
    }

    #[tokio::test]
    async fn only_a_spoken_end_says_that_the_dictation_is_over() {
        crate::legal_consent::enable_test_consent();
        for (last, ended) in [(Some(Message::DictationMuteEnd), true), (Some(Message::SyncDone), false), (None, false)] {
            let (mut near, mut far) = tokio::io::duplex(1 << 10);
            send_message(&mut far, Message::DictationMuteHeartbeat).await.unwrap();
            if let Some(last) = last { send_message(&mut far, last).await.unwrap(); }
            drop(far);
            let beats = std::cell::Cell::new(0);
            let said = wait_for_release(&mut near, || true, || beats.set(beats.get() + 1), &mut Instant::now(), LEASE_TIMEOUT, STATE_CHECK).await;
            assert_eq!((said, beats.get()), (ended, 1));
        }
    }

    #[tokio::test]
    async fn a_big_message_ends_a_mute_at_its_header() {
        use tokio::io::AsyncWriteExt;
        for header in [1u32 << 20, 1 << 31 | 64] {
            let (mut near, mut far) = tokio::io::duplex(64);
            far.write_all(&header.to_be_bytes()).await.unwrap();
            let started = Instant::now();
            wait_for_release(&mut near, || true, || (), &mut Instant::now(), LEASE_TIMEOUT, STATE_CHECK).await;
            assert!(started.elapsed() < Duration::from_secs(1), "it waited for the rest");
        }
    }

    #[tokio::test]
    async fn explicit_opt_out_waits_until_the_recording_ends() {
        let recording = Arc::new(AtomicBool::new(true));
        let active = recording.clone();
        let task = tokio::spawn(async move {
            wait_for_recording_to_end(|| active.load(Ordering::Relaxed)).await;
        });

        tokio::time::sleep(STATE_CHECK * 2).await;
        assert!(
            !task.is_finished(),
            "a declined mute request must not be retried during this recording"
        );

        recording.store(false, Ordering::Relaxed);
        tokio::time::timeout(STATE_CHECK * 2, task)
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn only_an_explicit_enabled_ack_allows_heartbeats() {
        assert!(mute_ack_enables(&Message::DictationMuteAck {
            enabled: true,
            busy: false,
        }));
        assert!(!mute_ack_enables(&Message::DictationMuteAck {
            enabled: false,
            busy: false,
        }));
        assert!(!mute_ack_enables(&Message::DictationMuteEnd));
    }

    #[test]
    fn busy_ack_retries_but_opt_out_and_legacy_ack_do_not() {
        let busy = Message::DictationMuteAck {
            enabled: false,
            busy: true,
        };
        let opted_out = Message::DictationMuteAck {
            enabled: false,
            busy: false,
        };
        let legacy: Message =
            serde_json::from_str(r#"{"type":"dictation_mute_ack","enabled":false}"#).unwrap();

        assert!(mute_ack_busy(&busy));
        assert!(!mute_ack_busy(&opted_out));
        assert!(!mute_ack_busy(&legacy));
    }

    #[test]
    fn only_an_explicit_negative_ack_declines_the_current_recording() {
        let closed: std::result::Result<
            std::result::Result<Message, &'static str>,
            tokio::time::error::Elapsed,
        > = Ok(Err("connection closed"));
        let declined: std::result::Result<
            std::result::Result<Message, &'static str>,
            tokio::time::error::Elapsed,
        > = Ok(Ok(Message::DictationMuteAck {
            enabled: false,
            busy: false,
        }));
        let legacy_declined: std::result::Result<
            std::result::Result<Message, &'static str>,
            tokio::time::error::Elapsed,
        > = Ok(Ok(serde_json::from_str(
            r#"{"type":"dictation_mute_ack","enabled":false}"#,
        )
        .unwrap()));

        assert_eq!(
            classify_mute_ack(&closed),
            MuteAckDisposition::RetryTransport
        );
        assert_eq!(classify_mute_ack(&declined), MuteAckDisposition::Declined);
        assert_eq!(
            classify_mute_ack(&legacy_declined),
            MuteAckDisposition::Declined
        );
    }

    #[test]
    fn transport_retry_backoff_is_exponential_and_capped_for_legacy_peers() {
        assert_eq!(
            (1..=7).map(transport_retry_delay).collect::<Vec<_>>(),
            [
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
                Duration::from_secs(8),
                Duration::from_secs(8),
                Duration::from_secs(8),
                Duration::from_secs(8),
            ]
        );
    }

    #[tokio::test]
    async fn transport_failure_retries_the_same_recording_until_acknowledged() {
        let active = Arc::new(AtomicBool::new(true));
        let mut attempts = [
            Ok(Err("transient close")),
            Ok(Ok(Message::DictationMuteAck {
                enabled: true,
                busy: false,
            })),
        ]
        .into_iter();
        let mut attempt_count = 0;
        let accepted = loop {
            let ack = attempts.next().expect("retry should make another attempt");
            attempt_count += 1;
            match classify_mute_ack(&ack) {
                MuteAckDisposition::Enabled => break true,
                MuteAckDisposition::RetryTransport => {
                    assert!(
                        wait_for_busy_retry(
                            || active.load(Ordering::Relaxed),
                            Duration::from_millis(1),
                        )
                        .await,
                        "transport retry must remain eligible for the active recording"
                    );
                }
                MuteAckDisposition::Busy => unreachable!("fixture has no busy ACK"),
                MuteAckDisposition::Declined => {
                    panic!("a transport failure must not be treated as explicit opt-out")
                }
            }
        };

        assert!(accepted);
        assert_eq!(attempt_count, 2);
    }

    #[tokio::test]
    async fn a_wrong_saved_route_pin_does_not_block_a_later_lan_candidate() {
        let attempted = Arc::new(std::sync::Mutex::new(Vec::new()));
        let attempted_by_connector = attempted.clone();
        let scan = first_pinned_candidate(
            ["saved Tailscale", "discovered LAN"],
            &std::collections::HashSet::new(),
            || true,
            move |route| {
                let attempted = attempted_by_connector.clone();
                async move {
                    attempted.lock().unwrap().push(route);
                    if route == "saved Tailscale" {
                        CandidateAttempt::PinMismatch
                    } else {
                        CandidateAttempt::Pinned(route)
                    }
                }
            },
        )
        .await;

        assert_eq!(scan.pinned, Some("discovered LAN"));
        assert_eq!(scan.pin_mismatches, ["saved Tailscale"]);
        assert_eq!(
            *attempted.lock().unwrap(),
            ["saved Tailscale", "discovered LAN"]
        );
    }

    #[tokio::test]
    async fn a_wrong_saved_pin_is_skipped_while_a_transient_lan_route_retries() {
        let attempted = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut rejected = std::collections::HashSet::new();

        let first_attempts = attempted.clone();
        let first = first_pinned_candidate(
            ["saved Tailscale", "discovered LAN"],
            &rejected,
            || true,
            move |route| {
                let attempts = first_attempts.clone();
                async move {
                    attempts.lock().unwrap().push(route);
                    if route == "saved Tailscale" {
                        CandidateAttempt::<()>::PinMismatch
                    } else {
                        CandidateAttempt::<()>::ConnectFailed
                    }
                }
            },
        )
        .await;
        rejected.extend(first.pin_mismatches);
        assert!(first.pinned.is_none());
        assert!(first.saw_connect_failed);
        assert_eq!(rejected, ["saved Tailscale"].into());

        let second_attempts = attempted.clone();
        let second = first_pinned_candidate(
            ["saved Tailscale", "discovered LAN"],
            &rejected,
            || true,
            move |route| {
                let attempts = second_attempts.clone();
                async move {
                    attempts.lock().unwrap().push(route);
                    CandidateAttempt::Pinned(route)
                }
            },
        )
        .await;

        assert_eq!(second.pinned, Some("discovered LAN"));
        assert_eq!(
            *attempted.lock().unwrap(),
            ["saved Tailscale", "discovered LAN", "discovered LAN"]
        );
    }

    #[tokio::test]
    async fn a_new_route_is_tried_after_known_pin_mismatches_are_filtered() {
        let mut rejected = std::collections::HashSet::new();
        let first = first_pinned_candidate(
            ["saved Tailscale"],
            &rejected,
            || true,
            |_| async { CandidateAttempt::<()>::PinMismatch },
        )
        .await;
        let should_retry = first.saw_connect_failed || !first.pin_mismatches.is_empty();
        rejected.extend(first.pin_mismatches);
        assert!(should_retry);

        let attempted = Arc::new(std::sync::Mutex::new(Vec::new()));
        let attempted_by_connector = attempted.clone();
        let second = first_pinned_candidate(
            ["saved Tailscale", "new LAN candidate"],
            &rejected,
            || true,
            move |route| {
                let attempted = attempted_by_connector.clone();
                async move {
                    attempted.lock().unwrap().push(route);
                    CandidateAttempt::Pinned(route)
                }
            },
        )
        .await;

        assert_eq!(second.pinned, Some("new LAN candidate"));
        assert_eq!(*attempted.lock().unwrap(), ["new LAN candidate"]);
    }

    #[tokio::test]
    async fn busy_retry_is_delayed_and_stops_when_recording_ends() {
        let active = Arc::new(AtomicBool::new(true));
        let active_for_task = active.clone();
        let retry = tokio::spawn(async move {
            wait_for_busy_retry(
                || active_for_task.load(Ordering::Relaxed),
                Duration::from_millis(60),
            )
            .await
        });

        tokio::time::sleep(Duration::from_millis(10)).await;
        active.store(false, Ordering::Relaxed);
        assert!(!tokio::time::timeout(Duration::from_millis(150), retry)
            .await
            .unwrap()
            .unwrap());
        assert!(wait_for_busy_retry(|| true, Duration::from_millis(20)).await);
    }

    #[test]
    fn active_mute_leases_release_general_slots_and_stay_bounded() {
        let incoming_slots = Arc::new(Semaphore::new(MAX_INCOMING_CONNECTIONS));
        let lease_slots = Arc::new(Semaphore::new(MAX_ACTIVE_MUTE_LEASES));
        let mut leases = Vec::new();

        for _ in 0..MAX_ACTIVE_MUTE_LEASES {
            let incoming = incoming_slots
                .clone()
                .try_acquire_owned()
                .expect("general slot is available");
            leases.push(
                handoff_to_mute_lease(incoming, &lease_slots)
                    .expect("dedicated lease slot is available"),
            );
        }

        assert_eq!(incoming_slots.available_permits(), MAX_INCOMING_CONNECTIONS);
        assert_eq!(lease_slots.available_permits(), 0);
        let incoming = incoming_slots
            .clone()
            .try_acquire_owned()
            .expect("long leases must not consume general slots");
        assert!(
            handoff_to_mute_lease(incoming, &lease_slots).is_none(),
            "the dedicated active lease pool must remain bounded"
        );
        assert_eq!(incoming_slots.available_permits(), MAX_INCOMING_CONNECTIONS);

        drop(leases.pop());
        let incoming = incoming_slots
            .clone()
            .try_acquire_owned()
            .expect("general capacity remains available");
        assert!(handoff_to_mute_lease(incoming, &lease_slots).is_some());
    }

    #[tokio::test]
    async fn a_new_recording_identity_can_retry_after_opt_out() {
        let declined_recording = Arc::new(AtomicBool::new(true));
        let current = Arc::new(std::sync::Mutex::new(declined_recording.clone()));
        let task_recording = declined_recording.clone();
        let task_current = current.clone();
        let task = tokio::spawn(async move {
            wait_for_recording_to_end(|| {
                let current = task_current.lock().unwrap();
                same_session(&task_recording, &current)
            })
            .await;
        });

        tokio::time::sleep(STATE_CHECK).await;
        let next_recording = Arc::new(AtomicBool::new(true));
        *current.lock().unwrap() = next_recording.clone();
        tokio::time::timeout(STATE_CHECK * 2, task)
            .await
            .unwrap()
            .unwrap();
        assert!(
            same_session(&next_recording, &current.lock().unwrap()),
            "a new recording has its own active identity and can start a fresh request"
        );
    }

    #[tokio::test]
    async fn disconnect_and_explicit_stop_release_without_waiting_for_expiry() {
        crate::legal_consent::enable_test_consent();
        for explicit in [false, true] {
            let (mut sender, mut receiver) = tokio::io::duplex(512);
            if explicit {
                send_message(&mut sender, Message::DictationMuteEnd)
                    .await
                    .unwrap();
            } else {
                drop(sender);
            }
            tokio::time::timeout(Duration::from_millis(40), lease(&mut receiver, || true))
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn stalled_connection_and_partial_frame_cannot_hold_mute_forever() {
        crate::legal_consent::enable_test_consent();
        for partial in [false, true] {
            let (mut sender, mut receiver) = tokio::io::duplex(512);
            if partial {
                sender.write_all(&[0, 0]).await.unwrap();
            }
            tokio::time::timeout(Duration::from_millis(200), lease(&mut receiver, || true))
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn heartbeats_renew_lease_but_revoking_consent_releases_it() {
        crate::legal_consent::enable_test_consent();
        let (mut sender, mut receiver) = tokio::io::duplex(512);
        let consent = Arc::new(AtomicBool::new(true));
        let enabled = consent.clone();
        let task =
            tokio::spawn(
                async move { lease(&mut receiver, || enabled.load(Ordering::Relaxed)).await },
            );
        for _ in 0..5 {
            send_message(&mut sender, Message::DictationMuteHeartbeat)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(25)).await;
            assert!(!task.is_finished(), "heartbeats must keep the lease alive");
        }
        consent.store(false, Ordering::Relaxed);
        tokio::time::timeout(Duration::from_millis(40), task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn state_checks_do_not_corrupt_a_slow_frame() {
        crate::legal_consent::enable_test_consent();
        let (mut sender, mut receiver) = tokio::io::duplex(512);
        let body = serde_json::to_vec(&Message::DictationMuteHeartbeat).unwrap();
        let task = tokio::spawn(async move { lease(&mut receiver, || true).await });
        sender
            .write_all(&(body.len() as u32).to_be_bytes()[..2])
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        sender
            .write_all(&(body.len() as u32).to_be_bytes()[2..])
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(15)).await;
        sender.write_all(&body).await.unwrap();
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(
            !task.is_finished(),
            "a completed slow heartbeat renews the lease"
        );
        send_message(&mut sender, Message::DictationMuteEnd)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_millis(40), task)
            .await
            .unwrap()
            .unwrap();
    }
}
