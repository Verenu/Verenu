//! Two or more real databases joined by a pipe that counts bytes and can break.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::watch;

use super::link::{self, Event, Handle};
use super::store as sync_store;
use super::tests::{count, pair_test_dbs, test_db, TestHost};
use crate::data::db;
use crate::DbHandle;

const A: &str = "11111111-1111-4111-8111-111111111111";
const B: &str = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";
const C: &str = "77777777-7777-4777-8777-777777777777";

struct Device { uuid: &'static str, db: DbHandle, host: Arc<TestHost>, changed: watch::Sender<u64> }

impl Device {
    fn new(uuid: &'static str) -> Self {
        Self { uuid, db: test_db(uuid), host: Arc::new(TestHost::new(uuid)), changed: watch::channel(0).0 }
    }

    fn pair(&self, other: &Device) { pair_test_dbs(&self.db, &other.db, self.uuid, other.uuid); }
    fn poke(&self) { self.changed.send_modify(|count| *count += 1); }

    fn dictate(&self, raw: &str, clean: &str) -> i64 {
        let used = "groq/whisper-large-v3-turbo;cleanup=groq/openai/gpt-oss-120b";
        let entry = db::insert_transcription_with_metrics(&self.db, raw, clean, 0, 6200, used, Some("slack"), None, None, Some((0, 0))).unwrap();
        db::insert_api_calls(&self.db, &db::build_api_calls(entry.id, &entry.created_at, used, 6200, raw, clean)).unwrap();
        self.poke();
        entry.id
    }

    fn word(&self, term: &str) { db::insert_dictionary_entry_returning(&self.db, term, None, None).unwrap(); self.poke(); }

    fn delete_dictation(&self, id: i64) { db::delete_history_entry(&self.db, id).unwrap(); self.poke(); }

    fn count(&self, sql: &str) -> i64 { count(&self.db.lock().unwrap(), sql) }

    /// Everything a person would notice, plus the stamps that decide later conflicts.
    fn contents(&self) -> Vec<String> {
        let conn = self.db.lock().unwrap();
        let mut rows = Vec::new();
        for sql in [
            "SELECT 'word '||uuid||term FROM dictionary",
            "SELECT 'context '||CASE WHEN is_everywhere THEN 'everywhere' ELSE uuid END||name||COALESCE(tone,'')||COALESCE(custom_instructions,'') FROM contexts",
            "SELECT 'member '||CASE WHEN c.is_everywhere THEN 'everywhere' ELSE c.uuid END||d.uuid FROM dictionary_contexts x JOIN contexts c ON c.id=x.context_id JOIN dictionary d ON d.id=x.dictionary_id",
            "SELECT 'dictation '||uuid||raw_text||clean_text||created_at||words FROM transcriptions",
            "SELECT 'call '||a.uuid||t.uuid||a.model||a.input_chars||a.output_chars FROM api_calls a JOIN transcriptions t ON t.id=a.transcription_id",
            "SELECT 'snippet '||uuid||trigger||expansion FROM snippets",
            "SELECT 'stamp '||table_name||row_uuid||op||ts_ms||origin||origin_seq FROM sync_log l WHERE table_name IN ('dictionary','snippets','transcriptions','api_calls','user_deleted_transcription')
               AND seq=(SELECT MAX(seq) FROM sync_log n WHERE n.table_name=l.table_name AND n.row_uuid=l.row_uuid)
               AND NOT (table_name IN ('transcriptions','api_calls') AND NOT EXISTS (SELECT 1 FROM transcriptions WHERE uuid=l.row_uuid UNION SELECT 1 FROM api_calls WHERE uuid=l.row_uuid))",
        ] {
            let mut statement = conn.prepare(sql).unwrap();
            rows.extend(statement.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap));
        }
        rows.sort();
        rows
    }
}

/// A running link between two devices.
struct Joined { handles: [Handle; 2], bytes: Arc<[AtomicU64; 2]>, messages: Arc<AtomicUsize>, settled: watch::Receiver<[bool; 2]>, tasks: Vec<tokio::task::JoinHandle<anyhow::Result<()>>>, applied: Arc<Mutex<[usize; 2]>> }

impl Joined {
    fn total(&self) -> u64 { self.bytes.iter().map(|bytes| bytes.load(Ordering::SeqCst)).sum() }

    async fn flush(&self) {
        for _ in 0..2 { for handle in &self.handles { tokio::time::timeout(Duration::from_secs(20), handle.flush()).await.expect("flush timed out").unwrap(); } }
    }

    async fn close(self) {
        self.handles[0].close();
        for task in self.tasks { let _ = task.await.unwrap(); }
    }
}

/// Copies bytes until `limit` have passed in both directions together, then drops both ends.
async fn carry(mut from: DuplexStream, mut to: DuplexStream, limit: u64, bytes: Arc<[AtomicU64; 2]>, messages: Arc<AtomicUsize>) {
    let mut buffers = [[0u8; 512], [0u8; 512]];
    let [left, right] = &mut buffers;
    loop {
        let used: u64 = bytes.iter().map(|bytes| bytes.load(Ordering::SeqCst)).sum();
        let room = usize::try_from(limit - used).unwrap().min(512);
        if room == 0 { return; }
        tokio::select! {
            read = from.read(&mut left[..room]) => { let Ok(n @ 1..) = read else { return }; messages.fetch_add(1, Ordering::SeqCst); bytes[0].fetch_add(n as u64, Ordering::SeqCst); if to.write_all(&left[..n]).await.is_err() { return; } }
            read = to.read(&mut right[..room]) => { let Ok(n @ 1..) = read else { return }; messages.fetch_add(1, Ordering::SeqCst); bytes[1].fetch_add(n as u64, Ordering::SeqCst); if from.write_all(&right[..n]).await.is_err() { return; } }
        }
    }
}

fn join_until(a: &Device, b: &Device, limit: u64) -> Joined {
    let (near, near_wire) = tokio::io::duplex(1 << 20);
    let (far, far_wire) = tokio::io::duplex(1 << 20);
    let bytes: Arc<[AtomicU64; 2]> = Arc::default();
    let messages = Arc::new(AtomicUsize::new(0));
    tokio::spawn(carry(near_wire, far_wire, limit, bytes.clone(), messages.clone()));
    let (settled_tx, settled) = watch::channel([false; 2]);
    let settled_tx = Arc::new(settled_tx);
    let applied = Arc::new(Mutex::new([0; 2]));
    let mut handles = Vec::new();
    let mut tasks = Vec::new();
    for (index, (device, peer, stream)) in [(a, b, near), (b, a, far)].into_iter().enumerate() {
        let (handle, control) = link::control();
        handles.push(handle);
        let (db, host, peer, changed) = (device.db.clone(), device.host.clone(), peer.uuid, device.changed.subscribe());
        let (settled_tx, applied) = (settled_tx.clone(), applied.clone());
        let changed_tx = device.changed.clone();
        tasks.push(tokio::spawn(async move {
            link::run(&db, host.as_ref(), stream, peer, index == 0, changed, control, |event| match event {
                Event::Settled => { settled_tx.send_modify(|settled| settled[index] = true); }
                Event::Busy => { settled_tx.send_modify(|settled| settled[index] = false); }
                // The app notices every commit. Other links of this device then relay it.
                Event::Applied(summary) => { applied.lock().unwrap()[index] += summary.applied; changed_tx.send_modify(|count| *count += 1); }
                Event::Ready => {}
            }).await
        }));
    }
    Joined { handles: handles.try_into().ok().unwrap(), bytes, messages, settled, tasks, applied }
}

fn join(a: &Device, b: &Device) -> Joined { join_until(a, b, u64::MAX) }

const RAW: &str = "um, can we move the meeting to Thursday afternoon, I have another call at the same time";
const CLEAN: &str = "Can we move the meeting to Thursday afternoon? I have another call at the same time.";

#[tokio::test]
async fn first_link_exchanges_everything_and_later_changes_stay_tiny() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..30 { a.dictate(&format!("dictation number {index} {RAW}"), &format!("Dictation number {index}. {CLEAN}")); }
    a.word("Kowalski");
    b.word("Szczecin");
    let link = join(&a, &b);
    link.flush().await;
    assert_eq!(a.contents(), b.contents());
    assert_eq!(b.count("SELECT COUNT(*) FROM transcriptions"), 30);

    // One dictation, from saved to visible, including the word count it changes.
    let before = link.total();
    let messages = link.messages.load(Ordering::SeqCst);
    a.dictate(RAW, CLEAN);
    while b.count("SELECT COUNT(*) FROM api_calls") < 62 { tokio::time::sleep(Duration::from_millis(2)).await; }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (bytes, messages) = (link.total() - before, link.messages.load(Ordering::SeqCst) - messages);
    eprintln!("one dictation: {bytes} bytes in {messages} messages");
    assert!(bytes < 120, "a dictation took {bytes} bytes");
    assert_eq!(messages, 1, "nothing should come back");

    let before = link.total();
    b.word("Gdynia");
    while a.count("SELECT COUNT(*) FROM dictionary WHERE term='Gdynia'") == 0 { tokio::time::sleep(Duration::from_millis(2)).await; }
    tokio::time::sleep(Duration::from_millis(100)).await;
    eprintln!("one word: {} bytes", link.total() - before);
    assert!(*link.settled.borrow() == [true, true]);
    assert_eq!(a.contents(), b.contents());

    // This pipe is fast, so the cleanup cache travels as well.
    db::cleanup_cache_insert_new(&a.db, &format!("cleanup-v3:{}", "ab".repeat(32)), CLEAN, "2999-01-01 00:00:00", false).unwrap();
    a.poke();
    let started = std::time::Instant::now();
    while b.count("SELECT COUNT(*) FROM cleanup_cache") == 0 { assert!(started.elapsed() < Duration::from_secs(5), "the cache did not arrive"); tokio::time::sleep(Duration::from_millis(2)).await; }
    link.flush().await;
    link.close().await;

    // A reconnect with nothing new is only the greeting.
    let link = join(&a, &b);
    link.flush().await;
    eprintln!("reconnect: {} bytes", link.total());
    assert!(link.total() < 160, "a reconnect took {} bytes", link.total());
    assert_eq!(*link.applied.lock().unwrap(), [0, 0]);
    link.close().await;
}

#[tokio::test]
async fn a_transfer_cut_anywhere_continues_without_loss_or_repeats() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..400 { a.dictate(&format!("entry {index} {RAW} {}", index * 7919), &format!("Entry {index}. {CLEAN} {}", index * 7919)); }
    for index in 0..40 { b.dictate(&format!("other {index} {RAW}"), &format!("Other {index}. {CLEAN}")); a.word(&format!("Word{index}")); }
    let mut moved = 0;
    let mut cuts = 0;
    let mut limit = 700;
    loop {
        let link = join_until(&a, &b, limit);
        let finished = tokio::time::timeout(Duration::from_secs(20), async { for handle in &link.handles { handle.flush().await?; } anyhow::Ok(()) }).await.unwrap().is_ok();
        moved += link.total();
        link.handles[0].close();
        for task in link.tasks { let _ = task.await.unwrap(); }
        if finished { break; }
        cuts += 1;
        limit = limit * 5 / 4 + 37;
        // Work goes on between attempts.
        if cuts % 3 == 0 { a.dictate(&format!("late {cuts} {RAW}"), CLEAN); }
        if cuts == 5 { let id = a.count("SELECT id FROM transcriptions ORDER BY id DESC LIMIT 1"); a.delete_dictation(id); }
    }
    assert!(cuts > 5, "only {cuts} cuts");
    let link = join(&a, &b);
    link.flush().await;
    assert_eq!(a.contents(), b.contents());
    link.close().await;

    let (c, d) = (Device::new(A), Device::new(B));
    c.pair(&d);
    for index in 0..400 { c.dictate(&format!("entry {index} {RAW} {}", index * 7919), &format!("Entry {index}. {CLEAN} {}", index * 7919)); }
    let link = join(&c, &d);
    link.flush().await;
    eprintln!("cut {cuts} times: {moved} bytes, 400 dictations uncut: {} bytes", link.total());
    link.close().await;
}

#[tokio::test]
async fn deletes_stay_deleted_and_travel_through_a_third_device() {
    let (a, b, c) = (Device::new(A), Device::new(B), Device::new(C));
    a.pair(&b);
    b.pair(&c);
    let id = a.dictate(RAW, CLEAN);
    a.word("Relay");
    let (left, right) = (join(&a, &b), join(&b, &c));
    left.flush().await;
    right.flush().await;
    assert_eq!(a.contents(), c.contents());
    // Taken offline, the third device keeps the dictation until it hears about the delete.
    right.close().await;
    a.delete_dictation(id);
    let word = a.count("SELECT id FROM dictionary WHERE term='Relay'");
    db::delete_dictionary_entry(&a.db, word).unwrap();
    a.poke();
    left.flush().await;
    left.close().await;
    assert_eq!(c.count("SELECT COUNT(*) FROM transcriptions"), 1);
    let right = join(&c, &b);
    right.flush().await;
    right.close().await;
    let left = join(&b, &a);
    left.flush().await;
    left.close().await;
    for device in [&a, &b, &c] {
        assert_eq!(device.count("SELECT COUNT(*) FROM transcriptions"), 0);
        assert_eq!(device.count("SELECT COUNT(*) FROM dictionary"), 0);
    }
    assert_eq!(a.contents(), c.contents());
}

#[tokio::test]
async fn a_restored_backup_gets_back_what_it_lost() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    a.word("Before");
    let link = join(&a, &b);
    link.flush().await;
    link.close().await;
    let backup = tempfile_path();
    a.db.lock().unwrap().execute("VACUUM INTO ?1", [&backup]).unwrap();
    a.word("After");
    a.dictate(RAW, CLEAN);
    let link = join(&a, &b);
    link.flush().await;
    link.close().await;
    assert_eq!(a.contents(), b.contents());

    let mut restored = Device::new(A);
    restored.db = db::open(&backup).unwrap();
    assert_eq!(restored.count("SELECT COUNT(*) FROM dictionary"), 1);
    restored.word("Newer");
    let link = join(&restored, &b);
    link.flush().await;
    link.close().await;
    assert_eq!(restored.count("SELECT COUNT(*) FROM dictionary"), 3);
    assert_eq!(restored.contents(), b.contents());
    drop(restored);
    let _ = std::fs::remove_file(backup);
}

fn tempfile_path() -> String {
    std::env::temp_dir().join(format!("verenu-link-{}.db", uuid::Uuid::new_v4())).to_string_lossy().into_owned()
}

#[tokio::test]
async fn versions_that_do_not_fit_end_the_link_with_a_reason() {
    let (a, mut b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    a.word("Kept");
    let mut newer = TestHost::new(B);
    newer.set_data_versions((9, 9));
    b.host = Arc::new(newer);
    let mut link = join(&a, &b);
    let errors: Vec<String> = { let mut errors = Vec::new(); for task in link.tasks.drain(..) { errors.push(task.await.unwrap().unwrap_err().to_string()); } errors };
    assert!(errors[0].contains("on this device is too old"), "{errors:?}");
    assert_eq!(b.count("SELECT COUNT(*) FROM dictionary"), 0);
    let _ = sync_store::list_peers(&a.db.lock().unwrap()).unwrap();
}

/// Time and bytes of a first pairing. Run it by hand, for example under a profiler.
#[tokio::test]
#[ignore = "measurement"]
async fn first_pairing_speed() {
    let rows = std::env::var("ROWS").ok().and_then(|rows| rows.parse().ok()).unwrap_or(1000);
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..rows { a.dictate(&format!("entry {index} {RAW} {}", index * 7919), &format!("Entry {index}. {CLEAN} {}", index * 7919)); }
    let started = std::time::Instant::now();
    let link = join(&a, &b);
    link.handles[0].flush().await.unwrap();
    eprintln!("{rows} dictations: {:?}, {} bytes, {} messages", started.elapsed(), link.total(), link.messages.load(Ordering::SeqCst));
    link.close().await;
}
