//! What two paired devices say to each other, over one lasting connection or over a line
//! of single packets (see `line`).
//!
//! Both devices send at any time and nobody waits for a turn. A change goes out as soon as
//! it is saved, in one small encrypted packet, and an idle link is silent. Old history
//! fills the gaps, newest first, and stops short of filling the connection so that a new
//! change never queues behind it.
//!
//! Messages arrive in order either way. The receiver saves how far it got together with the
//! data and says so when the devices next greet each other. TCP repeats lost packets by
//! itself, so over a connection a message is confirmed only along with another one, when
//! asked, or after a while. On a line, the line confirms each message once it is saved.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, ensure, Result};
use futures_util::{Stream, StreamExt};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use super::badges::{self, Badges};
use super::catch_up::{self, CatchUp, View, Way};
use super::compare::{self, Comparison};
use super::compat::{self, Build};
use super::engine::{self, ApplySummary, SyncHost};
use super::failure::{Failure, Reason};
use super::introductions::{self, Mail};
use super::ledger::{self, Backfill, Item, Position};
use super::limits::{Kind, Quota};
use super::protocol::SyncOp;
use super::store as sync_store;
use super::wire::{self, Damaged, Patch, Wire};
use crate::DbHandle;

pub const MAX_FRAME: usize = 32 * 1024 * 1024;
/// More changes than this are sent as a backfill, so that a new one does not wait for them.
const BURST: usize = 48;
/// Changes sent along with the greeting, before the other device says what it has.
const EARLY: usize = 20;
/// Rows applied under one database lock. A dictation may be waiting for it.
const MAX_ROWS: usize = 200;
/// Pages of old history that arrive close together are saved in one transaction. Each save
/// rewrites pages of the same indexes, so many small ones write several times as much. The
/// limits are in changes, for a dictation that waits for the database, and in unpacked bytes,
/// for the memory that unsaved pages take.
const HOLD_ROWS: usize = 800;
const HOLD_BYTES: usize = 512 << 10;
/// How long a page waits for the next one, and how long the first may wait for all others.
/// The other device sends again when nothing is confirmed for two seconds.
const NEXT_PAGE: Duration = Duration::from_millis(250);
const LONGEST_HOLD: Duration = Duration::from_millis(700);
/// How far a connection may run ahead of a device that is slow to save.
const LONGEST_QUEUE: Duration = Duration::from_millis(1500);
const LAZY_ACK: Duration = Duration::from_secs(300);
/// A compressor takes more than 5 MB. One that has nothing to do for this long gives most of it back.
const REST_AFTER: Duration = Duration::from_secs(5);
/// What the pages show of a long sync changes at most this often, and a device that only sends
/// saves it this often.
const SHOW_EVERY: Duration = Duration::from_millis(500);
const SAVE_EVERY: Duration = Duration::from_secs(2);
/// During a big sync, how often to look whether another device has brought part of it meanwhile.
const COUNT_AGAIN: Duration = Duration::from_secs(5);
/// After a new greeting, how long a device that still had something to send may take to start.
const START_WITHIN: Duration = Duration::from_secs(10);
const HOUSEKEEPING: Duration = Duration::from_secs(6 * 3600);
/// The shortest time between two rounds of small jobs.
const CHORES: Duration = Duration::from_secs(10);
/// The cleanup cache only saves a repeated request, so it never uses a slow link.
const FAST: Duration = Duration::from_millis(30);
/// Stands in for the number of shared values in a message about apps. Only devices that
/// answer such messages ever get one.
const APP_TALK: u64 = 1 << 40;
/// The same for a message that is a [`Note`].
const NOTE: u64 = 1 << 41;
/// The first data version that answers them.
const ANSWERS_ABOUT_APPS: u32 = 2;
/// Questions without an answer yet, in either direction. One at a time where nothing tells
/// that the answers before it arrived.
const MOST_QUESTIONS: usize = 24;
/// Messages without a confirmation. A device that keeps to the rules stays far below.
const MOST_UNANSWERED: usize = 2048;
/// How long a small part of a message may wait for a device that has stopped reading, or all
/// others for one that confirms nothing. Then the link starts over.
const STUCK: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Hello {
    data: (u32, u32),
    position: Position,
    /// Where the cleanup cache continues, if this device keeps one.
    cache: Option<i64>,
    head: i64,
    items: (u32, u32),
    card: Option<Card>,
}

/// What another device needs for a [`super::line`], told over a connection that has checked
/// who is there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Card { key: [u8; 32], now_ms: i64 }

/// Dictations that the sender has just trained its compressor on. The reader does the same
/// before it reads on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lesson { end: i64, check: u32 }

/// The devices do not have the same history after all, so this message cannot be read.
#[derive(Debug)]
pub struct OtherHistory;

impl std::fmt::Display for OtherHistory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { formatter.write_str("the devices have different histories") }
}

impl std::error::Error for OtherHistory {}

#[derive(Debug, Default)]
struct Batch { from: Option<i64>, to: i64, ops: Vec<Change> }

#[derive(Debug)]
struct Page { place: Backfill, ops: Vec<Change> }

/// A changed row. A big row that the other device has an earlier version of travels as the
/// difference from it.
#[derive(Debug, Clone)]
struct Change {
    /// On arrival it lacks its content when `patch` is set.
    op: SyncOp,
    base: Option<(u32, Value)>,
    patch: Option<(u32, Patch)>,
}

/// Questions about apps, and answers in the order of the questions (see `badges`).
#[derive(Debug, Default)]
struct AppTalk { questions: Vec<String>, answers: Vec<Vec<u8>> }

/// Something beside the changes, for devices that know it. It does not touch what the
/// compressor has learned, and nothing waits for it. The first byte says what it is.
type Note = Vec<u8>;
/// Which of these changes do you have? See `compare`.
const QUESTION: u8 = 1;
const ANSWER: u8 = 2;
/// See `introductions`.
const LETTERS: u8 = 3;
const RECEIPT: u8 = 4;
/// How many old changes are about to follow. See `catch_up`.
const SIZE: u8 = 5;
/// The first data version that says when everything it had is sent, see `Frame::says_all_sent`.
const SAYS_ALL_SENT: u32 = 7;
const MOST_NOTE: usize = if introductions::MOST_BYTES > compare::MOST_BYTES { introductions::MOST_BYTES } else { compare::MOST_BYTES } + 1;

/// One message. Every part is optional and an absent part costs a fraction of a bit.
#[derive(Debug, Default)]
struct Frame {
    acked: u64,
    want_ack: bool,
    bye: bool,
    hello: Option<Hello>,
    items: Vec<Item>,
    /// Then the message holds nothing else.
    apps: Option<AppTalk>,
    /// The same.
    note: Option<Note>,
    /// Rows (table and identifier) that are needed whole.
    wants: Vec<(String, String)>,
    live: Option<Batch>,
    page: Option<Page>,
    cache: Option<Batch>,
}

impl Frame {
    /// Changes to rows, and shared values such as settings.
    fn records(&self) -> usize {
        self.items.len() + self.live.iter().chain(&self.cache).map(|batch| batch.ops.len()).sum::<usize>() + self.page.as_ref().map_or(0, |page| page.ops.len())
    }

    /// Nothing but a page of old history.
    fn is_page(&self) -> bool {
        self.page.is_some() && self.hello.is_none() && !self.bye && self.acked == 0 && self.items.is_empty() && self.live.is_none() && self.cache.is_none() && self.wants.is_empty() && !self.is_aside()
    }

    /// Neither changes nor anything that belongs to them.
    fn is_aside(&self) -> bool { self.apps.is_some() || self.note.is_some() }

    /// The answer to an empty message from someone who waits: everything this device had by
    /// then is sent. No other batch is empty.
    fn says_all_sent(&self) -> bool { self.live.as_ref().is_some_and(|batch| batch.from.is_none() && batch.ops.is_empty()) }

    /// Which budget of the sender it counts against.
    fn kind(&self) -> Kind {
        match self.note.as_ref().map(|note| note.first()) { Some(Some(&LETTERS)) => return Kind::Letter, Some(Some(&QUESTION)) => return Kind::Compare, _ => {} }
        let changes = self.hello.is_some() || !self.items.is_empty() || self.live.is_some() && !self.says_all_sent() || !self.wants.is_empty() || self.apps.is_some();
        if changes { Kind::Changes } else { Kind::History }
    }

    fn has_content(&self) -> bool {
        self.hello.is_some() || !self.items.is_empty() || self.is_aside() || !self.wants.is_empty() || self.live.is_some() || self.page.is_some() || self.cache.is_some()
    }
}

/// Numbers in a frame are sent as steps from the previous one.
#[derive(Default)]
struct Steps { live: i64, cache: i64, place: Option<Backfill> }

type Coded<T> = std::result::Result<T, Damaged>;

fn code_lesson(wire: &mut Wire, lesson: Option<&Lesson>) -> Coded<Option<Lesson>> {
    if !wire.flag("lesson", lesson.is_some()) { return Ok(None); }
    let end = wire.count("lesson end", lesson.map_or(0, |lesson| lesson.end) as u64) as i64;
    Ok(Some(Lesson { end, check: wire.hash(lesson.map_or(0, |lesson| lesson.check))? }))
}

/// Writes `frame`, or reads one if there is none. The same code does both.
fn code(wire: &mut Wire, steps: &mut Steps, frame: Option<&Frame>) -> Coded<Frame> {
    let mut read = Frame {
        acked: wire.count("acked", frame.map_or(0, |frame| frame.acked)),
        want_ack: wire.flag("want ack", frame.is_some_and(|frame| frame.want_ack)),
        bye: wire.flag("bye", frame.is_some_and(|frame| frame.bye)),
        ..Frame::default()
    };
    let hello = frame.and_then(|frame| frame.hello.as_ref());
    if wire.flag("hello", hello.is_some()) {
        let value = hello.copied().unwrap_or_default();
        let mut number = |name: &str, value: i64| wire.count(name, value as u64) as i64;
        let data = (number("data", value.data.0.into()) as u32, number("oldest data", value.data.1.into()) as u32);
        let live = number("position", value.position.live);
        let head = number("head", value.head);
        let items = (number("items sent", value.items.0.into()) as u32, number("items got", value.items.1.into()) as u32);
        let cache = number("cache", value.cache.map_or(0, |cache| cache + 1));
        let backfill = value.position.backfill;
        let backfill = if wire.flag("cut short", backfill.is_some()) { Some(code_place(wire, backfill, None)?) } else { None };
        let card = value.card;
        let card = if wire.flag("card", card.is_some()) {
            let card = card.unwrap_or_default();
            let mut key = [0; 32];
            for (byte, own) in key.iter_mut().zip(card.key) { *byte = wire.byte(own); }
            Some(Card { key, now_ms: wire.count("now", card.now_ms as u64) as i64 })
        } else { None };
        read.hello = Some(Hello { card, data, position: Position { live, backfill, order: value.position.order }, cache: (cache > 0).then(|| cache - 1), head, items });
    }
    let items = frame.map_or(&[][..], |frame| &frame.items);
    let apps = frame.and_then(|frame| frame.apps.as_ref());
    let note = frame.and_then(|frame| frame.note.as_ref());
    let count = wire.count("items", if apps.is_some() { APP_TALK } else if note.is_some() { NOTE } else { items.len() as u64 });
    if count == NOTE {
        read.note = Some(wire.packed(note.map_or(&[][..], Vec::as_slice), MOST_NOTE)?);
        wire.forget()?;
        return Ok(read);
    }
    if count == APP_TALK {
        read.apps = Some(code_apps(wire, apps)?);
        // A dictation costs the same number of bytes whether or not there was such a message.
        wire.forget()?;
        return Ok(read);
    }
    for index in 0..wire.limited(count)? {
        #[cfg(test)] let started = wire.written();
        let item = wire.shared(items.get(index))?;
        #[cfg(test)] if frame.is_some() && std::env::var_os("TRACE").is_some() { eprintln!("  item {} {:.1} bytes {}", item.key, (wire.written() - started) / 8.0, item.value); }
        read.items.push(item);
    }

    let wants = frame.map_or(&[][..], |frame| &frame.wants);
    for index in 0..wire.items("wants", wants.len())? {
        let (table, row) = wants.get(index).map_or(("", ""), |(table, row)| (table, row));
        read.wants.push((wire.name("wanted table", table)?, wire.name("wanted row", row)?));
    }

    let live = frame.and_then(|frame| frame.live.as_ref());
    if wire.flag("live", live.is_some()) { read.live = Some(code_batch(wire, &mut steps.live, live)?); }
    let page = frame.and_then(|frame| frame.page.as_ref());
    if wire.flag("page", page.is_some()) {
        let place = code_place(wire, page.map(|page| page.place), steps.place)?;
        steps.place = Some(place);
        read.page = Some(Page { place, ops: code_ops(wire, page.map(|page| &page.ops))? });
    }
    let cache = frame.and_then(|frame| frame.cache.as_ref());
    if wire.flag("cache batch", cache.is_some()) { read.cache = Some(code_batch(wire, &mut steps.cache, cache)?); }
    Ok(read)
}

fn code_apps(wire: &mut Wire, apps: Option<&AppTalk>) -> Coded<AppTalk> {
    let mut read = AppTalk::default();
    for index in 0..wire.items("questions", apps.map_or(0, |apps| apps.questions.len()))? {
        let question = apps.and_then(|apps| apps.questions.get(index)).map_or("", String::as_str);
        read.questions.push(String::from_utf8(wire.packed(question.as_bytes(), badges::MAX_READ)?).map_err(|_| Damaged)?);
    }
    for index in 0..wire.items("answers", apps.map_or(0, |apps| apps.answers.len()))? {
        read.answers.push(wire.packed(apps.and_then(|apps| apps.answers.get(index)).map_or(&[][..], Vec::as_slice), badges::MAX_READ)?);
    }
    Ok(read)
}

fn code_batch(wire: &mut Wire, last: &mut i64, batch: Option<&Batch>) -> Coded<Batch> {
    let from = batch.and_then(|batch| batch.from);
    // Left out while each batch continues where the previous one ended.
    let from = if wire.flag("from", from.is_some()) { Some(wire.count("from", from.unwrap_or(0) as u64) as i64) } else { None };
    if let Some(from) = from { *last = from; }
    let to = last.wrapping_add(wire.signed("to", batch.map_or(0, |batch| batch.to.wrapping_sub(*last))));
    *last = to;
    Ok(Batch { from, to, ops: code_ops(wire, batch.map(|batch| &batch.ops))? })
}

fn code_place(wire: &mut Wire, place: Option<Backfill>, last: Option<Backfill>) -> Coded<Backfill> {
    let value = place.or(last).unwrap_or(Backfill { low: 0, high: 0, rank: 0, seq: 0 });
    let same = wire.flag("same range", last.is_some_and(|last| (last.low, last.high) == (value.low, value.high)));
    let (low, high) = match last.filter(|_| same) {
        Some(last) => (last.low, last.high),
        None => (wire.count("low", value.low as u64) as i64, wire.count("high", value.high as u64) as i64),
    };
    let previous = last.map_or(low, |last| last.seq);
    let rank = wire.count("rank", value.rank.into());
    let seq = previous.wrapping_add(wire.signed("seq", value.seq.wrapping_sub(previous)));
    Ok(Backfill { low, high, rank: u8::try_from(rank).map_err(|_| Damaged)?, seq })
}

fn code_ops(wire: &mut Wire, ops: Option<&Vec<Change>>) -> Coded<Vec<Change>> {
    let count = wire.items("ops", ops.map_or(0, Vec::len))?;
    let mut read = Vec::with_capacity(count.min(1024));
    for index in 0..count {
        #[cfg(test)] let started = wire.written();
        let change = ops.and_then(|ops| ops.get(index));
        let base = change.and_then(|change| change.base.as_ref());
        let (op, patch) = wire.op(change.map(|change| &change.op), base.map(|(_, value)| value))?;
        let patch = match patch { Some(patch) => Some((wire.hash(base.map_or(0, |(hash, _)| *hash))?, patch)), None => None };
        #[cfg(test)] if ops.is_some() && std::env::var_os("TRACE").is_some() { eprintln!("  {} {} patched={} {:.1} bytes", op.table, op.op, base.is_some(), (wire.written() - started) / 8.0); }
        read.push(Change { op, base: None, patch });
    }
    Ok(read)
}

/// What a link tells the app.
#[derive(Debug)]
pub enum Event<'a> {
    /// Both devices can sync and have said what they have.
    Ready,
    Applied(&'a ApplySummary),
    /// Everything is sent and nothing old is on its way in.
    Settled,
    Busy,
    /// Letters arrived.
    Letters(introductions::News),
    /// How far a sync is that is much bigger than normal, and when it began.
    CatchUp { started: i64, view: View },
}

/// Tells how long an answer takes on this connection, if the system knows.
pub type RoundTrip = Box<dyn Fn() -> Option<Duration> + Send + Sync>;

/// What a session is told besides messages.
#[derive(Debug)]
pub enum Arrival {
    Message(Vec<u8>),
    /// The other device has saved this many more messages. `window` bytes may be on their way.
    Confirmed { messages: usize, window: usize, round_trip: Option<Duration> },
    /// Nothing comes back at the moment.
    Trouble(bool),
}

/// What a session gives to a line.
#[derive(Debug)]
pub enum Departure {
    Message(Vec<u8>),
    /// The oldest message that arrived is saved.
    Saved,
    /// Something new waits for the other device to answer.
    Nudge,
}

/// What a session needs to know about this device.
#[derive(Default)]
pub struct Setup {
    /// This device's key for lines, told to devices that speak over a connection.
    pub card: Option<[u8; 32]>,
    /// Whether to train on shared history first. Turned off by each attempt until the other
    /// device has understood it, so a pair whose histories differ tries only once.
    pub teach: Arc<AtomicBool>,
    /// What this device and the other one may still ask of each other.
    pub quota: Quota,
}

/// The app's side of a running link.
#[derive(Clone)]
pub struct Handle { stop: watch::Sender<bool>, asks: mpsc::UnboundedSender<oneshot::Sender<()>> }

/// The link's side of its [`Handle`].
pub struct Control { round_trip: RoundTrip, setup: Setup, stop: watch::Receiver<bool>, asks: mpsc::UnboundedReceiver<oneshot::Sender<()>> }

pub fn control(round_trip: RoundTrip, setup: Setup) -> (Handle, Control) {
    let (stop, stopped) = watch::channel(false);
    let (asks, asked) = mpsc::unbounded_channel();
    (Handle { stop, asks }, Control { round_trip, setup, stop: stopped, asks: asked })
}

impl Handle {
    /// Says goodbye and closes.
    pub fn close(&self) { let _ = self.stop.send(true); }

    /// Waits until both devices have everything that the other one had at this moment. Fails if
    /// the link ends first. The cleanup cache does not count.
    pub async fn flush(&self) -> Result<()> {
        let (done, finished) = oneshot::channel();
        self.asks.send(done).map_err(|_| ended())?;
        finished.await.map_err(|_| ended())
    }
}

/// Bytes on their way. Grows while the way is quick.
struct Window { limit: usize, fastest: Option<Duration> }

impl Window {
    /// `took` runs until the answer is here, so it includes the time the other device needed for
    /// unpacking and saving. That says nothing about the network. `round_trip` does, where the
    /// system knows it.
    fn answered(&mut self, bytes: usize, took: Duration, round_trip: Option<Duration>) {
        let way = round_trip.unwrap_or(took);
        let fastest = self.fastest.map_or(way, |fastest| fastest.min(way));
        self.fastest = Some(fastest);
        // A slow device gets no long queue, because something new may have to wait behind it.
        let queue = if round_trip.is_some() { took } else { Duration::ZERO };
        if way < fastest * 3 / 2 + Duration::from_millis(50) && queue < LONGEST_QUEUE { self.limit = (self.limit + bytes).min(4 << 20); }
        else if way > fastest * 3 + Duration::from_millis(200) || queue > LONGEST_QUEUE * 2 { self.limit = (self.limit * 7 / 10).max(3 << 10); }
    }
}

struct Sent {
    number: u64, bytes: usize, rows: usize, at: Instant, asked: bool,
    /// The log position the other device has once it has handled this message.
    reaches: Option<i64>,
    items: Vec<Item>, contexts: Vec<String>,
    /// Nobody's reason to wait.
    aside: bool,
    /// Changes in a page of old history.
    old: u32,
}

/// Pages that have arrived and are not saved or confirmed yet.
#[derive(Default)]
struct Held { pages: Vec<Kept>, rows: usize, bytes: usize, asked: bool, since: Option<Instant>, last: Option<Instant> }

impl Held {
    /// When to save at the latest. `None` while nothing is held. A page that asks for an answer
    /// is the last of its group. Older versions ask with every page, and a line confirms what is
    /// saved, so only pages that are here already join those.
    fn due(&self) -> Option<Instant> {
        let (since, last) = (self.since?, self.last?);
        Some(if self.asked || self.pages.last().is_some_and(|page| page.place.done()) { last } else { (last + NEXT_PAGE).min(since + LONGEST_HOLD) })
    }
}

/// A page that waits. An unpacked row takes several times the memory of its text, so the rows
/// are text again until their turn comes. `texts` has one for each change that could be written.
struct Kept { place: Backfill, ops: Vec<Change>, texts: Vec<Option<String>> }

impl Kept {
    fn new(page: Page) -> Self {
        let Page { place, mut ops } = page;
        let texts = ops.iter_mut().map(|change| {
            let text = change.op.payload.as_ref().filter(|payload| reads_back(payload)).and_then(|payload| serde_json::to_string(payload).ok())?;
            change.op.payload = None;
            Some(text)
        }).collect();
        Self { place, ops, texts }
    }

    fn bytes(&self) -> usize {
        self.texts.iter().flatten().map(String::len).sum::<usize>()
            + self.ops.iter().map(change_bytes).sum::<usize>()
    }

    fn open(self) -> Result<Vec<Change>> {
        self.ops.into_iter().zip(self.texts).map(|(mut change, text)| {
            if let Some(text) = text { change.op.payload = Some(serde_json::from_str(&text)?); }
            Ok(change)
        }).collect()
    }
}

fn change_bytes(change: &Change) -> usize { text_bytes(&change.op) + change.patch.as_ref().map_or(0, |(_, patch)| patch.bytes()) }

fn text_bytes(op: &SyncOp) -> usize { op.payload.as_ref().map_or(0, |payload| payload.to_string().len()) }

/// Fractions may come back from text with another last digit, and everything else comes back
/// exactly. No synced table has fractions today.
fn reads_back(value: &Value) -> bool {
    match value {
        Value::Number(number) => !number.is_f64(),
        Value::Array(values) => values.iter().all(reads_back),
        Value::Object(fields) => fields.values().all(reads_back),
        _ => true,
    }
}

/// Lets SQLite keep less of the database in memory during one save. Many rows would fill its
/// cache, and hardly any of those pages are read again. Lasts no longer than the lock on the
/// database, because other sessions use the same connection.
struct SmallCache<'a> { conn: &'a rusqlite::Connection, usual: i64 }

impl<'a> SmallCache<'a> {
    fn new(conn: &'a rusqlite::Connection) -> Result<Self> {
        let usual = conn.query_row("PRAGMA cache_size", [], |row| row.get(0))?;
        conn.pragma_update(None, "cache_size", -500)?;
        Ok(Self { conn, usual })
    }
}

impl Drop for SmallCache<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.conn.pragma_update(None, "cache_size", self.usual) { log::warn!("sync: could not restore the cache size: {error:#}"); }
    }
}

/// What went over a link since both devices last had everything.
struct Tally { since: Instant, sent: u64, sent_rows: usize, received: u64, received_rows: usize }

impl Tally {
    fn new() -> Self { Self { since: Instant::now(), sent: 0, sent_rows: 0, received: 0, received_rows: 0 } }

    /// Called before anything is counted, so that idle time stays out.
    fn start(&mut self) { if self.sent_rows + self.received_rows == 0 { *self = Self::new(); } }

    /// Numbers only. Nothing here says what was synced or with whom.
    fn report(&self, outcome: &str) -> Option<String> {
        if self.sent_rows + self.received_rows == 0 { return None; }
        Some(format!("sync: {outcome} after {} ms, sent {} records in {} bytes, received {} records in {} bytes",
            self.since.elapsed().as_millis(), self.sent_rows, self.sent, self.received_rows, self.received))
    }

    fn log(&self, outcome: &str) { if let Some(report) = self.report(outcome) { log::info!("{report}"); } }
}

/// Someone who waits for both devices to have everything.
struct Ask {
    /// The message that has to be confirmed. `u64::MAX` until it is known.
    number: u64,
    /// What this device had at that moment.
    had: Had,
    /// Which question to the other device covers this, and whether it was answered.
    question: Option<u64>, here: bool,
    /// Since that question, a row came that has to be sent again whole.
    incomplete: bool,
    done: oneshot::Sender<()>,
}

/// The part of the log that somebody waits for. `looked` once this device has looked for changes
/// since. Rows that changed `again` before they were sent come after that part. Once history has
/// ended, the `rest` comes as new changes.
struct Had { up_to: i64, looked: bool, again: Vec<(String, String)>, rest: bool }

#[derive(Clone, Copy)]
struct Line { trouble: bool, window: usize, round_trip: Option<Duration> }

struct Session<'a> {
    db: &'a DbHandle,
    host: &'a dyn SyncHost,
    peer: String,
    out: Wire,
    inn: Wire,
    out_steps: Steps,
    in_steps: Steps,

    /// How things stand on the line. `None` over a connection.
    line: Option<Line>,
    setup: Setup,
    /// The message with the lesson, once it is written.
    taught: Option<u64>,

    /// Tells versions sent on this connection from those sent on earlier ones.
    connection: i64,
    wants: bool,
    wanted: Vec<(String, String)>,

    greeted: bool,
    their: Option<Hello>,
    /// The position in this device's log that everything sent so far reaches.
    live: i64,
    /// The position the other device was last told, once `backfill` is through as well.
    told: i64,
    /// Set when the next batch does not simply continue the previous one.
    live_from: Option<i64>,
    /// Where changes sent along with the greeting started.
    early: Option<i64>,
    backfill: Option<Backfill>,
    catch_up: CatchUp,
    /// Whether what `backfill` has left is counted, and whether the other device said the same of its own.
    counted: bool,
    counted_at: Instant,
    was_told: bool,
    greeted_at: Option<Instant>,
    /// What the pages show, and when that and what is saved last changed.
    shown: Option<(View, Instant)>,
    catch_up_saved: Instant,
    /// The first page tells the other device where changes continue. Until it is sent, the
    /// other device would drop them.
    unopened: bool,
    cache: Option<i64>,
    cache_from: Option<i64>,
    look: bool,

    sent: u64,
    unanswered: VecDeque<Sent>,
    window: Window,
    round_trip: RoundTrip,
    row_bytes: f64,

    position: Position,
    received: u64,
    confirmed: u64,
    held: Held,
    tally: Tally,
    owes: Option<Instant>,
    answer_now: bool,

    badges: Option<Arc<Badges>>,
    /// Apps this device asked about, oldest first.
    asked: VecDeque<String>,
    /// Questions of the other device.
    questions: VecDeque<String>,
    looking_up: Option<oneshot::Receiver<Vec<u8>>>,
    answer: Option<Vec<u8>>,

    /// Runs before a first exchange, to leave out what both have.
    comparison: Option<Comparison>,
    turn: u8,
    /// Answers and receipts that are ready to go.
    notes: VecDeque<Note>,
    /// Letters may be waiting, and whether some are on their way.
    mail: bool,
    posted: bool,

    /// Something waits until this device may send it.
    paused: Option<Instant>,
    /// Since when nothing may be sent, because too little is confirmed.
    full: Option<Instant>,

    asks: Vec<Ask>,
    /// Questions to the other device and answers from it. Both arrive in order.
    asked_all: u64,
    answered_all: u64,
    their_asks: VecDeque<Had>,
    /// Somebody stopped waiting, and the other device has not answered since.
    gave_up: bool,
    heard: Instant,
    settled: bool,
    kept_house: Instant,
}

/// Runs a link until either side ends it. `changed` moves whenever local data may have
/// changed. `dialed` is true on the device that opened the connection.
#[allow(clippy::too_many_arguments)]
pub async fn run<S>(
    db: &DbHandle, host: &dyn SyncHost, stream: S, peer: &str, dialed: bool,
    changed: watch::Receiver<u64>, mut control: Control, event: impl FnMut(Event),
) -> Result<()>
where S: AsyncRead + AsyncWrite + Unpin {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (arrived, mut frames) = mpsc::channel::<Arrival>(4);
    let (queue, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
    let reading = async move {
        loop {
            let frame = read_frame(&mut reader).await?;
            if arrived.send(Arrival::Message(frame)).await.is_err() { return Ok::<(), anyhow::Error>(()); }
        }
    };
    let writing = async move {
        while let Some(frame) = outgoing.recv().await {
            let mut length = frame.len();
            let mut message = Vec::with_capacity(length + 4);
            while length > 0x7f { message.push(length as u8 | 0x80); length >>= 7; }
            message.push(length as u8);
            message.extend_from_slice(&frame);
            // Whoever stops reading must not let messages pile up here.
            for part in message.chunks(16 << 10) { tokio::time::timeout(STUCK, writer.write_all(part)).await.map_err(|_| ended())??; }
            tokio::time::timeout(STUCK, writer.flush()).await.map_err(|_| ended())??;
        }
        let _ = writer.shutdown().await;
        Ok::<(), anyhow::Error>(())
    };
    let setup = std::mem::take(&mut control.setup);
    let round_trip = std::mem::replace(&mut control.round_trip, Box::new(|| None));
    let working = async move {
        let session = Session::new(db, host, peer, dialed.then_some(EARLY), None, round_trip, setup)?;
        let arrivals = futures_util::stream::poll_fn(move |context| frames.poll_recv(context));
        work(session, arrivals, |departure| if let Departure::Message(frame) = departure { let _ = queue.send(frame); }, changed, control, event).await
    };
    // The writer ends once the worker has dropped its queue, which lets a goodbye go out.
    tokio::pin!(reading, writing, working);
    let result = tokio::select! {
        result = &mut working => result.map(|_| ()),
        // What arrived before the connection broke still counts.
        result = &mut reading => { if (&mut working).await? { Ok(()) } else { return result.and(Err(ended())); } }
        result = &mut writing => return result.and(Err(ended())),
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), writing).await;
    result
}

/// Runs a session over a line until either side ends it. `first` is the message that came
/// with the other device's call, or `None` if this device calls. The first message this
/// session writes then goes out with the call or the answer.
#[allow(clippy::too_many_arguments)]
pub async fn converse(
    db: &DbHandle, host: &dyn SyncHost, peer: &str, first: Option<Vec<u8>>,
    arrivals: mpsc::UnboundedReceiver<Arrival>, depart: impl Fn(Departure),
    changed: watch::Receiver<u64>, mut control: Control, mut event: impl FnMut(Event),
) -> Result<()> {
    let line = Some(Line { trouble: false, window: 12 << 10, round_trip: None });
    // A call has no fresh keys yet. It only greets, and everything personal waits for the answer.
    let mut session = Session::new(db, host, peer, None, line, Box::new(|| None), std::mem::take(&mut control.setup))?;
    if let Some(first) = first { let first = session.read(first)?; if !session.handle(first, &mut event)? { return Ok(()); } }
    let mut arrivals = arrivals;
    work(session, futures_util::stream::poll_fn(move |context| arrivals.poll_recv(context)), depart, changed, control, event).await.map(|_| ())
}

/// Returns `true` after a goodbye from either side, and `false` when nothing more arrives.
async fn work(
    mut session: Session<'_>, mut arrivals: impl Stream<Item = Arrival> + Unpin, depart: impl Fn(Departure),
    mut changed: watch::Receiver<u64>, mut control: Control, mut event: impl FnMut(Event),
) -> Result<bool> {
    let mut used = Some(Instant::now());
    // The other device sent too much, and what it sends next waits until then.
    let mut slowed: Option<Instant> = None;
    loop {
        // Packing takes a while and never waits for anything. Whoever passes messages on usually
        // shares this thread and needs a turn after each one. Otherwise they leave only when all
        // are packed. A device that receives works faster and in less memory without this.
        if session.backfill.is_some() { tokio::task::yield_now().await; }
        let stopping = *control.stop.borrow();
        if !stopping {
            while let Some(frame) = session.next_frame()? {
                used = Some(Instant::now());
                depart(Departure::Message(frame));
                tokio::task::yield_now().await;
            }
        }
        if used.is_some_and(|at| at.elapsed() >= REST_AFTER) {
            session.out.rest();
            session.inn.rest();
            used = None;
        }
        session.answer_asks();
        session.report(&mut event)?;
        let held = session.held.due();
        let owed = session.owes.filter(|_| !session.is_full()).map(|at| at + LAZY_ACK);
        // A little late, so that `report` agrees that it is time. Past that it must not wake anyone.
        let gives_up = session.gives_up_at().map(|at| at + Duration::from_millis(50)).filter(|at| *at > Instant::now());
        let chores = session.kept_house + if !session.asks.is_empty() { CHORES } else { HOUSEKEEPING };
        let deadline = [owed, used.map(|at| at + REST_AFTER), session.paused, session.full.map(|at| at + STUCK), gives_up].into_iter().flatten().fold(chores, Instant::min);
        tokio::select! {
            biased;
            _ = control.stop.wait_for(|stop| *stop) => {
                // Held pages are dropped and come again. The pair may be linked anew already, and
                // an old position must not replace the new one.
                depart(Departure::Message(session.write(Frame { bye: true, ..Frame::default() })?));
                return Ok(true);
            }
            arrival = arrivals.next(), if slowed.is_none() => match arrival {
                None => { session.save_held(&mut event)?; return Ok(false); }
                Some(Arrival::Message(message)) => {
                    used = Some(Instant::now());
                    session.hear();
                    let frame = session.read(message)?;
                    slowed = session.setup.quota.spend(frame.kind());
                    let (saved, goes_on) = session.take(frame, &mut event)?;
                    for _ in 0..saved { depart(Departure::Saved); }
                    if !goes_on { return Ok(true); }
                }
                Some(Arrival::Confirmed { messages, window, round_trip }) => {
                    if let Some(line) = &mut session.line { (line.window, line.round_trip) = (window, round_trip); }
                    if messages > 0 { session.hear(); session.answered(messages as u64)?; }
                }
                Some(Arrival::Trouble(trouble)) => if let Some(line) = &mut session.line { line.trouble = trouble; },
            },
            () = async { match slowed { Some(until) => tokio::time::sleep_until(until).await, None => std::future::pending().await } } => slowed = None,
            result = changed.changed() => {
                result?;
                session.look = true;
                session.mail = true;
                if session.their.is_none() || session.line.is_some_and(|line| line.trouble) { depart(Departure::Nudge); }
            }
            answer = async { match &mut session.looking_up { Some(found) => found.await, None => std::future::pending().await } } => {
                session.looking_up = None;
                session.answer = Some(answer.unwrap_or_default());
            }
            ask = control.asks.recv() => if let Some(ask) = ask {
                session.look = true;
                if session.asks.is_empty() { session.heard = Instant::now(); }
                let had = session.has_now()?;
                session.asks.push(Ask { number: u64::MAX, had, question: None, here: false, incomplete: false, done: ask });
            },
            () = tokio::time::sleep_until(held.unwrap_or(deadline)), if held.is_some() => for _ in 0..session.save_held(&mut event)? { depart(Departure::Saved); },
            () = tokio::time::sleep_until(deadline) => if deadline == chores || Some(deadline) == owed { session.wake()?; },
        }
    }
}

async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> Result<Vec<u8>> {
    let mut length = 0usize;
    for shift in (0..).step_by(7) {
        ensure!(shift < 32, "the other device sent an unreadable message");
        let byte = reader.read_u8().await?;
        length |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 { break; }
    }
    ensure!(length <= MAX_FRAME, "the other device sent a message that is too large");
    let mut frame = Vec::new();
    // Grows with what arrives, not with what was announced.
    ensure!(reader.take(length as u64).read_to_end(&mut frame).await? == length, "the connection ended inside a message");
    Ok(frame)
}

fn ended() -> anyhow::Error { Failure::new(Reason::Interrupted, "the connection ended").into() }

/// Tells a device that is not paired so, before closing the connection.
pub async fn refuse(stream: &mut (impl AsyncWrite + Unpin)) -> std::io::Result<()> {
    stream.write_all(&[0]).await?;
    stream.shutdown().await
}

fn lock(db: &DbHandle) -> Result<std::sync::MutexGuard<'_, rusqlite::Connection>> {
    db.lock().map_err(|_| anyhow!("database lock was poisoned"))
}

impl<'a> Session<'a> {
    /// Sends up to `early` waiting changes along with the greeting, if this device goes first.
    fn new(db: &'a DbHandle, host: &'a dyn SyncHost, peer: &str, early: Option<usize>, line: Option<Line>, round_trip: RoundTrip, setup: Setup) -> Result<Self> {
        let own = host.device_uuid();
        let (position, early, catch_up) = {
            let conn = lock(db)?;
            let tx = conn.unchecked_transaction()?;
            // Unpairing may have come after the certificate was checked.
            ensure!(sync_store::get_peer(&tx, peer)?.is_some(), "not paired with this device");
            engine::note_capabilities(&tx, peer)?;
            let (acked, snapshot) = sync_store::peer_send_position(&tx, peer)?;
            // Most reconnects carry a change or two. Send them with the greeting.
            let early = match early {
                Some(most) if !snapshot && acked > 0 => ledger::waiting_for(&tx, peer, acked, most + 1)? <= most,
                _ => false,
            };
            let position = ledger::position(&tx, peer)?;
            let catch_up = catch_up::load(&tx, peer)?;
            tx.commit()?;
            (position, early.then_some(acked), catch_up)
        };
        let (out, inn) = Wire::pair(&own, peer);
        Ok(Self {
            db, host, peer: peer.to_string(),
            out, inn,
            out_steps: Steps::default(), in_steps: Steps::default(),
            line, setup, taught: None,
            connection: i64::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..8].try_into().expect("eight bytes")), wants: true, wanted: Vec::new(),
            greeted: false, their: None,
            live: early.unwrap_or(0), told: early.unwrap_or(0), live_from: early, early, backfill: None, catch_up, counted: false, counted_at: Instant::now(), was_told: false, greeted_at: None, shown: None, catch_up_saved: Instant::now(), unopened: false, cache: None, cache_from: None,
            look: early.is_some(),
            sent: 0, unanswered: VecDeque::new(), window: Window { limit: 12 << 10, fastest: None }, round_trip, row_bytes: 60.0,
            position, received: 0, confirmed: 0, held: Held::default(), tally: Tally::new(), owes: None, answer_now: false,
            badges: host.badges(), asked: VecDeque::new(), questions: VecDeque::new(), looking_up: None, answer: None,
            comparison: None, turn: 0, notes: VecDeque::new(), mail: false, posted: false, paused: None, full: None,
            asks: Vec::new(), asked_all: 0, answered_all: 0, their_asks: VecDeque::new(), gave_up: false, heard: Instant::now(), settled: false, kept_house: Instant::now(),
        })
    }

    /// The database, as long as the two devices are paired. Unpairing holds the same lock, so
    /// after it nothing more is read or saved for that device.
    fn conn(&self) -> Result<std::sync::MutexGuard<'a, rusqlite::Connection>> {
        let conn = lock(self.db)?;
        ensure!(sync_store::get_peer(&conn, &self.peer)?.is_some(), "not paired with this device");
        Ok(conn)
    }

    fn hello(&self) -> Result<Hello> {
        let conn = self.conn()?;
        let cache = if crate::data::db::cleanup_cache_enabled_conn(&conn)? { Some(ledger::cache_position(&conn, &self.peer)?) } else { None };
        let card = self.setup.card.map(|key| anyhow::Ok(Card { key, now_ms: sync_store::calls_until(&conn, &self.peer)? })).transpose()?;
        Ok(Hello { card, data: self.host.data_versions(), position: self.position, cache, head: ledger::log_head(&conn)?, items: ledger::item_digests(&conn, &self.peer)? })
    }

    /// Bytes that an expected answer has not covered yet, and bytes nobody asked about.
    fn in_flight(&self) -> (usize, usize) {
        let asked = self.unanswered.iter().rposition(|sent| sent.asked).map_or(0, |last| last + 1);
        let bytes = |range: std::collections::vec_deque::Iter<Sent>| range.map(|sent| sent.bytes).sum();
        (bytes(self.unanswered.range(..asked)), bytes(self.unanswered.range(asked..)))
    }

    /// The other device has far more to confirm than this one ever sends ahead.
    fn is_full(&self) -> bool { self.unanswered.len() >= MOST_UNANSWERED }

    /// The next message worth sending now, or none.
    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let mut frame = Frame::default();
        self.paused = None;
        // Receipts add up into the next one, so nothing is missing later.
        if !self.is_full() { self.full = None; }
        else if self.full.get_or_insert_with(Instant::now).elapsed() < STUCK { return Ok(None); }
        else { return Err(ended()); }
        if !self.greeted {
            frame.hello = Some(self.hello()?);
            self.greeted = true;
        }
        let (in_flight, unasked) = self.in_flight();
        let room = self.line.map_or(in_flight < self.window.limit, |line| !line.trouble && in_flight + unasked < line.window);
        if room && frame.hello.is_none() {
            if let Some(frame) = self.ask_or_answer()? { return self.write(frame).map(Some); }
            if let Some(note) = self.next_note()? { return self.write(Frame { note: Some(note), ..Frame::default() }).map(Some); }
        }
        if (self.line.is_none() || self.their.is_some()) && std::mem::take(&mut self.wants) { frame.wants = ledger::wanted(&*self.conn()?, &self.peer)?; }
        self.look |= !self.wanted.is_empty();
        if self.look && room && (self.their.is_some() || self.early.is_some()) {
            // What waits here leaves together with everything that changes until then.
            match self.setup.quota.left(Kind::OwnChanges) {
                Ok(_) => {
                    self.add_changes(&mut frame)?;
                    if frame.live.is_some() || !frame.items.is_empty() { self.setup.quota.spend(Kind::OwnChanges); }
                }
                Err(at) => self.pause(at),
            }
        }
        if self.their.is_some() && room {
            // New changes go first, but must not hold up history that somebody waits for.
            let alone = frame.live.is_none() || !self.asks.is_empty() || !self.their_asks.is_empty();
            if self.backfill.is_none() { self.add_cache(&mut frame)?; } else if alone && self.comparison.is_none() {
                match self.size_note()? {
                    Some(note) if !frame.has_content() => return self.write(Frame { note: Some(note), ..Frame::default() }).map(Some),
                    // It has to leave before the first page does.
                    Some(note) => self.notes.push_front(note),
                    None => self.add_page(&mut frame)?,
                }
            }
        }
        if room && !frame.has_content() {
            if let Some(frame) = self.ask_or_answer()? { return self.write(frame).map(Some); }
        }
        frame.want_ack = self.line.is_none() && (frame.page.as_ref().is_some_and(|page| self.ends_group(page, unasked))
            || frame.live.is_some() && self.look
            || (frame.live.is_some() || frame.cache.is_some()) && (unasked > 8 << 10 || frame.records() > BURST));
        if !frame.has_content() { self.add_app_talk(&mut frame); }
        let ack_due = self.answer_now || self.owes.is_some_and(|at| at.elapsed() >= LAZY_ACK);
        if !frame.has_content() && !ack_due { return Ok(None); }
        self.write(frame).map(Some)
    }

    /// Something waits until `at`.
    fn pause(&mut self, at: Instant) { self.paused = Some(self.paused.map_or(at, |other| other.min(at))); }

    /// Answers first, then letters, and then what this device wants to know.
    fn next_note(&mut self) -> Result<Option<Note>> {
        if let Some(note) = self.notes.pop_front() { return Ok(Some(note)); }
        if self.their.is_none_or(|their| their.data.0 < introductions::SINCE) { return Ok(None); }
        if self.mail && !self.posted {
            match self.setup.quota.left(Kind::OwnLetter) {
                Ok(_) => {
                    self.mail = false;
                    let mail = Mail::collect(&*self.conn()?, &self.peer, sync_store::now_ms())?;
                    if !mail.is_empty() {
                        self.setup.quota.spend(Kind::OwnLetter);
                        self.posted = true;
                        let letters = mail.pack(|device| self.host.places(device))?;
                        return Ok(Some([&[LETTERS], &letters[..]].concat()));
                    }
                }
                Err(at) => self.pause(at),
            }
        }
        if self.comparison.as_ref().is_some_and(Comparison::is_done) { self.comparison = None; }
        Ok(self.comparison.as_mut().filter(|comparison| !comparison.is_waiting()).map(|comparison| {
            let question = [&[QUESTION], &comparison.question()[..]].concat();
            self.turn = comparison.turn();
            question
        }))
    }

    /// The answer to the other device's question, or a question from this one. A question is an
    /// empty message, and an ask is answered once everything sent up to it is confirmed.
    fn ask_or_answer(&mut self) -> Result<Option<Frame>> {
        if self.their_asks.front().is_some_and(|had| self.has_sent(had)) {
            self.their_asks.pop_front();
            return Ok(Some(Frame { live: Some(Batch { from: None, to: self.out_steps.live, ops: Vec::new() }), ..Frame::default() }));
        }
        // Whoever asked first waits for the least.
        let Some(next) = self.asks.iter().position(|ask| ask.number == u64::MAX) else { return Ok(None) };
        if !self.has_sent(&self.asks[next].had) { return Ok(None); }
        self.asked_all += 1;
        let ask = &mut self.asks[next];
        ask.number = self.sent + 1;
        if std::mem::take(&mut ask.incomplete) || ask.question.is_none() { ask.question = Some(self.asked_all); }
        Ok(Some(Frame { want_ack: self.line.is_none(), ..Frame::default() }))
    }

    fn has_now(&self) -> Result<Had> { Ok(Had { up_to: ledger::log_head(&*self.conn()?)?, looked: false, again: Vec::new(), rest: false }) }

    /// Later changes do not count, except to rows that were not sent before they changed again.
    fn has_sent(&self, had: &Had) -> bool {
        had.looked && had.again.is_empty() && self.their.is_some() && self.backfill.is_none() && !self.wants && self.wanted.is_empty() && self.live >= had.up_to
    }

    /// Both devices have to know how.
    fn can_say_all_sent(&self) -> bool { self.their.is_some_and(|their| their.data.0.min(self.host.data_versions().0) >= SAYS_ALL_SENT) }

    /// Counts what is left to send, once, and says so to devices that may know what it means. The
    /// last few pages cost no more than the number itself, so they just leave.
    fn size_note(&mut self) -> Result<Option<Note>> {
        let Some(backfill) = self.backfill.filter(|_| !self.counted) else { return Ok(None) };
        let left = {
            let conn = self.conn()?;
            let left = backfill.left(&conn, &self.peer)?;
            self.catch_up.expect(Way::Send, left, sync_store::now_ms());
            catch_up::save(&conn, &self.peer, &self.catch_up)?;
            left
        };
        (self.counted, self.counted_at) = (true, Instant::now());
        Ok(self.their.filter(|their| their.data.0 >= introductions::SINCE && left >= catch_up::WORTH_SAYING).map(|_| [&[SIZE], &catch_up::pack(left)[..]].concat()))
    }

    /// What two devices both have for a third one leaves only once, so less may be left than was
    /// counted. The other device hears of it when that makes a difference. `records` are in the
    /// message that is about to go.
    fn count_again(&mut self, records: usize) -> Result<()> {
        let Some(backfill) = self.backfill.filter(|_| self.catch_up.view().is_some() && self.counted_at.elapsed() >= COUNT_AGAIN) else { return Ok(()) };
        self.counted_at = Instant::now();
        let left = {
            let conn = self.conn()?;
            // With one paired device, there is nobody else to bring anything.
            let others: bool = conn.query_row("SELECT COUNT(*) > 1 FROM sync_peers", [], |r| r.get(0))?;
            if !others { return Ok(()); }
            backfill.left(&conn, &self.peer)?
        };
        let on_the_way = self.unanswered.iter().map(|sent| sent.old).sum::<u32>() + records as u32;
        let before = self.catch_up.left(Way::Send);
        if left + on_the_way >= before - before / 20 { return Ok(()); }
        self.catch_up.expect(Way::Send, left + on_the_way, sync_store::now_ms());
        if self.their.is_some_and(|their| their.data.0 >= introductions::SINCE) { self.notes.push_back([&[SIZE], &catch_up::pack(left)[..]].concat()); }
        Ok(())
    }

    /// Old changes were saved. `ended` if they were the last.
    fn note_page(&mut self, conn: &rusqlite::Connection, records: usize, ended: bool) -> Result<()> {
        let records = u32::try_from(records).unwrap_or(u32::MAX);
        if self.was_told { self.catch_up.passed(Way::Get, records); } else { self.catch_up.arrived_uncounted(records, sync_store::now_ms()); }
        if ended { self.catch_up.through(Way::Get); }
        catch_up::save(conn, &self.peer, &self.catch_up)
    }

    fn hear_note(&mut self, note: &[u8], event: &mut impl FnMut(Event)) -> Result<()> {
        let Some((&kind, note)) = note.split_first() else { return Ok(()) };
        let reply = match kind {
            QUESTION => Some([&[ANSWER], &compare::answer(&*self.conn()?, note)?[..]].concat()),
            ANSWER => {
                let shared = self.comparison.as_mut().map(|comparison| comparison.hear(note.to_vec())).transpose()?.unwrap_or_default();
                // A dictation may be waiting for the database.
                for shared in shared.chunks(HOLD_ROWS) {
                    let conn = self.conn()?;
                    let tx = conn.unchecked_transaction()?;
                    compare::note_shared(&tx, ledger::tag(&self.peer), shared)?;
                    tx.commit()?;
                }
                None
            }
            LETTERS => {
                let (receipt, news) = {
                    let conn = self.conn()?;
                    let tx = conn.unchecked_transaction()?;
                    let read = introductions::receive(&tx, &self.host.device_uuid(), &self.peer, note, sync_store::now_ms())?;
                    tx.commit()?;
                    read
                };
                event(Event::Letters(news));
                Some([&[RECEIPT], &receipt[..]].concat())
            }
            RECEIPT => {
                introductions::delivered(&*self.conn()?, &self.peer, note)?;
                (self.posted, self.mail) = (false, true);
                None
            }
            SIZE => {
                if let Some(left) = catch_up::unpack(note) {
                    self.was_told = true;
                    self.catch_up.expect(Way::Get, left, sync_store::now_ms());
                    catch_up::save(&*self.conn()?, &self.peer, &self.catch_up)?;
                }
                None
            }
            _ => None,
        };
        self.notes.extend(reply);
        Ok(())
    }

    /// Questions and answers about apps go out one message at a time, and only when both
    /// devices have everything else.
    fn add_app_talk(&mut self, frame: &mut Frame) {
        let idle = !self.look && self.backfill.is_none() && self.position.backfill.is_none()
            && self.line.map_or(self.in_flight().0 == 0, |line| !line.trouble && self.unanswered.is_empty());
        let Some(badges) = self.badges.clone().filter(|_| idle && self.their.is_some_and(|their| their.data.0 >= ANSWERS_ABOUT_APPS)) else { return };
        let answers: Vec<_> = self.answer.take().into_iter().collect();
        if answers.is_empty() && self.looking_up.is_none() {
            // Looking up an icon is work. A question that comes too early is answered later.
            if !self.questions.is_empty() {
                match self.setup.quota.left(Kind::App) {
                    Ok(_) => { self.setup.quota.spend(Kind::App); self.looking_up = self.questions.pop_front().map(|question| badges.answer(question)); }
                    Err(at) => self.pause(at),
                }
            }
        }
        let most = if self.line.is_some() { MOST_QUESTIONS } else { 1 };
        let most = match self.setup.quota.left(Kind::OwnApp) {
            Ok(left) => most.min(left + self.asked.len()),
            Err(at) => { self.pause(at); 0 }
        };
        let mut questions = Vec::new();
        for (id, question) in badges.questions(&self.peer, self.connection, most.saturating_sub(self.asked.len())) {
            questions.push(question);
            self.setup.quota.spend(Kind::OwnApp);
            self.asked.push_back(id);
        }
        if !questions.is_empty() || !answers.is_empty() { frame.apps = Some(AppTalk { questions, answers }); }
    }

    /// Everything that changed since the last look: shared values first, then rows.
    fn add_changes(&mut self, frame: &mut Frame) -> Result<()> {
        let settings = self.host.settings_payload()?;
        let limit = self.rows();
        let conn = self.conn()?;
        let version = match self.their { Some(their) => Some(their.data.0), None => introductions::version_of(&conn, &self.peer)? };
        let mut items = engine::shared_items(&conn, settings, version)?;
        items.extend(engine::news_items(self.host, version));
        let items = ledger::new_items(&conn, &self.peer, items)?;
        frame.items = items.into_iter().filter(|item| !self.unanswered.iter().any(|sent| sent.items.contains(item))).collect();
        for had in self.their_asks.iter_mut().chain(self.asks.iter_mut().map(|ask| &mut ask.had)) { had.looked = true; }
        // More history would move the end of what somebody waits for, again and again.
        let rest = self.their_asks.iter().chain(self.asks.iter().map(|ask| &ask.had)).any(|had| had.rest && (self.live < had.up_to || !had.again.is_empty()));
        if self.their.is_some() && self.backfill.is_none() && !rest && self.fell_behind(&conn)? { self.start_backfill(ledger::log_head(&conn)?); }
        if self.unopened { return Ok(()); }
        let (mut ops, to) = ledger::changes(&conn, &self.peer, self.live, limit)?;
        if self.their.is_some() && !self.wanted.is_empty() {
            let rows = std::mem::take(&mut self.wanted);
            ops.retain(|op| !rows.iter().any(|(table, row)| *table == op.table && *row == op.row_uuid));
            ops.extend(ledger::whole_rows(&conn, &self.peer, &rows)?);
        }
        let ops = self.shaped(&conn, ops)?;
        self.look = to < ledger::log_head(&conn)?;
        // With nothing for this device in between, the next batch still continues the last one.
        if !ops.is_empty() { frame.live = Some(Batch { from: self.live_from.take(), to, ops }); self.told = to; }
        for had in self.their_asks.iter_mut().chain(self.asks.iter_mut().map(|ask| &mut ask.had)) {
            had.again = ledger::changed_again(&conn, &self.peer, self.live, had.up_to, to, &had.again)?;
        }
        self.live = to;
        Ok(())
    }

    /// After a long dead spot, the newest dictation should not wait for all the others.
    fn fell_behind(&self, conn: &rusqlite::Connection) -> Result<bool> {
        Ok(ledger::waiting_for(conn, &self.peer, self.live, BURST + 1)? > BURST)
    }

    fn start_backfill(&mut self, head: i64) {
        self.backfill = Some(Backfill::new(self.live, head));
        self.live = head;
        self.live_from = Some(head);
        self.unopened = true;
        self.counted = false;
    }

    /// Rows for one message: a quarter of the window, so that messages keep flowing, but
    /// enough to fill a packet.
    fn rows(&self) -> usize { (self.line.map_or(self.window.limit / 4, |line| (line.window / 4).max(super::line::PACKET)) as f64 / self.row_bytes).clamp(8.0, MAX_ROWS as f64) as usize }

    /// The other device saves the pages up to one that asks for an answer together. The first page
    /// brings the newest dictations, so nothing holds it up.
    fn ends_group(&self, page: &Page, unasked: usize) -> bool {
        let rows: usize = self.unanswered.iter().rev().take_while(|sent| !sent.asked).map(|sent| sent.rows).sum();
        self.window.fastest.is_none() || page.place.done() || unasked >= self.window.limit / 4 || rows + page.ops.len() + MAX_ROWS > HOLD_ROWS
    }

    fn add_page(&mut self, frame: &mut Frame) -> Result<()> {
        let limit = self.rows();
        let Some(mut place) = self.backfill else { return Ok(()) };
        let ops = {
            let conn = self.conn()?;
            let (start, mut limit) = (place, limit);
            // Long dictations: fewer of them, so that both devices can hold and save the page.
            let ops = loop {
                let ops = place.next(&conn, &self.peer, limit)?;
                if limit == 1 || ops.iter().map(text_bytes).sum::<usize>() <= HOLD_BYTES { break ops; }
                (place, limit) = (start, limit / 2);
            };
            if place.done() {
                // History leaves out rows that changed again meanwhile. Their new versions are among the new changes.
                let head = ledger::log_head(&conn)?;
                for had in self.their_asks.iter_mut().chain(self.asks.iter_mut().map(|ask| &mut ask.had)) { (had.up_to, had.rest, self.look) = (head, true, true); }
            }
            self.shaped(&conn, ops)?
        };
        self.backfill = (!place.done()).then_some(place);
        self.told = self.told.max(place.high);
        self.unopened = false;
        self.count_again(ops.len())?;
        frame.page = Some(Page { place, ops });
        Ok(())
    }

    fn add_cache(&mut self, frame: &mut Frame) -> Result<()> {
        let Some(from) = self.cache else { return Ok(()) };
        let round_trip = match &self.line { Some(line) => line.round_trip, None => (self.round_trip)() };
        if self.look || !round_trip.is_some_and(|took| took < FAST) { return Ok(()); }
        // Turning the cache off waits for this gate, so nothing leaves after that.
        let Ok(_gate) = engine::cleanup_cache_send_gate().try_read() else { return Ok(()) };
        let conn = self.conn()?;
        if from >= ledger::log_head(&conn)? { return Ok(()); }
        let (ops, to) = ledger::cache_changes(&conn, &self.peer, from, MAX_ROWS)?;
        self.cache = Some(to);
        if !ops.is_empty() { frame.cache = Some(Batch { from: self.cache_from.take(), to, ops: self.shaped(&conn, ops)? }); }
        Ok(())
    }

    /// Finds an earlier version for each row that has one, and notes the new version.
    fn shaped(&self, conn: &rusqlite::Connection, ops: Vec<SyncOp>) -> Result<Vec<Change>> {
        let mut changes = Vec::with_capacity(ops.len());
        for op in ops {
            let base = ledger::base(conn, &self.peer, &op, self.connection)?;
            ledger::note_shape(conn, &self.peer, &op, Some(self.connection))?;
            changes.push(Change { op, base, patch: None });
        }
        Ok(changes)
    }

    /// Completes received changes with the versions they build on.
    fn whole(&mut self, conn: &rusqlite::Connection, changes: Vec<Change>) -> Result<Vec<SyncOp>> {
        let mut ops = Vec::with_capacity(changes.len());
        for Change { mut op, patch, .. } in changes {
            if let Some((hash, patch)) = patch {
                let base = ledger::shape(conn, &self.peer, &op.table, &op.row_uuid, hash)?;
                op.payload = base.as_ref().and_then(Value::as_object).and_then(|base| patch.apply(base));
                if op.payload.is_none() {
                    ledger::want(conn, &self.peer, &op.table, &op.row_uuid)?;
                    self.wants = true;
                    for ask in &mut self.asks { ask.incomplete = true; }
                    continue;
                }
            }
            ledger::note_shape(conn, &self.peer, &op, None)?;
            ops.push(op);
        }
        Ok(ops)
    }

    /// The lesson that goes with the first dictations of a session. Between sessions the
    /// compressor forgets how this person speaks, and learning it again takes a while.
    fn lesson(&mut self, frame: &Frame) -> Result<Option<(Lesson, Vec<SyncOp>)>> {
        let batches = frame.live.iter().chain(&frame.cache).map(|batch| &batch.ops).chain(frame.page.iter().map(|page| &page.ops));
        if self.taught.is_some() || !batches.flatten().any(|change| change.op.table == "transcriptions" && change.op.payload.is_some()) { return Ok(None); }
        self.taught = Some(self.sent + 1);
        if !self.setup.teach.load(Ordering::Relaxed) { return Ok(None); }
        let conn = self.conn()?;
        let Some(end) = ledger::lesson_end(&conn, &self.peer)?.and_then(|end| wire::parse_time(&end)) else { return Ok(None) };
        let Some((ops, check)) = ledger::lesson(&conn, &wire::format_time(end).unwrap_or_default())? else { return Ok(None) };
        self.setup.teach.store(false, Ordering::Relaxed);
        Ok(Some((Lesson { end, check }, ops)))
    }

    fn write(&mut self, mut frame: Frame) -> Result<Vec<u8>> {
        // A line confirms every packet. A stream counts messages, and does not count these.
        if frame.is_aside() && self.line.is_none() {
            self.out.start_writing();
            code_lesson(&mut self.out, None)?;
            code(&mut self.out, &mut self.out_steps, Some(&frame))?;
            return Ok(self.out.finish());
        }
        self.tally.start();
        let lesson = self.lesson(&frame)?;
        frame.want_ack |= lesson.is_some() && self.line.is_none();
        // How many more messages arrived since this was last said.
        frame.acked = if self.line.is_some() { 0 } else { self.received - self.confirmed };
        self.confirmed = self.received;
        self.owes = None;
        self.answer_now = false;
        self.out.start_writing();
        code_lesson(&mut self.out, lesson.as_ref().map(|(lesson, _)| lesson))?;
        if let Some((_, ops)) = &lesson { self.out.practice(ops); }
        code(&mut self.out, &mut self.out_steps, Some(&frame))?;
        let message = self.out.finish();

        let ops = || frame.live.iter().chain(&frame.cache).map(|batch| &batch.ops).chain(frame.page.iter().map(|page| &page.ops)).flatten();
        let rows = ops().count();
        #[cfg(test)] if std::env::var_os("TRACE").is_some() {
            eprintln!("message {} bytes: acked {}, want {}, hello {}, items {:?}, live {:?}, page {:?}, cache {:?}, round trip {:?}", message.len(), frame.acked, frame.want_ack, frame.hello.is_some(),
                frame.items.iter().map(|item| &item.key).collect::<Vec<_>>(), frame.live.as_ref().map(|batch| batch.ops.len()), frame.page.as_ref().map(|page| page.ops.len()), frame.cache.as_ref().map(|batch| batch.ops.len()), (self.round_trip)());
        }
        self.tally.sent += message.len() as u64;
        self.tally.sent_rows += frame.records();
        if rows > 4 { self.row_bytes = self.row_bytes * 0.5 + message.len() as f64 / rows as f64 * 0.5; }
        self.sent += 1;
        self.unanswered.push_back(Sent {
            number: self.sent, bytes: message.len(), rows, at: Instant::now(), asked: frame.want_ack,
            reaches: (self.backfill.is_none() && (self.their.is_some() || self.early.is_some())).then_some(self.told),
            aside: frame.is_aside(),
            old: frame.page.as_ref().map_or(0, |page| page.ops.len() as u32),
            contexts: ops().map(|change| &change.op).filter(|op| op.table == "contexts" && !op.is_delete()).map(|op| op.row_uuid.clone()).collect(),
            items: frame.items,
        });
        Ok(message)
    }

    fn hear_about_apps(&mut self, apps: AppTalk) -> Result<()> {
        ensure!(self.questions.len() + apps.questions.len() <= MOST_QUESTIONS, "the other device asks too much");
        self.questions.extend(apps.questions);
        let Some(badges) = &self.badges else { return Ok(()) };
        for answer in apps.answers {
            if let Some(id) = self.asked.pop_front() { badges.learn(&self.peer, &id, answer); }
        }
        Ok(())
    }

    fn read(&mut self, bytes: Vec<u8>) -> Result<Frame> {
        self.tally.start();
        self.tally.received += bytes.len() as u64;
        ensure!(self.line.is_some() || !bytes.is_empty(), Failure::new(Reason::NotRecognized, "not paired with this device"));
        self.inn.start_reading(bytes);
        if let Some(lesson) = code_lesson(&mut self.inn, None)? {
            let same = ledger::lesson(&*self.conn()?, &wire::format_time(lesson.end).ok_or(Damaged)?)?.filter(|(_, check)| *check == lesson.check);
            self.inn.practice(&same.ok_or(OtherHistory)?.0);
        }
        let frame = code(&mut self.inn, &mut self.in_steps, None)?;
        self.tally.received_rows += frame.records();
        Ok(frame)
    }

    /// Handles a message, or keeps it if it is only a page of old history. Everything is saved
    /// in the order in which it was sent. Returns how many messages were saved, and false when
    /// the other device said goodbye.
    fn take(&mut self, mut frame: Frame, event: &mut impl FnMut(Event)) -> Result<(usize, bool)> {
        // A page that is too big to keep, from an older version, is saved the way it came.
        let small = frame.page.as_ref().is_some_and(|page| page.ops.iter().map(change_bytes).sum::<usize>() <= HOLD_BYTES);
        let page = if small && frame.is_page() { frame.page.take().map(Kept::new) } else { None };
        let (rows, bytes) = page.as_ref().map_or((0, 0), |page| (page.ops.len(), page.bytes()));
        let more = page.is_none() || self.held.rows + rows > HOLD_ROWS || self.held.bytes + bytes > HOLD_BYTES;
        let saved = if more { self.save_held(event)? } else { 0 };
        let Some(page) = page else { return Ok((saved + 1, self.handle(frame, event)?)) };
        let now = Instant::now();
        self.held.since.get_or_insert(now);
        self.held.last = Some(now);
        self.held.rows += rows;
        self.held.bytes += bytes;
        self.held.asked |= frame.want_ack || self.line.is_some();
        self.held.pages.push(page);
        Ok((saved, true))
    }

    /// Saves the pages kept by [`Self::take`] and returns how many there were.
    fn save_held(&mut self, event: &mut impl FnMut(Event)) -> Result<usize> {
        let held = std::mem::take(&mut self.held);
        let count = held.pages.len();
        if count == 0 { return Ok(0); }
        let summary = {
            let conn = self.conn()?;
            let _small = SmallCache::new(&conn)?;
            let tx = conn.unchecked_transaction()?;
            let mut position = self.position;
            let mut summary = ApplySummary::default();
            for page in held.pages {
                let place = page.place;
                let ops = self.whole(&tx, page.open()?)?;
                summary.merge(ledger::apply(&tx, self.host, &self.peer, ops)?);
                position.live = position.live.max(place.high);
                position.backfill = (!place.done()).then_some(place);
            }
            ledger::save_position(&tx, &self.peer, &position)?;
            self.note_page(&tx, held.rows, position.backfill.is_none())?;
            tx.commit()?;
            self.position = position;
            summary
        };
        self.received += count as u64;
        self.answer_now |= held.asked && self.line.is_none();
        if self.line.is_none() { self.owes.get_or_insert_with(Instant::now); }
        if summary.applied > 0 || summary.stats { event(Event::Applied(&summary)); }
        Ok(count)
    }

    /// Returns false when the other device said goodbye.
    fn handle(&mut self, frame: Frame, event: &mut impl FnMut(Event)) -> Result<bool> {
        if let Some(apps) = frame.apps {
            if self.line.is_some() { self.received += 1; }
            self.hear_about_apps(apps)?;
            return Ok(true);
        }
        if let Some(note) = frame.note {
            if self.line.is_some() { self.received += 1; }
            self.hear_note(&note, event)?;
            return Ok(true);
        }
        self.received += 1;
        if frame.bye { return Ok(false); }
        if frame.acked > 0 { self.answered(frame.acked)?; }
        if let Some(hello) = frame.hello { self.greet(hello, event)?; }
        if frame.says_all_sent() { self.hear_all_sent(); return Ok(true); }
        let empty = !frame.has_content();
        // The other device could not read all of it, so what was confirmed is not enough.
        if !frame.wants.is_empty() { for ask in &mut self.asks { ask.number = u64::MAX; } }
        self.wanted.extend(frame.wants);
        if let Some(badges) = &self.badges {
            // Old history can wait until somebody looks at it.
            for change in frame.live.iter().flat_map(|batch| &batch.ops).filter(|change| change.op.table == "transcriptions") {
                if let Some(app) = change.op.payload.as_ref().and_then(|payload| payload.get("app_name")).and_then(Value::as_str) { badges.note(app); }
            }
        }
        if frame.items.is_empty() && frame.live.is_none() && frame.page.is_none() && frame.cache.is_none() && frame.hello.is_none() {
            self.answer_now |= frame.want_ack;
            if empty && (frame.want_ack || self.line.is_some()) && self.can_say_all_sent() {
                self.their_asks.push_back(self.has_now()?);
                self.look = true;
            }
            return Ok(true);
        }
        let mut summary = ApplySummary::default();
        {
            let conn = self.conn()?;
            let tx = conn.unchecked_transaction()?;
            let mut position = self.position;
            if !frame.items.is_empty() {
                summary.merge(engine::apply_shared_items(&tx, self.host, &self.peer, &frame.items)?);
                ledger::note_got(&tx, &self.peer, &frame.items)?;
            }
            if let Some(batch) = frame.live {
                // A greeting can cross with changes that start further on than this device
                // is. The other device sees the greeting and sends them again.
                if batch.from.is_none_or(|from| from <= position.live) {
                    let ops = self.whole(&tx, batch.ops)?;
                    summary.merge(ledger::apply(&tx, self.host, &self.peer, ops)?);
                    position.live = position.live.max(batch.to);
                }
            }
            if let Some(page) = frame.page {
                self.note_page(&tx, page.ops.len(), page.place.done())?;
                let ops = self.whole(&tx, page.ops)?;
                summary.merge(ledger::apply(&tx, self.host, &self.peer, ops)?);
                position.live = position.live.max(page.place.high);
                position.backfill = (!page.place.done()).then_some(page.place);
            }
            if let Some(batch) = frame.cache {
                let ops = self.whole(&tx, batch.ops)?;
                summary.merge(ledger::apply(&tx, self.host, &self.peer, ops)?);
                ledger::save_cache_position(&tx, &self.peer, batch.to)?;
            }
            if position != self.position { ledger::save_position(&tx, &self.peer, &position)?; }
            tx.commit()?;
            self.position = position;
        }
        self.answer_now |= frame.want_ack;
        if self.line.is_none() { self.owes.get_or_insert_with(Instant::now); }
        if summary.applied > 0 || summary.stats { event(Event::Applied(&summary)); }
        Ok(true)
    }

    fn greet(&mut self, hello: Hello, event: &mut impl FnMut(Event)) -> Result<()> {
        let version = self.host.app_version();
        let (writes, oldest) = self.host.data_versions();
        compat::check(Build::new(&version, writes, oldest), Build::new(&version, hello.data.0, hello.data.1))?;
        let conn = self.conn()?;
        let tx = conn.unchecked_transaction()?;
        if let Some(card) = hello.card { sync_store::save_line_key(&tx, &self.peer, &card.key, card.now_ms)?; }
        introductions::note_version(&tx, &self.peer, hello.data.0)?;
        let (acked, _) = sync_store::peer_send_position(&tx, &self.peer)?;
        if hello.head < self.position.live || hello.position.live < acked {
            log::info!("sync: {} lost some data, comparing everything again", self.peer);
            ledger::start_over(&tx, &self.peer, hello.position.live)?;
            // Greet again, now asking for everything.
            self.position = ledger::position(&tx, &self.peer)?;
            self.greeted = false;
        }
        let (sent, got) = ledger::item_digests(&tx, &self.peer)?;
        if (sent, got) != (hello.items.1, hello.items.0) { ledger::forget_items(&tx, &self.peer)?; }

        ledger::settle_shapes(&tx, &self.peer, &hello.position, self.connection)?;
        let from = hello.position.live.min(ledger::log_head(&tx)?);
        if !self.early.take().is_some_and(|early| early <= from && from <= self.live) {
            self.live = from;
            self.told = from;
            self.live_from = Some(from);
            for sent in &mut self.unanswered { sent.reaches = None; }
            ledger::unsend_shapes(&tx, &self.peer, self.connection)?;
        }
        self.backfill = hello.position.backfill;
        (self.counted, self.was_told, self.greeted_at) = (false, false, Some(Instant::now()));
        self.unopened = false;
        self.comparison = None;
        self.mail = true;
        if self.backfill.is_none() && (from == 0 || self.fell_behind(&tx)?) {
            if from == 0 { engine::log_unlogged_rows(&tx)?; }
            let head = ledger::log_head(&tx)?;
            // Both may have got the same from a third device, or from each other long ago.
            if from == 0 && hello.data.0 >= introductions::SINCE && head.min(hello.head) >= compare::WORTH_IT { self.comparison = Some(Comparison::new(&tx, self.turn)?); }
            self.start_backfill(head);
        }
        if self.backfill.is_none() && self.catch_up.left(Way::Send) > 0 {
            // The last messages were saved over there, and the connection ended before it said so.
            self.catch_up.through(Way::Send);
            catch_up::save(&tx, &self.peer, &self.catch_up)?;
        }
        self.cache = hello.cache;
        self.cache_from = hello.cache;
        self.look = true;
        // What was sent or promised before may have to come again.
        for ask in &mut self.asks { (ask.number, ask.question, ask.here) = (u64::MAX, None, false); }
        for had in self.their_asks.iter_mut().chain(self.asks.iter_mut().map(|ask| &mut ask.had)) { had.looked = false; }
        tx.commit()?;
        drop(conn);
        let first = self.their.replace(hello).is_none();
        if first { event(Event::Ready); }
        Ok(())
    }

    fn answered(&mut self, count: u64) -> Result<()> {
        let up_to = self.unanswered.front().map_or(0, |sent| sent.number - 1) + count;
        let (mut reached, mut items, mut contexts) = (None, Vec::new(), Vec::new());
        let (mut bytes, mut old) = (0, 0);
        while let Some(sent) = self.unanswered.pop_front_if(|sent| sent.number <= up_to) {
            bytes += sent.bytes;
            if sent.asked { self.window.answered(std::mem::take(&mut bytes), sent.at.elapsed(), (self.round_trip)()); }
            items.extend(sent.items);
            contexts.extend(sent.contexts);
            old += sent.old;
            reached = sent.reaches.or(reached);
        }
        if self.catch_up.left(Way::Send) > 0 && self.counted {
            self.catch_up.passed(Way::Send, old);
            if self.backfill.is_none() && !self.unanswered.iter().any(|sent| sent.old > 0) { self.catch_up.through(Way::Send); }
        }
        {
            let conn = self.conn()?;
            let tx = conn.unchecked_transaction()?;
            if old > 0 && self.catch_up_saved.elapsed() >= SAVE_EVERY {
                catch_up::save(&tx, &self.peer, &self.catch_up)?;
                self.catch_up_saved = Instant::now();
            }
            ledger::note_sent(&tx, &self.peer, &items)?;
            ledger::note_everywhere(&tx, &self.peer, &contexts)?;
            if let Some(reached) = reached { sync_store::set_peer_send_position(&tx, &self.peer, reached, false)?; }
            tx.commit()?;
        }
        if self.taught.is_some_and(|taught| taught <= up_to) { self.setup.teach.store(true, Ordering::Relaxed); }
        self.wake()
    }

    /// The other device has sent everything that it had when it was asked.
    fn hear_all_sent(&mut self) {
        self.answered_all += 1;
        self.gave_up &= self.answered_all < self.asked_all;
        for ask in self.asks.iter_mut().filter(|ask| ask.question.is_some_and(|question| question <= self.answered_all)) {
            if ask.incomplete { ask.number = u64::MAX; } else { ask.here = true; }
        }
    }

    fn hear(&mut self) {
        self.heard = Instant::now();
        self.gave_up &= self.can_say_all_sent() && self.answered_all < self.asked_all;
    }

    /// Lets those go who wait for both devices to have everything.
    fn answer_asks(&mut self) {
        // Nobody waits any more after giving up on a device that does not answer.
        let before = self.asks.len();
        self.asks.retain(|ask| !ask.done.is_closed());
        self.gave_up |= self.asks.len() < before;
        let answered = self.confirmed_up_to();
        // An older version does not say when it has sent everything.
        let here = !self.can_say_all_sent() && self.position.backfill.is_none();
        let (ready, waiting) = std::mem::take(&mut self.asks).into_iter().partition(|ask| ask.number <= answered && (ask.here || here));
        self.asks = waiting;
        for ask in ready { let _: std::result::Result<(), ()> = ask.done.send(()); }
    }

    /// The last of this device's messages that the other one has saved.
    fn confirmed_up_to(&self) -> u64 { self.unanswered.front().map_or(self.sent, |sent| sent.number - 1) }

    /// Someone waits until everything is here, and only the other device has something to send.
    fn waits_for_history(&self) -> bool { !self.asks.is_empty() && (self.position.backfill.is_some() || self.can_say_all_sent()) }

    /// Small jobs that are not worth doing for every message.
    fn wake(&mut self) -> Result<()> {
        if self.kept_house.elapsed() < CHORES { return Ok(()); }
        // Also when there is nothing to do yet, or the caller would not wait any more.
        self.kept_house = Instant::now();
        let waits = self.gave_up || !self.asks.is_empty() || !self.their_asks.is_empty();
        // The system can keep a connection open for an app that is frozen. Whoever waits hears that it failed.
        if self.heard.elapsed() >= STUCK && !self.asks.is_empty() { self.asks.clear(); self.gave_up = true; }
        // A device that only listens does not notice that the signal is gone, so it asks again.
        let confirmed = self.confirmed_up_to();
        if self.waits_for_history() { for ask in self.asks.iter_mut().filter(|ask| ask.number <= confirmed && !ask.here) { ask.number = u64::MAX; } }
        // While somebody waits, nobody knows yet whether the other device is still there.
        if self.backfill.is_some() || self.their.is_none() || waits { return Ok(()); }
        let conn = self.conn()?;
        sync_store::mark_peer_synced(&conn, &self.peer, 0)?;
        sync_store::compact_log(&conn)?;
        Ok(())
    }

    fn report(&mut self, event: &mut impl FnMut(Event)) -> Result<()> {
        // Whoever hears this may close the connection for a line, and the other device would have
        // to get everything again that it has not saved. A connection confirms small changes
        // only later, so those do not count.
        let waits = |sent: &Sent| if self.line.is_some() { !sent.aside } else { sent.asked };
        let settled = self.their.is_some() && !self.look && self.backfill.is_none() && self.position.backfill.is_none() && self.held.pages.is_empty() && self.asks.is_empty() && self.their_asks.is_empty() && !self.gave_up && !self.unanswered.iter().any(waits);
        self.report_catch_up(settled, event)?;
        if settled != self.settled && self.their.is_some() {
            self.settled = settled;
            event(if settled { Event::Settled } else { Event::Busy });
        }
        if settled { self.tally.log("complete"); self.tally = Tally::new(); }
        Ok(())
    }

    /// When a device that said it has more to send counts as having nothing after all.
    fn gives_up_at(&self) -> Option<Instant> {
        self.greeted_at.map(|at| at + START_WITHIN).filter(|_| self.catch_up.left(Way::Get) > 0 && self.position.backfill.is_none())
    }

    fn report_catch_up(&mut self, settled: bool, event: &mut impl FnMut(Event)) -> Result<()> {
        if !self.catch_up.is_on() { return Ok(()); }
        let started = self.catch_up.started;
        if settled && self.catch_up.left(Way::Send) == 0 && self.gives_up_at().is_none_or(|at| at <= Instant::now()) {
            let seen = self.catch_up.finish();
            catch_up::save(&*self.conn()?, &self.peer, &self.catch_up)?;
            self.shown = None;
            if seen { event(Event::CatchUp { started, view: View { percent: Some(100), records: 0, done: true } }); }
            return Ok(());
        }
        let Some(view) = self.catch_up.view() else { return Ok(()) };
        let news = self.shown.is_none_or(|(shown, at)| at.elapsed() >= SHOW_EVERY && (shown.percent != view.percent || view.percent.is_none() && shown.records != view.records));
        if news {
            self.shown = Some((view, Instant::now()));
            event(Event::CatchUp { started, view });
        }
        Ok(())
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.tally.log("stopped");
        if let Some(badges) = &self.badges { badges.hang_up(self.connection); }
    }
}

#[cfg(test)]
#[path = "hold_tests.rs"]
mod hold_tests;

#[cfg(test)]
#[path = "sync_now_tests.rs"]
mod sync_now_tests;

#[cfg(test)]
mod format {
    use sha2::{Digest, Sha256};

    use super::*;

    /// One made-up row for every synced table, with a likely value in every field.
    fn rows() -> Vec<SyncOp> {
        let rows = compat::SYNCED.iter().enumerate().map(|(index, (table, fields))| {
            let uuid = format!("{index:08x}-1111-4111-8111-1234567890ab");
            let payload = fields.iter().enumerate().map(|(at, field)| (field.to_string(), match *field {
                name if name.ends_with("uuid") => serde_json::json!(uuid),
                name if name.ends_with("_at") => serde_json::json!("2026-12-28 20:15:09"),
                name if name.ends_with("_day") => serde_json::json!("2026-12-28"),
                name if ["text", "term", "expansion", "instructions", "model", "used", "name"].iter().any(|part| name.ends_with(part)) => serde_json::json!("Can we move the meeting to Thursday?"),
                _ => serde_json::json!(at * 37),
            })).collect::<serde_json::Map<_, _>>();
            SyncOp { table: table.to_string(), row_uuid: uuid.clone(), op: "upsert".into(), ts_ms: 1_766_966_000_123 + index as i64, origin: uuid, origin_seq: 40 + index as i64, payload: (!payload.is_empty()).then(|| payload.into()) }
        });
        rows.collect()
    }

    /// Two builds that agree on the name of the format have to agree on every byte.
    #[test]
    fn keeps_its_name_only_while_the_bytes_stay_the_same() {
        let mut wire = Wire::new("11111111-1111-4111-8111-111111111111", "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee");
        let mut steps = Steps::default();
        let ops: Vec<Change> = rows().into_iter().map(|op| {
            let base = op.payload.clone().filter(|_| op.table == "contexts").map(|mut old| { old["name"] = serde_json::json!("Work"); (77, old) });
            Change { op, base, patch: None }
        }).collect();
        let place = Backfill { low: 3, high: 900, rank: 2, seq: 40 };
        let hello = Hello { data: (1, 1), position: Position { live: 77, backfill: Some(place), order: 1 }, cache: Some(5), head: 901, items: (7, 0), card: Some(Card { key: [9; 32], now_ms: 1_766_966_000_123 }) };
        let item = Item { key: "setting:default_tone".into(), ts_ms: 1_766_966_000_123, origin: String::new(), value: serde_json::json!("formal") };
        let frames = [
            Frame { hello: Some(hello), ..Frame::default() },
            Frame { acked: 2, items: vec![item], page: Some(Page { place, ops: ops.clone() }), ..Frame::default() },
            Frame { live: Some(Batch { from: Some(900), to: 903, ops: ops.clone() }), wants: vec![("contexts".into(), "11111111-1111-4111-8111-111111111111".into())], cache: Some(Batch { from: None, to: 9, ops: Vec::new() }), want_ack: true, ..Frame::default() },
            Frame { bye: true, ..Frame::default() },
        ];
        let mut hash = Sha256::new();
        for (index, frame) in frames.iter().enumerate() {
            wire.start_writing();
            let lesson = (index == 2).then_some(Lesson { end: 1_766_966_000, check: 5 });
            code_lesson(&mut wire, lesson.as_ref()).unwrap();
            if lesson.is_some() { wire.practice(&rows()); }
            code(&mut wire, &mut steps, Some(frame)).unwrap();
            hash.update(wire.finish());
        }
        let found = format!("{:x}", hash.finalize());
        assert_eq!((super::super::transport::LINK, &found[..16]), (b"s2".as_slice(), "3c8e29a48a79e585"), "the format changed: raise `transport::LINK` and update this hash");
    }
    /// A question about an app and its answer must not make any later message bigger.
    #[test]
    fn dictations_stay_as_small_after_an_exchange_about_an_app() {
        let sizes = |exchange: bool| {
            let mut wire = Wire::new("11111111-1111-4111-8111-111111111111", "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee");
            let mut steps = Steps::default();
            let mut send = |frame: Frame| { wire.start_writing(); code_lesson(&mut wire, None).unwrap(); code(&mut wire, &mut steps, Some(&frame)).unwrap(); wire.finish().len() };
            (0..12i64).map(|index| {
                if exchange && index == 3 {
                    send(Frame { apps: Some(AppTalk { questions: vec!["com.example.clips".into(); 24], answers: Vec::new() }), ..Frame::default() });
                    send(Frame { apps: Some(AppTalk { questions: Vec::new(), answers: vec![(0..1170u32).map(|at| ((at * at) >> 3) as u8).collect()] }), ..Frame::default() });
                }
                let op = SyncOp { table: "transcriptions".into(), row_uuid: format!("{index:08x}-1111-4111-8111-1234567890ab"), op: "upsert".into(), ts_ms: 1_766_966_000_123 + index * 60_000, origin: "11111111-1111-4111-8111-111111111111".into(), origin_seq: 40 + index,
                    payload: Some(serde_json::json!({ "raw_text": format!("um, sample note {index} about the garden"), "clean_text": format!("Sample note {index} about the garden."), "app_name": if index % 2 == 0 { "slack" } else { "com.example.clips" }, "words": 7, "duration_ms": 3000 + index, "created_at": format!("2026-12-28 20:{:02}:09", 10 + index) })) };
                send(Frame { live: Some(Batch { from: Some(900 + index), to: 901 + index, ops: vec![Change { op, base: None, patch: None }] }), ..Frame::default() })
            }).collect::<Vec<_>>()
        };
        let (without, with) = (sizes(false), sizes(true));
        eprintln!("without {without:?}, with {with:?}");
        assert_eq!(without, with);
    }
}
