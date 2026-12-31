//! Devices that call each other over a pretend network. Time is pretend as well, so hours
//! of silence pass at once.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::{rngs::StdRng, Rng, SeedableRng};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::limits::{Kind, Limits, Quota};
use super::line::Keys;
use super::link::{self, Event, Handle, OtherHistory, Setup};
use super::link_tests::{join, Device, A, B, C, CLEAN, RAW};
use super::office::{News, Office, Order, Post, Target, EVERYONE};
use super::store as sync_store;
use crate::data::db;

/// IPv4 and UDP headers.
const HEADERS: u64 = 28;

type Packet = (Vec<u8>, SocketAddr);

struct Net {
    doors: Mutex<HashMap<SocketAddr, mpsc::UnboundedSender<Packet>>>,
    /// Addresses where a firewall only lets answers in, and who was spoken to from where.
    walls: Mutex<HashSet<SocketAddr>>,
    spoken: Mutex<HashMap<(SocketAddr, SocketAddr), Instant>>,
    random: Mutex<StdRng>,
    loss: Mutex<f64>,
    delay: Duration,
    down: AtomicBool,
    /// First bytes of addresses that do not work at the moment.
    dead: Mutex<HashSet<u8>>,
    /// First bytes of packets that get lost, as if the other device did not know them.
    unknown: Mutex<HashSet<u8>>,
    bytes: AtomicU64,
    packets: AtomicU64,
    /// Every packet that was ever sent, for replays.
    seen: Mutex<Vec<(Vec<u8>, SocketAddr, SocketAddr)>>,
}

impl Net {
    fn new(seed: u64, loss: f64, delay: Duration) -> Arc<Self> {
        Arc::new(Self { doors: Mutex::default(), walls: Mutex::default(), spoken: Mutex::default(), random: Mutex::new(StdRng::seed_from_u64(seed)), loss: Mutex::new(loss), delay, down: AtomicBool::new(false), dead: Mutex::default(), unknown: Mutex::default(), bytes: AtomicU64::new(0), packets: AtomicU64::new(0), seen: Mutex::default() })
    }

    fn send(self: &Arc<Self>, packet: Vec<u8>, from: SocketAddr, to: SocketAddr) {
        self.bytes.fetch_add(packet.len() as u64 + HEADERS, Ordering::SeqCst);
        self.packets.fetch_add(1, Ordering::SeqCst);
        if std::env::var_os("TRACE").is_some() { eprintln!("{:?} {from} > {to} {} bytes, head {:02x}", Instant::now(), packet.len(), packet[0]); }
        self.seen.lock().unwrap().push((packet.clone(), from, to));
        self.spoken.lock().unwrap().insert((from, to), Instant::now());
        if to != EVERYONE { return self.carry(packet, from, to); }
        // Only reaches the network that the sender is on.
        let doors: Vec<SocketAddr> = self.doors.lock().unwrap().keys().filter(|door| network(**door) == network(from) && door.ip() != from.ip()).copied().collect();
        for door in doors { self.carry(packet.clone(), SocketAddr::new(from.ip(), 0), door); }
    }

    /// Packets that went to everyone.
    fn shouts(&self) -> Vec<(Vec<u8>, SocketAddr)> { self.seen.lock().unwrap().iter().filter(|(.., to)| *to == EVERYONE).map(|(packet, from, _)| (packet.clone(), *from)).collect() }

    fn carry(self: &Arc<Self>, packet: Vec<u8>, from: SocketAddr, to: SocketAddr) {
        let (lost, delay) = { let mut random = self.random.lock().unwrap(); (random.gen_bool(*self.loss.lock().unwrap()), self.delay.mul_f64(random.gen_range(0.8..1.3))) };
        if lost || self.down.load(Ordering::SeqCst) { return; }
        let network = network(to);
        if self.dead.lock().unwrap().contains(&network) || self.unknown.lock().unwrap().contains(&packet[0]) { return; }
        // The way through Tailscale is longer.
        let delay = if network == 100 { delay * 3 } else { delay };
        if self.walls.lock().unwrap().contains(&to) && !self.spoken.lock().unwrap().get(&(to, from)).is_some_and(|at| at.elapsed() < Duration::from_secs(120)) { return; }
        let net = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            if let Some(door) = net.doors.lock().unwrap().get(&to) { let _ = door.send((packet, from)); }
        });
    }

    fn total(&self) -> (u64, u64) { (self.packets.load(Ordering::SeqCst), self.bytes.load(Ordering::SeqCst)) }
}

fn address(last: u8) -> SocketAddr { SocketAddr::from(([10, 0, 0, last], 50_000)) }
fn far(last: u8) -> SocketAddr { SocketAddr::from(([100, 64, 0, last], 50_000)) }
fn network(address: SocketAddr) -> u8 { match address.ip() { IpAddr::V4(ip) => ip.octets()[0], IpAddr::V6(_) => 0 } }
fn places(last: u8) -> Order { Order::Here([far(last), address(last)].into_iter().map(|at| match at { SocketAddr::V4(at) => at, SocketAddr::V6(_) => unreachable!() }).collect()) }
fn keys(uuid: &str) -> Keys { Keys::from_identity(uuid.as_bytes()).unwrap() }

struct Mailbox { net: Arc<Net>, at: Arc<Mutex<SocketAddr>>, arriving: tokio::sync::Mutex<mpsc::UnboundedReceiver<Packet>> }

impl Post for Mailbox {
    async fn receive(&self) -> Packet { match self.arriving.lock().await.recv().await { Some(packet) => packet, None => std::future::pending().await } }
    async fn send(&self, packet: Vec<u8>, to: SocketAddr, unused_port: bool) {
        let mut from = *self.at.lock().unwrap();
        // As the system does it: the sender's address is the one on the same network.
        if network(to) == 100 { if let IpAddr::V4(ip) = from.ip() { from.set_ip(Ipv4Addr::new(100, 64, 0, ip.octets()[3]).into()); } }
        if unused_port { from.set_port(60_000); }
        self.net.send(packet, from, to);
    }
}

/// One run of the app on a device.
struct App {
    uuid: &'static str,
    db: crate::DbHandle,
    orders: mpsc::UnboundedSender<Order>,
    lines: Arc<Mutex<HashMap<String, (u64, Handle)>>>,
    log: Arc<Mutex<Vec<String>>>,
    at: Arc<Mutex<SocketAddr>>,
    limits: Arc<Limits>,
    task: tokio::task::JoinHandle<()>,
}

impl App {
    fn start(net: &Arc<Net>, device: &Device, at: SocketAddr) -> Self { Self::start_with(net, device, at, Limits::default()) }

    fn start_with(net: &Arc<Net>, device: &Device, at: SocketAddr, limits: Limits) -> Self {
        let limits = Arc::new(limits);
        let own_limits = limits.clone();
        // The clock in a call has to be later than that of the last run.
        std::thread::sleep(Duration::from_millis(3));
        let (orders, taken) = mpsc::unbounded_channel();
        let (door, arriving) = mpsc::unbounded_channel();
        net.doors.lock().unwrap().insert(at, door);
        let office = Office::new(device.db.clone(), device.uuid.into(), keys(device.uuid), Arc::new(AtomicU64::new(1)), limits.clone(), Instant::now());
        let lines: Arc<Mutex<HashMap<String, (u64, Handle)>>> = Arc::default();
        let log: Arc<Mutex<Vec<String>>> = Arc::default();
        let at = Arc::new(Mutex::new(at));
        let (net, place) = (net.clone(), at.clone());
        let news = {
            let (db, host, changed, orders, lines, log, uuid) = (device.db.clone(), device.host.clone(), device.changed.clone(), orders.clone(), lines.clone(), log.clone(), device.uuid);
            let teach: Mutex<HashMap<String, Arc<AtomicBool>>> = Mutex::default();
            move |news: News| match news {
                News::Start { peer, id, first, arrivals } => {
                    let teach = teach.lock().unwrap().entry(peer.clone()).or_insert_with(|| Arc::new(AtomicBool::new(true))).clone();
                    let (handle, control) = link::control(Box::new(|| None), Setup { card: None, teach, quota: Quota::new(&limits, &peer) });
                    let (db, host, listening, changed, orders, lines, log) = (db.clone(), host.clone(), changed.subscribe(), changed.clone(), orders.clone(), lines.clone(), log.clone());
                    tokio::spawn(async move {
                        let depart = { let (orders, peer) = (orders.clone(), peer.clone()); move |departure| { let _ = orders.send(Order::Depart(peer.clone(), id, departure)); } };
                        let result = link::converse(&db, host.as_ref(), &peer, first, arrivals, depart, listening, control, |event| match event {
                            Event::Ready => { lines.lock().unwrap().insert(peer.clone(), (id, handle.clone())); log.lock().unwrap().push("ready".into()); }
                            Event::Applied(_) => changed.send_modify(|count| *count += 1),
                            _ => {}
                        }).await;
                        let _ = orders.send(Order::Ended { peer: peer.clone(), id, deliver: result.is_ok() });
                        { let mut lines = lines.lock().unwrap(); if lines.get(&peer).is_some_and(|(own, _)| *own == id) { lines.remove(&peer); } }
                        if let Err(error) = result {
                            log.lock().unwrap().push(format!("failed: {error}"));
                            assert!(error.is::<OtherHistory>(), "{error:#}");
                            call(&db, &orders, &peer, &[], true, false);
                        }
                    });
                }
                News::Moved { peer, address } => { sync_store::note_line_address(&db.lock().unwrap(), &peer, &address.to_string()).unwrap(); }
                News::Places { places, .. } => log.lock().unwrap().push(format!("places {places:?}")),
                News::Named { name, .. } => log.lock().unwrap().push(format!("named {name}")),
                News::Lost { peer } => { log.lock().unwrap().push("lost".into()); call(&db, &orders, &peer, &[], true, false); }
                News::Silent { silent, .. } => log.lock().unwrap().push(format!("silent {silent}")),
                News::Unreachable { .. } => log.lock().unwrap().push(format!("{uuid} is unreachable")),
                News::Unanswered { .. } => log.lock().unwrap().push("unanswered".into()),
            }
        };
        let task = tokio::spawn(office.run(taken, Mailbox { net, at: place, arriving: tokio::sync::Mutex::new(arriving) }, news));
        Self { uuid: device.uuid, db: device.db.clone(), orders, lines, log, at, limits: own_limits, task }
    }

    fn call(&self, peer: &Device, addresses: &[SocketAddr]) { call(&self.db, &self.orders, peer.uuid, addresses, false, false); }

    /// Moves this device to another address without telling anyone.
    fn move_to(&self, net: &Net, to: SocketAddr) {
        let mut at = self.at.lock().unwrap();
        let mut doors = net.doors.lock().unwrap();
        let door = doors.remove(&at).unwrap();
        doors.insert(to, door);
        *at = to;
    }

    /// Makes this device reachable through Tailscale as well.
    fn on_tailscale(&self, net: &Net, last: u8) {
        let mut doors = net.doors.lock().unwrap();
        let door = doors[&address(last)].clone();
        doors.insert(far(last), door);
    }

    fn quit(self, net: &Net) {
        self.task.abort();
        net.doors.lock().unwrap().remove(&*self.at.lock().unwrap());
    }

    fn log(&self) -> Vec<String> { self.log.lock().unwrap().clone() }

    async fn flush(&self, peer: &str) -> bool {
        let handle = self.lines.lock().unwrap().get(peer).map(|(_, handle)| handle.clone());
        match handle { Some(handle) => tokio::time::timeout(Duration::from_secs(60), handle.flush()).await.is_ok_and(|result| result.is_ok()), None => false }
    }
}

fn call(db: &crate::DbHandle, orders: &mpsc::UnboundedSender<Order>, peer: &str, addresses: &[SocketAddr], recall: bool, brief: bool) {
    let key = sync_store::line_keys(&db.lock().unwrap()).unwrap().into_iter().find(|key| key.device_uuid == peer).expect("the devices met before");
    let mut all: Vec<SocketAddr> = key.address.iter().filter_map(|address| address.parse().ok()).collect();
    for address in addresses { if !all.contains(address) { all.push(*address); } }
    let _ = orders.send(Order::Call(Target { key, addresses: all, recall, brief }));
}

/// What a connection leaves behind.
fn meet(a: &Device, b: &Device) {
    a.pair(b);
    introduce(a, b);
}

fn introduce(a: &Device, b: &Device) {
    for (device, other) in [(a, b), (b, a)] { sync_store::save_line_key(&device.db.lock().unwrap(), other.uuid, &keys(other.uuid).public, 0).unwrap(); }
}

async fn settle(apps: &[&App]) {
    for _ in 0..60 {
        let mut settled = true;
        for app in apps {
            let peers: Vec<String> = app.lines.lock().unwrap().keys().cloned().collect();
            settled &= !peers.is_empty();
            for peer in peers { settled &= app.flush(&peer).await; }
        }
        if settled { return; }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    panic!("the devices did not settle: {:?}", apps.iter().map(|app| (app.uuid, app.log())).collect::<Vec<_>>());
}

#[tokio::test(start_paused = true)]
async fn a_change_is_two_packets_and_silence_costs_nothing() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let context = db::insert_context_returning(&a.db, "Customer mail", None, Some("formal"), None, Some("Keep the greeting."), false).unwrap().id;
    for index in 0..40 { a.dictate(&format!("dictation number {index} {RAW}"), &format!("Dictation number {index}. {CLEAN}")); }
    let link = join(&a, &b);
    link.flush().await;
    link.close().await;
    introduce(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(40));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    eprintln!("calling: {:?}", net.total());
    assert_eq!(left.log(), ["ready"]);
    assert!(net.total().1 < 900, "{:?}", net.total());

    let before = net.total();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(net.total(), before, "an idle hour costs nothing");

    let cost = async |what: &str, sql: &str, most: u64, change: &dyn Fn()| {
        let before = net.total();
        change();
        a.poke();
        let started = Instant::now();
        while b.count(sql) == 0 { assert!(started.elapsed() < Duration::from_secs(5), "{what} did not arrive"); tokio::time::sleep(Duration::from_millis(1)).await; }
        let took = started.elapsed();
        tokio::time::sleep(Duration::from_secs(20)).await;
        let after = net.total();
        eprintln!("{what}: {} packets, {} bytes, {took:?}", after.0 - before.0, after.1 - before.1);
        assert_eq!(after.0 - before.0, 2, "{what}: one packet and its confirmation");
        assert!(after.1 - before.1 < most, "{what} took {} bytes", after.1 - before.1);
        assert!(took < Duration::from_millis(80), "{what} took {took:?}");
    };
    cost("a rename", "SELECT COUNT(*) FROM contexts WHERE name='Client mail'", 110, &|| db::update_context(&a.db, context, "Client mail").unwrap()).await;
    cost("a word", "SELECT COUNT(*) FROM dictionary WHERE term='Szczecin'", 150, &|| a.word("Szczecin")).await;
    cost("a dictation", "SELECT COUNT(*) FROM transcriptions WHERE raw_text LIKE '%Kowalski%'", 210, &|| { a.dictate("um, tell Kowalski that the train to Gdynia leaves at noon", "Tell Kowalski that the train to Gdynia leaves at noon."); }).await;
    cost("another rename", "SELECT COUNT(*) FROM contexts WHERE name='Work mail'", 100, &|| db::update_context(&a.db, context, "Work mail").unwrap()).await;
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test(start_paused = true)]
async fn calls_that_cross_end_in_one_line() {
    for seed in 0..12 {
        let (a, b) = (Device::new(A), Device::new(B));
        meet(&a, &b);
        a.word("Gdynia");
        b.word("Sopot");
        let net = Net::new(seed, if seed < 4 { 0.0 } else { 0.2 }, Duration::from_millis(400));
        let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
        left.call(&b, &[address(2)]);
        tokio::time::sleep(Duration::from_millis(seed * 60)).await;
        right.call(&a, &[address(1)]);
        settle(&[&left, &right]).await;
        assert_eq!(a.contents(), b.contents());
        if seed < 4 { assert_eq!((left.log(), right.log()), (vec!["ready".to_string()], vec!["ready".to_string()]), "seed {seed}"); }
        left.quit(&net);
        right.quit(&net);
    }
}

#[tokio::test(start_paused = true)]
async fn a_restarted_device_calls_and_gets_what_it_missed() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(3, 0.0, Duration::from_millis(100));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;

    right.quit(&net);
    a.word("Missed");
    tokio::time::sleep(Duration::from_secs(8 * 3600)).await;
    assert_eq!(left.log(), ["ready", "silent true"]);
    let (packets, bytes) = net.total();
    eprintln!("eight hours of trying: {packets} packets, {bytes} bytes");
    assert!(bytes < 6500, "{bytes}");

    // Back at another address.
    let before = net.total().1;
    let right = App::start(&net, &b, address(9));
    right.call(&a, &[]);
    settle(&[&right, &left]).await;
    assert_eq!(b.count("SELECT COUNT(*) FROM dictionary WHERE term='Missed'"), 1);
    assert_eq!(a.contents(), b.contents());
    eprintln!("coming back: {} bytes", net.total().1 - before);

    // The other device is found at its new address, and calls that go on for hours stay small.
    left.quit(&net);
    right.quit(&net);
    let left = App::start(&net, &a, address(1));
    a.word("Alone");
    let before = net.total().1;
    left.call(&b, &[address(2)]);
    tokio::time::sleep(Duration::from_secs(8 * 3600)).await;
    eprintln!("eight hours of calling: {} bytes", net.total().1 - before);
    assert!(net.total().1 - before < 20_000);
    let right = App::start(&net, &b, address(9));
    right.call(&a, &[]);
    settle(&[&right, &left]).await;
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test(start_paused = true)]
async fn a_firewall_that_only_lets_answers_in_is_noticed() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(5, 0.05, Duration::from_millis(60));
    net.walls.lock().unwrap().insert(address(1));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(left.log().contains(&format!("{A} is unreachable")), "{:?}", left.log());
    assert_eq!(right.log(), ["ready"]);
}

#[tokio::test(start_paused = true)]
async fn different_histories_only_cost_a_second_call() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..20 { a.dictate(&format!("dictation number {index} {RAW}"), &format!("Dictation number {index}. {CLEAN}")); }
    a.db.lock().unwrap().execute("UPDATE transcriptions SET created_at=datetime(created_at,'-1 hour')", []).unwrap();
    let link = join(&a, &b);
    link.flush().await;
    link.close().await;
    introduce(&a, &b);
    // As if this device kept its history for a shorter time.
    b.db.lock().unwrap().execute("DELETE FROM transcriptions WHERE id IN (SELECT id FROM transcriptions ORDER BY id LIMIT 3)", []).unwrap();
    b.db.lock().unwrap().execute("UPDATE sync_peers SET last_sync_at='2999-01-01 00:00:00'", []).unwrap();
    a.db.lock().unwrap().execute("UPDATE sync_peers SET last_sync_at='2999-01-01 00:00:00'", []).unwrap();
    let net = Net::new(1, 0.0, Duration::from_millis(100));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    a.dictate("the first one after that", "The first one after that.");
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    assert_eq!(b.count("SELECT COUNT(*) FROM transcriptions WHERE raw_text='the first one after that'"), 1);
    assert_eq!(right.log(), ["ready", "failed: the devices have different histories", "ready"]);
    a.dictate("and one more", "And one more.");
    settle(&[&left, &right]).await;
    assert_eq!(b.count("SELECT COUNT(*) FROM transcriptions WHERE raw_text='and one more'"), 1);
    assert_eq!(right.log().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_removed_device_gets_and_changes_nothing() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(50));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    a.word("Before");
    settle(&[&left, &right]).await;

    // What the manager does when somebody removes a device. The other one has not heard of it.
    assert!(sync_store::remove_peer(&a.db.lock().unwrap(), B).unwrap());
    let handle = left.lines.lock().unwrap()[B].1.clone();
    handle.close();
    tokio::time::sleep(Duration::from_secs(5)).await;
    let sent = || net.seen.lock().unwrap().iter().filter(|(_, from, _)| *from == address(1)).count();
    let before = sent();
    a.word("Private");
    a.poke();
    b.word("Late");
    right.call(&a, &[address(1)]);
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(b.count("SELECT COUNT(*) FROM dictionary WHERE term='Private'"), 0);
    assert_eq!(a.count("SELECT COUNT(*) FROM dictionary WHERE term='Late'"), 0);
    assert!(net.seen.lock().unwrap().iter().any(|(packet, from, _)| *from == address(2) && packet[0] == super::line::CALL), "nobody called");
    assert_eq!(sent(), before, "a removed device got an answer");
}

#[tokio::test(start_paused = true)]
async fn sync_now_notices_that_the_signal_is_gone_while_only_listening() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(200));
    // Random text hardly gets smaller, so this takes many round trips.
    for _ in 0..600 { a.dictate(&std::array::from_fn::<_, 6, _>(|_| uuid::Uuid::new_v4().to_string()).join(" "), CLEAN); }
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    while b.count("SELECT COUNT(*) FROM transcriptions") == 0 { tokio::time::sleep(Duration::from_millis(10)).await; }
    let handle = right.lines.lock().unwrap()[A].1.clone();
    let sync_now = tokio::spawn(async move { handle.flush().await });
    // The question arrives and is confirmed, and then there is nothing left to say.
    tokio::time::sleep(Duration::from_secs(1)).await;
    net.down.store(true, Ordering::SeqCst);
    assert!(b.count("SELECT COUNT(*) FROM transcriptions") < 600, "everything had arrived already");
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(right.log(), ["ready", "silent true"]);
    assert!(!sync_now.is_finished());

    net.down.store(false, Ordering::SeqCst);
    settle(&[&left, &right]).await;
    sync_now.await.unwrap().unwrap();
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test(start_paused = true)]
async fn packets_from_the_past_change_nothing() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(50));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    a.word("Before");
    settle(&[&left, &right]).await;
    left.quit(&net);
    let left = App::start(&net, &a, address(1));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    let word = a.count("SELECT id FROM dictionary WHERE term='Before'");
    db::delete_dictionary_entry(&a.db, word).unwrap();
    a.poke();
    settle(&[&left, &right]).await;
    tokio::time::sleep(Duration::from_secs(20)).await;
    let (contents, lines) = (b.contents(), (left.log(), right.log()));

    // Someone on the way repeats everything, from another address.
    let old = net.seen.lock().unwrap().clone();
    let before = net.total();
    for (packet, _, to) in old { net.carry(packet, address(66), to); tokio::time::sleep(Duration::from_millis(5)).await; }
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(net.seen.lock().unwrap()[before.0 as usize..].iter().all(|(_, _, to)| *to != address(66)), "nobody talks to the stranger");
    a.word("After");
    settle(&[&left, &right]).await;
    assert_eq!((left.log(), right.log()), lines);
    assert_eq!(b.count("SELECT COUNT(*) FROM dictionary WHERE term='Before'"), 0);
    assert_eq!(a.contents(), b.contents());
    assert_ne!(b.contents(), contents);
}

/// The network that the last packet with content in each direction took.
fn used(net: &Net) -> [u8; 2] {
    let seen = net.seen.lock().unwrap();
    [address(1), address(2)].map(|from| seen.iter().rev().find(|(packet, sender, _)| packet[0] >> 6 < 2 && sender.ip().to_string().ends_with(&from.ip().to_string()[6..])).map_or(0, |(_, _, to)| network(*to)))
}

async fn arrives(from: &Device, to: &Device, word: &str) -> Duration {
    let started = Instant::now();
    from.word(word);
    from.poke();
    while to.count(&format!("SELECT COUNT(*) FROM dictionary WHERE term='{word}'")) == 0 {
        assert!(started.elapsed() < Duration::from_secs(30), "{word} did not arrive");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    started.elapsed()
}

#[tokio::test(start_paused = true)]
async fn devices_learn_the_other_routes_and_change_over_by_themselves() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(10));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.on_tailscale(&net, 1);
    right.on_tailscale(&net, 2);
    left.orders.send(places(1)).unwrap();
    right.orders.send(places(2)).unwrap();
    // All that one of them knows is one address on Tailscale.
    left.call(&b, &[far(2)]);
    settle(&[&left, &right]).await;
    let before = net.total();
    tokio::time::sleep(Duration::from_secs(60)).await;
    let after = net.total();
    eprintln!("learning and changing over: {} packets, {} bytes with headers", after.0 - before.0, after.1 - before.1);
    assert!(after.1 - before.1 < 1000, "{after:?}");
    assert_eq!((left.log(), right.log()), (vec!["ready".to_string(), format!("places {:?}", [far(2), address(2)])], vec!["ready".to_string(), format!("places {:?}", [far(1), address(1)])]));
    arrives(&a, &b, "Gdynia").await;
    arrives(&b, &a, "Sopot").await;
    assert_eq!(used(&net), [10, 10], "both use the faster network");

    let before = net.total();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(net.total(), before, "an idle hour costs nothing");

    // One of them leaves the house and nobody notices anything but a short wait.
    net.dead.lock().unwrap().insert(10);
    let took = arrives(&b, &a, "Hel").await;
    eprintln!("the network in use went away: {took:?}");
    assert!(took < Duration::from_secs(4), "{took:?}");
    assert!(arrives(&a, &b, "Reda").await < Duration::from_millis(100));
    assert_eq!(used(&net), [100, 100]);

    // Back home. The device that moved looks around.
    net.dead.lock().unwrap().clear();
    left.orders.send(Order::Wake { moved: true }).unwrap();
    tokio::time::sleep(Duration::from_secs(30)).await;
    arrives(&a, &b, "Puck").await;
    arrives(&b, &a, "Rumia").await;
    assert_eq!(used(&net), [10, 10]);
    assert!(!left.log().iter().chain(&right.log()).any(|entry| entry.contains("unreachable") || entry.contains("lost")), "{:?} {:?}", left.log(), right.log());

    // Another address, while nothing else happens. The other device learns it without a change.
    let mut news = places(1);
    if let Order::Here(places) = &mut news { places.push("192.168.7.7:50000".parse().unwrap()); }
    left.orders.send(news).unwrap();
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(right.log().last().unwrap().contains("192.168.7.7"));
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test(start_paused = true)]
async fn a_network_where_a_device_cannot_be_called_is_left_for_another() {
    for walled in [1, 2] {
        let (a, b) = (Device::new(A), Device::new(B));
        meet(&a, &b);
        let net = Net::new(2, 0.0, Duration::from_millis(10));
        net.walls.lock().unwrap().insert(address(walled));
        let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
        left.on_tailscale(&net, 1);
        right.on_tailscale(&net, 2);
        left.orders.send(places(1)).unwrap();
        right.orders.send(places(2)).unwrap();
        left.call(&b, &[far(2)]);
        settle(&[&left, &right]).await;
        tokio::time::sleep(Duration::from_secs(120)).await;
        for app in [&left, &right] { assert!(!app.log().iter().any(|entry| entry.contains("unreachable")), "{:?}", app.log()); }
        // Long after the firewall has forgotten who spoke to whom.
        for (from, to, word) in [(&b, &a, "Hel"), (&a, &b, "Reda")] {
            tokio::time::sleep(Duration::from_secs(600)).await;
            let took = arrives(from, to, word).await;
            assert!(took < Duration::from_millis(200), "wall at {walled}: {took:?}");
        }
        assert_eq!(a.contents(), b.contents());
    }
}

#[tokio::test(start_paused = true)]
async fn a_build_that_does_not_know_about_routes_is_asked_three_times() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(10));
    net.unknown.lock().unwrap().insert(0b1100_0110);
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    left.orders.send(places(1)).unwrap();
    settle(&[&left, &right]).await;
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let asked = || net.seen.lock().unwrap().iter().filter(|(packet, ..)| packet[0] == 0b1100_0110).count();
    assert_eq!(asked(), 3);
    assert!(arrives(&a, &b, "Gdynia").await < Duration::from_millis(100));
    left.orders.send(places(1)).unwrap();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(asked(), 3);
    assert_eq!((left.log(), right.log()), (vec!["ready".to_string()], vec!["ready".to_string()]));
}

#[tokio::test(start_paused = true)]
async fn devices_that_both_moved_find_each_other() {
    for seed in 0..8 {
        let restarted = seed % 2 == 1;
        let (a, b, stranger) = (Device::new(A), Device::new(B), Device::new(C));
        meet(&a, &b);
        let net = Net::new(seed, if seed < 4 { 0.0 } else { 0.1 }, Duration::from_millis(20));
        let (mut left, mut right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
        let other = App::start(&net, &stranger, address(3));
        left.call(&b, &[address(2)]);
        settle(&[&left, &right]).await;
        if seed < 4 { assert!(net.shouts().is_empty(), "nobody is looked for while an address works"); }

        if restarted {
            left.quit(&net);
            right.quit(&net);
            left = App::start(&net, &a, address(11));
            right = App::start(&net, &b, address(12));
            left.call(&b, &[]);
            tokio::time::sleep(Duration::from_secs(seed)).await;
            right.call(&a, &[]);
        } else {
            left.move_to(&net, address(11));
            right.move_to(&net, address(12));
            left.orders.send(Order::Wake { moved: true }).unwrap();
            right.orders.send(Order::Wake { moved: true }).unwrap();
        }
        let took = arrives(&a, &b, "Gdynia").await;
        eprintln!("seed {seed}, restarted {restarted}: found after {took:?} with {} packets to everyone", net.shouts().len());
        arrives(&b, &a, "Sopot").await;
        settle(&[&left, &right]).await;
        assert_eq!(a.contents(), b.contents());

        let shouts = net.shouts();
        assert!((1..12).contains(&shouts.len()), "{}", shouts.len());
        for (index, (packet, _)) in shouts.iter().enumerate() {
            for secret in [A.as_bytes(), B.as_bytes(), &keys(A).public, &keys(B).public, &[10, 0, 0, 11], &[10, 0, 0, 12]] {
                assert!(!packet.windows(secret.len()).any(|part| part == secret), "a stranger can read who this is");
            }
            // A call that nobody answered yet is repeated as it is. A ping never is.
            if packet.len() < 20 { assert!(shouts[..index].iter().all(|(earlier, _)| earlier[1..] != packet[1..])); }
        }
        assert!(!net.seen.lock().unwrap().iter().any(|(_, from, _)| from.ip() == address(3).ip()), "a stranger has nothing to say");
        assert!(other.log().is_empty());

        tokio::time::sleep(Duration::from_secs(60)).await;
        let before = net.total();
        tokio::time::sleep(Duration::from_secs(8 * 3600)).await;
        assert_eq!(net.total(), before, "an idle pair sends nothing");
    }
}

#[tokio::test(start_paused = true)]
async fn a_device_that_is_off_is_looked_for_less_and_less() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(20));
    let left = App::start(&net, &a, address(1));
    left.call(&b, &[address(2)]);
    tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
    let shouts = net.shouts();
    eprintln!("a day alone: {} packets to everyone, {} bytes", shouts.len(), shouts.iter().map(|(packet, _)| packet.len() as u64 + HEADERS).sum::<u64>());
    assert!((1..14).contains(&shouts.len()), "{}", shouts.len());
}

#[tokio::test(start_paused = true)]
async fn a_name_is_told_once_and_again_when_it_changes() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(10));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.orders.send(Order::Name("Kitchen laptop".into())).unwrap();
    left.orders.send(places(1)).unwrap();
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let known = vec!["ready".to_string(), format!("places {:?}", [far(1), address(1)]), "named Kitchen laptop".into()];
    assert_eq!(right.log(), known);
    let before = net.total();
    left.orders.send(Order::Name("Kitchen laptop".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(net.total(), before, "a name that is known is not told again");
    left.orders.send(Order::Name("Küche".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(right.log().last().unwrap(), "named Küche");
    let after = net.total();
    eprintln!("a new name: {} packets, {} bytes with headers", after.0 - before.0, after.1 - before.1);
    assert!(after.1 - before.1 < 200);

    // A version that knew the packet gets it three times more before this one gives up for good.
    net.unknown.lock().unwrap().insert(0b1100_0111);
    let told = || net.seen.lock().unwrap().iter().filter(|(packet, ..)| packet[0] == 0b1100_0111).count();
    let before = told();
    left.orders.send(Order::Name("Office".into())).unwrap();
    for word in ["Hel", "Oliwa", "Reda"] { arrives(&b, &a, word).await; tokio::time::sleep(Duration::from_secs(3600)).await; }
    assert_eq!(told() - before, 6);
    assert!(arrives(&a, &b, "Gdynia").await < Duration::from_millis(100));
}

/// How much of a budget was used at most, in percent.
fn used_of(app: &App, kind: Kind) -> f64 { app.limits.used.lock().unwrap().get(&kind).map_or(0.0, |used| (used * 100.0).round()) }

#[tokio::test(start_paused = true)]
async fn everyday_use_stays_far_below_every_limit() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..1500 { a.dictate(&format!("dictation number {index} {RAW}"), &format!("Dictation number {index}. {CLEAN}")); }
    introduce(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(2));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    let started = Instant::now();
    settle(&[&left, &right]).await;
    eprintln!("1500 dictations after {:?}: history {}%, changes {}%", started.elapsed(), used_of(&right, Kind::History), used_of(&right, Kind::Changes));
    // Dictations back to back, faster than anyone speaks, with words added in between.
    for index in 0..120 {
        a.dictate(&format!("quick {index} {RAW}"), &format!("Quick {index}. {CLEAN}"));
        a.poke();
        if index % 3 == 0 { b.word(&format!("Word{index}")); }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    settle(&[&left, &right]).await;
    assert_eq!(a.contents(), b.contents());
    for app in [&left, &right] {
        for (kind, used) in app.limits.used.lock().unwrap().iter() {
            eprintln!("{} {kind:?}: {:.0}% used at most", app.uuid, used * 100.0);
            assert!(*used < 0.5, "{kind:?}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_device_that_sends_too_much_waits_and_loses_nothing() {
    for careless in [false, true] {
        let (a, b, c) = (Device::new(A), Device::new(B), Device::new(C));
        meet(&a, &b);
        meet(&a, &c);
        let net = Net::new(1, 0.0, Duration::from_millis(2));
        let noisy = App::start_with(&net, &b, address(2), Limits::small(careless));
        let (left, quiet) = (App::start_with(&net, &a, address(1), Limits::small(false)), App::start(&net, &c, address(3)));
        noisy.call(&a, &[address(1)]);
        quiet.call(&a, &[address(1)]);
        settle(&[&noisy, &quiet]).await;
        let started = Instant::now();
        for index in 0..80 { b.word(&format!("Noise{index}")); tokio::time::sleep(Duration::from_millis(30)).await; }
        // Everyone else is as quick as ever.
        let took = arrives(&c, &a, "Gdynia").await;
        assert!(took < Duration::from_millis(50), "{took:?}");
        settle(&[&noisy, &left]).await;
        let all = started.elapsed();
        eprintln!("careless {careless}: 80 changes in 2.4 s arrived after {all:?}, limit used {}%", used_of(&left, Kind::Changes));
        assert_eq!(a.count("SELECT COUNT(*) FROM dictionary WHERE term LIKE 'Noise%'"), 80);
        settle(&[&noisy, &quiet, &left]).await;
        assert_eq!(a.contents(), b.contents());
        assert_eq!(used_of(&left, Kind::Changes) > 100.0, careless, "only the receiver can stop a careless sender");
        assert!(all < Duration::from_secs(if careless { 40 } else { 10 }));
        // Back to normal by itself.
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert!(arrives(&b, &a, "Sopot").await < Duration::from_millis(50));
        assert!(!left.log().iter().chain(&noisy.log()).any(|entry| entry.contains("failed") || entry.contains("lost")), "{:?} {:?}", left.log(), noisy.log());
    }
}

#[tokio::test(start_paused = true)]
async fn the_last_of_many_moves_is_saved_once_there_is_room() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(2));
    let (left, right) = (App::start_with(&net, &a, address(1), Limits::small(false)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    for place in 10..20 { right.move_to(&net, address(place)); arrives(&b, &a, &format!("Word{place}")).await; }
    let saved = || a.count(&format!("SELECT COUNT(*) FROM sync_lines WHERE address = '{}'", address(19)));
    assert_eq!(saved(), 0, "saved without a limit");
    let before = net.total();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(saved(), 1, "even if the other device says nothing more");
    assert_eq!(net.total(), before);
}

#[tokio::test(start_paused = true)]
async fn strangers_cannot_get_in_the_way() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(2));
    let (left, mut right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    let flood = {
        let net = net.clone();
        tokio::spawn(async move {
            let mut random = StdRng::seed_from_u64(7);
            loop {
                for _ in 0..50 {
                    let from = SocketAddr::from(([10, 1, random.gen(), random.gen()], 50_000));
                    let mut packet: Vec<u8> = (0..random.gen_range(9..200)).map(|_| random.gen()).collect();
                    // Half of them look like calls.
                    if random.gen_bool(0.5) { packet.resize(120, 1); packet[0] = super::line::CALL; }
                    net.carry(packet, from, address(1));
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
    };
    tokio::time::sleep(Duration::from_secs(5)).await;
    for word in ["Gdynia", "Sopot"] { assert!(arrives(&b, &a, word).await < Duration::from_millis(50)); }
    // Even a device that has to start over gets through.
    right.quit(&net);
    right = App::start(&net, &b, address(2));
    b.word("Hel");
    let started = Instant::now();
    right.call(&a, &[address(1)]);
    while a.count("SELECT COUNT(*) FROM dictionary WHERE term='Hel'") == 0 { assert!(started.elapsed() < Duration::from_secs(2)); tokio::time::sleep(Duration::from_millis(5)).await; }
    flood.abort();
    settle(&[&left, &right]).await;
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test(start_paused = true)]
async fn a_device_that_slept_through_a_new_name_gets_it_later() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let net = Net::new(1, 0.0, Duration::from_millis(2));
    let (left, right) = (App::start(&net, &a, address(1)), App::start(&net, &b, address(2)));
    left.call(&b, &[address(2)]);
    settle(&[&left, &right]).await;
    let door = net.doors.lock().unwrap().remove(&address(2)).unwrap();
    left.orders.send(Order::Name("Kitchen laptop".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    let total = net.total();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert_eq!(net.total(), total, "it is not asked again and again");
    net.doors.lock().unwrap().insert(address(2), door);
    arrives(&b, &a, "Gdynia").await;
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(right.log().iter().filter(|entry| *entry == "named Kitchen laptop").count(), 1, "{:?}", right.log());

    // The answer to the first of two names says nothing about the second one.
    let now = Instant::now();
    left.orders.send(Order::Name("One".into())).unwrap();
    while !net.seen.lock().unwrap().iter().rev().take(1).any(|(packet, ..)| packet[0] == 0b1100_0111) { assert!(now.elapsed() < Duration::from_secs(10)); tokio::time::sleep(Duration::from_millis(1)).await; }
    left.orders.send(Order::Name("Two".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(right.log().last().unwrap(), "named Two");

    // It took the new name, but its answers get lost, and then the old name comes back.
    net.unknown.lock().unwrap().insert(0b1100_0101);
    left.orders.send(Order::Name("Three".into())).unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(right.log().last().unwrap(), "named Three");
    left.orders.send(Order::Name("Two".into())).unwrap();
    net.unknown.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(right.log().last().unwrap(), "named Two");
}

/// Random work on three devices, with packets lost, apps restarted, and devices moving to
/// other addresses at any moment.
#[test]
fn a_clock_that_was_set_back_brings_no_old_call_back() {
    let (a, b) = (Device::new(A), Device::new(B));
    meet(&a, &b);
    let tomorrow = chrono::Utc::now().timestamp_millis() + 86_400_000;
    let near = a.db.lock().unwrap();
    near.execute("UPDATE sync_lines SET called = ?1", [tomorrow]).unwrap();
    let old = sync_store::next_call(&near, B).unwrap();
    let far = b.db.lock().unwrap();
    assert!(sync_store::note_call(&far, A, old).unwrap());
    sync_store::save_line_key(&far, A, &keys(A).public, sync_store::calls_until(&near, B).unwrap()).unwrap();
    assert!(!sync_store::note_call(&far, A, old).unwrap(), "an old call counts again");
    assert!(sync_store::note_call(&far, A, sync_store::next_call(&near, B).unwrap()).unwrap());
}

async fn random_life(seed: u64) {
    let mut random = StdRng::seed_from_u64(seed);
    let devices = [Device::new(A), Device::new(C), Device::new(B)];
    for (one, other) in [(0, 1), (1, 2), (0, 2)] { meet(&devices[one], &devices[other]); }
    let loss = [0.0, 0.1, 0.3][seed as usize % 3];
    let net = Net::new(seed, loss, Duration::from_millis([5, 150, 800][(seed / 3) as usize % 3]));
    let mut places = [1u8, 2, 3];
    let mut next_place = 10u8;
    // On odd seeds, the first and the last device only hear of each other through the middle one.
    let pairs: &[(usize, usize)] = if seed % 2 == 1 { &[(0, 1), (1, 2)] } else { &[(0, 1), (1, 2), (0, 2)] };
    let here = |place: u8| Order::Here(vec![SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, place), 50_000)]);
    let greet = |app: &App, index: usize, places: &[u8; 3]| {
        let _ = app.orders.send(here(places[index]));
        for (one, other) in pairs {
            if *one == index { app.call(&devices[*other], &[address(places[*other])]); }
            if *other == index { app.call(&devices[*one], &[address(places[*one])]); }
        }
    };
    let mut apps: Vec<App> = (0..3).map(|index| App::start(&net, &devices[index], address(places[index]))).collect();
    for (index, app) in apps.iter().enumerate() { greet(app, index, &places); }
    let mut dictations: Vec<Vec<i64>> = vec![Vec::new(); 3];
    let mut moved = Vec::new();
    for step in 0..60 {
        let index = random.gen_range(0..3);
        let device = &devices[index];
        match random.gen_range(0..20) {
            0..=7 => { let id = device.dictate(&format!("seed {seed} step {step} {RAW}"), &format!("Seed {seed}, step {step}. {CLEAN}")); dictations[index].push(id); }
            8..=10 => device.word(&format!("Word{seed}x{step}")),
            11 => if let Some(id) = dictations[index].pop() { device.delete_dictation(id); },
            12 => { for count in 0..70 { device.dictate(&format!("burst {count} of {step} {RAW}"), &format!("Burst {count} of {step}. {CLEAN}")); } }
            13 | 14 => {
                let old = std::mem::replace(&mut apps[index], App::start(&Net::new(0, 0.0, Duration::ZERO), device, address(0)));
                old.quit(&net);
                tokio::time::sleep(Duration::from_secs(random.gen_range(0..100))).await;
                let app = App::start(&net, device, address(places[index]));
                greet(&app, index, &places);
                std::mem::replace(&mut apps[index], app).task.abort();
            }
            15 => { places[index] = next_place; next_place += 1; apps[index].move_to(&net, address(places[index])); let _ = apps[index].orders.send(Order::Wake { moved: true }); let _ = apps[index].orders.send(here(places[index])); moved.push(index); }
            16 => { net.down.store(true, Ordering::SeqCst); tokio::time::sleep(Duration::from_secs(random.gen_range(1..600))).await; net.down.store(false, Ordering::SeqCst); }
            _ => tokio::time::sleep(Duration::from_millis(random.gen_range(0..9000))).await,
        }
        // On the same network, the others find it again after a while.
        if random.gen_bool(0.3) { for index in moved.drain(..) { for (other, app) in apps.iter().enumerate() { if other != index { let _ = app.orders.send(Order::Learn(devices[index].uuid.into(), vec![address(places[index])])); } } } }
        if random.gen_bool(0.4) { tokio::time::sleep(Duration::from_millis(random.gen_range(0..3000))).await; }
    }
    *net.loss.lock().unwrap() = loss / 2.0;
    for index in 0..3 { for (other, app) in apps.iter().enumerate() { if other != index { let _ = app.orders.send(Order::Learn(devices[index].uuid.into(), vec![address(places[index])])); } } }
    // Long enough for the longest pause between two attempts.
    let started = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(20)).await;
        if devices[0].contents() == devices[1].contents() && devices[1].contents() == devices[2].contents() { break; }
        if started.elapsed() > Duration::from_secs(1500) {
            for app in &apps { eprintln!("{} {:?}", app.uuid, app.log()); }
            for pair in [(0, 1), (1, 2)] {
                let (one, other) = (devices[pair.0].contents(), devices[pair.1].contents());
                eprintln!("{pair:?}: {:?} / {:?}", one.iter().filter(|row| !other.contains(row)).take(3).collect::<Vec<_>>(), other.iter().filter(|row| !one.contains(row)).take(3).collect::<Vec<_>>());
            }
            panic!("seed {seed}: the devices still differ");
        }
    }
    for device in &devices { assert_eq!(device.count("SELECT COUNT(*) FROM transcriptions"), device.count("SELECT COUNT(DISTINCT raw_text) FROM transcriptions"), "seed {seed}"); }
}

fn random_lives(from: u64) {
    let seeds: Vec<u64> = match std::env::var("SEED") { Ok(seed) => seed.split(',').map(|seed| seed.parse().unwrap()).collect(), Err(_) => (from..from + std::env::var("SEEDS").map_or(6, |seeds| seeds.parse().unwrap())).collect() };
    for seed in seeds { tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap().block_on(random_life(seed)); }
}

#[test] fn random_lives_end_the_same_1() { random_lives(0); }
#[test] fn random_lives_end_the_same_2() { random_lives(6); }
#[test] fn random_lives_end_the_same_3() { random_lives(12); }

/// What a lesson costs and saves. Run it by hand.
#[test]
#[ignore = "measurement"]
fn lesson_speed() {
    let a = Device::new(A);
    let b = Device::new(B);
    a.pair(&b);
    let text = std::fs::read_to_string(std::env::var("CORPUS").unwrap()).unwrap();
    let words: Vec<&str> = text.split_whitespace().skip(2000).collect();
    for index in 0..120 { let said = words[index * 40..index * 40 + 40].join(" "); a.dictate(&said.to_lowercase(), &said); }
    let conn = a.db.lock().unwrap();
    for _ in 0..3 {
        let started = std::time::Instant::now();
        let (ops, _) = super::ledger::lesson(&conn, "2999-01-01 00:00:00").unwrap().unwrap();
        let read = started.elapsed();
        let (mut wire, _) = super::wire::Wire::pair(A, B);
        let started = std::time::Instant::now();
        wire.practice(&ops);
        eprintln!("{} changes: {read:?} with the database, {:?} to learn", ops.len(), started.elapsed());
    }
}
