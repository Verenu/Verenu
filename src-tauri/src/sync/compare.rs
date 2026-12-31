//! Finds out which changes two devices both have already, without sending them.
//!
//! Two devices that got the same history from a third one have the same newest version of
//! almost every row. Whoever is about to send everything first asks about ranges of its change
//! log, sorted by time. The other device says for each range whether it has exactly the same,
//! something else, or nothing at all. Ranges that differ are split until single changes are
//! left. Two equal logs take one question of about 20 bytes, whatever their size.
//!
//! The device that answers keeps nothing between two questions. The one that asks holds 24 bytes
//! for each row until it is through.

use std::collections::{HashMap, VecDeque};

use anyhow::Result;
use rusqlite::{params, Connection};
use sha2::{Digest, Sha256};

use super::ledger;
use super::wire::Damaged;

/// With fewer log entries than this on either side, asking is not worth a round trip.
pub const WORTH_IT: i64 = 200;
/// More bytes than this are not read from the link.
pub const MOST_BYTES: usize = 16 << 10;
const FULL: usize = MOST_BYTES - 512;
/// Into how many parts a range is split.
const SPLIT: usize = 16;
/// Ranges up to this size are listed change by change.
const LIST: usize = 16;
/// Then the rest is sent without asking.
const MOST_QUESTIONS: u32 = 60;
/// Bytes of a hash. One wrong match in about ten million comparisons of two full histories.
const HASH: usize = 5;
const MASK: u64 = (1 << (8 * HASH)) - 1;
/// Later than any change.
const END: i64 = 1 << 61;

/// Where a change is in the order: its time, and its hash among those of the same time.
type Place = (i64, u64);

/// Calls `each` with every row's newest entry in the log.
fn walk(conn: &Connection, mut each: impl FnMut(Place, i64)) -> Result<()> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT seq, table_name, row_uuid, op, ts_ms, origin, origin_seq FROM sync_log AS entry
         WHERE table_name NOT IN {} AND NOT EXISTS (SELECT 1 FROM sync_log AS newer
           WHERE newer.table_name = entry.table_name AND newer.row_uuid = entry.row_uuid AND newer.seq > entry.seq)", ledger::CACHE))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let mut hash = Sha256::new();
        for column in [1, 2, 3, 5] { hash.update(row.get_ref(column)?.as_str()?); hash.update([0]); }
        let ts: i64 = row.get(4)?;
        hash.update(ts.to_le_bytes());
        hash.update(row.get::<_, i64>(6)?.to_le_bytes());
        let hash = u64::from_le_bytes(hash.finalize()[..8].try_into().expect("eight bytes")) & MASK;
        each((ts.clamp(0, END - 1), hash), row.get(0)?);
    }
    Ok(())
}

fn put_number(bytes: &mut Vec<u8>, mut number: u64) {
    while number > 0x7f { bytes.push(number as u8 | 0x80); number >>= 7; }
    bytes.push(number as u8);
}

fn put_hash(bytes: &mut Vec<u8>, hash: u64) { bytes.extend(&hash.to_le_bytes()[..HASH]); }

/// Written as the step from `last`. Most places are between two times and need no hash.
fn put_place(bytes: &mut Vec<u8>, last: Place, place: Place) {
    put_number(bytes, ((place.0 - last.0) as u64) << 1 | u64::from(place.1 != 0));
    if place.1 != 0 { put_hash(bytes, place.1); }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8, Damaged> { let (&first, rest) = self.0.split_first().ok_or(Damaged)?; self.0 = rest; Ok(first) }
    fn number(&mut self) -> Result<u64, Damaged> {
        let mut number = 0;
        for shift in (0..63).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 { return Ok(number); }
        }
        Err(Damaged)
    }
    fn hash(&mut self) -> Result<u64, Damaged> { let mut hash = [0; 8]; for byte in &mut hash[..HASH] { *byte = self.byte()?; } Ok(u64::from_le_bytes(hash)) }
    fn place(&mut self, last: Place) -> Result<Place, Damaged> {
        let step = self.number()?;
        let place = (last.0.checked_add((step >> 1) as i64).filter(|ts| *ts <= END).ok_or(Damaged)?, if step & 1 == 1 { self.hash()? } else { 0 });
        if place < last { Err(Damaged) } else { Ok(place) }
    }
}

const DIFFERENT: u8 = 0;
const SAME: u8 = 1;
const NOTHING: u8 = 2;

#[derive(Default)]
struct Bits { bytes: Vec<u8>, count: usize }

impl Bits {
    fn put(&mut self, value: u8, width: usize) {
        for bit in 0..width {
            if self.count.is_multiple_of(8) { self.bytes.push(0); }
            *self.bytes.last_mut().expect("pushed above") |= (value >> bit & 1) << (self.count % 8);
            self.count += 1;
        }
    }
    fn take(&mut self, width: usize) -> Result<u8, Damaged> {
        let mut value = 0;
        for bit in 0..width {
            value |= (self.bytes.get(self.count / 8).ok_or(Damaged)? >> (self.count % 8) & 1) << bit;
            self.count += 1;
        }
        Ok(value)
    }
}

/// What this device has of the ranges and changes in a question.
pub fn answer(conn: &Connection, question: &[u8]) -> Result<Vec<u8>> {
    struct Part { from: Place, to: Place, sum: u64, found: bool, hash: u64, list: Option<(usize, usize)> }
    let mut reader = Reader(question);
    let turn = reader.byte()?;
    let (mut parts, mut listed, mut last) = (Vec::new(), HashMap::new(), (0, 0));
    let mut has = Vec::new();
    while !reader.0.is_empty() {
        let from = reader.place(last)?;
        let to = reader.place(from)?;
        let count = reader.number()? as usize;
        let mut part = Part { from, to, sum: 0, found: false, hash: 0, list: None };
        if count == 0 { part.hash = reader.hash()?; } else {
            if count > question.len() { return Err(Damaged.into()); }
            part.list = Some((has.len(), count));
            for _ in 0..count { listed.insert((parts.len(), reader.hash()?), has.len()); has.push(false); }
        }
        last = to;
        parts.push(part);
    }
    walk(conn, |place, _| {
        let index = parts.partition_point(|part| part.to <= place);
        let Some(part) = parts.get_mut(index).filter(|part| part.from <= place) else { return };
        part.found = true;
        part.sum = part.sum.wrapping_add(place.1) & MASK;
        if part.list.is_some() { if let Some(at) = listed.get(&(index, place.1)) { has[*at] = true; } }
    })?;
    let mut bits = Bits::default();
    for part in parts {
        match part.list {
            Some((start, count)) => for has in &has[start..start + count] { bits.put(u8::from(*has), 1); },
            None => bits.put(if !part.found { NOTHING } else if part.sum == part.hash { SAME } else { DIFFERENT }, 2),
        }
    }
    Ok([&[turn], &bits.bytes[..]].concat())
}

struct Row { place: Place, seq: i64 }

/// The questions of one device, and what it has learned so far.
pub struct Comparison {
    rows: Vec<Row>,
    /// Ranges of `rows` to ask about, in order.
    todo: VecDeque<(usize, usize)>,
    asked: Vec<(usize, usize)>,
    turn: u8,
    questions: u32,
}

impl Comparison {
    /// `turn` tells the answers to this comparison from those to an earlier one.
    pub fn new(conn: &Connection, turn: u8) -> Result<Self> {
        let mut rows = Vec::new();
        walk(conn, |place, seq| rows.push(Row { place, seq }))?;
        rows.sort_unstable_by_key(|row| row.place);
        let todo = if rows.is_empty() { VecDeque::new() } else { [(0, rows.len())].into() };
        Ok(Self { rows, todo, asked: Vec::new(), turn, questions: 0 })
    }

    pub fn turn(&self) -> u8 { self.turn }
    pub fn is_waiting(&self) -> bool { !self.asked.is_empty() }
    pub fn is_done(&self) -> bool { self.asked.is_empty() && (self.todo.is_empty() || self.questions >= MOST_QUESTIONS) }

    /// The border before `index`. Everything before the first row and after the last one counts
    /// as well, so that changes that only the other device has are noticed.
    fn border(&self, index: usize) -> Place {
        if index == 0 { return (0, 0); }
        let Some(row) = self.rows.get(index) else { return (END, 0) };
        if self.rows[index - 1].place.0 == row.place.0 { row.place } else { (row.place.0, 0) }
    }

    pub fn question(&mut self) -> Vec<u8> {
        self.turn = self.turn.wrapping_add(1);
        self.questions += 1;
        let mut bytes = vec![self.turn];
        let mut last = (0, 0);
        while let Some(&(from, to)) = self.todo.front() {
            let list = to - from <= LIST;
            if bytes.len() + 32 + if list { LIST * HASH } else { HASH } > FULL { break; }
            self.todo.pop_front();
            put_place(&mut bytes, last, self.border(from));
            last = self.border(to);
            put_place(&mut bytes, self.border(from), last);
            put_number(&mut bytes, if list { (to - from) as u64 } else { 0 });
            let rows = self.rows[from..to].iter().map(|row| row.place.1);
            if list { for hash in rows { put_hash(&mut bytes, hash); } } else { put_hash(&mut bytes, rows.fold(0, |sum, hash| sum.wrapping_add(hash) & MASK)); }
            self.asked.push((from, to));
        }
        bytes
    }

    /// Returns the log entries that the other device turned out to have.
    pub fn hear(&mut self, answer: Vec<u8>) -> Result<Vec<i64>> {
        if self.asked.is_empty() || answer.first() != Some(&self.turn) { return Ok(Vec::new()); }
        let mut bits = Bits { bytes: answer, count: 8 };
        let (mut known, mut next) = (Vec::new(), Vec::new());
        for (from, to) in std::mem::take(&mut self.asked) {
            let size = to - from;
            if size <= LIST {
                for row in &self.rows[from..to] { if bits.take(1)? == 1 { known.push(row.seq); } }
                continue;
            }
            match bits.take(2)? {
                SAME => known.extend(self.rows[from..to].iter().map(|row| row.seq)),
                NOTHING => {}
                _ => {
                    let step = size.div_ceil(SPLIT).max(LIST);
                    next.extend((from..to).step_by(step).map(|start| (start, (start + step).min(to))));
                }
            }
        }
        for part in next.into_iter().rev() { self.todo.push_front(part); }
        Ok(known)
    }
}

/// Notes that the other device has these entries' versions, so that they are never sent to it.
pub fn note_shared(conn: &Connection, tag: &str, entries: &[i64]) -> Result<()> {
    let mut statement = conn.prepare_cached("UPDATE sync_log SET known_by=COALESCE(known_by,'')||?1 WHERE seq=?2 AND (known_by IS NULL OR instr(known_by, ?1)=0)")?;
    for seq in entries { statement.execute(params![tag, seq])?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(rows: impl IntoIterator<Item = (u32, i64)>) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE sync_log(seq INTEGER PRIMARY KEY, table_name TEXT, row_uuid TEXT, op TEXT, ts_ms INTEGER, origin TEXT, origin_seq INTEGER, known_by TEXT);
            CREATE INDEX rows ON sync_log(table_name, row_uuid, seq);").unwrap();
        for (row, ts) in rows { conn.execute("INSERT INTO sync_log(table_name,row_uuid,op,ts_ms,origin,origin_seq) VALUES ('transcriptions',?1,'upsert',?2,'x',?3)", params![format!("row {row}"), ts, row]).unwrap(); }
        conn
    }

    /// Which rows are taken for known, and the bytes in both directions.
    fn compare(own: &Connection, other: &Connection) -> (Vec<String>, usize, u32) {
        let mut comparison = Comparison::new(own, 3).unwrap();
        let mut bytes = 0;
        let mut known = Vec::new();
        while !comparison.is_done() {
            let question = comparison.question();
            assert!(question.len() <= MOST_BYTES);
            let reply = answer(other, &question).unwrap();
            bytes += question.len() + reply.len();
            known.extend(comparison.hear(reply).unwrap());
        }
        let mut names: Vec<String> = known.iter().map(|seq| own.query_row("SELECT row_uuid FROM sync_log WHERE seq=?1", [seq], |r| r.get(0)).unwrap()).collect();
        names.sort();
        (names, bytes, comparison.questions)
    }

    fn names(rows: impl IntoIterator<Item = u32>) -> Vec<String> { let mut names: Vec<_> = rows.into_iter().map(|row| format!("row {row}")).collect(); names.sort(); names }

    #[test]
    fn equal_logs_take_one_small_question() {
        let rows = || (0..5000).map(|row| (row, 1_766_966_000_000 + i64::from(row) * 7000));
        let (known, bytes, questions) = compare(&log(rows()), &log(rows()));
        assert_eq!((known.len(), questions), (5000, 1));
        assert!(bytes < 25, "{bytes} bytes");
    }

    #[test]
    fn finds_exactly_what_the_other_device_has() {
        let time = |row: u32| 1_766_966_000_000 + i64::from(row) * 7000;
        let all = log((0..5000).map(|row| (row, time(row))));
        // One is missing in the middle, one has another version, and a few new ones are only there.
        let other = log((0..5000).filter(|row| *row != 1234).map(|row| (row, time(row) + i64::from(row == 4000))).chain((5000..5010).map(|row| (row, time(row)))));
        let (known, bytes, _) = compare(&all, &other);
        assert_eq!(known, names((0..5000).filter(|row| ![1234, 4000].contains(row))));
        assert!(bytes < 1500, "{bytes} bytes");
        assert_eq!(compare(&other, &all).0, known);
    }

    #[test]
    fn a_shorter_history_and_strangers_cost_little() {
        let time = |row: u32| 1_766_966_000_000 + i64::from(row) * 7000;
        let (all, newest) = (log((0..5000).map(|row| (row, time(row)))), log((4000..5000).map(|row| (row, time(row)))));
        let (known, bytes, _) = compare(&all, &newest);
        assert_eq!(known, names(4000..5000));
        assert!(bytes < 1000, "{bytes} bytes");
        assert!(compare(&all, &log((9000..9500).map(|row| (row, time(row))))).0.is_empty());
        assert!(compare(&all, &log([])).0.is_empty());
        assert!(compare(&log([]), &all).0.is_empty());
    }

    #[test]
    fn many_changes_at_the_same_moment_can_be_told_apart() {
        let all = log((0..3000).map(|row| (row, 5)));
        let other = log((0..3000).filter(|row| row % 1000 != 1).map(|row| (row, 5)));
        let (known, bytes, _) = compare(&all, &other);
        assert_eq!(known, names((0..3000).filter(|row| row % 1000 != 1)));
        assert!(bytes < 4000, "{bytes} bytes");
    }

    #[test]
    fn nonsense_is_refused_and_a_late_answer_ignored() {
        let conn = log((0..300).map(|row| (row, i64::from(row))));
        for bytes in [&[][..], &[1, 0x80], &[1, 0, 0, 0xff, 0xff, 3], &[1, 0, 2, 0, 1], &[1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0]] { assert!(answer(&conn, bytes).is_err(), "{bytes:?}"); }
        let mut comparison = Comparison::new(&conn, 0).unwrap();
        let old = answer(&conn, &comparison.question()).unwrap();
        let mut again = Comparison::new(&conn, comparison.turn()).unwrap();
        let question = again.question();
        assert!(again.hear(old).unwrap().is_empty() && again.is_waiting());
        assert!(again.hear(vec![again.turn()]).is_err(), "cut short");
        let mut again = Comparison::new(&conn, 1).unwrap();
        again.question();
        assert_eq!(again.hear(answer(&conn, &question).unwrap()).unwrap().len(), 300);
    }
}
