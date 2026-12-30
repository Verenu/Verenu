//! Turns sync changes into as few bytes as possible.
//!
//! One function describes each piece of the format for both directions (see
//! `verenu_sync_codec::Coder`): writing returns what a reader will see, so every change is
//! checked against the original as it is written. A payload the format cannot reproduce
//! exactly is sent as its JSON text instead.
//!
//! What a reader can work out costs nothing: word counts, days, a provider call's sizes.
//! What it has seen before on this connection costs a reference: identifiers, app and model
//! names. Only the rest, mostly dictated words, is really sent.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde_json::{Map, Value};
use verenu_sync_codec::Coder;

use super::compat::SYNCED;
use super::ledger::Item;
use super::protocol::SyncOp;

const PRIME: &str = include_str!("../../sync-codec/src/prime.txt");
const MAX_TEXT: usize = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 200_000;
const MAX_DEPTH: u32 = 8;
/// Identifiers and names remembered per connection. Both sides forget at the same moment.
const MAX_REMEMBERED: usize = 1 << 16;

/// Fields of the objects inside a payload.
const NESTED: &[(&str, &[&str])] = &[
    ("targets", &["executable", "platform", "app_name", "developer"]),
    ("dictionary_entries", &["uuid", "term"]),
    ("metadata_stamp", &["ts_ms", "origin"]),
    ("restore_basis", &["origin", "origin_seq"]),
];

fn place(parent: u32, name: &str) -> u32 {
    name.bytes().fold(parent.wrapping_mul(0x0100_0193) ^ 0x811c_9dc5, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

/// What the current change is about, for predicting its times and identifiers.
#[derive(Clone, Copy)]
struct Now { ts_ms: i64, origin: usize, seq: i64 }

/// The last dictation, which its provider calls repeat.
#[derive(Clone, Default)]
struct Dictation { uuid: String, raw_chars: i64, clean_chars: i64, duration_ms: i64, created_at: String, day: String }

#[derive(Clone, Default)]
struct Memory {
    ids: Vec<String>,
    id_index: HashMap<String, u32>,
    last_id: i64,
    names: HashMap<u32, Vec<String>>,
    origins: Vec<(String, i64)>,
    terms: HashMap<String, String>,
    dictation: Dictation,
    last_table: usize,
    last_ts: i64,
}

impl Memory {
    fn learn_id(&mut self, id: &str) {
        if self.ids.len() >= MAX_REMEMBERED { self.ids.clear(); self.id_index.clear(); self.last_id = 0; }
        if !self.id_index.contains_key(id) {
            self.id_index.insert(id.to_string(), self.ids.len() as u32);
            self.ids.push(id.to_string());
        }
        self.last_id = i64::from(self.id_index[id]);
    }

    fn learn_name(&mut self, place: u32, name: &str) {
        let names = self.names.entry(place).or_default();
        if let Some(index) = names.iter().position(|known| known == name) { names.remove(index); }
        names.insert(0, name.to_string());
        names.truncate(24);
    }

    fn learn_term(&mut self, id: &str, term: &str) {
        if self.terms.len() >= MAX_REMEMBERED { self.terms.clear(); }
        self.terms.insert(id.to_string(), term.to_string());
    }
}

/// One direction of one lane. Changes must be read in the order they were written.
#[derive(Clone)]
pub struct Wire {
    coder: Coder,
    memory: Memory,
    /// What the compressor knew before the first message, packed. Both directions share it.
    start: Arc<Coder>,
}

/// Damaged or foreign bytes. The connection cannot continue after it.
#[derive(Debug)]
pub struct Damaged;

impl std::fmt::Display for Damaged {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { formatter.write_str("the sync data could not be read") }
}

impl std::error::Error for Damaged {}

type Coded<T> = Result<T, Damaged>;

pub fn parse_time(text: &str) -> Option<i64> {
    if text.len() != 19 { return None; }
    let seconds = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok()?.and_utc().timestamp();
    (format_time(seconds)? == text).then_some(seconds)
}

pub fn format_time(seconds: i64) -> Option<String> {
    Some(chrono::DateTime::from_timestamp(seconds, 0)?.format("%Y-%m-%d %H:%M:%S").to_string())
}

fn parse_day(text: &str) -> Option<i64> {
    if text.len() != 10 { return None; }
    let day = i64::from(NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?.num_days_from_ce());
    (format_day(day)? == text).then_some(day)
}

fn format_day(day: i64) -> Option<String> {
    Some(NaiveDate::from_num_days_from_ce_opt(i32::try_from(day).ok()?)?.format("%Y-%m-%d").to_string())
}

/// 128 bits written as a UUID (`true`) or as plain hexadecimal.
fn parse_hex(text: &str) -> Option<(u128, bool)> {
    let bytes = text.as_bytes();
    let dashed = bytes.len() == 36 && [8, 13, 18, 23].iter().all(|at| bytes[*at] == b'-');
    if !dashed && bytes.len() != 32 { return None; }
    let mut value = 0u128;
    for (index, byte) in bytes.iter().enumerate() {
        if dashed && matches!(index, 8 | 13 | 18 | 23) { continue; }
        value = value << 4 | match byte { b'0'..=b'9' => byte - b'0', b'a'..=b'f' => byte - b'a' + 10, _ => return None } as u128;
    }
    Some((value, dashed))
}

fn format_hex(value: u128, dashed: bool) -> String {
    let hex = format!("{value:032x}");
    if dashed { format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]) } else { hex }
}

/// Where and when a row was made, written into its identifier by `db::MADE_ID`: the time,
/// the number of its first entry in the change log, and the start of the device's name.
#[derive(Clone, Copy, PartialEq)]
struct Made { ts_ms: i64, seq: i64, device: u64 }

const MADE_FORM: u128 = 0x8 << 76 | 0b10 << 62;
const MADE_FORM_BITS: u128 = 0xf << 76 | 0b11 << 62;

impl Made {
    fn parse(id: u128) -> Option<Self> {
        if id & MADE_FORM_BITS != MADE_FORM { return None; }
        let seq = (id >> 64 & 0xfff) << 22 | (id >> 48 & 0x3fff) << 8 | (id >> 40 & 0xff);
        Some(Self { ts_ms: (id >> 80) as i64, seq: seq as i64, device: (id & 0xff_ffff_ffff) as u64 })
    }

    fn id(self) -> Option<u128> {
        let ts = u128::try_from(self.ts_ms).ok().filter(|ts| *ts < 1 << 48)?;
        let seq = u128::try_from(self.seq).ok().filter(|seq| *seq < 1 << 34)?;
        Some(ts << 80 | MADE_FORM | (seq >> 22) << 64 | (seq >> 8 & 0x3fff) << 48 | (seq & 0xff) << 40 | u128::from(self.device))
    }

    fn device(uuid: &str) -> Option<u64> { Some((parse_hex(uuid)?.0 >> 88) as u64) }
}

impl Wire {
    /// The two directions of a connection: what this device writes and what it reads. Each
    /// takes some megabytes, so nothing is kept around for the next connection.
    pub fn pair(own: &str, peer: &str) -> (Self, Self) {
        let primed = primed();
        (primed.clone().between(own, peer), primed.between(peer, own))
    }

    #[cfg(test)] pub fn new(writer: &str, reader: &str) -> Self { primed().between(writer, reader) }

    fn between(mut self, writer: &str, reader: &str) -> Self {
        self.memory = Memory { names: std::mem::take(&mut self.memory.names), ..Memory::default() };
        for device in [writer, reader] {
            self.memory.origins.push((device.to_string(), 0));
            self.memory.learn_id(device);
        }
        self
    }

    /// Gives back most of the memory while nothing is sent. The next message takes a few
    /// milliseconds longer. The other device sees no difference.
    pub fn rest(&mut self) {
        if !self.coder.resting() { self.coder.rest(&unpacked(&self.start)); }
    }

    fn wake(&mut self) {
        if self.coder.resting() { self.coder.wake(unpacked(&self.start)); }
    }

    /// Trains on changes that both devices already have, as if they had just been sent.
    pub fn practice(&mut self, ops: &[SyncOp]) {
        self.wake();
        let paused = self.coder.practice();
        for op in ops { let _ = self.op(Some(op), None); }
        self.coder.resume(paused);
    }

    pub fn start_writing(&mut self) { self.wake(); self.coder.start_writing(); }
    pub fn finish(&mut self) -> Vec<u8> { self.coder.finish() }
    pub fn start_reading(&mut self, bytes: Vec<u8>) { self.wake(); self.coder.start_reading(bytes); }

    pub fn count(&mut self, name: &str, value: u64) -> u64 { self.coder.number(place(1, name), value) }
    pub fn signed(&mut self, name: &str, value: i64) -> i64 { self.coder.signed(place(1, name), value) }
    pub fn flag(&mut self, name: &str, value: bool) -> bool { self.coder.flag(place(2, name), value) }

    #[cfg(test)] fn trace(&self, depth: u32, what: &str, started: f64) {
        let bytes = (self.written() - started) / 8.0;
        if bytes > 0.3 && std::env::var_os("TRACE").is_some() { eprintln!("    {:indent$}{what} {bytes:.1}", "", indent = depth as usize * 2); }
    }
    #[cfg(test)] pub fn written(&self) -> f64 { self.coder.written() }
    pub fn name(&mut self, name: &str, value: &str) -> Coded<String> { self.string(place(8, name), value, None, None) }
    /// A number without a pattern, below 2^24.
    pub fn hash(&mut self, value: u32) -> Coded<u32> {
        let value = self.coder.plain(value.into(), 24) as u32;
        if self.coder.overrun() { Err(Damaged) } else { Ok(value) }
    }

    pub fn byte(&mut self, value: u8) -> u8 { self.coder.plain(value.into(), 8) as u8 }

    /// Bytes that are compressed already. Nothing is learned from them.
    pub fn packed(&mut self, value: &[u8], limit: usize) -> Coded<Vec<u8>> {
        let length = self.count("packed", value.len() as u64) as usize;
        if length > limit || self.coder.overrun() { return Err(Damaged); }
        let read = (0..length).map(|index| self.byte(value.get(index).copied().unwrap_or(0))).collect();
        if self.coder.overrun() { Err(Damaged) } else { Ok(read) }
    }

    /// Leaves both ends as if this message had never been. For counts, flags, and `packed`.
    pub fn forget(&mut self) -> Coded<()> { if self.coder.forget() { Ok(()) } else { Err(Damaged) } }

    /// A shared value. Pass `None` to read one.
    pub fn shared(&mut self, item: Option<&Item>) -> Coded<Item> {
        let key = self.string(place(8, "key"), item.map_or("", |item| item.key.as_str()), None, None)?;
        let at = place(8, &key);
        let (mut ts_ms, mut origin) = (0, String::new());
        if self.coder.flag(place(at, "stamped"), item.is_some_and(|item| item.ts_ms != 0 || !item.origin.is_empty())) {
            let last = self.memory.last_ts;
            ts_ms = last.wrapping_add(self.coder.signed(place(8, "ts"), item.map_or(0, |item| item.ts_ms.wrapping_sub(last))));
            origin = self.string(place(8, "origin"), item.map_or("", |item| item.origin.as_str()), None, None)?;
        }
        let now = Now { ts_ms: self.memory.last_ts, origin: 0, seq: 0 };
        let value = self.value(at, &key, item.map(|item| &item.value), None, now, 0)?;
        Ok(Item { key, ts_ms, origin, value })
    }

    pub fn items(&mut self, name: &str, value: usize) -> Coded<usize> {
        let count = self.count(name, value as u64);
        self.limited(count)
    }

    /// A count that was read already, if it is one that can be true.
    pub fn limited(&self, count: u64) -> Coded<usize> {
        let count = usize::try_from(count).map_err(|_| Damaged)?;
        if count > MAX_ITEMS || self.coder.overrun() { return Err(Damaged); }
        Ok(count)
    }

    /// One change. Pass `None` to read one. `base` is an earlier payload of the same row
    /// that the other side also has; only the difference is then sent.
    pub fn op(&mut self, op: Option<&SyncOp>, base: Option<&Value>) -> Coded<(SyncOp, Option<Patch>)> {
        let table_known = op.map(|op| SYNCED.iter().position(|(name, _)| *name == op.table).unwrap_or(SYNCED.len()));
        let table_place = place(3, "table").wrapping_add(self.memory.last_table as u32);
        let table_index = self.coder.number(table_place, table_known.unwrap_or(0) as u64) as usize;
        let (table, fields) = match SYNCED.get(table_index) {
            Some((name, fields)) => (name.to_string(), *fields),
            None => (self.text(place(3, "name"), op.map(|op| op.table.as_str()).unwrap_or(""))?, &[][..]),
        };
        self.memory.last_table = table_index.min(SYNCED.len());
        let at = place(4, &table);

        let origin = op.map(|op| op.origin.as_str()).unwrap_or("");
        let known = self.memory.origins.iter().position(|(name, _)| name == origin).unwrap_or(self.memory.origins.len());
        let origin_index = self.coder.number(place(at, "origin"), known as u64) as usize;
        if origin_index > self.memory.origins.len() { return Err(Damaged); }
        if origin_index == self.memory.origins.len() {
            let origin = self.string(place(5, "origin"), origin, None, None)?;
            self.memory.origins.push((origin, 0));
        }
        let origin = self.memory.origins[origin_index].0.clone();
        let ts_ms = self.memory.last_ts.wrapping_add(self.coder.signed(place(at, "ts"), op.map_or(0, |op| op.ts_ms.wrapping_sub(self.memory.last_ts))));
        self.memory.last_ts = ts_ms;
        let expected = self.memory.origins[origin_index].1.wrapping_add(1);
        let origin_seq = expected.wrapping_add(self.coder.signed(place(at, "seq"), op.map_or(0, |op| op.origin_seq.wrapping_sub(expected))));
        self.memory.origins[origin_index].1 = origin_seq;
        let now = Now { ts_ms, origin: origin_index, seq: origin_seq };

        let row_uuid = self.string(place(at, "row"), op.map(|op| op.row_uuid.as_str()).unwrap_or(""), None, Some(now))?;
        let delete = self.coder.flag(place(at, "delete"), op.is_some_and(SyncOp::is_delete));
        let name = if delete { "delete" } else { "upsert" };
        let payload = op.and_then(|op| op.payload.as_ref());
        let has_payload = self.coder.flag(place(at, "payload"), payload.is_some());
        let mut read = SyncOp { table, row_uuid, op: name.to_string(), ts_ms, origin, origin_seq, payload: None };
        if !has_payload { return Ok((read, None)); }

        let object = payload.and_then(Value::as_object);
        let patched = self.coder.flag(place(at, "patched"), base.is_some() && object.is_some());
        if patched {
            let empty = Map::new();
            let old = base.and_then(Value::as_object).unwrap_or(&empty);
            let patch = self.patch(at, fields, payload.is_some().then(|| object.unwrap_or(&empty)), old, now)?;
            let exact = payload.is_none_or(|payload| patch.apply(old).is_some_and(|value| &value == payload));
            if self.coder.flag(place(at, "exact"), exact) {
                if payload.is_some() { read.payload = payload.cloned(); }
                return Ok((read, Some(patch)));
            }
        } else {
            let value = self.object(at, fields, object, now, 0, &read.row_uuid)?;
            let exact = payload.is_none_or(|payload| *payload == value);
            if self.coder.flag(place(at, "exact"), exact) {
                self.remember_row(&read, &value);
                read.payload = Some(value);
                return Ok((read, None));
            }
        }
        let literal = payload.map(Value::to_string).unwrap_or_default();
        read.payload = Some(serde_json::from_str(&self.long_text(7, &literal)?).map_err(|_| Damaged)?);
        Ok((read, None))
    }

    fn remember_row(&mut self, op: &SyncOp, value: &Value) {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default();
        match op.table.as_str() {
            "dictionary" => self.memory.learn_term(&op.row_uuid, text("term")),
            "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" => {
                self.memory.dictation = Dictation {
                    uuid: op.row_uuid.clone(),
                    raw_chars: text("raw_text").chars().count() as i64,
                    clean_chars: text("clean_text").chars().count() as i64,
                    duration_ms: value.get("duration_ms").and_then(Value::as_i64).unwrap_or(0),
                    created_at: text("created_at").to_string(),
                    day: text("activity_day").to_string(),
                };
            }
            _ => {}
        }
    }

    /// Reads or writes an object field by field. Known fields need no names.
    fn object(&mut self, at: u32, fields: &[&str], value: Option<&Map<String, Value>>, now: Now, depth: u32, row: &str) -> Coded<Value> {
        if depth > MAX_DEPTH || self.coder.overrun() { return Err(Damaged); }
        let mut result = Map::new();
        for field in fields {
            let here = place(at, field);
            let current = value.and_then(|value| value.get(*field));
            if !self.coder.flag(place(here, "present"), current.is_some()) { continue; }
            let guess = self.guess(field, &result, row, depth);
            #[cfg(test)] let started = self.written();
            let read = self.value(here, field, current, guess, now, depth)?;
            #[cfg(test)] self.trace(depth, field, started);
            result.insert(field.to_string(), read);
        }
        let extra: Vec<(&String, &Value)> = value.map(|value| value.iter().filter(|(key, _)| !fields.contains(&key.as_str())).collect()).unwrap_or_default();
        let count = self.coder.number(place(at, "extra"), extra.len() as u64) as usize;
        if count > MAX_ITEMS { return Err(Damaged); }
        for index in 0..count {
            let entry = extra.get(index);
            let key = self.string(place(at, "key"), entry.map(|(key, _)| key.as_str()).unwrap_or(""), None, None)?;
            let read = self.value(place(at, &key), &key, entry.map(|(_, value)| *value), None, now, depth)?;
            result.insert(key, read);
        }
        Ok(Value::Object(result))
    }

    /// What a field will hold if it follows from the fields before it.
    fn guess(&self, field: &str, so_far: &Map<String, Value>, row: &str, depth: u32) -> Option<Value> {
        let text = |key: &str| so_far.get(key).and_then(Value::as_str);
        let last = &self.memory.dictation;
        let cleanup = text("task") == Some("cleanup");
        Some(match field {
            "clean_text" => Value::from(text("raw_text")?),
            "words" => Value::from(text("raw_text")?.split_whitespace().count()),
            "spoken_words" => so_far.get("words")?.clone(),
            "uuid" if depth == 0 => Value::from(row),
            "transcription_uuid" => Value::from(last.uuid.as_str()),
            "audio_ms" => Value::from(if cleanup { 0 } else { last.duration_ms }),
            "input_chars" => Value::from(if cleanup { last.raw_chars } else { 0 }),
            "output_chars" => Value::from(if cleanup { last.clean_chars } else { 0 }),
            "created_at" if so_far.contains_key("task") => Value::from(last.created_at.as_str()),
            "activity_day" if so_far.contains_key("task") => Value::from(last.day.as_str()),
            "dictionary_term" => Value::from(self.memory.terms.get(text("dictionary_uuid")?)?.as_str()),
            "term" if depth > 0 => Value::from(self.memory.terms.get(text("uuid")?)?.as_str()),
            "updated_at" => so_far.get("created_at")?.clone(),
            _ => return None,
        })
    }

    fn value(&mut self, at: u32, field: &str, value: Option<&Value>, guess: Option<Value>, now: Now, depth: u32) -> Coded<Value> {
        if let Some(guess) = guess {
            if self.coder.flag(place(at, "guessed"), value == Some(&guess)) {
                if let Some(text) = guess.as_str() { self.memory.learn_name(at, text); }
                return Ok(guess);
            }
        }
        let kind = match value {
            None => 0,
            Some(Value::Null) => 0,
            Some(Value::Bool(false)) => 1,
            Some(Value::Bool(true)) => 2,
            Some(Value::Number(number)) if number.as_i64().is_some() => 3,
            Some(Value::String(_)) => 4,
            Some(Value::Array(_)) => 5,
            Some(Value::Object(_)) => 6,
            Some(Value::Number(_)) => 7,
        };
        let kind = [4, 2, 1].into_iter().fold(0u32, |sofar, bit| sofar | if self.coder.flag(place(at, "kind") ^ (sofar | bit << 4), kind & bit != 0) { bit } else { 0 });
        Ok(match kind {
            0 => Value::Null,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => {
                let value = value.and_then(Value::as_i64).unwrap_or(0);
                // Milliseconds since 1970 sit close to the change itself.
                let near = self.coder.flag(place(at, "near"), value.abs_diff(now.ts_ms) < 1 << 40);
                let base = if near { now.ts_ms } else { 0 };
                Value::from(base.wrapping_add(self.coder.signed(at.wrapping_add(u32::from(near)), value.wrapping_sub(base))))
            }
            4 => Value::from(self.string(at, value.and_then(Value::as_str).unwrap_or(""), Some(field), Some(now))?),
            5 => {
                let empty = Vec::new();
                let items = value.and_then(Value::as_array).unwrap_or(&empty);
                let count = self.coder.number(place(at, "length"), items.len() as u64) as usize;
                if count > MAX_ITEMS || depth >= MAX_DEPTH { return Err(Damaged); }
                let mut result = Vec::with_capacity(count.min(1024));
                for index in 0..count { result.push(self.item(at, field, items.get(index), now, depth)?); }
                Value::Array(result)
            }
            6 => {
                let fields = NESTED.iter().find(|(name, _)| *name == field).map(|(_, fields)| *fields).unwrap_or(&[]);
                self.object(at, fields, value.and_then(Value::as_object), now, depth + 1, "")?
            }
            _ => serde_json::from_str(&self.long_text(7, &value.map(Value::to_string).unwrap_or_default())?).map_err(|_| Damaged)?,
        })
    }

    fn item(&mut self, at: u32, field: &str, value: Option<&Value>, now: Now, depth: u32) -> Coded<Value> {
        if self.coder.overrun() { return Err(Damaged); }
        self.value(place(at, "item"), field, value, None, now, depth + 1)
    }

    /// A short string: a repeat, an identifier, a time, a day or plain text.
    fn string(&mut self, at: u32, value: &str, field: Option<&str>, now: Option<Now>) -> Coded<String> {
        let prose = matches!(field, Some("raw_text" | "clean_text" | "custom_instructions" | "expansion" | "instructions"));
        if prose { return self.long_text(if field == Some("clean_text") { 1 } else { 0 }, value); }
        let writing = !self.coder.reading();
        let names = self.memory.names.get(&at).map(Vec::len).unwrap_or(0);
        let repeat = self.memory.names.get(&at).and_then(|names| names.iter().position(|name| name == value));
        if names > 0 && self.coder.flag(place(at, "repeat"), writing && repeat.is_some()) {
            let index = self.coder.number(place(at, "which"), repeat.unwrap_or(0) as u64) as usize;
            let name = self.memory.names.get(&at).and_then(|names| names.get(index)).cloned().ok_or(Damaged)?;
            self.memory.learn_name(at, &name);
            if parse_hex(&name).is_some() { self.memory.learn_id(&name); }
            return Ok(name);
        }
        const TEXT: u32 = 0;
        const ID: u32 = 1;
        const TIME: u32 = 2;
        const DAY: u32 = 3;
        const KEY: u32 = 4;
        const PAIR: u32 = 5;
        let digest = value.strip_prefix("cleanup-v3:").filter(|hex| hex.len() == 64).and_then(|hex| Some((parse_hex(hex.get(..32)?)?.0, parse_hex(hex.get(32..)?)?.0)));
        let pair = value.split_once(':').filter(|(left, right)| parse_hex(left).is_some_and(|id| id.1) && parse_hex(right).is_some_and(|id| id.1));
        let class = if parse_hex(value).is_some() { ID }
            else if now.is_some() && parse_time(value).is_some() { TIME }
            else if now.is_some() && parse_day(value).is_some() { DAY }
            else if digest.is_some() { KEY }
            else if pair.is_some() { PAIR }
            else { TEXT };
        let class = self.coder.number(place(at, "class"), u64::from(class)) as u32;
        let result = match class {
            ID => return self.id(at, value, now),
            TIME => {
                let base = now.ok_or(Damaged)?.ts_ms.div_euclid(1000);
                format_time(base.wrapping_add(self.coder.signed(place(at, "time"), parse_time(value).unwrap_or(base).wrapping_sub(base)))).ok_or(Damaged)?
            }
            DAY => {
                let base = now.ok_or(Damaged)?.ts_ms.div_euclid(86_400_000) + 719_163;
                format_day(base.wrapping_add(self.coder.signed(place(at, "day"), parse_day(value).unwrap_or(base).wrapping_sub(base)))).ok_or(Damaged)?
            }
            KEY => {
                let (left, right) = digest.unwrap_or_default();
                let (left, right) = (self.plain128(left), self.plain128(right));
                return Ok(format!("cleanup-v3:{left:032x}{right:032x}"));
            }
            PAIR => {
                let (left, right) = pair.unwrap_or_default();
                let left = self.id(place(at, "left"), left, None)?;
                let right = self.id(place(at, "right"), right, None)?;
                return Ok(format!("{left}:{right}"));
            }
            TEXT => {
                let text = self.long_text(2, value)?;
                if text.len() <= 64 && !text.is_empty() { self.memory.learn_name(at, &text); }
                text
            }
            _ => return Err(Damaged),
        };
        Ok(result)
    }

    fn plain128(&mut self, value: u128) -> u128 {
        let high = self.coder.plain((value >> 64) as u64, 64);
        u128::from(high) << 64 | u128::from(self.coder.plain(value as u64, 64))
    }

    fn id(&mut self, at: u32, value: &str, now: Option<Now>) -> Coded<String> {
        let known = self.memory.id_index.get(value).copied();
        let result = if self.coder.flag(place(at, "known"), known.is_some()) {
            // Lists of rows repeat the order in which the rows themselves arrived, and
            // other references are to something recent.
            let index = i64::from(known.unwrap_or(0));
            let count = self.memory.ids.len() as i64;
            let next = self.memory.last_id + 1;
            let from_end = self.coder.flag(place(at, "recent"), (count - 1 - index) < (index - next).abs());
            let index = if from_end { count - 1 - self.coder.number(place(at, "back"), (count - 1 - index).max(0) as u64) as i64 }
                else { next.wrapping_add(self.coder.signed(place(at, "ahead"), index - next)) };
            self.memory.ids.get(usize::try_from(index).map_err(|_| Damaged)?).cloned().ok_or(Damaged)?
        } else {
            let (bits, dashed) = parse_hex(value).unwrap_or((0, true));
            let dashed = self.coder.flag(place(at, "dashed"), dashed);
            let now = now.unwrap_or(Now { ts_ms: self.memory.last_ts, origin: 0, seq: 0 });
            let made = Made::parse(bits).and_then(|made| {
                let is_maker = |(name, _): &(String, i64)| Made::device(name) == Some(made.device);
                let maker = if self.memory.origins.get(now.origin).is_some_and(is_maker) { now.origin } else { self.memory.origins.iter().position(is_maker)? };
                Some((made, maker))
            });
            let bits = if self.coder.flag(place(at, "made"), made.is_some()) {
                let (made, maker) = made.unwrap_or((Made { ts_ms: 0, seq: 0, device: 0 }, 0));
                let maker = if self.coder.flag(place(at, "own"), maker == now.origin) { now.origin } else { self.coder.number(place(at, "maker"), maker as u64) as usize };
                let ts_ms = now.ts_ms.wrapping_add(self.coder.signed(place(at, "made at"), made.ts_ms.wrapping_sub(now.ts_ms)));
                let seq = now.seq.wrapping_add(self.coder.signed(place(at, "made seq"), made.seq.wrapping_sub(now.seq)));
                let device = self.memory.origins.get(maker).and_then(|(name, _)| Made::device(name)).ok_or(Damaged)?;
                Made { ts_ms, seq, device }.id().ok_or(Damaged)?
            } else {
                self.plain128(bits)
            };
            format_hex(bits, dashed)
        };
        self.memory.learn_id(&result);
        self.memory.learn_name(at, &result);
        Ok(result)
    }

    fn text(&mut self, at: u32, value: &str) -> Coded<String> { self.string(at, value, None, None) }

    fn long_text(&mut self, kind: u8, value: &str) -> Coded<String> {
        // Zero ends a text, so one that contains it is sent byte by byte.
        let bytes = if self.coder.flag(place(6, "zero"), value.as_bytes().contains(&0)) {
            let length = self.coder.number(place(6, "length"), value.len() as u64) as usize;
            if length > MAX_TEXT { return Err(Damaged); }
            let mut bytes = Vec::new();
            for index in 0..length {
                bytes.push(self.coder.plain(u64::from(value.as_bytes().get(index).copied().unwrap_or(0)), 8) as u8);
                if self.coder.overrun() { return Err(Damaged); }
            }
            bytes
        } else {
            self.coder.text(kind, value.as_bytes(), MAX_TEXT).ok_or(Damaged)?
        };
        String::from_utf8(bytes).map_err(|_| Damaged)
    }

    /// The difference between two versions of a row. It can be read without the old version,
    /// so a device that turns out not to have it can still ask for the whole row.
    fn patch(&mut self, at: u32, fields: &[&str], new: Option<&Map<String, Value>>, old: &Map<String, Value>, now: Now) -> Coded<Patch> {
        let mut changes: Vec<(String, Change)> = Vec::new();
        let changed: Vec<(&str, Option<&Value>)> = new.map(|new| {
            let extra = new.keys().chain(old.keys()).map(String::as_str).filter(|key| !fields.contains(key)).collect::<std::collections::BTreeSet<_>>();
            fields.iter().copied().chain(extra).filter(|key| new.get(*key) != old.get(*key)).map(|key| (key, new.get(key))).collect()
        }).unwrap_or_default();
        let count = self.coder.number(place(at, "changed"), changed.len() as u64) as usize;
        if count > 4096 { return Err(Damaged); }
        let mut previous = 0u32;
        for index in 0..count {
            let entry = changed.get(index);
            let known = entry.map(|(key, _)| fields.iter().position(|field| field == key).unwrap_or(fields.len())).unwrap_or(0);
            let which = self.coder.number(place(at, "field").wrapping_add(previous), known as u64) as usize;
            previous = which as u32 + 1;
            let key = match fields.get(which) { Some(field) => field.to_string(), None => self.text(place(at, "key"), entry.map(|(key, _)| *key).unwrap_or(""))? };
            let here = place(at, &key);
            let value = entry.and_then(|(_, value)| *value);
            let before = old.get(&key);
            let change = if self.coder.flag(place(here, "removed"), entry.is_some() && value.is_none()) {
                Change::Remove
            } else {
                let splice = match (before, value) {
                    (Some(Value::Array(old)), Some(Value::Array(new))) => Some((shared(old, new), old.len(), new.len())),
                    (Some(Value::String(old)), Some(Value::String(new))) if new.len() > 24 => Some((shared(old.as_bytes(), new.as_bytes()), old.len(), new.len()))
                        .filter(|((start, end), _, length)| (start + end) * 2 > *length && old.is_char_boundary(*start) && new.is_char_boundary(*start) && old.is_char_boundary(old.len() - end) && new.is_char_boundary(new.len() - end)),
                    _ => None,
                };
                if self.coder.flag(place(here, "splice"), splice.is_some()) {
                    let ((start, end), old_length, new_length) = splice.unwrap_or(((0, 0), 0, 0));
                    let text = self.coder.flag(place(here, "text"), matches!(value, Some(Value::String(_))));
                    let end = self.coder.number(place(here, "end"), end as u64) as usize;
                    let start = self.coder.number(place(here, "start"), start as u64) as usize;
                    let removed = self.coder.number(place(here, "drop"), (old_length.saturating_sub(start + end)) as u64) as usize;
                    if text {
                        let middle = value.and_then(Value::as_str).and_then(|new| new.get(start..new_length - end)).unwrap_or("");
                        Change::Text { start, removed, insert: self.long_text(0, middle)? }
                    } else {
                        let middle = value.and_then(Value::as_array).and_then(|new| new.get(start..new_length - end)).unwrap_or(&[]);
                        let count = self.coder.number(place(here, "insert"), middle.len() as u64) as usize;
                        if count > MAX_ITEMS { return Err(Damaged); }
                        let mut insert = Vec::new();
                        for index in 0..count { insert.push(self.item(here, &key, middle.get(index), now, 0)?); }
                        Change::Items { start, removed, insert }
                    }
                } else {
                    Change::Set(self.value(here, &key, value, None, now, 0)?)
                }
            };
            changes.push((key, change));
        }
        Ok(Patch(changes))
    }
}

/// How much two sequences share at the start and at the end.
fn shared<T: PartialEq>(old: &[T], new: &[T]) -> (usize, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let most = old.len().min(new.len()) - start;
    let end = old.iter().rev().zip(new.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
    (start, end)
}

#[derive(Debug, Clone)]
enum Change {
    Set(Value),
    Remove,
    Items { start: usize, removed: usize, insert: Vec<Value> },
    Text { start: usize, removed: usize, insert: String },
}

#[derive(Debug, Clone)]
pub struct Patch(Vec<(String, Change)>);

impl Patch {
    /// About as many as its values have as text.
    pub fn bytes(&self) -> usize {
        self.0.iter().map(|(key, change)| key.len() + match change {
            Change::Set(value) => value.to_string().len(),
            Change::Remove => 0,
            Change::Text { insert, .. } => insert.len(),
            Change::Items { insert, .. } => insert.iter().map(|value| value.to_string().len()).sum(),
        }).sum()
    }

    /// `None` means the patch does not fit this version of the row.
    pub fn apply(&self, old: &Map<String, Value>) -> Option<Value> {
        let mut result = old.clone();
        for (key, change) in &self.0 {
            match change {
                Change::Set(value) => { result.insert(key.clone(), value.clone()); }
                Change::Remove => { result.remove(key); }
                Change::Items { start, removed, insert } => {
                    let items = result.get_mut(key)?.as_array_mut()?;
                    let end = start.checked_add(*removed).filter(|end| *end <= items.len())?;
                    items.splice(*start..end, insert.iter().cloned());
                }
                Change::Text { start, removed, insert } => {
                    let text = result.get(key)?.as_str()?;
                    let end = start.checked_add(*removed)?;
                    let changed = format!("{}{insert}{}", text.get(..*start)?, text.get(end..)?);
                    result.insert(key.clone(), Value::from(changed));
                }
            }
        }
        Some(Value::Object(result))
    }
}

/// A fresh model has seen everyday English and a few typical changes, so that even the
/// first message on a connection is small.
fn primed() -> Wire {
    let (writer, reader) = ("0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d", "f0e1d2c3-b4a5-4968-8776-655443322110");
    let mut wire = Wire { coder: Coder::new(), memory: Memory::default(), start: Arc::new(Coder::new()) };
    for device in [writer, reader] { wire.memory.origins.push((device.to_string(), 0)); wire.memory.learn_id(device); }
    wire.start_writing();
    for line in PRIME.lines() { let _ = wire.coder.text(0, line.as_bytes(), MAX_TEXT); }
    for op in prime_ops(writer) {
        let base = match (&op.payload, op.table.as_str()) {
            (Some(Value::Object(new)), "contexts") if op.origin_seq > 6 => {
                let mut old = new.clone();
                if op.origin_seq % 2 == 1 { old.insert("name".into(), Value::from("Work")); } else {
                    for key in ["dictionary_uuids", "dictionary_entries"] { if let Some(Value::Array(items)) = old.get_mut(key) { items.pop(); } }
                }
                old.insert("updated_at".into(), Value::from("2025-01-01 00:00:00"));
                Some(Value::Object(old))
            }
            _ => None,
        };
        let _ = wire.op(Some(&op), base.as_ref());
        wire.count("batch", 1);
    }
    wire.start_writing();
    let mut start = wire.coder.clone();
    start.rest(&Coder::new());
    wire.start = Arc::new(start);
    wire
}

fn unpacked(start: &Coder) -> Coder {
    let mut start = start.clone();
    start.wake(Coder::new());
    start
}

fn prime_ops(origin: &str) -> Vec<SyncOp> {
    let mut ops = Vec::new();
    let mut ts_ms = 1_750_000_000_123i64;
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut random = || { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); seed >> 32 };
    let device = Made::device(origin).unwrap_or(0);
    let next = std::cell::Cell::new(1i64);
    let id = |ts_ms: i64| format_hex(Made { ts_ms, seq: next.get(), device }.id().unwrap_or(0), true);
    let lines: Vec<&str> = PRIME.lines().collect();
    let context = id(ts_ms - 86_400_000);
    let mut push = |table: &str, row: String, ts_ms: i64, payload: Value| {
        let origin_seq = next.replace(next.get() + 1);
        ops.push(SyncOp { table: table.into(), row_uuid: row, op: "upsert".into(), ts_ms, origin: origin.into(), origin_seq, payload: Some(payload) });
    };
    let mut words: Vec<(String, &str)> = Vec::new();
    for round in 0..14i64 {
        ts_ms += 61_007 + round * 7919;
        let time = format_time(ts_ms / 1000).unwrap_or_default();
        if round % 3 == 0 {
            let term = ["Kubernetes", "Johansson", "PostgreSQL", "Verenu", "Montreal"][round as usize / 3];
            let word = id(ts_ms);
            words.push((word.clone(), term));
            push("dictionary", word.clone(), ts_ms, serde_json::json!({"term":term,"replacement_confidence":"low","mistake":null,"auto_learned":false,"correction_count":0,"confidence_tier":"low","last_seen_at":null,"created_at":time}));
            push("vocabulary_membership_dots", id(ts_ms).replace('-', ""), ts_ms, serde_json::json!({"context_uuid":context,"dictionary_uuid":word,"dictionary_term":term,"removed":false,"legacy":false}));
            let uuids: Vec<&str> = words.iter().map(|(id, _)| id.as_str()).collect();
            let entries: Vec<Value> = words.iter().map(|(id, term)| serde_json::json!({"uuid":id,"term":term})).collect();
            push("contexts", context.clone(), ts_ms, serde_json::json!({"name":"Work chat","is_everywhere":false,"icon":"chat","tone":"formal","cleanup_intensity":null,"color":null,"custom_instructions":"Keep it short.","contextual_formatting_disabled":false,"paste_in_chunks":false,"t3_skill_mentions_disabled":false,"contextual_formatting_override":null,"pinned_at":null,"created_at":time,"updated_at":time,"targets":[{"executable":"slack","platform":"linux","app_name":"Slack","developer":null}],"websites":["example.com"],"dictionary_uuids":uuids,"dictionary_entries":entries,"snippet_uuids":[],"vocabulary_membership_dots":true}));
        }
        let clean = lines[(round * 3) as usize];
        let raw = if round % 2 == 0 { clean.replacen(", ", ", um, ", 1) } else { clean.replacen(',', "", 1) };
        let count = raw.split_whitespace().count() as i64;
        let duration = count * 371 + (random() % 1000) as i64;
        let dictation = id(ts_ms);
        let day = time[..10].to_string();
        push("transcriptions", dictation.clone(), ts_ms, serde_json::json!({"raw_text":raw,"clean_text":clean,"words":count,"spoken_words":count,"duration_ms":duration,"api_used":"groq/whisper-large-v3-turbo;cleanup=groq/openai/gpt-oss-120b","app_name":(["slack","firefox"][round as usize % 2]),"context_uuid":context,"created_at":time,"activity_day":day,"activity_hour":(time[11..13].parse::<i64>().unwrap_or(0))}));
        for (task, model) in [("transcription", "whisper-large-v3-turbo"), ("cleanup", "openai/gpt-oss-120b")] {
            let cleanup = task == "cleanup";
            push("api_calls", id(ts_ms + 4), ts_ms + 4, serde_json::json!({"transcription_uuid":dictation,"model":model,"provider":"groq","task":task,"audio_ms":(if cleanup { 0 } else { duration }),"input_chars":(if cleanup { raw.chars().count() } else { 0 }),"output_chars":(if cleanup { clean.chars().count() } else { 0 }),"created_at":time,"activity_day":day}));
        }
        push("stats", origin.to_string(), ts_ms, serde_json::json!({"total_words":(1000 + round * 40),"dictionary_fixes":3}));
    }
    ops
}
