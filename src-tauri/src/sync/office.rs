//! Calls other devices over [`super::line`], answers their calls, and sorts out which packet
//! belongs to which line.
//!
//! One socket serves every device. Whoever starts, or has lost its side of a line, calls. A
//! line then lasts until one of the devices closes Verenu. It costs nothing while it is idle.
//!
//! This file does not touch the network, so tests can put anything between two offices.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::anyhow;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::line::{self, Call, Caller, Fact, Heard, Keys, Line, Way, ANSWER, CALL, MOST_PLACES, RECALL};
use super::limits::{Kind, Limits};
use super::link::{Arrival, Departure};
use super::manager::listener_port_for_uuid;
use super::store::{self as sync_store, LineKey};
use crate::DbHandle;

/// Two calls that cross on the way are this close together.
const CROSSING: Duration = Duration::from_secs(3);
/// A call that only checks whether packets get through ends after this many attempts.
const BRIEF: u32 = 3;
/// Reading a call takes a tenth of a millisecond for each paired device.
const CALLS_A_SECOND: f64 = 5.0;
const MOST_CALLS: f64 = 20.0;
const KNOCKS: u32 = 4;
/// How long the last message, normally a goodbye, may take.
const LAST_WORDS: Duration = Duration::from_secs(2);
const RECALL_PAUSE: Duration = Duration::from_secs(60);
/// Lets a network that has just changed come to rest, and changes go first.
const TELL_AFTER: Duration = Duration::from_secs(2);
/// Builds that do not know the packet never answer it.
const TELLS: u32 = 3;
/// When to compare addresses after a line has started or new ones are known. The device with
/// the bigger name waits longer, so that the two do not choose at the same moment.
const RACE_AFTER: Duration = Duration::from_secs(1);

/// Every device on the local network. When no known address answers, the packet that would
/// have gone there goes here as well. It is a call or a ping, so it only means something to the
/// device it is for, and looks new to anyone else each time.
pub const EVERYONE: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(239, 255, 86, 82), 38_686));

/// What an office wants from its owner.
#[derive(Debug)]
pub enum News {
    /// Run a session. `first` is what the other device said, if it called.
    Start { peer: String, id: u64, first: Option<Vec<u8>>, arrivals: mpsc::UnboundedReceiver<Arrival> },
    /// The other device is at another address now.
    Moved { peer: String, address: SocketAddr },
    /// Where else the other device says it can be reached.
    Places { peer: String, places: Vec<SocketAddr> },
    /// What the other device is called.
    Named { peer: String, name: String },
    /// Nothing comes back, or something does again.
    Silent { peer: String, id: u64, silent: bool },
    /// This device can call but not be called here.
    Unreachable { peer: String, id: u64 },
    /// Nobody answered a brief call.
    Unanswered { peer: String },
    /// The devices have lost each other. Call again.
    Lost { peer: String },
}

/// What the rest of the app asks for.
#[derive(Debug)]
pub enum Order {
    Call(Target),
    HangUp(String),
    Depart(String, u64, Departure),
    Ended { peer: String, id: u64, deliver: bool },
    Learn(String, Vec<SocketAddr>),
    Wake { moved: bool },
    /// This device's own addresses.
    Here(Vec<SocketAddrV4>),
    /// What this device is called.
    Name(String),
    /// Lets goodbyes go out, then ends.
    Stop,
}

/// Where packets come from and go to.
pub trait Post: Send + Sync {
    /// Waits for a packet. Giving up on waiting loses nothing. One that was sent to
    /// [`EVERYONE`] comes from port 0, because its real one says nothing.
    fn receive(&self) -> impl Future<Output = (Vec<u8>, SocketAddr)> + Send;
    /// Sends a packet, or leaves it if that is not possible now.
    fn send(&self, packet: Vec<u8>, to: SocketAddr, unused_port: bool) -> impl Future<Output = ()> + Send;
}

/// Someone to call, with the most likely address first.
#[derive(Debug, Clone)]
pub struct Target { pub key: LineKey, pub addresses: Vec<SocketAddr>, pub recall: bool, pub brief: bool }

struct Contact {
    id: u64,
    key: [u8; 32],
    addresses: Vec<SocketAddr>,
    /// It moved, and that is not saved yet.
    moved: bool,
    arrivals: mpsc::UnboundedSender<Arrival>,
    phase: Phase,
    since: Instant,
    trouble: bool,
    silent: bool,
    knocks: Option<Knocks>,
    /// Addresses over which this device can call but not be called.
    closed: Vec<SocketAddr>,
    /// When to find out which address answers first.
    race: Option<Instant>,
    /// Attempts to tell something about this device, and when the next one is due.
    tell: Option<(u32, Instant)>,
    /// When it was last told something.
    told: Instant,
    /// Attempts without an answer since this device was last in touch, woke up, or moved.
    missed: u32,
    /// Packets from this device that no line can read.
    unreadable: u32,
    ending: Option<Instant>,
}

enum Phase {
    /// The call is there once the session has written its greeting.
    Calling { call: Option<Call>, recall: bool, brief: bool, tries: u32, sent: Option<Instant>, next: Option<Instant> },
    Answering { caller: Option<Caller>, start: [u8; 32] },
    /// `start` tells a repeat of the call that was answered.
    Talking { line: Box<Line>, start: Option<[u8; 32]> },
}

/// Finds out whether an unexpected packet from the other device would get through to this
/// one, since a firewall may only let answers in. Without `door`, any sign of life will do.
struct Knocks { door: bool, tries: u32, since: Instant, next: Instant }

impl Knocks {
    fn new(door: bool, now: Instant) -> Self { Self { door, tries: 0, since: now, next: now + Duration::from_secs(1) } }
}

impl Contact {
    /// Asks every address at once. The other device answers the copy that arrives first and
    /// both go on there, so the fastest address wins and one that does not work never does.
    fn race(&mut self, out: &mut Vec<(Vec<u8>, SocketAddr, bool)>) {
        self.race = None;
        let Phase::Talking { line, .. } = &mut self.phase else { return };
        let ping = line.ping(false);
        let anywhere = line.in_trouble();
        for address in self.addresses.iter().take(MOST_PLACES).filter(|address| anywhere || !self.closed.contains(address)) { out.push((ping.clone(), *address, false)); }
    }
}

/// Whether an attempt should reach for [`EVERYONE`] too: the second one in a row without an
/// answer, the third, and then ever less often, because most devices are just off.
fn seeks(missed: &mut u32) -> bool {
    *missed = missed.saturating_add(1);
    *missed > 1 && (*missed - 1).is_power_of_two()
}

/// Where a packet to everyone came from. A device listens on the same port everywhere.
fn whereabouts(peer: &str, from: SocketAddr, known: Option<SocketAddr>) -> SocketAddr {
    if from.port() != 0 { from } else { SocketAddr::new(from.ip(), known.map_or_else(|| listener_port_for_uuid(peer), |known| known.port())) }
}

/// What this device says about itself, and what each other device has read of it.
#[derive(Default)]
struct Facts { here: Vec<SocketAddrV4>, name: String, places: HashMap<String, Vec<SocketAddrV4>>, names: HashMap<String, String>, answers: HashSet<String> }

impl Facts {
    fn untold(&self, peer: &str) -> Option<Fact> {
        if !self.here.is_empty() && self.places.get(peer) != Some(&self.here) { Some(Fact::Places) }
        else if !self.name.is_empty() && self.names.get(peer) != Some(&self.name) { Some(Fact::Name) }
        else { None }
    }

    fn note(&mut self, peer: &str, fact: Fact) {
        match fact {
            Fact::Places => { self.places.insert(peer.to_string(), self.here.clone()); }
            Fact::Name => { self.names.insert(peer.to_string(), self.name.clone()); }
        }
    }

    /// When to tell `peer` the next thing.
    fn plan(&self, peer: &str, now: Instant) -> Option<(u32, Instant)> { self.untold(peer).map(|_| (0, now + TELL_AFTER)) }
}

pub struct Office {
    db: DbHandle,
    own: String,
    keys: Keys,
    ids: Arc<AtomicU64>,
    contacts: HashMap<String, Contact>,
    ways: HashMap<String, Way>,
    calls: (f64, Instant),
    limits: Arc<Limits>,
    recalled: HashMap<String, Instant>,
    facts: Facts,
    news: Vec<News>,
    /// Packets, and whether each has to leave from a port that was not used before.
    out: Vec<(Vec<u8>, SocketAddr, bool)>,
}

impl Office {
    pub fn new(db: DbHandle, own: String, keys: Keys, ids: Arc<AtomicU64>, limits: Arc<Limits>, now: Instant) -> Self {
        Self { db, own, keys, ids, contacts: HashMap::new(), ways: HashMap::new(), calls: (MOST_CALLS, now), limits, recalled: HashMap::new(), facts: Facts::default(), news: Vec::new(), out: Vec::new() }
    }

    /// Calls a device. If a call is already under way, it only learns the new addresses.
    fn call(&mut self, mut target: Target, now: Instant) {
        let peer = target.key.device_uuid.clone();
        if let Some(contact) = self.contacts.get_mut(&peer) {
            if let Phase::Calling { recall, brief, next, .. } = &mut contact.phase {
                if *recall || !target.recall {
                    *brief &= target.brief;
                    for address in target.addresses { if !contact.addresses.contains(&address) { contact.addresses.push(address); } }
                    if let Some(next) = next { *next = now; }
                    return;
                }
            } else if !target.recall && contact.ending.is_none() { return; }
            for address in &contact.addresses { if !target.addresses.contains(address) { target.addresses.push(*address); } }
        }
        if target.addresses.is_empty() { return; }
        let phase = Phase::Calling { call: None, recall: target.recall, brief: target.brief, tries: 0, sent: None, next: None };
        self.open(&peer, target.key.key, target.addresses, phase, None, now);
    }

    fn open(&mut self, peer: &str, key: [u8; 32], addresses: Vec<SocketAddr>, phase: Phase, first: Option<Vec<u8>>, now: Instant) {
        self.drop_contact(peer);
        let id = self.ids.fetch_add(1, Ordering::Relaxed);
        let (arrivals, arriving) = mpsc::unbounded_channel();
        self.contacts.insert(peer.to_string(), Contact { id, key, addresses, moved: false, arrivals, phase, since: now, trouble: false, silent: false, knocks: None, closed: Vec::new(), race: None, tell: None, told: now, missed: 0, unreadable: 0, ending: None });
        self.news.push(News::Start { peer: peer.to_string(), id, first, arrivals: arriving });
    }

    /// Ends a line without a word. Its session ends because nothing can arrive any more.
    fn drop_contact(&mut self, peer: &str) {
        let Some(contact) = self.contacts.remove(peer) else { return };
        // New lines are limited too, so this needs no room of its own.
        if contact.moved { self.news.push(News::Moved { peer: peer.to_string(), address: contact.addresses[0] }); }
        if let Phase::Talking { line, .. } = contact.phase { self.ways.insert(peer.to_string(), line.way); }
    }

    /// Carries out what the rest of the app asks for.
    fn take(&mut self, order: Order, now: Instant) {
        match order {
            Order::Call(target) => self.call(target, now),
            Order::HangUp(peer) => self.hang_up(&peer),
            Order::Depart(peer, id, departure) => self.depart(&peer, id, departure, now),
            Order::Ended { peer, id, deliver } => self.ended(&peer, id, deliver, now),
            Order::Learn(peer, addresses) => self.learn(&peer, &addresses, now),
            Order::Wake { moved } => self.wake(moved, now),
            // Whatever others knew before may be out of date by now, even if it is the same again:
            // an answer to what was told in between may have got lost.
            Order::Here(places) if !places.is_empty() => { if self.facts.here != places { self.facts.places.clear(); } self.facts.here = places; self.tell(now); }
            Order::Here(_) => {}
            Order::Name(name) => { if self.facts.name != name { self.facts.names.clear(); } self.facts.name = name; self.tell(now); }
            Order::Stop => {}
        }
    }

    /// Runs until told to stop.
    pub async fn run(mut self, mut orders: mpsc::UnboundedReceiver<Order>, post: impl Post, news: impl Fn(News)) {
        let mut stop: Option<Instant> = None;
        loop {
            let next = self.next().into_iter().chain(stop).min();
            tokio::select! {
                biased;
                order = orders.recv() => match order {
                    None => return,
                    Some(Order::Stop) => stop = Some(Instant::now() + LAST_WORDS),
                    Some(Order::Call(_)) if stop.is_some() => {}
                    Some(order) => self.take(order, Instant::now()),
                },
                (packet, from) = post.receive() => self.hear(&packet, from, Instant::now()),
                () = tokio::time::sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {}
            }
            for (packet, to, unused_port) in self.due(Instant::now()) { post.send(packet, to, unused_port).await; }
            self.news.drain(..).for_each(&news);
            if stop.is_some_and(|stop| self.contacts.is_empty() || Instant::now() >= stop) { return; }
        }
    }

    /// Stops calling. A line stays.
    fn hang_up(&mut self, peer: &str) {
        if matches!(self.contacts.get(peer), Some(Contact { phase: Phase::Calling { .. }, .. })) { self.drop_contact(peer); }
    }

    /// A message or a confirmation from session `id`.
    fn depart(&mut self, peer: &str, id: u64, departure: Departure, now: Instant) {
        let way = self.ways.get(peer).copied().unwrap_or_default();
        let Some(contact) = self.contacts.get_mut(peer).filter(|contact| contact.id == id) else { return };
        let message = match departure {
            Departure::Nudge => {
                match &mut contact.phase {
                    Phase::Talking { line, .. } => line.nudge(now),
                    Phase::Calling { next: Some(next), sent: Some(sent), .. } if now - *sent > line::NUDGE => *next = now,
                    _ => {}
                }
                return;
            }
            Departure::Saved => { if let Phase::Talking { line, .. } = &mut contact.phase { line.handled(now); } return; }
            Departure::Message(message) => message,
        };
        let mut talking = None;
        let done = match &mut contact.phase {
            Phase::Talking { line, .. } => { line.send(&message); Ok(()) }
            // Nobody is there to say goodbye to.
            Phase::Calling { call: Some(_), .. } => Ok(()),
            Phase::Calling { call, recall, next, .. } => {
                let time = self.db.lock().map_err(|_| anyhow!("database lock was poisoned")).and_then(|conn| sync_store::next_call(&conn, peer));
                time.and_then(|time| Call::new(&self.keys, &contact.key, *recall, time as u64, &message)).map(|made| { *call = Some(made); *next = Some(now); })
            }
            Phase::Answering { caller, start } => match caller.take() {
                Some(caller) => caller.answer(&message, way).map(|line| talking = Some(Phase::Talking { line: Box::new(line), start: Some(*start) })),
                None => Ok(()),
            },
        };
        if let Some(talking) = talking {
            contact.phase = talking;
            contact.since = now;
            contact.knocks = Some(Knocks::new(true, now));
            contact.tell = self.facts.plan(peer, now);
        }
        if let Err(error) = done { log::warn!("sync: could not make a packet: {error:#}"); self.drop_contact(peer); }
    }

    /// Session `id` has ended. With `deliver`, what it said last still goes out.
    fn ended(&mut self, peer: &str, id: u64, deliver: bool, now: Instant) {
        let Some(contact) = self.contacts.get_mut(peer).filter(|contact| contact.id == id) else { return };
        if deliver && matches!(contact.phase, Phase::Talking { .. }) { contact.ending = Some(now + LAST_WORDS); } else { self.drop_contact(peer); }
    }

    /// Tells every other device that this one is awake. It may have `moved` to another network.
    fn wake(&mut self, moved: bool, now: Instant) {
        for (peer, contact) in &mut self.contacts {
            contact.missed = 0;
            match &mut contact.phase {
                Phase::Talking { line, .. } => {
                    if moved { line.way = Way::default(); contact.closed.clear(); }
                    let door = moved || contact.knocks.as_ref().is_some_and(|knocks| knocks.door);
                    contact.knocks = Some(Knocks::new(door, now));
                    line.hurry(now);
                    contact.race(&mut self.out);
                }
                Phase::Calling { next: Some(next), .. } => *next = now,
                _ => {}
            }
            if moved { self.ways.remove(peer); }
        }
    }

    /// Other addresses to try when the usual one stops working. If it has, tries them now.
    fn learn(&mut self, peer: &str, addresses: &[SocketAddr], now: Instant) {
        let Some(contact) = self.contacts.get_mut(peer) else { return };
        let known = contact.addresses.len();
        // Right behind the one in use, because the last ones may never get a turn.
        for address in addresses { if !contact.addresses.contains(address) { contact.addresses.insert(1, *address); } }
        if contact.addresses.len() == known { return; }
        contact.addresses.truncate(2 * MOST_PLACES);
        match &mut contact.phase {
            Phase::Calling { next: Some(next), .. } => *next = now,
            Phase::Talking { line, .. } if line.in_trouble() => contact.race(&mut self.out),
            Phase::Talking { .. } => { contact.race.get_or_insert(now + RACE_AFTER * if self.own.as_str() < peer { 1 } else { 3 }); }
            _ => {}
        }
    }

    /// Something about this device is new. Devices that know it differently are told.
    fn tell(&mut self, now: Instant) {
        for (peer, contact) in &mut self.contacts {
            if let Phase::Talking { line, .. } = &mut contact.phase { line.stop_telling(); }
            contact.tell = self.facts.plan(peer, now).filter(|_| matches!(contact.phase, Phase::Talking { .. }));
        }
    }

    fn hear(&mut self, packet: &[u8], from: SocketAddr, now: Instant) {
        match packet.first() {
            Some(&(CALL | RECALL)) => self.hear_call(packet, from, now),
            Some(&ANSWER) => self.hear_answer(packet, from, now),
            Some(head) => self.hear_line(head >> 6 < 2, packet, from, now),
            None => {}
        }
    }

    /// Whether a paired device was last heard or is looked for at this address.
    fn knows(&self, from: SocketAddr) -> bool { self.contacts.values().any(|contact| contact.addresses.iter().any(|address| address.ip() == from.ip())) }

    fn hear_call(&mut self, packet: &[u8], from: SocketAddr, now: Instant) {
        let recall = packet[0] == RECALL;
        let Some(start) = packet.get(1..33).and_then(|start| <[u8; 32]>::try_from(start).ok()) else { return };
        for contact in self.contacts.values_mut() {
            match &mut contact.phase {
                Phase::Talking { line, start: Some(answered) } if *answered == start => return line.answer_again(),
                Phase::Answering { start: answered, .. } if *answered == start => return,
                _ => {}
            }
        }
        // Finding out who calls takes the database and some work. Addresses can be made up, so
        // all strangers together have a limit too, and cannot use up what paired devices need.
        if !self.limits.allow_address(Kind::Call, from.ip()) { return; }
        if !self.knows(from) {
            let (left, at) = self.calls;
            let left = (left + (now - at).as_secs_f64() * CALLS_A_SECOND).min(MOST_CALLS);
            self.calls = (left, now);
            if left < 1.0 { return; }
            self.calls.0 -= 1.0;
        }
        let known = { let Ok(conn) = self.db.lock() else { return }; sync_store::line_keys(&conn).unwrap_or_default() };
        let Some((key, caller)) = known.into_iter().find_map(|key| Caller::hear(&self.keys, &key.key, packet).map(|caller| (key, caller))) else { return };
        let peer = key.device_uuid;
        if (caller.ts_ms as i64) <= key.last_call { return; }
        let from = whereabouts(&peer, from, self.contacts.get(&peer).map(|contact| contact.addresses[0]).or_else(|| key.address.as_deref()?.parse().ok()));
        let mut addresses = vec![from];
        if let Some(contact) = self.contacts.get(&peer) {
            match &contact.phase {
                // Both devices called at once. The more urgent call counts, or that of the
                // device with the smaller name.
                Phase::Calling { sent: Some(sent), recall: own, .. } if now - *sent < CROSSING && (*own, self.own < peer) > (recall, peer < self.own) => return,
                // This one left before the other device heard the call that led to this line.
                Phase::Talking { start: None, .. } if now - contact.since < CROSSING && !recall => return,
                _ => {}
            }
            addresses.extend(contact.addresses.iter().filter(|address| **address != from));
        }
        // The caller repeats its call, so this only makes it wait.
        if !self.limits.allow(Kind::Call, &peer) { return; }
        let new = { let Ok(conn) = self.db.lock() else { return }; sync_store::note_call(&conn, &peer, caller.ts_ms as i64).unwrap_or(false) };
        if !new { return; }
        let mut caller = caller;
        let first = std::mem::take(&mut caller.message);
        self.open(&peer, key.key, addresses, Phase::Answering { caller: Some(caller), start }, Some(first), now);
        self.news.push(News::Moved { peer, address: from });
    }

    fn hear_answer(&mut self, packet: &[u8], from: SocketAddr, now: Instant) {
        let ways = &self.ways;
        let found = self.contacts.iter_mut().find_map(|(peer, contact)| {
            let Phase::Calling { call: Some(call), tries, sent, .. } = &mut contact.phase else { return None };
            let mut way = ways.get(peer).copied().unwrap_or_default();
            // An answer to a repeated call may belong to any of its copies.
            if let (1, Some(sent)) = (*tries, *sent) { way.learn(now - sent, call.packet.len()); }
            let (line, message) = call.answered(packet, way, now)?;
            Some((peer.clone(), contact, line, message))
        });
        let Some((peer, contact, line, message)) = found else { return };
        contact.since = now;
        contact.knocks = Some(Knocks::new(true, now));
        contact.trouble = false;
        let way = line.way;
        contact.phase = Phase::Talking { line: Box::new(line), start: None };
        if !message.is_empty() { let _ = contact.arrivals.send(Arrival::Message(message)); }
        let _ = contact.arrivals.send(Arrival::Confirmed { messages: 1, window: way.window(), round_trip: way.round_trip() });
        contact.addresses.retain(|address| *address != from);
        contact.addresses.insert(0, from);
        // The address that worked last was asked first, and another one may be better by now.
        contact.race = (contact.addresses.len() > 1).then_some(now + RACE_AFTER);
        contact.missed = 0;
        contact.tell = self.facts.plan(&peer, now);
        self.news.push(News::Moved { peer, address: from });
    }

    fn hear_line(&mut self, message: bool, packet: &[u8], from: SocketAddr, now: Instant) {
        let stranger = !self.knows(from);
        if stranger && !self.limits.has_left(Kind::Noise, from.ip()) { return; }
        let mut order: Vec<&String> = self.contacts.keys().collect();
        order.sort_by_key(|peer| self.contacts[*peer].addresses[0] != from);
        let order: Vec<String> = order.into_iter().cloned().collect();
        for peer in &order {
            let contact = self.contacts.get_mut(peer).expect("listed above");
            let Phase::Talking { line, .. } = &mut contact.phase else { continue };
            let Some(heard) = line.hear(packet, now) else { continue };
            contact.unreadable = 0;
            let from = whereabouts(peer, from, Some(contact.addresses[0]));
            return self.heard(&peer.clone(), heard, from, now);
        }
        if stranger { self.limits.allow_address(Kind::Noise, from.ip()); }
        // A device that this one has a line with speaks on another one.
        let Some(peer) = order.first().filter(|_| message) else { return };
        let contact = self.contacts.get_mut(peer).expect("listed above");
        if contact.addresses[0] != from || !matches!(contact.phase, Phase::Talking { .. }) || now - contact.since < CROSSING * 3 { return; }
        contact.unreadable += 1;
        if contact.unreadable >= 3 { self.lost(&peer.clone(), now); }
    }

    fn lost(&mut self, peer: &str, now: Instant) {
        if self.recalled.get(peer).is_some_and(|at| now - *at < RECALL_PAUSE) { return; }
        self.recalled.insert(peer.to_string(), now);
        self.news.push(News::Lost { peer: peer.to_string() });
    }

    fn heard(&mut self, peer: &str, mut heard: Heard, from: SocketAddr, now: Instant) {
        // Without an answer, the other device tells it again.
        if (heard.name.is_some() || heard.places.is_some()) && !self.limits.allow(Kind::Fact, peer) { (heard.name, heard.places, heard.reply) = (None, None, None); }
        let contact = self.contacts.get_mut(peer).expect("it just spoke");
        let Phase::Talking { line, .. } = &mut contact.phase else { return };
        // Going on where this device cannot be called would only bring the other one back there.
        let avoided = contact.addresses[0] != from && contact.closed.contains(&from) && !line.in_trouble();
        if heard.fresh && contact.addresses[0] != from && !avoided {
            contact.addresses.retain(|address| *address != from);
            contact.addresses.insert(0, from);
            line.way = Way::default();
            if heard.echo { contact.knocks = Some(Knocks::new(true, now)); }
            contact.moved = true;
        }
        if let Some((reply, unused_port)) = heard.reply.filter(|_| !avoided) { self.out.push((reply, from, unused_port)); }
        if heard.reachable { contact.knocks = None; }
        contact.missed = 0;
        if let Some(fact) = heard.told {
            self.facts.note(peer, fact);
            self.facts.answers.insert(peer.to_string());
            contact.tell = self.facts.untold(peer).map(|_| (0, now));
        }
        if contact.tell.is_none() { contact.tell = self.facts.plan(peer, now); }
        for message in heard.messages { let _ = contact.arrivals.send(Arrival::Message(message)); }
        if heard.confirmed > 0 { let _ = contact.arrivals.send(Arrival::Confirmed { messages: heard.confirmed, window: line.way.window(), round_trip: line.way.round_trip() }); }
        Self::watch(&mut self.news, peer, contact, now);
        if let Some(name) = heard.name { self.news.push(News::Named { peer: peer.to_string(), name }); }
        if let Some(places) = heard.places {
            let places: Vec<SocketAddr> = places.into_iter().filter(is_place).map(SocketAddr::V4).collect();
            self.learn(peer, &places, now);
            self.news.push(News::Places { peer: peer.to_string(), places });
        }
    }

    /// Passes on whether packets get through.
    fn watch(news: &mut Vec<News>, peer: &str, contact: &mut Contact, now: Instant) {
        let Phase::Talking { line, .. } = &contact.phase else { return };
        if contact.trouble != line.in_trouble() {
            contact.trouble = line.in_trouble();
            let _ = contact.arrivals.send(Arrival::Trouble(contact.trouble));
        }
        let silent = if contact.silent { contact.trouble } else { line.is_silent(now) };
        if contact.silent != silent {
            contact.silent = silent;
            news.push(News::Silent { peer: peer.to_string(), id: contact.id, silent });
        }
    }

    /// Packets to send now, where to, and whether from an unused port.
    fn due(&mut self, now: Instant) -> Vec<(Vec<u8>, SocketAddr, bool)> {
        let mut out = std::mem::take(&mut self.out);
        let mut lost = Vec::new();
        let mut over = Vec::new();
        for (peer, contact) in &mut self.contacts {
            let addresses = &contact.addresses;
            // It is answered where it is now either way. The news is saved, which costs more.
            if contact.moved && self.limits.allow(Kind::Move, peer) {
                contact.moved = false;
                self.news.push(News::Moved { peer: peer.clone(), address: addresses[0] });
            }
            match &mut contact.phase {
                Phase::Calling { call: Some(call), brief, tries, sent, next: Some(next), .. } if *next <= now => {
                    if *brief && *tries >= BRIEF { self.news.push(News::Unanswered { peer: peer.clone() }); over.push(peer.clone()); continue; }
                    out.push((call.packet.clone(), addresses[0], false));
                    // The second attempt goes everywhere, because this device may have moved.
                    let turn = *tries as usize % addresses.len();
                    let others = if *tries == 1 { 1..addresses.len().min(MOST_PLACES) } else if turn > 0 { turn..turn + 1 } else { 0..0 };
                    for address in &addresses[others] { out.push((call.packet.clone(), *address, false)); }
                    if !*brief && seeks(&mut contact.missed) { out.push((call.packet.clone(), EVERYONE, true)); }
                    *tries += 1;
                    *sent = Some(now);
                    let patience = self.ways.get(peer).copied().unwrap_or_default().patience(call.packet.len(), now);
                    *next = now + line::pause(patience, *tries - 1, now - contact.since);
                }
                Phase::Talking { line, .. } => {
                    let turn = if line.attempts() >= 2 { line.attempts() as usize % addresses.len() } else { 0 };
                    let failed = line.attempts();
                    let mut packets = line.due(now);
                    let mut alone = line.attempts() >= 2;
                    // One lost packet is common. Two in a row may mean that this address is gone.
                    if failed < 2 && line.attempts() == 2 && addresses.len() > 1 { contact.race = Some(now); }
                    if let Some((tries, next)) = contact.tell.as_mut().filter(|(_, next)| *next <= now && !line.in_trouble() && contact.ending.is_none()) {
                        if *tries < TELLS {
                            // Tells a build that does not know the packet from a device that is asleep.
                            // It goes first, because a line drops what a later packet has overtaken.
                            if *tries + 1 == TELLS { packets.push(line.ping(false)); }
                            match self.facts.untold(peer) {
                                Some(Fact::Places) => packets.push(line.tell_places(&self.facts.here)),
                                Some(Fact::Name) => packets.push(line.tell_name(&self.facts.name)),
                                None => {}
                            }
                            *tries += 1;
                            contact.told = now;
                            *next = now + line.way.patience(0, now).max(Duration::from_secs(1)) * 2;
                        } else if line.way.heard().is_none_or(|heard| heard < contact.told) || self.facts.answers.remove(peer) {
                            // Goes on when there is a sign of life. A build that has answered before
                            // knows the packet, so all three got lost.
                            contact.tell = None;
                        } else {
                            // This build does not know the packet. It may know the next one.
                            if let Some(fact) = self.facts.untold(peer) { self.facts.note(peer, fact); }
                            contact.tell = self.facts.plan(peer, now);
                        }
                    }
                    if let Some(knocks) = contact.knocks.as_mut().filter(|knocks| knocks.next <= now && contact.ending.is_none()) {
                        let alive = line.way.heard().is_some_and(|heard| heard > knocks.since);
                        if alive && !knocks.door { contact.knocks = None; }
                        else if knocks.tries < KNOCKS {
                            alone |= !alive && knocks.tries > 0;
                            if knocks.door { packets.push(line.ping(true)); }
                            // Tells a closed door from an empty house.
                            if knocks.tries > 0 || !knocks.door { packets.push(line.ping(false)); }
                            knocks.tries += 1;
                            knocks.next = now + line.way.patience(0, now).max(Duration::from_secs(1)) * (1 << knocks.tries) / 2;
                        } else if alive && !contact.closed.contains(&addresses[0]) && addresses.len() > 1 {
                            contact.closed.push(addresses[0]);
                            contact.race = Some(now);
                            *knocks = Knocks::new(true, now);
                        } else if alive {
                            contact.knocks = None;
                            self.news.push(News::Unreachable { peer: peer.clone(), id: contact.id });
                        } else { *knocks = Knocks { next: now + Duration::from_secs(600), ..Knocks::new(knocks.door, now) }; }
                    }
                    if alone && !packets.is_empty() && seeks(&mut contact.missed) { out.push((line.ping(false), EVERYONE, true)); }
                    for packet in packets {
                        if turn > 0 { out.push((packet.clone(), addresses[turn], false)); }
                        out.push((packet, addresses[0], false));
                    }
                    let gone = line.is_unheard() && line.is_silent(now) || line.is_broken();
                    if contact.ending.is_some_and(|end| end <= now || line.is_idle()) { over.push(peer.clone()); }
                    else if gone { lost.push(peer.clone()); }
                    Self::watch(&mut self.news, peer, contact, now);
                    if contact.race.is_some_and(|at| at <= now) { contact.race(&mut out); }
                }
                _ => {}
            }
        }
        for peer in over { self.drop_contact(&peer); }
        for peer in lost { self.lost(&peer, now); }
        out
    }

    /// When [`Self::due`] has something to do next.
    fn next(&self) -> Option<Instant> {
        let saves = self.contacts.iter().filter(|(_, contact)| contact.moved).map(|(peer, _)| self.limits.ready(Kind::Move, peer));
        self.contacts.values().filter_map(|contact| match &contact.phase {
            Phase::Calling { next, .. } => *next,
            Phase::Talking { line, .. } => line.next().into_iter().chain(contact.knocks.as_ref().map(|knocks| knocks.next)).chain(contact.ending).chain(contact.race)
                .chain(contact.tell.filter(|_| !line.in_trouble() && contact.ending.is_none()).map(|(_, next)| next)).min(),
            Phase::Answering { .. } => None,
        }).chain(saves).min()
    }
}

/// Whether another device can be at this address at all.
fn is_place(place: &SocketAddrV4) -> bool {
    let ip = place.ip();
    !(ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() || ip.is_multicast() || ip.is_broadcast())
}
