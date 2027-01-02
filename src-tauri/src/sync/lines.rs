use std::future::Future;
use std::net::SocketAddrV4;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};

use super::linking::{Carrier, Running};
use super::nearby::Group;
use super::*;
use crate::sync::limits::Quota;
use crate::sync::line::{Keys, MOST_PLACES};
use crate::sync::link::{self, Arrival, Event, OtherHistory, Setup};
use crate::sync::office::{News, Office, Order, Post, Target, EVERYONE};

const CALL_PATIENCE: Duration = Duration::from_secs(3);
const DETOUR: Duration = Duration::from_secs(600);
const LONGEST_DETOUR: Duration = Duration::from_secs(24 * 3600);
const ASLEEP: Duration = Duration::from_secs(20);

const WHERE: u8 = 0xc8;
const WHERE_LENGTH: usize = 27;
const ASK_AGAIN: [Duration; 4] = [Duration::from_secs(5), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(600)];
const MOST_A_SECOND: u32 = 16;

fn where_are_you(from: &str, to: &str, port: u16, nonce: [u8; 8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let head = [&[WHERE], &nonce[..], &port.to_be_bytes()].concat();
    let proof = Sha256::digest([b"verenu where are you", &head[..], from.as_bytes(), b"|", to.as_bytes()].concat());
    [&head[..], &proof[..16]].concat()
}

fn asks_for(packet: &[u8], from: &str, to: &str) -> Option<u16> {
    if packet.len() != WHERE_LENGTH || packet[0] != WHERE { return None; }
    let port = u16::from_be_bytes([packet[9], packet[10]]);
    (packet == where_are_you(from, to, port, packet[1..9].try_into().expect("eight bytes"))).then_some(port)
}

fn has_room(heard: &mut (Option<Instant>, u32), now: Instant) -> bool {
    if heard.0.is_none_or(|since| now - since >= Duration::from_secs(1)) { *heard = (Some(now), 0); }
    heard.1 += 1;
    heard.1 <= MOST_A_SECOND
}

struct Detour { until: Instant, times: u32 }

struct Desk { orders: mpsc::UnboundedSender<Order>, public: [u8; 32], open: bool, task: tauri::async_runtime::JoinHandle<()> }

#[derive(Default)]
struct Asking { times: usize, next: Option<Instant> }

#[derive(Default)]
pub(super) struct Lines {
    asking: Mutex<Asking>,
    desk: Mutex<Option<Desk>>,
    teach: Mutex<HashMap<String, Arc<AtomicBool>>>,
    recalls: Mutex<HashSet<String>>,
    detours: Mutex<HashMap<String, Detour>>,
    ringing: Mutex<HashMap<String, Vec<oneshot::Sender<()>>>>,
    looked: Mutex<Option<SystemTime>>,
    here: Mutex<Vec<SocketAddrV4>>,
    group: Mutex<Option<Arc<Group>>>,
}

impl Lines {
    fn order(&self, order: Order) { if let Some(desk) = &*self.desk.lock().expect("desk lock") { let _ = desk.orders.send(order); } }

    pub fn setup(&self, peer: &str, quota: Quota) -> Setup {
        Setup { card: self.desk.lock().expect("desk lock").as_ref().filter(|desk| desk.open).map(|desk| desk.public), teach: self.teach(peer), quota }
    }

    fn is_open(&self) -> bool { self.desk.lock().expect("desk lock").as_ref().is_some_and(|desk| desk.open) }

    fn picked_up(&self, peer: &str, answered: bool) {
        let waiting = self.ringing.lock().expect("ringing lock").remove(peer).unwrap_or_default();
        if answered { for tell in waiting { let _ = tell.send(()); } }
    }

    fn teach(&self, peer: &str) -> Arc<AtomicBool> {
        self.teach.lock().expect("teach lock").entry(peer.to_string()).or_insert_with(|| Arc::new(AtomicBool::new(true))).clone()
    }

    pub fn hang_up(&self, peer: &str) {
        self.picked_up(peer, false);
        self.order(Order::HangUp(peer.to_string()));
    }
    pub fn learn(&self, peer: &str, addresses: Vec<SocketAddr>) { self.order(Order::Learn(peer.to_string(), addresses)); }

    pub fn here(&self, interfaces: &[if_addrs::Interface], port: u16) {
        if let Some(group) = &*self.group.lock().expect("group lock") { group.follow(interfaces); }
        let mut found: Vec<_> = interfaces.iter().filter(|interface| is_own_route(&interface.name, interface.ip(), interface.is_p2p()))
            .filter_map(|interface| match interface.ip() { IpAddr::V4(ip) => Some(SocketAddrV4::new(ip, port)), IpAddr::V6(_) => None }).collect();
        found.sort_unstable_by_key(|place| (!is_tailscale_address(*place.ip()), *place.ip()));
        found.dedup();
        found.truncate(MOST_PLACES);
        let mut here = self.here.lock().expect("here lock");
        if found.is_empty() || *here == found || !self.is_open() { return; }
        here.clone_from(&found);
        self.order(Order::Here(found));
    }

    pub fn call_me(&self, name: &str) { self.order(Order::Name(name.to_string())); }

    pub fn take_detour(&self, peer: &str) {
        let mut detours = self.detours.lock().expect("detours lock");
        let times = detours.get(peer).map_or(0, |detour| detour.times + 1);
        detours.insert(peer.to_string(), Detour { until: Instant::now() + (DETOUR * (1 << times.min(8))).min(LONGEST_DETOUR), times });
    }

    fn on_detour(&self, peer: &str) -> bool { self.detours.lock().expect("detours lock").get(peer).is_some_and(|detour| detour.until > Instant::now()) }

    pub fn look_around(&self, moved: bool) {
        let now = SystemTime::now();
        let last = self.looked.lock().expect("looked lock").replace(now);
        let slept = last.is_some_and(|last| now.duration_since(last).is_ok_and(|passed| passed > ASLEEP));
        if moved { self.detours.lock().expect("detours lock").clear(); }
        if moved || slept { *self.asking.lock().expect("asking lock") = Asking::default(); }
        if moved || slept { self.order(Order::Wake { moved }); }
    }
}

async fn answered_or<T>(mut told: oneshot::Receiver<()>, wait: bool, otherwise: impl Future<Output = T>) -> Option<T> {
    if wait {
        match tokio::time::timeout(CALL_PATIENCE, &mut told).await {
            Ok(Ok(())) => return None,
            // The call is off, and a receiver must not be asked twice.
            Ok(Err(_)) => return Some(otherwise.await),
            Err(_) => {}
        }
    }
    tokio::select! {
        biased;
        Ok(()) = &mut told => None,
        result = otherwise => Some(result),
    }
}

struct Mailbox { socket: UdpSocket, group: Option<Arc<Group>>, manager: SyncManager, heard: Mutex<(Option<Instant>, u32)> }

impl Post for Mailbox {
    async fn receive(&self) -> (Vec<u8>, SocketAddr) {
        let mut buffer = [0; 2048];
        let mut shared = [0; 2048];
        loop {
            let everyone = async { match &self.group { Some(group) => group.receive(&mut shared).await, None => std::future::pending().await } };
            let arrived = tokio::select! {
                arrived = self.socket.recv_from(&mut buffer) => arrived,
                arrived = everyone => arrived.inspect(|(length, _)| buffer[..*length].copy_from_slice(&shared[..*length])),
            };
            match arrived {
                Ok((WHERE_LENGTH, from)) if buffer[0] == WHERE => {
                    if from.port() == 0 && has_room(&mut self.heard.lock().expect("heard lock"), Instant::now()) { self.manager.hear_where(&buffer[..WHERE_LENGTH], from.ip()); }
                }
                Ok((length, from)) => return (buffer[..length].to_vec(), from),
                // Windows says here that nobody was there for an earlier packet.
                Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
    }

    async fn send(&self, packet: Vec<u8>, to: SocketAddr, unused_port: bool) {
        if crate::legal_consent::require_network().is_err() { return; }
        #[cfg(test)] if std::env::var_os("TRACE").is_some() { eprintln!("{} packet to {to}: {} bytes, head {:02x}", chrono::Utc::now().format("%M:%S%.3f"), packet.len(), packet[0]); }
        if to == EVERYONE { if let Some(group) = &self.group { group.send(&packet); } }
        else if !unused_port { let _ = self.socket.send_to(&packet, to).await; }
        else if let Ok(socket) = UdpSocket::bind("0.0.0.0:0").await { let _ = socket.send_to(&packet, to).await; }
    }
}

impl SyncManager {
    pub(super) async fn open_lines(&self, port: u16) -> Result<()> {
        let keys = {
            let guard = self.inner.identity.read().expect("identity lock");
            Keys::from_identity(guard.as_ref().ok_or_else(|| anyhow!("identity missing"))?.tls_key().secret_pkcs8_der())?
        };
        let last = self.inner.links.lines.desk.lock().expect("desk lock").take();
        if let Some(last) = last { let _ = last.task.await; }
        let socket = UdpSocket::bind(("0.0.0.0", port)).await?;
        for key in { let conn = self.lock_db()?; sync_store::line_keys(&conn)? } {
            if let Some(address) = key.address.and_then(|address| address.parse().ok()) { self.inner.links.remember(&key.device_uuid, address); }
        }
        let group = Group::open().inspect_err(|error| log::warn!("sync: devices with new addresses are only found by their old ones: {error:#}")).ok().map(Arc::new);
        *self.inner.links.lines.group.lock().expect("group lock") = group.clone();
        let (orders, taken) = mpsc::unbounded_channel();
        let public = keys.public;
        let office = Office::new(self.inner.db.clone(), self.device_uuid(), keys, self.inner.links.next_id.clone(), self.inner.limits.clone(), tokio::time::Instant::now());
        let manager = self.clone();
        let task = tauri::async_runtime::spawn(office.run(taken, Mailbox { socket, group, manager: self.clone(), heard: Mutex::default() }, move |news| manager.hear_news(news)));
        self.inner.links.lines.here.lock().expect("here lock").clear();
        *self.inner.links.lines.desk.lock().expect("desk lock") = Some(Desk { orders, public, open: true, task });
        self.inner.links.lines.call_me(&self.device_info().name);
        Ok(())
    }

    fn own_fingerprint(&self) -> Option<String> {
        self.inner.identity.read().expect("identity lock").as_ref().map(|identity| identity::fingerprint_of(identity.cert_der()))
    }

    pub(super) fn ask_for_lost_devices(&self) {
        let lines = &self.inner.links.lines;
        let Some(group) = lines.group.lock().expect("group lock").clone() else { return };
        let times = {
            let mut asking = lines.asking.lock().expect("asking lock");
            if asking.next.is_some_and(|next| Instant::now() < next) { return; }
            asking.next = Some(Instant::now() + ASK_AGAIN[asking.times.min(ASK_AGAIN.len() - 1)]);
            asking.times += 1;
            asking.times
        };
        let Some(own) = self.own_fingerprint() else { return };
        let port = self.inner.listener_port.load(Ordering::Relaxed);
        let mut peers = conn_peers(&self.inner.db);
        let turn = (times - 1) * MOST_A_SECOND as usize % peers.len().max(1);
        peers.rotate_left(turn);
        for peer in peers {
            let uuid = &peer.device_uuid;
            if self.inner.links.has(uuid) || !self.addr_candidates_for_peer(uuid).is_ok_and(|routes| routes.is_empty() || self.line_key(uuid).is_none() && self.keeps_failing(uuid)) { continue; }
            let nonce = uuid::Uuid::new_v4().as_bytes()[..8].try_into().expect("eight bytes");
            group.send(&where_are_you(&own, &peer.cert_fp, port, nonce));
        }
    }

    fn hear_where(&self, packet: &[u8], ip: IpAddr) {
        let Some(own) = self.own_fingerprint() else { return };
        let Some((peer, port)) = conn_peers(&self.inner.db).into_iter().find_map(|peer| asks_for(packet, &peer.cert_fp, &own).map(|port| (peer.device_uuid, port))) else { return };
        if port == 0 || self.inner.links.has(&peer) || !self.inner.links.may_look_after(&peer) { return; }
        self.remember_routes(&peer, &[SocketAddr::new(ip, port)], true);
        let manager = self.clone();
        tauri::async_runtime::spawn(async move { let _ = manager.sync_to_peer(&peer, "automatic").await; });
    }

    pub(super) fn close_lines(&self) {
        self.inner.links.lines.order(Order::Stop);
        self.inner.links.lines.group.lock().expect("group lock").take();
        if let Some(desk) = &mut *self.inner.links.lines.desk.lock().expect("desk lock") { desk.open = false; }
        self.inner.links.lines.ringing.lock().expect("ringing lock").clear();
    }

    fn line_key(&self, peer: &str) -> Option<sync_store::LineKey> {
        self.lock_db().ok().and_then(|conn| sync_store::line_keys(&conn).ok())?.into_iter().find(|key| key.device_uuid == peer)
    }

    pub(super) fn can_call(&self, peer: &str) -> bool {
        let lines = &self.inner.links.lines;
        lines.is_open() && !lines.on_detour(peer) && self.line_key(peer).is_some()
    }

    fn call(&self, peer: &str, addresses: &[SocketAddr], brief: bool) -> Option<oneshot::Receiver<()>> {
        let links = &self.inner.links;
        if !links.lines.is_open() || links.lines.on_detour(peer) { return None; }
        let key = self.line_key(peer)?;
        let addresses: Vec<SocketAddr> = unique_routes(links.last_address(peer).into_iter().chain(addresses.iter().copied()).filter(SocketAddr::is_ipv4));
        if addresses.is_empty() { return None; }
        let recall = links.lines.recalls.lock().expect("recalls lock").remove(peer);
        let (tell, told) = oneshot::channel();
        {
            let mut ringing = links.lines.ringing.lock().expect("ringing lock");
            let waiting = ringing.entry(peer.to_string()).or_default();
            waiting.retain(|tell| !tell.is_closed());
            waiting.push(tell);
        }
        links.lines.order(Order::Call(Target { key, addresses, recall, brief }));
        Some(told)
    }

    pub(super) async fn reach(&self, peer: &SyncPeer, addresses: &[SocketAddr], finish: bool, patience: Duration) -> Result<Option<engine::SessionSummary>> {
        let uuid = peer.device_uuid.as_str();
        let ringing = self.inner.links.lines.ringing.lock().expect("ringing lock").contains_key(uuid);
        let connect = self.run_client_session(peer, addresses, finish, patience);
        let Some(told) = self.call(uuid, addresses, false) else { return connect.await };
        match answered_or(told, finish || !ringing, connect).await {
            Some(result) => result,
            None => self.await_link(uuid, None, finish).await.map(|()| None),
        }
    }

    pub(super) fn leave_connections(&self) {
        for peer in self.inner.links.settled_connections() {
            if self.inner.links.lines.on_detour(&peer) { continue; }
            self.inner.links.lines.detours.lock().expect("detours lock").entry(peer.clone()).or_insert(Detour { until: Instant::now(), times: 0 });
            let addresses = self.addr_candidates_for_peer(&peer).unwrap_or_default();
            let calling = self.call(&peer, &addresses, true).is_some();
            let mut detours = self.inner.links.lines.detours.lock().expect("detours lock");
            if let Some(detour) = detours.get_mut(&peer) { detour.until = Instant::now() + if calling { Duration::from_secs(60) } else { DETOUR }; }
        }
    }

    fn hear_news(&self, news: News) {
        let links = &self.inner.links;
        match news {
            News::Start { peer, id, first, arrivals } => self.talk(peer, id, first, arrivals),
            News::Moved { peer, address } => {
                links.remember(&peer, address);
                if let Ok(conn) = self.lock_db() { let _ = sync_store::note_line_address(&conn, &peer, &address.to_string()); }
                self.inner.emit_devices_changed();
            }
            News::Places { peer, places } => self.remember_routes(&peer, &places, true),
            News::Named { peer, name } => self.note_peer_name(&peer, &name),
            News::Silent { peer, id, silent } => {
                if !links.note_silence(&peer, id, silent) { return; }
                self.set_status(&peer, if silent { PeerState::Offline } else { PeerState::Syncing });
                if silent { if let Ok(addresses) = self.addr_candidates_for_peer(&peer) { links.lines.learn(&peer, addresses); } }
            }
            News::Unreachable { peer, id } => {
                if !links.is_running(&peer, id) { return; }
                log::info!("sync: a firewall only lets answers in, so {peer} gets a connection instead");
                links.lines.take_detour(&peer);
                let manager = self.clone();
                tauri::async_runtime::spawn(async move { let _ = manager.sync_to_peer(&peer, linking::CONNECT).await; });
            }
            News::Unanswered { peer } => {
                links.lines.picked_up(&peer, false);
                links.lines.take_detour(&peer);
            }
            News::Lost { peer } => self.call_again(&peer),
        }
    }

    fn call_again(&self, peer: &str) {
        self.inner.links.lines.recalls.lock().expect("recalls lock").insert(peer.to_string());
        let addresses = self.addr_candidates_for_peer(peer).unwrap_or_default();
        let _ = self.call(peer, &addresses, false);
    }

    fn talk(&self, peer: String, id: u64, first: Option<Vec<u8>>, arrivals: mpsc::UnboundedReceiver<Arrival>) {
        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            let links = &manager.inner.links;
            let (handle, control) = link::control(Box::new(|| None), Setup { card: None, teach: links.lines.teach(&peer), quota: Quota::new(&manager.inner.limits, &peer) });
            let host = ManagerHost::new(&manager.inner);
            let depart = |departure| links.lines.order(Order::Depart(peer.clone(), id, departure));
            let (mut greeted, mut settled) = (false, false);
            let result = link::converse(&manager.inner.db, &host, &peer, first, arrivals, depart, links.listen(), control, |event| {
                if matches!(event, Event::Ready) && !greeted {
                    greeted = true;
                    links.replace(&peer, Running::new(id, handle.clone(), Carrier::Packets { silent: None, redial: Instant::now() }));
                    let paired = manager.lock_db().and_then(|conn| sync_store::get_peer(&conn, &peer)).is_ok_and(|peer| peer.is_some());
                    if !paired { handle.close(); }
                    if let Some(detour) = links.lines.detours.lock().expect("detours lock").get_mut(&peer) { detour.until = Instant::now(); }
                    links.lines.picked_up(&peer, true);
                }
                manager.follow(&peer, event, &mut settled);
            }).await;
            links.lines.order(Order::Ended { peer: peer.clone(), id, deliver: result.is_ok() });
            if !links.forget(&peer, id) && greeted { return; }
            match result {
                Ok(()) => {}
                Err(error) if error.is::<OtherHistory>() => manager.call_again(&peer),
                Err(error) => {
                    links.lines.picked_up(&peer, false);
                    links.lines.recalls.lock().expect("recalls lock").insert(peer.clone());
                    manager.link_failed(&peer, &error, greeted, settled);
                    if !greeted { manager.bump_backoff(&peer); }
                    manager.inner.pending_changes.lock().expect("pending changes lock").insert(peer.clone());
                }
            }
            manager.inner.emit_devices_changed();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_devices_understand_who_asks_for_whom() {
        let (a, b, c) = ("aa11", "bb22", "cc33");
        let packet = where_are_you(a, b, 50_123, [7; 8]);
        assert_eq!(packet.len(), WHERE_LENGTH);
        assert_eq!(asks_for(&packet, a, b), Some(50_123));
        for (from, to) in [(a, c), (c, b), (b, a)] { assert_eq!(asks_for(&packet, from, to), None); }
        for index in 0..WHERE_LENGTH { let mut other = packet.clone(); other[index] ^= 1; assert_eq!(asks_for(&other, a, b), None, "byte {index}"); }
        assert_ne!(packet[11..], where_are_you(a, b, 50_123, [8; 8])[11..], "the same packet twice would give them away");
    }

    #[test]
    fn a_flood_of_questions_costs_little() {
        let (mut heard, start) = ((None, 0), Instant::now());
        for second in 0..3 { assert_eq!((0..1000).filter(|at| has_room(&mut heard, start + Duration::from_millis(second * 1000 + at))).count(), 16); }
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_is_called_off_leaves_it_to_a_connection() {
        for wait in [true, false] {
            let (tell, told) = oneshot::channel();
            drop(tell);
            assert_eq!(answered_or(told, wait, async { "connected" }).await, Some("connected"));

            let (tell, told) = oneshot::channel();
            let answer = async { tokio::time::sleep(CALL_PATIENCE * 2).await; let _ = tell.send(()); };
            let (result, ()) = tokio::join!(answered_or(told, wait, std::future::pending::<&str>()), answer);
            assert_eq!(result, None);
        }
    }
}
