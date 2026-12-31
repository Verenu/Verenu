//! Messages between two paired devices as single encrypted packets, without a connection.
//!
//! A change is one packet and its confirmation another. Between changes nothing is sent, and
//! nothing has to be opened again after a dead spot, sleep, or a change of network: the keys
//! stay valid, and a packet may come from anywhere.
//!
//! Both devices know each other's public key from a connection that checked the pinned
//! certificates. The first packet uses the Noise handshake KK, so it is encrypted for exactly
//! that device, proves who sent it, and already carries a message. The answer adds fresh keys
//! from both sides (forward secrecy). After that every packet is sealed with AES-256-CCM and
//! the 8-byte tag of TLS_AES_128_CCM_8. A line stops after `FORGERIES` packets that fail the
//! check, so guessing a tag stays hopeless.
//!
//! This file does no input or output and never looks at the clock, so tests can lose, repeat,
//! and reorder packets as they like.

use std::collections::{BTreeMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use aes::Aes256;
use anyhow::{anyhow, Result};
use ccm::aead::{Aead, KeyInit, Payload};
use ccm::consts::{U13, U8};
use ccm::Ccm;
use hkdf::Hkdf;
use sha2::Sha256;
use snow::params::DHChoice;
use snow::resolvers::{CryptoResolver, DefaultResolver};
use tokio::time::Instant;

const NOISE: &str = "Noise_KK_25519_ChaChaPoly_SHA256";
const TAG: usize = 8;
const FORGERIES: u32 = 1 << 20;
/// Fits every network Verenu runs on, Tailscale's 1,280 bytes included.
pub const PACKET: usize = 1200;
/// The longest message that fits into a first packet: header, public key, tag, and time.
pub const FIRST: usize = PACKET - 1 - 32 - 16 - 6;
/// Packets on their way at most. A header names the last six bits of a number, which is
/// enough to tell the next packets from repeats of the last ones.
const WINDOW: u64 = 31;
/// What even a very slow link carries in a second.
const SLOWEST: f64 = 2500.0;
/// With nothing known about the way there yet.
const FIRST_WAIT: Duration = Duration::from_millis(1200);
/// Without a limit, waits after repeats would lengthen each other when many packets get lost.
const LONGEST_ROUND_TRIP: Duration = Duration::from_secs(4);
const LONGEST_PAUSE: Duration = Duration::from_secs(900);
pub const NUDGE: Duration = Duration::from_secs(5);

// The first two bits of a packet. For `OTHER`, the other six say what it is.
const LAST: u8 = 0;
const MORE: u8 = 1;
const CONFIRM: u8 = 2;
const OTHER: u8 = 3;
pub const CALL: u8 = OTHER << 6;
/// A call that has to replace the one it answers.
pub const RECALL: u8 = OTHER << 6 | 1;
pub const ANSWER: u8 = OTHER << 6 | 2;
const PING: u8 = OTHER << 6 | 3;
/// Asks for a reply from a port that has not been used, as a new packet would come from.
const KNOCK: u8 = OTHER << 6 | 4;
const PONG: u8 = OTHER << 6 | 5;
/// Where else the sender can be reached. Answered like a ping. Older builds ignore it.
const PLACES: u8 = OTHER << 6 | 6;
/// What the sender is called. Answered like a ping. Older builds ignore it.
const NAME: u8 = OTHER << 6 | 7;
/// No name is longer, whatever another device sends.
const LONGEST_NAME: usize = 240;
/// More addresses than this say little and would only cost packets.
pub const MOST_PLACES: usize = 8;

/// What one device tells the other about itself, next to the messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact { Places, Name }

/// The port, then four bytes for each address. A device listens on one port everywhere.
fn write_places(places: &[SocketAddrV4]) -> Vec<u8> {
    let port = places.first().map_or(0, SocketAddrV4::port);
    port.to_be_bytes().into_iter().chain(places.iter().take(MOST_PLACES).flat_map(|place| place.ip().octets())).collect()
}

fn read_places(body: &[u8]) -> Option<Vec<SocketAddrV4>> {
    let (port, places) = body.split_first_chunk::<2>()?;
    let port = u16::from_be_bytes(*port);
    let (places, []) = places.as_chunks::<4>() else { return None };
    if port == 0 || places.len() > MOST_PLACES { return None; }
    Some(places.iter().map(|ip| SocketAddrV4::new(Ipv4Addr::from(*ip), port)).collect())
}

/// This device's key pair for lines, made from its identity key, so nothing more has to be
/// kept secret.
pub struct Keys { private: [u8; 32], pub public: [u8; 32] }

impl Keys {
    pub fn from_identity(identity: &[u8]) -> Result<Self> {
        let mut private = [0; 32];
        Hkdf::<Sha256>::new(None, identity).expand(b"verenu sync line x25519", &mut private).map_err(|_| anyhow!("no line key"))?;
        let mut pair = DefaultResolver.resolve_dh(&DHChoice::Curve25519).ok_or_else(|| anyhow!("no line key"))?;
        pair.set(&private);
        Ok(Self { private, public: pair.pubkey().try_into()? })
    }

    fn noise<'a>(&'a self, other: &'a [u8; 32]) -> Result<snow::Builder<'a>> {
        // Another version of the message format does not get past the first packet.
        Ok(snow::Builder::new(NOISE.parse()?).local_private_key(&self.private)?.remote_public_key(other)?.prologue(super::transport::LINK)?)
    }
}

/// The first packet to a device, kept until the answer arrives.
pub struct Call { noise: snow::HandshakeState, pub packet: Vec<u8> }

impl Call {
    /// `ts_ms` has to grow with every call, because the other device ignores older ones.
    pub fn new(keys: &Keys, other: &[u8; 32], recall: bool, ts_ms: u64, message: &[u8]) -> Result<Self> {
        let mut noise = keys.noise(other)?.build_initiator()?;
        let mut packet = vec![0; PACKET];
        packet[0] = if recall { RECALL } else { CALL };
        let length = noise.write_message(&[&ts_ms.to_be_bytes()[2..], message].concat(), &mut packet[1..])?;
        packet.truncate(1 + length);
        Ok(Self { noise, packet })
    }

    /// The open line and the first message from the other side.
    pub fn answered(&mut self, packet: &[u8], way: Way, now: Instant) -> Option<(Line, Vec<u8>)> {
        let mut message = vec![0; packet.len()];
        let length = self.noise.read_message(packet.get(1..)?, &mut message).ok()?;
        message.truncate(length);
        let (own, other) = self.noise.dangerously_get_raw_split();
        let mut line = Line::new(&own, &other, way);
        line.base = 1;
        if message.is_empty() { line.confirm = Some(now); } else { line.handed.push_back(0); }
        Some((line, message))
    }
}

/// A first packet from another device, before it is answered.
pub struct Caller { noise: snow::HandshakeState, pub ts_ms: u64, pub message: Vec<u8> }

impl Caller {
    pub fn hear(keys: &Keys, other: &[u8; 32], packet: &[u8]) -> Option<Self> {
        let mut noise = keys.noise(other).ok()?.build_responder().ok()?;
        let mut message = vec![0; packet.len()];
        let length = noise.read_message(packet.get(1..)?, &mut message).ok()?;
        let ts_ms = message.get(..6)?.iter().fold(0, |ts, byte| ts << 8 | u64::from(*byte));
        Some(Self { noise, ts_ms, message: message.get(6..length)?.to_vec() })
    }

    pub fn answer(mut self, message: &[u8], way: Way) -> Result<Line> {
        let fits = message.len() <= FIRST;
        let mut packet = vec![0; PACKET];
        packet[0] = ANSWER;
        let length = self.noise.write_message(if fits { message } else { &[] }, &mut packet[1..])?;
        packet.truncate(1 + length);
        let (other, own) = self.noise.dangerously_get_raw_split();
        let mut line = Line::new(&own, &other, way);
        line.queue.push_back(Packet::new(packet));
        if fits { line.ends.push_back(0); } else { line.send(message); }
        Ok(line)
    }
}

struct Seal(Ccm<Aes256, U8, U13>);

impl Seal {
    /// No two different packets of one direction may share `kind`, `number`, and `extra`.
    fn nonce(kind: u8, number: u64, extra: u32) -> [u8; 13] {
        let mut nonce = [kind; 13];
        nonce[1..9].copy_from_slice(&number.to_be_bytes());
        nonce[9..].copy_from_slice(&extra.to_be_bytes());
        nonce
    }

    fn close(&self, kind: u8, number: u64, extra: u32, head: &[u8], body: &[u8]) -> Vec<u8> {
        let sealed = self.0.encrypt(&Self::nonce(kind, number, extra).into(), Payload { msg: body, aad: head }).expect("a packet is short");
        [head, &sealed].concat()
    }

    fn open(&self, kind: u8, number: u64, extra: u32, head: usize, packet: &[u8]) -> Option<Vec<u8>> {
        let (head, body) = packet.split_at_checked(head)?;
        self.0.decrypt(&Self::nonce(kind, number, extra).into(), Payload { msg: body, aad: head }).ok()
    }
}

/// The number closest to `around` that ends in these bits.
fn near(around: u64, low: u64, bits: u32) -> Option<u64> {
    let (size, half) = (1u64 << bits, 1u64 << (bits - 1));
    let number = around & !(size - 1) | low;
    if number + half <= around { Some(number + size) } else if number >= around + half { number.checked_sub(size) } else { Some(number) }
}

/// What is known about the way to the other device. It outlives a line.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    round_trip: Option<Duration>,
    varies: Duration,
    shortest: Duration,
    /// Bytes per second that got through at least.
    rate: f64,
    /// Packets on their way at once.
    window: f64,
    /// The longest that the answer to a needlessly repeated packet may have taken, since the
    /// last round trip that is certain. Nobody knows which copy was answered, so a way that has
    /// become longer shows only here.
    perhaps: Duration,
    heard: Option<Instant>,
}

impl Default for Way {
    fn default() -> Self { Self { round_trip: None, varies: Duration::ZERO, shortest: Duration::MAX, rate: SLOWEST, window: 4.0, perhaps: Duration::ZERO, heard: None } }
}

impl Way {
    pub fn round_trip(&self) -> Option<Duration> { self.round_trip }
    /// Bytes that may be on their way at once.
    pub fn window(&self) -> usize { self.window as usize * PACKET }
    /// The last sign of life.
    pub fn heard(&self) -> Option<Instant> { self.heard }

    pub fn learn(&mut self, took: Duration, ahead: usize) {
        self.perhaps = Duration::ZERO;
        // A small packet that had the way to itself and still took this long is on another network.
        if ahead <= PACKET && self.round_trip.is_some_and(|before| took > before * 2 + Duration::from_millis(50)) {
            (self.round_trip, self.shortest) = (None, Duration::MAX);
        }
        // Forgets slowly, in case the way has become longer for good.
        self.shortest = if took < self.shortest { took } else { self.shortest + (took - self.shortest) / 50 };
        self.rate = (self.rate * 0.95).max(ahead as f64 / took.as_secs_f64().max(0.001)).max(SLOWEST);
        match self.round_trip {
            None => { self.round_trip = Some(took); self.varies = took / 2; }
            Some(before) => { self.varies = self.varies * 3 / 4 + before.abs_diff(took) / 4; self.round_trip = Some(before * 7 / 8 + took / 8); }
        }
        // Waiting in a queue on the way shows as longer round trips, long before packets get lost.
        if took < self.shortest * 3 / 2 + Duration::from_millis(50) { self.window = (self.window + 1.0).min(WINDOW as f64); }
        else if took > self.shortest * 5 / 2 + Duration::from_millis(150) { self.window = (self.window * 0.9).max(2.0); }
    }

    /// How long an answer may take when `ahead` bytes are on their way.
    pub fn patience(&self, ahead: usize, now: Instant) -> Duration {
        let queue = Duration::from_secs_f64(ahead as f64 / self.rate);
        let perhaps = self.perhaps * 5 / 4;
        let Some(round_trip) = self.round_trip else { return (FIRST_WAIT + queue).max(perhaps) };
        let expected = round_trip.max(self.shortest + queue);
        let usual = (expected + (self.varies * 4).max(expected / 4).max(Duration::from_millis(100))).max(perhaps);
        // After a long pause, the devices may be on another network.
        if self.heard.is_none_or(|heard| now - heard > Duration::from_secs(60)) { usual.max(Duration::from_millis(700)) } else { usual }
    }
}

fn longer(patience: Duration, times: u32) -> Duration { patience * 8u32.pow(times.min(3)) / 5u32.pow(times.min(3)) }

/// The pause after a failed attempt. It grows with the time the other device has been away,
/// so that a long absence costs little and a short one is noticed soon.
pub fn pause(patience: Duration, failed: u32, away: Duration) -> Duration {
    let usual = longer(patience, failed);
    // Most dead spots end within a minute. After ten, the other device is more likely off. It
    // calls when it starts, and a new change or another network also starts an attempt.
    let part = match away.as_secs() { 0..60 => Duration::ZERO, 60..600 => away / 20, _ => away / 8 };
    if failed < 3 { usual } else { part.clamp(usual.min(Duration::from_secs(2)), LONGEST_PAUSE) }
}

struct Packet { bytes: Vec<u8>, first: Option<Instant>, sent: Option<Instant>, order: u64, tries: u32, arrived: bool, lost: bool, ahead: usize }

impl Packet {
    fn new(bytes: Vec<u8>) -> Self { Self { bytes, first: None, sent: None, order: 0, tries: 0, arrived: false, lost: false, ahead: 0 } }
    fn on_the_way(&self) -> bool { self.sent.is_some() && !self.arrived && !self.lost }
}

/// What a packet brought.
#[derive(Debug, Default)]
pub struct Heard {
    /// Complete messages in the order they were sent. Call [`Line::handled`] for each one
    /// once it is saved.
    pub messages: Vec<Vec<u8>>,
    /// How many more own messages the other device has saved.
    pub confirmed: usize,
    /// A packet to send back, and whether from an unused port.
    pub reply: Option<(Vec<u8>, bool)>,
    /// An unexpected packet can reach this device.
    pub reachable: bool,
    /// Not a repeat, so the address it came from is where the other device is now.
    pub fresh: bool,
    /// The answer to a [`Line::ping`] that went to one or more addresses.
    pub echo: bool,
    /// Where else the other device can be reached.
    pub places: Option<Vec<SocketAddrV4>>,
    /// What the other device is called.
    pub name: Option<String>,
    /// The other device has read [`Line::tell_places`] or [`Line::tell_name`].
    pub told: Option<Fact>,
}

/// The two directions between two devices, after the first packet and its answer.
pub struct Line {
    seal: Seal,
    open: Seal,
    forged: u32,

    /// Own packets from number `base` on, sent or waiting to be sent.
    queue: VecDeque<Packet>,
    base: u64,
    /// The last packet of every message that is not confirmed.
    ends: VecDeque<u64>,
    order: u64,
    newest_arrived: u64,
    timer: Option<Instant>,
    /// How long the last confirmed packet may have taken, if it was sent more than once.
    repeated: Option<Duration>,
    /// Attempts in a row without any sign of life.
    failed: u32,
    failing_since: Option<Instant>,
    tried: Option<Instant>,

    expect: u64,
    parts: BTreeMap<u64, (bool, Vec<u8>)>,
    partial: Vec<u8>,
    /// The last packet of every message that arrived and is not saved yet.
    handed: VecDeque<u64>,
    confirm: Option<Instant>,
    unconfirmed: u32,

    pings: u64,
    /// Pings that may still be answered, and whether each asked for an unused port.
    asked: VecDeque<(u64, bool)>,
    pinged: u64,
    /// The packet that told something about this device, until it is answered.
    telling: Option<(u64, Fact)>,
    pub way: Way,
}

impl Line {
    fn new(own: &[u8; 32], other: &[u8; 32], way: Way) -> Self {
        Self {
            seal: Seal(Ccm::new(own.into())), open: Seal(Ccm::new(other.into())), forged: 0,
            queue: VecDeque::new(), base: 0, ends: VecDeque::new(), order: 0, newest_arrived: 0, timer: None, repeated: None, failed: 0, failing_since: None, tried: None,
            expect: 1, parts: BTreeMap::new(), partial: Vec::new(), handed: VecDeque::new(), confirm: None, unconfirmed: 0,
            pings: 0, asked: VecDeque::new(), pinged: 0, telling: None, way,
        }
    }

    pub fn send(&mut self, message: &[u8]) {
        let mut rest = message;
        loop {
            let (part, after) = rest.split_at(rest.len().min(PACKET - 1 - TAG));
            let number = self.base + self.queue.len() as u64;
            let head = (if after.is_empty() { LAST } else { MORE }) << 6 | (number & 63) as u8;
            self.queue.push_back(Packet::new(self.seal.close(0, number, 0, &[head], part)));
            if after.is_empty() { self.ends.push_back(number); return; }
            rest = after;
        }
    }

    /// The oldest message handed out by [`Self::hear`] is saved.
    pub fn handled(&mut self, now: Instant) {
        self.handed.pop_front();
        self.confirm = Some(now);
    }

    /// The other device repeats its call, so it has not received the answer.
    pub fn answer_again(&mut self) { if self.base == 0 { self.queue[0].lost = true; } }

    /// Nothing is on its way or waiting in either direction.
    pub fn is_idle(&self) -> bool { self.queue.is_empty() && self.confirm.is_none() && self.handed.is_empty() }

    /// The last packets went unanswered.
    pub fn in_trouble(&self) -> bool { self.failed > 0 }
    pub fn attempts(&self) -> u32 { self.failed }
    /// The other device has not reacted to the answer to its call.
    pub fn is_unheard(&self) -> bool { self.base == 0 }

    /// Nothing has come back for so long that this is more than a few lost packets.
    pub fn is_silent(&self, now: Instant) -> bool { self.failed >= 3 && self.failing_since.is_some_and(|since| now - since > Duration::from_secs(5)) }

    /// Too many forged packets, or a message without end. Start over with new keys.
    pub fn is_broken(&self) -> bool { self.forged >= FORGERIES }

    /// Starts sending again at once, for example on another network.
    pub fn hurry(&mut self, now: Instant) { if self.timer.is_some() { self.timer = Some(now); } }

    /// Tries again if the last attempt was a while ago, because somebody just saved something.
    pub fn nudge(&mut self, now: Instant) { if self.tried.is_some_and(|tried| now - tried > NUDGE) { self.hurry(now); } }

    /// Reads a packet. `None` if it is not from the other device or says nothing new.
    pub fn hear(&mut self, packet: &[u8], now: Instant) -> Option<Heard> {
        let head = *packet.first()?;
        let low = u64::from(head & 63);
        let heard = match head >> 6 {
            CONFIRM => self.hear_confirmation(low, packet, now)?,
            OTHER => self.hear_other(head, packet, now)?,
            kind => self.hear_part(kind == MORE, low, packet, now)?,
        };
        if heard.fresh {
            self.way.heard = Some(now);
            if self.failed > 0 { self.progress(now); }
        }
        Some(heard)
    }

    fn unsealed(&mut self, kind: u8, number: u64, extra: u32, head: usize, packet: &[u8]) -> Option<Vec<u8>> {
        let body = self.open.open(kind, number, extra, head, packet);
        if body.is_none() { self.forged += 1; }
        body
    }

    fn hear_part(&mut self, more: bool, low: u64, packet: &[u8], now: Instant) -> Option<Heard> {
        // Nobody who waits for confirmations gets this far ahead, and the other device repeats it.
        if self.handed.len() > 2 * WINDOW as usize { return None; }
        let number = near(self.expect, low, 6)?;
        let body = self.unsealed(0, number, 0, 1, packet)?;
        if number < self.expect || self.parts.contains_key(&number) {
            // The confirmation got lost, or the message is still being saved.
            self.confirm = Some(now);
            return Some(Heard::default());
        }
        self.parts.insert(number, (more, body));
        let mut messages = Vec::new();
        while let Some((more, part)) = self.parts.remove(&self.expect) {
            self.partial.extend(part);
            if !more { messages.push(std::mem::take(&mut self.partial)); self.handed.push_back(self.expect); }
            self.expect += 1;
        }
        if self.partial.len() > super::link::MAX_FRAME { self.forged = FORGERIES; return None; }
        if more || !self.parts.is_empty() {
            self.unconfirmed += 1;
            let soon = if self.unconfirmed > 1 || !self.parts.is_empty() { now } else { now + Duration::from_millis(40) };
            self.confirm = Some(self.confirm.map_or(soon, |due| due.min(soon)));
        }
        Some(Heard { messages, fresh: true, ..Heard::default() })
    }

    /// Everything before the first number is done. The bits say what else has arrived.
    fn confirmation(&self) -> Vec<u8> {
        let done = self.handed.front().copied().unwrap_or(self.expect);
        let arrived = (0..32).filter(|bit| { let number = done + bit; number < self.expect || self.parts.contains_key(&number) }).fold(0u32, |bits, bit| bits | 1 << bit);
        let bytes = arrived.to_le_bytes();
        let length = 4 - bytes.iter().rev().take_while(|byte| **byte == 0).count();
        self.seal.close(CONFIRM, done, arrived, &[&[CONFIRM << 6 | (done & 63) as u8], &bytes[..length]].concat(), &[])
    }

    fn hear_confirmation(&mut self, low: u64, packet: &[u8], now: Instant) -> Option<Heard> {
        let bits = packet.get(1..packet.len().checked_sub(TAG)?).filter(|bits| bits.len() <= 4)?;
        let arrived = bits.iter().rev().fold(0u32, |all, byte| all << 8 | u32::from(*byte));
        let done = near(self.base + 1, low, 6)?;
        let sent = self.queue.iter().take_while(|packet| packet.sent.is_some()).count() as u64;
        if done < self.base || done > self.base + sent { return None; }
        self.unsealed(CONFIRM, done, arrived, 1 + bits.len(), packet)?;
        let mut newest: Option<(u64, Instant, u32, usize)> = None;
        let (mut news, mut perhaps, mut repeated) = (false, Duration::ZERO, None);
        for (index, packet) in self.queue.iter_mut().enumerate().take(sent as usize) {
            let number = self.base + index as u64;
            if packet.arrived || !(number < done || number - done < 32 && arrived >> (number - done) & 1 == 1) { continue; }
            packet.arrived = true;
            news = true;
            if let (true, Some(at)) = (packet.tries > 1, packet.first) { perhaps = perhaps.max(now - at); }
            if let Some(at) = packet.sent { if newest.is_none_or(|(order, ..)| packet.order > order) { newest = Some((packet.order, at, packet.tries, packet.ahead)); } }
        }
        news |= done > self.base;
        while self.base < done { self.queue.pop_front(); self.base += 1; }
        let before = self.ends.len();
        while self.ends.front().is_some_and(|end| *end < self.base) { self.ends.pop_front(); }
        if let Some((order, at, tries, ahead)) = newest {
            self.newest_arrived = self.newest_arrived.max(order);
            // An answer to a repeated packet may belong to any of its copies.
            if tries == 1 { self.way.learn(now - at, ahead); } else if self.failed < 3 && ahead <= PACKET { repeated = Some(perhaps); }
        }
        if news { self.repeated = repeated; self.progress(now); }
        // The other device confirms every copy, so nothing was lost and the wait was too short.
        else if let Some(took) = self.repeated.take() { self.way.perhaps = self.way.perhaps.max(took).min(LONGEST_ROUND_TRIP); }
        Some(Heard { confirmed: before - self.ends.len(), fresh: news, ..Heard::default() })
    }

    /// A sign of life. What was sent into a dead spot goes out again right away.
    fn progress(&mut self, now: Instant) {
        if self.failed > 0 {
            let patience = self.patience(now);
            for packet in &mut self.queue { packet.lost |= packet.on_the_way() && packet.sent.is_some_and(|at| at + patience <= now); }
        }
        // The signal may have come back as something much slower.
        if self.failed >= 3 { self.way = Way { heard: self.way.heard, ..Way::default() }; }
        self.failed = 0;
        self.failing_since = None;
        self.tried = None;
        self.timer = None;
        self.start_timer(now);
    }

    fn start_timer(&mut self, now: Instant) {
        if self.timer.is_some() || self.queue.front().is_none_or(|packet| packet.sent.is_none()) { return; }
        let patience = self.patience(now);
        // Once everything has arrived, the other device is busy saving it.
        self.timer = Some(now + if self.queue.iter().any(Packet::on_the_way) { patience } else { patience.max(Duration::from_secs(2)) });
    }

    fn patience(&self, now: Instant) -> Duration {
        self.way.patience(self.queue.iter().filter(|packet| packet.on_the_way()).map(|packet| packet.bytes.len()).sum(), now)
    }

    fn hear_other(&mut self, head: u8, packet: &[u8], now: Instant) -> Option<Heard> {
        let low = u64::from(u16::from_be_bytes(packet.get(1..3)?.try_into().ok()?));
        match head {
            PING | KNOCK | PLACES | NAME => {
                let number = near(self.pinged + (1 << 15) - 1, low, 16)?;
                if number <= self.pinged { return None; }
                let body = self.unsealed(head, number, 0, 3, packet)?;
                self.pinged = number;
                let reply = self.seal.close(PONG, number, 0, &[&[PONG], &packet[1..3]].concat(), &[]);
                Some(Heard { reply: Some((reply, head == KNOCK)), fresh: true, places: read_places(&body).filter(|_| head == PLACES),
                    name: String::from_utf8(body).ok().filter(|name| head == NAME && name.len() <= LONGEST_NAME), ..Heard::default() })
            }
            PONG => {
                let number = near(self.pings, low, 16)?;
                let index = self.asked.iter().position(|(asked, _)| *asked == number)?;
                self.unsealed(PONG, number, 0, 3, packet)?;
                let knocked = self.asked[index].1;
                self.asked.drain(..=index);
                self.progress(now);
                // The reply to a knock comes from a port that is of no use later.
                let told = self.telling.take_if(|(telling, _)| *telling == number).map(|(_, fact)| fact);
                Some(Heard { reachable: knocked, fresh: !knocked, echo: !knocked, told, ..Heard::default() })
            }
            _ => None,
        }
    }

    /// A packet that only asks for a sign of life. With `knock`, the reply takes the way that
    /// an unexpected packet would take, through every firewall in between.
    pub fn ping(&mut self, knock: bool) -> Vec<u8> {
        self.pings += 1;
        self.asked.push_back((self.pings, knock));
        if self.asked.len() > 8 { self.asked.pop_front(); }
        let kind = if knock { KNOCK } else { PING };
        self.seal.close(kind, self.pings, 0, &[&[kind], &(self.pings as u16).to_be_bytes()[..]].concat(), &[])
    }

    /// A packet with this device's own addresses.
    pub fn tell_places(&mut self, places: &[SocketAddrV4]) -> Vec<u8> { self.tell(PLACES, Fact::Places, &write_places(places)) }

    /// A packet with this device's name.
    pub fn tell_name(&mut self, name: &str) -> Vec<u8> { self.tell(NAME, Fact::Name, name.as_bytes()) }

    fn tell(&mut self, kind: u8, fact: Fact, body: &[u8]) -> Vec<u8> {
        self.pings += 1;
        self.asked.push_back((self.pings, false));
        if self.asked.len() > 8 { self.asked.pop_front(); }
        self.telling = Some((self.pings, fact));
        self.seal.close(kind, self.pings, 0, &[&[kind], &(self.pings as u16).to_be_bytes()[..]].concat(), body)
    }

    /// What is on its way is out of date. An answer to it says nothing any more.
    pub fn stop_telling(&mut self) { self.telling = None; }

    /// The packets to send now.
    pub fn due(&mut self, now: Instant) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        if self.confirm.is_some_and(|at| at <= now) {
            self.confirm = None;
            self.unconfirmed = 0;
            packets.push(self.confirmation());
        }
        let reorder = self.reordering();
        for packet in &mut self.queue {
            if packet.on_the_way() && packet.order < self.newest_arrived && packet.sent.is_some_and(|at| at + reorder <= now) { packet.lost = true; }
        }
        if self.timer.is_some_and(|at| at <= now) {
            self.failed += 1;
            self.failing_since.get_or_insert(now);
            self.tried = Some(now);
            self.way.window = 2.0;
            self.timer = Some(now + pause(self.patience(now), self.failed, self.failing_since.map_or(Duration::ZERO, |since| now - since)));
            // An answer from now on says nothing about how long the way is.
            for packet in &mut self.queue { packet.tries = packet.tries.saturating_mul(2); }
            // In a dead spot, the smallest packet that brings a sign of life will do. Everything
            // else follows it at once.
            let oldest = self.queue.iter().position(|packet| packet.on_the_way()).unwrap_or(0);
            match self.queue.get_mut(oldest) {
                Some(oldest) if self.failed < 3 => {
                    oldest.sent = Some(now);
                    oldest.tries = oldest.tries.saturating_add(1);
                    packets.push(oldest.bytes.clone());
                }
                _ => { let ping = self.ping(false); packets.push(ping); }
            }
            return packets;
        }
        let mut on_the_way = self.queue.iter().filter(|packet| packet.on_the_way()).count();
        let mut ahead: usize = self.queue.iter().filter(|packet| packet.on_the_way()).map(|packet| packet.bytes.len()).sum();
        for packet in self.queue.iter_mut().take(WINDOW as usize) {
            if on_the_way >= self.way.window as usize || (self.failed > 0 && packet.sent.is_none()) { break; }
            if packet.arrived || packet.on_the_way() { continue; }
            ahead += packet.bytes.len();
            on_the_way += 1;
            self.order += 1;
            packet.first.get_or_insert(now);
            (packet.sent, packet.order, packet.lost, packet.ahead) = (Some(now), self.order, false, ahead);
            packet.tries = packet.tries.saturating_add(1);
            packets.push(packet.bytes.clone());
        }
        self.start_timer(now);
        packets
    }

    /// How much later than a newer packet an older one may still arrive.
    fn reordering(&self) -> Duration { self.way.round_trip.map_or(FIRST_WAIT, |round_trip| round_trip * 5 / 4 + Duration::from_millis(5)) }

    /// When [`Self::due`] has something to do next.
    pub fn next(&self) -> Option<Instant> {
        let reorder = self.reordering();
        let overtaken = self.queue.iter().filter(|packet| packet.on_the_way() && packet.order < self.newest_arrived).filter_map(|packet| packet.sent).map(|at| at + reorder);
        self.confirm.into_iter().chain(self.timer).chain(overtaken).min()
    }
}

#[cfg(test)]
impl std::fmt::Debug for Line {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let packets: Vec<String> = self.queue.iter().take(40).map(|packet| format!("{}{}{}", packet.tries, if packet.arrived { "a" } else { "" }, if packet.lost { "l" } else { "" })).collect();
        write!(formatter, "base {} waiting {} {packets:?} failed {} expect {} parts {:?} handed {:?} {:?}", self.base, self.queue.len(), self.failed, self.expect, self.parts.keys().collect::<Vec<_>>(), self.handed, self.way)
    }
}
