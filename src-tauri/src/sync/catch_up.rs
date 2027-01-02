use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::data::db::CachedStatements as _;

pub const BIG: u32 = 3000;
pub const WORTH_SAYING: u32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way { Send, Get }

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatchUp {
    pub started: i64,
    big: bool,
    share: f64,
    send: u32,
    get: u32,
    uncounted: u32,
    blind: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct View {
    pub percent: Option<u8>,
    pub records: u32,
    pub done: bool,
}

impl CatchUp {
    pub fn is_on(&self) -> bool { self.started != 0 }
    pub fn left(&self, way: Way) -> u32 { match way { Way::Send => self.send, Way::Get => self.get } }
    fn slot(&mut self, way: Way) -> &mut u32 { match way { Way::Send => &mut self.send, Way::Get => &mut self.get } }

    pub fn expect(&mut self, way: Way, left: u32, now_ms: i64) {
        let before = self.left(way);
        if left < before { self.passed(way, before - left); } else { *self.slot(way) = left; }
        if way == Way::Get { self.blind = false; }
        if left > 0 && !self.is_on() { self.started = now_ms; }
        if self.big { return; }
        self.share = 0.0;
        if self.send.saturating_add(self.get) >= BIG { (self.big, self.started) = (true, now_ms); }
    }

    pub fn passed(&mut self, way: Way, records: u32) {
        let all = f64::from(self.send) + f64::from(self.get);
        let records = records.min(self.left(way));
        if records == 0 { return; }
        self.share = 1.0 - (1.0 - self.share) * (all - f64::from(records)) / all;
        *self.slot(way) -= records;
    }

    pub fn through(&mut self, way: Way) {
        self.passed(way, u32::MAX);
        if way == Way::Get { self.blind = false; }
    }

    pub fn arrived_uncounted(&mut self, records: u32, now_ms: i64) {
        if !self.is_on() { self.started = now_ms; }
        self.blind = true;
        self.uncounted = self.uncounted.saturating_add(records);
        if !self.big && self.uncounted >= BIG { (self.big, self.started) = (true, now_ms); }
    }

    pub fn view(&self) -> Option<View> {
        if !self.big { return None; }
        let unknown = self.uncounted >= BIG || self.blind && self.uncounted >= WORTH_SAYING && self.send == 0 && self.get == 0;
        Some(if unknown { View { percent: None, records: self.uncounted, done: false } }
            else { View { percent: Some((self.share * 100.0).clamp(0.0, 99.0) as u8), records: self.send.saturating_add(self.get), done: false } })
    }

    pub fn finish(&mut self) -> bool { std::mem::take(self).big }
}

pub fn pack(left: u32) -> Vec<u8> {
    let bytes = left.to_le_bytes();
    bytes[..4 - left.leading_zeros() as usize / 8].to_vec()
}

pub fn unpack(bytes: &[u8]) -> Option<u32> {
    let mut whole = [0; 4];
    whole.get_mut(..bytes.len())?.copy_from_slice(bytes);
    Some(u32::from_le_bytes(whole))
}

pub fn load(conn: &Connection, peer: &str) -> Result<CatchUp> {
    let saved: Option<String> = conn.query_row_cached("SELECT catch_up FROM sync_peers WHERE device_uuid=?1", [peer], |r| r.get(0)).optional()?.flatten();
    Ok(saved.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default())
}

pub fn save(conn: &Connection, peer: &str, catch_up: &CatchUp) -> Result<()> {
    let text = catch_up.is_on().then(|| serde_json::to_string(catch_up)).transpose()?;
    conn.execute_cached("UPDATE sync_peers SET catch_up=?2 WHERE device_uuid=?1", params![peer, text])?;
    Ok(())
}

const SAME_CATCH_UP_MS: i64 = 3600 * 1000;

pub fn should_tell(conn: &Connection, peer: &str, started: i64, busy: &[String], now_ms: i64) -> Result<bool> {
    let told: Vec<(String, i64)> = conn.prepare_cached("SELECT device_uuid, catch_up_told FROM sync_peers WHERE catch_up_told > 0")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    if told.iter().any(|(device, at)| device == peer && *at >= started) { return Ok(false); }
    let covered = told.iter().any(|(device, at)| (0..SAME_CATCH_UP_MS).contains(&(now_ms - at)) || (device != peer && busy.contains(device)));
    conn.execute_cached("UPDATE sync_peers SET catch_up_told=?2 WHERE device_uuid=?1", params![peer, now_ms.max(started)])?;
    Ok(!covered)
}

pub fn note_end(conn: &Connection, peer: &str, now_ms: i64) -> Result<()> {
    conn.execute_cached("UPDATE sync_peers SET catch_up_told=?2 WHERE device_uuid=?1 AND catch_up_told > 0", params![peer, now_ms])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn percent(state: &CatchUp) -> u8 { state.view().unwrap().percent.unwrap() }

    #[test]
    fn a_normal_sync_shows_nothing() {
        let mut state = CatchUp::default();
        state.expect(Way::Send, 1400, 5);
        state.expect(Way::Get, 1500, 6);
        state.passed(Way::Send, 1400);
        assert_eq!(state.view(), None);
        assert!(!state.finish());
        assert!(!state.is_on());
    }

    #[test]
    fn both_directions_count_together() {
        let mut state = CatchUp::default();
        state.expect(Way::Send, 1500, 5);
        state.passed(Way::Send, 500);
        state.expect(Way::Get, 3000, 9);
        assert_eq!((percent(&state), state.started), (0, 9));
        state.passed(Way::Get, 2000);
        assert_eq!((percent(&state), state.view().unwrap().records), (50, 2000));
        state.through(Way::Get);
        state.through(Way::Send);
        assert_eq!(percent(&state), 99);
        assert!(state.finish());
    }

    #[test]
    fn more_work_never_moves_it_back() {
        let mut state = CatchUp::default();
        state.expect(Way::Get, 4000, 1);
        let mut last = 0;
        for step in 0..400 {
            state.passed(Way::Get, 97);
            if step % 9 == 0 { state.expect(Way::Send, 100 * step, 2); }
            if step % 7 == 0 { let left = state.left(Way::Get); state.expect(Way::Get, left + 500, 3); }
            assert!(percent(&state) >= last, "{} after {last}", percent(&state));
            last = percent(&state);
        }
    }

    #[test]
    fn an_uncounted_part_has_no_percent() {
        let mut state = CatchUp::default();
        state.arrived_uncounted(BIG - 1, 5);
        assert_eq!(state.view(), None);
        state.arrived_uncounted(1, 8);
        assert_eq!(state.view(), Some(View { percent: None, records: BIG, done: false }));
        assert_eq!(state.started, 8);
        state.expect(Way::Send, 1000, 9);
        state.passed(Way::Send, 500);
        assert_eq!(state.view().unwrap().percent, None);
        state.through(Way::Get);
        state.through(Way::Send);
        assert_eq!(state.view(), Some(View { percent: None, records: BIG, done: false }));

        let mut state = CatchUp::default();
        state.expect(Way::Send, 4000, 1);
        state.arrived_uncounted(40, 2);
        state.passed(Way::Send, 2000);
        assert_eq!(percent(&state), 50);
        state.through(Way::Send);
        assert_eq!(percent(&state), 99);
        state.arrived_uncounted(WORTH_SAYING, 3);
        assert_eq!(state.view().unwrap().percent, None);
    }

    #[test]
    fn the_number_takes_few_bytes() {
        for left in [0, 1, 255, 256, 13_704, 70_000, u32::MAX] { assert_eq!(unpack(&pack(left)), Some(left)); }
        assert_eq!(pack(13_704).len(), 2);
        assert_eq!(unpack(&[1; 5]), None);
    }

    #[test]
    fn one_catch_up_is_told_once() {
        let db = super::super::tests::test_db("own");
        let conn = db.lock().unwrap();
        for peer in ["one", "two"] { super::super::store::upsert_peer(&conn, peer, peer, peer).unwrap(); }
        let hour = SAME_CATCH_UP_MS;
        let start = hour * 1000;
        assert!(should_tell(&conn, "one", start, &[], start + 2000).unwrap());
        assert!(!should_tell(&conn, "one", start, &[], start + 5 * hour).unwrap());
        assert!(!should_tell(&conn, "two", start + 5 * hour, &["one".into()], start + 5 * hour).unwrap());
        note_end(&conn, "one", start + 9 * hour).unwrap();
        assert!(!should_tell(&conn, "two", start + 9 * hour + 5, &[], start + 9 * hour + 10).unwrap());
        assert!(should_tell(&conn, "two", start + 400 * hour, &[], start + 400 * hour).unwrap());
    }
}
