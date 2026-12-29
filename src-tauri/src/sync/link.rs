//! One lasting connection between two paired devices.
//!
//! Both devices send at any time and nobody waits for a turn. A change goes out as soon as
//! it is saved, in one small encrypted packet, and an idle link is silent. Old history
//! fills the gaps, newest first, and stops short of filling the connection so that a new
//! change never queues behind it.
//!
//! TCP keeps everything in order, so a frame needs no answer. The receiver saves how far
//! it got together with the data and says so when the devices next connect. It confirms
//! frames only when it has something to send anyway, when asked, or after a while.

use std::collections::VecDeque;
use std::time::Duration;

use anyhow::{anyhow, ensure, Result};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use super::compat::{self, Build};
use super::engine::{self, ApplySummary, SyncHost};
use super::ledger::{self, Backfill, Item, Position};
use super::protocol::SyncOp;
use super::store as sync_store;
use super::wire::{Damaged, Patch, Wire};
use crate::DbHandle;

const MAX_FRAME: usize = 32 * 1024 * 1024;
/// More changes than this are sent as a backfill, so that a new one does not wait for them.
const BURST: usize = 48;
/// Changes sent along with the greeting, before the other device says what it has.
const EARLY: usize = 20;
/// Rows applied under one database lock. A dictation may be waiting for it.
const MAX_ROWS: usize = 200;
const LAZY_ACK: Duration = Duration::from_secs(300);
const HOUSEKEEPING: Duration = Duration::from_secs(6 * 3600);
/// The cleanup cache only saves a repeated request, so it never uses a slow link.
const FAST: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Hello {
    data: (u32, u32),
    position: Position,
    /// Where the cleanup cache continues, if this device keeps one.
    cache: Option<i64>,
    head: i64,
    items: (u32, u32),
}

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

/// One message. Every part is optional and an absent part costs a fraction of a bit.
#[derive(Debug, Default)]
struct Frame {
    acked: u64,
    want_ack: bool,
    bye: bool,
    hello: Option<Hello>,
    items: Vec<Item>,
    /// Rows (table and identifier) that are needed whole.
    wants: Vec<(String, String)>,
    live: Option<Batch>,
    page: Option<Page>,
    cache: Option<Batch>,
}

/// Numbers in a frame are sent as steps from the previous one.
#[derive(Default)]
struct Steps { live: i64, cache: i64, place: Option<Backfill> }

type Coded<T> = std::result::Result<T, Damaged>;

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
        read.hello = Some(Hello { data, position: Position { live, backfill, order: value.position.order }, cache: (cache > 0).then(|| cache - 1), head, items });
    }
    let items = frame.map_or(&[][..], |frame| &frame.items);
    for index in 0..wire.items("items", items.len())? {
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
}

/// Tells how long an answer takes on this connection, if the system knows.
pub type RoundTrip = Box<dyn Fn() -> Option<Duration> + Send + Sync>;

/// The app's side of a running link.
#[derive(Clone)]
pub struct Handle { stop: watch::Sender<bool>, asks: mpsc::UnboundedSender<oneshot::Sender<()>> }

/// The link's side of its [`Handle`].
pub struct Control { round_trip: RoundTrip, stop: watch::Receiver<bool>, asks: mpsc::UnboundedReceiver<oneshot::Sender<()>> }

pub fn control(round_trip: RoundTrip) -> (Handle, Control) {
    let (stop, stopped) = watch::channel(false);
    let (asks, asked) = mpsc::unbounded_channel();
    (Handle { stop, asks }, Control { round_trip, stop: stopped, asks: asked })
}

impl Handle {
    /// Says goodbye and closes.
    pub fn close(&self) { let _ = self.stop.send(true); }

    /// Waits until both devices have everything. Fails if the link ends first.
    pub async fn flush(&self) -> Result<()> {
        let (done, finished) = oneshot::channel();
        self.asks.send(done).map_err(|_| anyhow!("the connection ended"))?;
        finished.await.map_err(|_| anyhow!("the connection ended"))
    }
}

/// Bytes on their way. Grows while answers come back quickly.
struct Window { limit: usize, fastest: Option<Duration> }

impl Window {
    fn answered(&mut self, bytes: usize, took: Duration) {
        let fastest = self.fastest.map_or(took, |fastest| fastest.min(took));
        self.fastest = Some(fastest);
        if took < fastest * 3 / 2 + Duration::from_millis(50) { self.limit = (self.limit + bytes).min(4 << 20); }
        else if took > fastest * 3 + Duration::from_millis(200) { self.limit = (self.limit * 7 / 10).max(3 << 10); }
    }
}

struct Sent {
    number: u64, bytes: usize, at: Instant, asked: bool,
    /// The log position the other device has once it has handled this message.
    reaches: Option<i64>,
    items: Vec<Item>, contexts: Vec<String>,
}

struct Session<'a> {
    db: &'a DbHandle,
    host: &'a dyn SyncHost,
    peer: String,
    out: Wire,
    inn: Wire,
    out_steps: Steps,
    in_steps: Steps,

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
    owes: Option<Instant>,
    answer_now: bool,

    asks: Vec<(u64, oneshot::Sender<()>)>,
    settled: bool,
    kept_house: Instant,
}

/// Runs a link until either side ends it. `changed` moves whenever local data may have
/// changed. `dialed` is true on the device that opened the connection.
#[allow(clippy::too_many_arguments)]
pub async fn run<S>(
    db: &DbHandle, host: &dyn SyncHost, stream: S, peer: &str, dialed: bool,
    mut changed: watch::Receiver<u64>, mut control: Control, mut event: impl FnMut(Event),
) -> Result<()>
where S: AsyncRead + AsyncWrite + Unpin {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (arrived, mut frames) = mpsc::channel::<Vec<u8>>(4);
    let (queue, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
    let reading = async move {
        loop {
            let frame = read_frame(&mut reader).await?;
            if arrived.send(frame).await.is_err() { return Ok::<(), anyhow::Error>(()); }
        }
    };
    let writing = async move {
        while let Some(frame) = outgoing.recv().await {
            writer.write_all(&frame).await?;
            writer.flush().await?;
        }
        let _ = writer.shutdown().await;
        Ok::<(), anyhow::Error>(())
    };
    // Ends with `true` after a goodbye from either side.
    let working = async move {
        let mut session = Session::new(db, host, peer, dialed, std::mem::replace(&mut control.round_trip, Box::new(|| None)))?;
        loop {
            while let Some(frame) = session.next_frame()? { let _ = queue.send(frame); }
            session.answer_asks();
            session.report(&mut event);
            let owed = session.owes.map(|at| at + LAZY_ACK);
            let deadline = owed.unwrap_or(session.kept_house + HOUSEKEEPING).min(session.kept_house + HOUSEKEEPING);
            tokio::select! {
                biased;
                _ = control.stop.wait_for(|stop| *stop) => {
                    let _ = queue.send(session.write(Frame { bye: true, ..Frame::default() })?);
                    return Ok(true);
                }
                frame = frames.recv() => {
                    let Some(frame) = frame else { return Ok::<bool, anyhow::Error>(false) };
                    if !session.handle(frame, &mut event)? { return Ok(true); }
                }
                result = changed.changed() => { result?; session.look = true; }
                ask = control.asks.recv() => if let Some(ask) = ask { session.look = true; session.asks.push((u64::MAX, ask)); },
                () = tokio::time::sleep_until(deadline) => session.wake()?,
            }
        }
    };
    // The writer ends once the worker has dropped its queue, which lets a goodbye go out.
    tokio::pin!(reading, writing, working);
    let result = tokio::select! {
        result = &mut working => result.map(|_| ()),
        // What arrived before the connection broke still counts.
        result = &mut reading => { if (&mut working).await? { Ok(()) } else { return result.and(Err(anyhow!("the connection ended"))); } }
        result = &mut writing => return result.and(Err(anyhow!("the connection ended"))),
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), writing).await;
    result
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

/// Tells a device that is not paired so, before closing the connection.
pub async fn refuse(stream: &mut (impl AsyncWrite + Unpin)) -> std::io::Result<()> {
    stream.write_all(&[0]).await?;
    stream.shutdown().await
}

fn lock(db: &DbHandle) -> Result<std::sync::MutexGuard<'_, rusqlite::Connection>> {
    db.lock().map_err(|_| anyhow!("database lock was poisoned"))
}

impl<'a> Session<'a> {
    fn new(db: &'a DbHandle, host: &'a dyn SyncHost, peer: &str, dialed: bool, round_trip: RoundTrip) -> Result<Self> {
        let own = host.device_uuid();
        let (position, early) = {
            let conn = lock(db)?;
            let tx = conn.unchecked_transaction()?;
            // Unpairing may have come after the certificate was checked.
            ensure!(sync_store::get_peer(&tx, peer)?.is_some(), "not paired with this device");
            engine::note_capabilities(&tx, peer)?;
            let (acked, snapshot) = sync_store::peer_send_position(&tx, peer)?;
            // Most reconnects carry a change or two. Send them with the greeting.
            let early = dialed && !snapshot && acked > 0 && ledger::waiting_for(&tx, peer, acked, EARLY + 1)? <= EARLY;
            let position = ledger::position(&tx, peer)?;
            tx.commit()?;
            (position, early.then_some(acked))
        };
        let (out, inn) = Wire::pair(&own, peer);
        Ok(Self {
            db, host, peer: peer.to_string(),
            out, inn,
            out_steps: Steps::default(), in_steps: Steps::default(),
            connection: i64::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..8].try_into().expect("eight bytes")), wants: true, wanted: Vec::new(),
            greeted: false, their: None,
            live: early.unwrap_or(0), told: early.unwrap_or(0), live_from: early, early, backfill: None, unopened: false, cache: None, cache_from: None,
            look: early.is_some(),
            sent: 0, unanswered: VecDeque::new(), window: Window { limit: 12 << 10, fastest: None }, round_trip, row_bytes: 60.0,
            position, received: 0, confirmed: 0, owes: None, answer_now: false,
            asks: Vec::new(), settled: false, kept_house: Instant::now(),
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
        Ok(Hello { data: self.host.data_versions(), position: self.position, cache, head: ledger::log_head(&conn)?, items: ledger::item_digests(&conn, &self.peer)? })
    }

    /// Bytes that an expected answer has not covered yet, and bytes nobody asked about.
    fn in_flight(&self) -> (usize, usize) {
        let asked = self.unanswered.iter().rposition(|sent| sent.asked).map_or(0, |last| last + 1);
        let bytes = |range: std::collections::vec_deque::Iter<Sent>| range.map(|sent| sent.bytes).sum();
        (bytes(self.unanswered.range(..asked)), bytes(self.unanswered.range(asked..)))
    }

    /// The next message worth sending now, or none.
    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let mut frame = Frame::default();
        if !self.greeted {
            frame.hello = Some(self.hello()?);
            self.greeted = true;
        }
        let (in_flight, unasked) = self.in_flight();
        let room = in_flight < self.window.limit;
        if std::mem::take(&mut self.wants) { frame.wants = ledger::wanted(&*self.conn()?, &self.peer)?; }
        self.look |= !self.wanted.is_empty();
        if self.look && room && (self.their.is_some() || self.early.is_some()) { self.add_changes(&mut frame)?; }
        if frame.live.is_none() && self.their.is_some() && room {
            if self.backfill.is_some() { self.add_page(&mut frame)?; } else { self.add_cache(&mut frame)?; }
        }
        // An ask is answered once everything sent up to here is confirmed.
        let complete = !self.look && self.backfill.is_none() && self.their.is_some();
        let asking = complete && self.asks.iter().any(|(number, _)| *number == u64::MAX);
        frame.want_ack = asking || frame.page.is_some()
            || frame.live.is_some() && self.look
            || (frame.live.is_some() || frame.cache.is_some()) && unasked > 8 << 10;
        let content = frame.hello.is_some() || !frame.items.is_empty() || !frame.wants.is_empty() || frame.live.is_some() || frame.page.is_some() || frame.cache.is_some() || asking;
        let ack_due = self.answer_now || self.owes.is_some_and(|at| at.elapsed() >= LAZY_ACK);
        if !content && !ack_due { return Ok(None); }
        if asking { for (number, _) in &mut self.asks { if *number == u64::MAX { *number = self.sent + 1; } } }
        self.write(frame).map(Some)
    }

    /// Everything that changed since the last look: shared values first, then rows.
    fn add_changes(&mut self, frame: &mut Frame) -> Result<()> {
        let settings = self.host.settings_payload()?;
        let limit = self.rows();
        let conn = self.conn()?;
        let items = ledger::new_items(&conn, &self.peer, engine::shared_items(&conn, settings)?)?;
        frame.items = items.into_iter().filter(|item| !self.unanswered.iter().any(|sent| sent.items.contains(item))).collect();
        if self.their.is_some() && self.backfill.is_none() && self.fell_behind(&conn)? { self.start_backfill(ledger::log_head(&conn)?); }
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
    }

    /// Rows for one message: a quarter of the window, so that messages keep flowing.
    fn rows(&self) -> usize { ((self.window.limit / 4) as f64 / self.row_bytes).clamp(8.0, MAX_ROWS as f64) as usize }

    fn add_page(&mut self, frame: &mut Frame) -> Result<()> {
        let limit = self.rows();
        let Some(mut place) = self.backfill else { return Ok(()) };
        let ops = { let conn = self.conn()?; let ops = place.next(&conn, &self.peer, limit)?; self.shaped(&conn, ops)? };
        self.backfill = (!place.done()).then_some(place);
        self.told = self.told.max(place.high);
        self.unopened = false;
        frame.page = Some(Page { place, ops });
        Ok(())
    }

    fn add_cache(&mut self, frame: &mut Frame) -> Result<()> {
        let Some(from) = self.cache else { return Ok(()) };
        if self.look || !(self.round_trip)().is_some_and(|took| took < FAST) { return Ok(()); }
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
                    continue;
                }
            }
            ledger::note_shape(conn, &self.peer, &op, None)?;
            ops.push(op);
        }
        Ok(ops)
    }

    fn write(&mut self, mut frame: Frame) -> Result<Vec<u8>> {
        // How many more messages arrived since this was last said.
        frame.acked = self.received - self.confirmed;
        self.confirmed = self.received;
        self.owes = None;
        self.answer_now = false;
        self.out.start_writing();
        code(&mut self.out, &mut self.out_steps, Some(&frame))?;
        let body = self.out.finish();
        let mut message = Vec::with_capacity(body.len() + 4);
        let mut length = body.len();
        while length > 0x7f { message.push(length as u8 | 0x80); length >>= 7; }
        message.push(length as u8);
        message.extend_from_slice(&body);

        let ops = || frame.live.iter().chain(&frame.cache).map(|batch| &batch.ops).chain(frame.page.iter().map(|page| &page.ops)).flatten();
        let rows = ops().count();
        #[cfg(test)] if std::env::var_os("TRACE").is_some() {
            eprintln!("message {} bytes: acked {}, want {}, hello {}, items {:?}, live {:?}, page {:?}, cache {:?}, round trip {:?}", message.len(), frame.acked, frame.want_ack, frame.hello.is_some(),
                frame.items.iter().map(|item| &item.key).collect::<Vec<_>>(), frame.live.as_ref().map(|batch| batch.ops.len()), frame.page.as_ref().map(|page| page.ops.len()), frame.cache.as_ref().map(|batch| batch.ops.len()), (self.round_trip)());
        }
        if rows > 4 { self.row_bytes = self.row_bytes * 0.5 + body.len() as f64 / rows as f64 * 0.5; }
        self.sent += 1;
        self.unanswered.push_back(Sent {
            number: self.sent, bytes: message.len(), at: Instant::now(), asked: frame.want_ack,
            reaches: (self.backfill.is_none() && (self.their.is_some() || self.early.is_some())).then_some(self.told),
            contexts: ops().map(|change| &change.op).filter(|op| op.table == "contexts" && !op.is_delete()).map(|op| op.row_uuid.clone()).collect(),
            items: frame.items,
        });
        Ok(message)
    }

    /// Returns false when the other device said goodbye.
    fn handle(&mut self, bytes: Vec<u8>, event: &mut impl FnMut(Event)) -> Result<bool> {
        ensure!(!bytes.is_empty(), "not paired with this device");
        self.inn.start_reading(bytes);
        let frame = code(&mut self.inn, &mut self.in_steps, None)?;
        self.received += 1;
        if frame.bye { return Ok(false); }
        if frame.acked > 0 { self.answered(frame.acked)?; }
        if let Some(hello) = frame.hello { self.greet(hello, event)?; }
        self.wanted.extend(frame.wants);
        if frame.items.is_empty() && frame.live.is_none() && frame.page.is_none() && frame.cache.is_none() && frame.hello.is_none() {
            self.answer_now |= frame.want_ack;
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
        self.owes.get_or_insert_with(Instant::now);
        if summary.applied > 0 || summary.stats { event(Event::Applied(&summary)); }
        Ok(true)
    }

    fn greet(&mut self, hello: Hello, event: &mut impl FnMut(Event)) -> Result<()> {
        let version = self.host.app_version();
        let (writes, oldest) = self.host.data_versions();
        compat::check(Build::new(&version, writes, oldest), Build::new(&version, hello.data.0, hello.data.1))?;
        let conn = self.conn()?;
        let tx = conn.unchecked_transaction()?;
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
        self.unopened = false;
        if self.backfill.is_none() && (from == 0 || self.fell_behind(&tx)?) {
            if from == 0 { engine::log_unlogged_rows(&tx)?; }
            self.start_backfill(ledger::log_head(&tx)?);
        }
        self.cache = hello.cache;
        self.cache_from = hello.cache;
        self.look = true;
        tx.commit()?;
        drop(conn);
        let first = self.their.replace(hello).is_none();
        if first { event(Event::Ready); }
        Ok(())
    }

    fn answered(&mut self, count: u64) -> Result<()> {
        let up_to = self.unanswered.front().map_or(0, |sent| sent.number - 1) + count;
        let (mut reached, mut items, mut contexts) = (None, Vec::new(), Vec::new());
        while let Some(sent) = self.unanswered.pop_front_if(|sent| sent.number <= up_to) {
            if sent.asked { self.window.answered(sent.bytes, sent.at.elapsed()); }
            items.extend(sent.items);
            contexts.extend(sent.contexts);
            reached = sent.reaches.or(reached);
        }
        {
            let conn = self.conn()?;
            let tx = conn.unchecked_transaction()?;
            ledger::note_sent(&tx, &self.peer, &items)?;
            ledger::note_everywhere(&tx, &self.peer, &contexts)?;
            if let Some(reached) = reached { sync_store::set_peer_send_position(&tx, &self.peer, reached, false)?; }
            tx.commit()?;
        }
        self.wake()
    }

    /// Lets those go who wait for both devices to have everything.
    fn answer_asks(&mut self) {
        if self.position.backfill.is_some() { return; }
        let answered = self.unanswered.front().map_or(self.sent, |sent| sent.number - 1);
        let (ready, waiting) = std::mem::take(&mut self.asks).into_iter().partition(|(number, _)| *number <= answered);
        self.asks = waiting;
        for (_, ask) in ready { let _: std::result::Result<(), ()> = ask.send(()); }
    }

    /// Small jobs that are not worth doing for every message.
    fn wake(&mut self) -> Result<()> {
        if self.kept_house.elapsed() < Duration::from_secs(10) { return Ok(()); }
        // Also when there is nothing to do yet, or the caller would not wait any more.
        self.kept_house = Instant::now();
        if self.backfill.is_some() || self.their.is_none() { return Ok(()); }
        let conn = self.conn()?;
        sync_store::mark_peer_synced(&conn, &self.peer, 0)?;
        sync_store::compact_log(&conn)?;
        Ok(())
    }

    fn report(&mut self, event: &mut impl FnMut(Event)) {
        let settled = self.their.is_some() && !self.look && self.backfill.is_none() && self.position.backfill.is_none();
        if settled != self.settled && self.their.is_some() {
            self.settled = settled;
            event(if settled { Event::Settled } else { Event::Busy });
        }
    }
}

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
        let hello = Hello { data: (1, 1), position: Position { live: 77, backfill: Some(place), order: 1 }, cache: Some(5), head: 901, items: (7, 0) };
        let item = Item { key: "setting:default_tone".into(), ts_ms: 1_766_966_000_123, origin: String::new(), value: serde_json::json!("formal") };
        let frames = [
            Frame { hello: Some(hello), ..Frame::default() },
            Frame { acked: 2, items: vec![item], page: Some(Page { place, ops: ops.clone() }), ..Frame::default() },
            Frame { live: Some(Batch { from: Some(900), to: 903, ops: ops.clone() }), wants: vec![("contexts".into(), "11111111-1111-4111-8111-111111111111".into())], cache: Some(Batch { from: None, to: 9, ops: Vec::new() }), want_ack: true, ..Frame::default() },
            Frame { bye: true, ..Frame::default() },
        ];
        let mut hash = Sha256::new();
        for frame in &frames {
            wire.start_writing();
            code(&mut wire, &mut steps, Some(frame)).unwrap();
            hash.update(wire.finish());
        }
        let found = format!("{:x}", hash.finalize());
        assert_eq!((super::super::transport::LINK, &found[..16]), (b"s1".as_slice(), "06cb3a36c15a5da3"), "the format changed: raise `transport::LINK` and update this hash");
    }
}
