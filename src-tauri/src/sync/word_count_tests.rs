//! The number of all-time words on several devices, over real links.

use rusqlite::params;
use serde_json::{json, Value};

use super::engine;
use super::ledger::Item;
use super::link_tests::{join, Device, A, B, C, CLEAN, RAW};
use crate::data::db::{self, word_counts};

/// The words in `RAW`.
const WORDS: i64 = 17;

impl Device {
    fn total(&self) -> i64 { db::query_stats(&self.db).unwrap().total_words }
    fn run_sql(&self, sql: &str) { self.db.lock().unwrap().execute_batch(sql).unwrap(); }
    /// A row from a version that counted every word between spaces.
    fn inflated(&self, spoken: i64, counted: i64) {
        self.db.lock().unwrap().execute("INSERT INTO transcriptions(raw_text, clean_text, words, spoken_words, duration_ms, api_used) VALUES ('made up','made up',?1,?2,4000,'test')", params![counted, spoken]).unwrap();
        self.run_sql(&format!("UPDATE lifetime_stats SET total_words=total_words+{counted}"));
        self.poke();
    }
    fn launch(&self) { db::repair_inflated_word_counts(&mut self.db.lock().unwrap()).unwrap(); self.poke(); }
    fn say(&self) -> String {
        let id = self.dictate(RAW, CLEAN);
        self.db.lock().unwrap().query_row("SELECT uuid FROM transcriptions WHERE id=?1", [id], |r| r.get(0)).unwrap()
    }
    fn delete(&self, uuid: &str) {
        let id = self.db.lock().unwrap().query_row("SELECT id FROM transcriptions WHERE uuid=?1", [uuid], |r| r.get(0)).unwrap();
        self.delete_dictation(id);
    }
    /// What Insights shows for all days together, by day and by hour.
    fn insights(&self) -> (i64, i64, i64) {
        let conn = self.db.lock().unwrap();
        let sum = |sql: &str| conn.query_row(sql, [], |r| r.get(0)).unwrap();
        (sum("SELECT COALESCE(SUM(total_words),0) FROM transcription_daily_stats"), sum("SELECT COALESCE(SUM(total_words),0) FROM transcription_context_daily_stats"),
            sum("SELECT COALESCE((SELECT SUM(total_words) FROM transcription_hourly_stats),0)+COALESCE((SELECT SUM(words) FROM transcriptions),0)"))
    }
    /// What another device says about counters.
    fn hears(&self, from: &Device, key: &str, value: Value) {
        let item = Item { key: key.into(), ts_ms: 0, origin: String::new(), value };
        engine::apply_shared_items(&self.db.lock().unwrap(), self.host.as_ref(), from.uuid, &[item]).unwrap();
        self.poke();
    }
    /// Everything older than a day goes, the way the history setting does it.
    fn clean_up(&self) -> usize { db::prune_transcriptions_older_than(&self.db, 1).unwrap() }
}

async fn sync(a: &Device, b: &Device) {
    let link = join(a, b);
    link.flush().await;
    link.close().await;
}

struct Three { a: Device, b: Device, c: Device }

impl Three {
    fn new() -> Self {
        let three = Self { a: Device::new(A), b: Device::new(B), c: Device::new(C) };
        three.a.pair(&three.b);
        three.b.pair(&three.c);
        three.a.pair(&three.c);
        three
    }
    async fn sync(&self) {
        for _ in 0..2 { sync(&self.a, &self.b).await; sync(&self.b, &self.c).await; sync(&self.a, &self.c).await; }
    }
    fn agree_on(&self, total: i64) { assert_eq!([&self.a, &self.b, &self.c].map(Device::total), [total; 3]); }
    fn insights_agree_on(&self, total: i64) { for device in [&self.a, &self.b, &self.c] { assert_eq!((device.total(), device.insights()), (total, (total, total, total)), "{}", &device.uuid[..1]); } }
}

#[tokio::test]
async fn a_number_that_was_too_high_is_corrected_everywhere() {
    let three = Three::new();
    three.a.inflated(100, 130);
    three.b.say();
    three.sync().await;
    three.agree_on(130 + WORDS);
    three.a.launch();
    three.sync().await;
    three.agree_on(100 + WORDS);
    // An older version still has the old number and passes it on.
    three.b.hears(&three.c, &format!("stats:{A}"), json!([130, 0]));
    three.c.hears(&three.b, &format!("count:{A}"), json!([1, 130, 0]));
    three.sync().await;
    three.agree_on(100 + WORDS);
    three.a.say();
    three.sync().await;
    three.agree_on(100 + 2 * WORDS);
}

#[tokio::test]
async fn a_number_that_was_too_high_before_the_update_is_corrected_too() {
    let three = Three::new();
    three.a.inflated(100, 100);
    for device in [&three.b, &three.c] { device.run_sql(&format!("INSERT INTO sync_remote_stats(device_id, total_words) VALUES ('{A}', 721); INSERT INTO backup_device_counters VALUES ('{A}', 721, 0)")); }
    assert_eq!(three.b.total(), 721);
    three.sync().await;
    three.agree_on(100);
}

#[tokio::test]
async fn a_device_only_corrects_what_it_counted_itself() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    a.inflated(100, 130);
    b.say();
    sync(&a, &b).await;
    // Both start a version that repairs the same row.
    a.launch();
    b.launch();
    sync(&a, &b).await;
    assert_eq!((a.total(), b.total()), (100 + WORDS, 100 + WORDS));
}

#[tokio::test]
async fn a_delete_takes_off_its_words_once_on_every_device() {
    let three = Three::new();
    let mine: Vec<String> = [&three.a, &three.b, &three.c].iter().flat_map(|device| (0..3).map(|_| device.say()).collect::<Vec<_>>()).collect();
    three.sync().await;
    three.insights_agree_on(9 * WORDS);
    // Each deletes something while nobody is there: its own, somebody else's, and the same one twice.
    three.a.delete(&mine[0]);
    assert_eq!(three.a.total(), 8 * WORDS, "at once on this device");
    three.a.delete(&mine[4]);
    three.b.delete(&mine[4]);
    three.b.delete(&mine[8]);
    three.c.delete(&mine[4]);
    three.sync().await;
    three.insights_agree_on(6 * WORDS);
    // Again, from the start.
    for device in [&three.a, &three.b, &three.c] { for peer in [A, B, C] { super::ledger::start_over(&device.db.lock().unwrap(), peer, 0).unwrap(); } }
    three.sync().await;
    three.insights_agree_on(6 * WORDS);
    for uuid in [&mine[1], &mine[2], &mine[3], &mine[5], &mine[6], &mine[7]] { three.b.delete(uuid); }
    three.sync().await;
    three.insights_agree_on(0);
}

#[tokio::test]
async fn a_delete_can_arrive_before_its_dictation() {
    let three = Three::new();
    let uuid = three.a.say();
    three.a.say();
    sync(&three.a, &three.b).await;
    let old = engine::collect_ops(&three.a.db.lock().unwrap(), 0, false, 1000, &mut engine::SnapshotProgress::default()).unwrap().0;
    three.b.delete(&uuid);
    sync(&three.b, &three.c).await;
    assert_eq!(three.c.total(), WORDS);
    engine::apply_ops(&three.c.db.lock().unwrap(), &old).unwrap();
    three.sync().await;
    three.insights_agree_on(WORDS);
}

#[tokio::test]
async fn cleaning_up_old_history_is_not_a_delete() {
    let three = Three::new();
    let old = three.a.say();
    three.b.say();
    for device in [&three.a] { device.run_sql("UPDATE transcriptions SET created_at=datetime('now','-9 days'), activity_day=date('now','localtime','-9 days')"); }
    three.sync().await;
    three.agree_on(2 * WORDS);
    assert_eq!(three.b.clean_up(), 1);
    three.sync().await;
    three.agree_on(2 * WORDS);
    assert_eq!((three.a.count("SELECT COUNT(*) FROM transcriptions"), three.b.count("SELECT COUNT(*) FROM transcriptions"), three.c.count("SELECT COUNT(*) FROM deleted_words")), (2, 1, 0));
    // One that is still there on another device can be deleted there.
    three.c.delete(&old);
    three.sync().await;
    three.insights_agree_on(WORDS);
    // The counts of the cleaned up one do not come back either.
    assert_eq!(three.b.count("SELECT COUNT(*) FROM transcription_receipts"), 0);
}

#[tokio::test]
async fn a_delete_from_an_older_version_counts_for_everybody() {
    let three = Three::new();
    let (first, second) = (three.a.say(), three.a.say());
    three.sync().await;
    three.c.run_sql(&format!("UPDATE transcriptions SET created_at=datetime('now','-9 days') WHERE uuid='{second}'"));
    three.c.clean_up();
    // It only says which one, and it still counts the words itself.
    for uuid in [&first, &second] { three.a.delete(uuid); }
    three.a.run_sql("DELETE FROM deleted_words; DELETE FROM sync_log WHERE table_name='deleted_words'");
    sync(&three.a, &three.b).await;
    assert_eq!(three.b.total(), 0);
    three.sync().await;
    three.agree_on(0);
}

#[tokio::test]
async fn an_older_version_gets_the_numbers_it_can_read() {
    let mut old = Device::new(A);
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((3, 1));
    let new = Device::new(B);
    old.pair(&new);
    new.say();
    old.say();
    sync(&old, &new).await;
    assert_eq!((old.total(), new.total()), (2 * WORDS, 2 * WORDS));
    assert_eq!(new.count("SELECT COUNT(*) FROM sync_known_items WHERE item LIKE 'count:%' AND sent IS NOT NULL"), 0);
    assert_eq!(old.count("SELECT COUNT(*) FROM device_word_counters"), 0);
    assert_eq!(old.count("SELECT total_words FROM sync_remote_stats"), WORDS);
}

#[test]
fn counters_merge_the_same_way_in_any_order() {
    let values = [(0, 900, 9), (1, 700, 7), (1, 710, 7), (2, 600, 8), (2, 640, 8)];
    for first in 0..values.len() {
        let (device, other) = (Device::new(A), Device::new(B));
        for step in 0..2 * values.len() {
            let (epoch, words, fixes) = values[(first + step * 3) % values.len()];
            let (key, value) = if epoch == 0 { (format!("stats:{C}"), json!([words, fixes])) } else { (format!("count:{C}"), json!([epoch, words, fixes])) };
            device.hears(&other, &key, value);
        }
        assert_eq!(word_counts::other_counters(&device.db.lock().unwrap()).unwrap(), [word_counts::WordCounter { device_id: C.into(), epoch: 2, total_words: 640, dictionary_fixes: 8 }]);
    }
}

#[test]
fn a_device_gets_back_what_it_lost_but_never_an_old_mistake() {
    let (device, other) = (Device::new(A), Device::new(B));
    device.run_sql("UPDATE lifetime_stats SET total_words=500, epoch=2");
    device.hears(&other, &format!("stats:{A}"), json!([900, 0]));
    device.hears(&other, &format!("count:{A}"), json!([1, 900, 0]));
    device.hears(&other, &format!("count:{A}"), json!([2, -5, 0]));
    assert_eq!(device.total(), 500);
    // This device went back to older data, and the others know better.
    device.hears(&other, &format!("count:{A}"), json!([2, 560, 0]));
    assert_eq!(device.total(), 560);
}

#[test]
fn the_total_never_goes_below_zero() {
    let device = Device::new(A);
    let uuid = device.say();
    device.run_sql("UPDATE lifetime_stats SET total_words=3");
    device.delete(&uuid);
    assert_eq!(device.total(), 0);
}
