//! Two or more real databases joined by a pipe that counts bytes and can break.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::watch;

use super::catch_up::View;
use super::link::{self, Event, Handle};
use super::store as sync_store;
use super::tests::{count, pair_test_dbs, test_db, TestHost};
use crate::data::db;
use crate::DbHandle;

pub(super) const A: &str = "11111111-1111-4111-8111-111111111111";
pub(super) const B: &str = "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee";
pub(super) const C: &str = "77777777-7777-4777-8777-777777777777";

pub(super) struct Device {
    pub uuid: &'static str, pub db: DbHandle, pub host: Arc<TestHost>, pub changed: watch::Sender<u64>,
    /// A word this device adds the moment its next link is ready.
    when_ready: Arc<Mutex<Option<&'static str>>>,
}

impl Device {
    pub fn new(uuid: &'static str) -> Self {
        Self { uuid, db: test_db(uuid), host: Arc::new(TestHost::new(uuid)), changed: watch::channel(0).0, when_ready: Arc::default() }
    }

    pub fn pair(&self, other: &Device) { pair_test_dbs(&self.db, &other.db, self.uuid, other.uuid); }
    pub fn poke(&self) { self.changed.send_modify(|count| *count += 1); }

    pub fn dictate(&self, raw: &str, clean: &str) -> i64 {
        let used = "groq/whisper-large-v3-turbo;cleanup=groq/openai/gpt-oss-120b";
        let entry = db::insert_transcription_with_metrics(&self.db, raw, clean, 0, 6200, used, Some("slack"), None, None, Some((0, 0))).unwrap();
        db::insert_api_calls(&self.db, &db::build_api_calls(entry.id, &entry.created_at, used, 6200, raw, clean)).unwrap();
        self.poke();
        entry.id
    }

    pub fn word(&self, term: &str) { db::insert_dictionary_entry_returning(&self.db, term, None, None).unwrap(); self.poke(); }

    pub fn delete_dictation(&self, id: i64) { db::delete_history_entry(&self.db, id).unwrap(); self.poke(); }

    pub fn count(&self, sql: &str) -> i64 { count(&self.db.lock().unwrap(), sql) }

    /// Everything a person would notice, plus the stamps that decide later conflicts.
    pub fn contents(&self) -> Vec<String> {
        let conn = self.db.lock().unwrap();
        let mut rows = Vec::new();
        for sql in [
            "SELECT 'word '||uuid||term FROM dictionary",
            "SELECT 'context '||CASE WHEN is_everywhere THEN 'everywhere' ELSE uuid END||name||COALESCE(tone,'')||COALESCE(custom_instructions,'') FROM contexts",
            "SELECT 'member '||CASE WHEN c.is_everywhere THEN 'everywhere' ELSE c.uuid END||d.uuid FROM dictionary_contexts x JOIN contexts c ON c.id=x.context_id JOIN dictionary d ON d.id=x.dictionary_id",
            "SELECT 'dictation '||uuid||raw_text||clean_text||created_at||words FROM transcriptions",
            "SELECT 'call '||a.uuid||t.uuid||a.model||a.input_chars||a.output_chars FROM api_calls a JOIN transcriptions t ON t.id=a.transcription_id",
            "SELECT 'snippet '||uuid||trigger||expansion FROM snippets",
            "SELECT DISTINCT 'deleted '||row_uuid FROM sync_log WHERE table_name='user_deleted_transcription'",
            // A word both devices added is kept once. The copy that lost is gone on both, which one
            // side records as a delete and the other as an entry without a row.
            "SELECT 'stamp '||table_name||row_uuid||CASE WHEN table_name='dictionary' AND NOT EXISTS (SELECT 1 FROM dictionary WHERE uuid=l.row_uuid) THEN 'delete' ELSE op END||ts_ms||origin||origin_seq FROM sync_log l WHERE table_name IN ('dictionary','snippets','transcriptions','api_calls')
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
pub(super) struct Joined { pub(super) handles: [Handle; 2], bytes: Arc<[AtomicU64; 2]>, messages: Arc<AtomicUsize>, settled: watch::Receiver<[bool; 2]>, tasks: Vec<tokio::task::JoinHandle<anyhow::Result<()>>>, applied: Arc<Mutex<[usize; 2]>>,
    /// What each device showed of a big sync.
    seen: Arc<Mutex<[Vec<View>; 2]>> }

impl Joined {
    pub(super) fn total(&self) -> u64 { self.bytes.iter().map(|bytes| bytes.load(Ordering::SeqCst)).sum() }

    pub async fn flush(&self) {
        for _ in 0..2 { for handle in &self.handles { tokio::time::timeout(Duration::from_secs(60), handle.flush()).await.expect("flush timed out").unwrap(); } }
    }

    /// Waits a moment for the pipe to break, and closes the link if it holds.
    pub async fn breaks(mut self) {
        for task in &mut self.tasks { if let Ok(ended) = tokio::time::timeout(Duration::from_millis(500), &mut *task).await { let _ = ended.unwrap(); } else { self.handles[0].close(); let _ = task.await.unwrap(); } }
    }

    pub async fn close(self) {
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

pub(super) fn join_until(a: &Device, b: &Device, limit: u64) -> Joined {
    let (near, near_wire) = tokio::io::duplex(1 << 20);
    let (far, far_wire) = tokio::io::duplex(1 << 20);
    let bytes: Arc<[AtomicU64; 2]> = Arc::default();
    let messages = Arc::new(AtomicUsize::new(0));
    tokio::spawn(carry(near_wire, far_wire, limit, bytes.clone(), messages.clone()));
    let (settled_tx, settled) = watch::channel([false; 2]);
    let settled_tx = Arc::new(settled_tx);
    let applied = Arc::new(Mutex::new([0; 2]));
    let seen: Arc<Mutex<[Vec<View>; 2]>> = Arc::default();
    let mut handles = Vec::new();
    let mut tasks = Vec::new();
    for (index, (device, peer, stream)) in [(a, b, near), (b, a, far)].into_iter().enumerate() {
        let (handle, control) = link::control(Box::new(|| Some(Duration::from_millis(1))), link::Setup::default());
        handles.push(handle);
        let (db, host, peer, changed) = (device.db.clone(), device.host.clone(), peer.uuid, device.changed.subscribe());
        let (settled_tx, applied, seen) = (settled_tx.clone(), applied.clone(), seen.clone());
        let changed_tx = device.changed.clone();
        let when_ready = device.when_ready.clone();
        tasks.push(tokio::spawn(async move {
            link::run(&db, host.as_ref(), stream, peer, index == 0, changed, control, |event| match event {
                Event::Settled => { settled_tx.send_modify(|settled| settled[index] = true); }
                Event::Busy => { settled_tx.send_modify(|settled| settled[index] = false); }
                // The app notices every commit. Other links of this device then relay it.
                Event::Applied(summary) => { applied.lock().unwrap()[index] += summary.applied; changed_tx.send_modify(|count| *count += 1); }
                Event::CatchUp { view, .. } => seen.lock().unwrap()[index].push(view),
                Event::Letters(_) => changed_tx.send_modify(|count| *count += 1),
                Event::Ready => if let Some(term) = when_ready.lock().unwrap().take() { db::insert_dictionary_entry_returning(&db, term, None, None).unwrap(); }
            }).await
        }));
    }
    Joined { handles: handles.try_into().ok().unwrap(), bytes, messages, settled, tasks, applied, seen }
}

pub(super) fn join(a: &Device, b: &Device) -> Joined { join_until(a, b, u64::MAX) }

pub(super) const RAW: &str = "um, can we move the meeting to Thursday afternoon, I have another call at the same time";
pub(super) const CLEAN: &str = "Can we move the meeting to Thursday afternoon? I have another call at the same time.";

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
    assert!(bytes < 40, "a dictation took {bytes} bytes");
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
    assert!(link.total() < 80, "a reconnect took {} bytes", link.total());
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
    let mut limit = 300;
    loop {
        let link = join_until(&a, &b, limit);
        let finished = tokio::time::timeout(Duration::from_secs(20), async { for handle in &link.handles { handle.flush().await?; } anyhow::Ok(()) }).await.unwrap().is_ok();
        moved += link.total();
        link.handles[0].close();
        for task in link.tasks { let _ = task.await.unwrap(); }
        if finished { break; }
        cuts += 1;
        limit = limit * 6 / 5 + 37;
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
async fn after_a_dead_spot_the_newest_dictation_comes_first() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let removed = a.dictate("a dictation that is deleted later", CLEAN);
    let link = join(&a, &b);
    link.flush().await;
    // Nothing is awaited here, so the link sees all of this at once, as after a dead spot.
    for index in 0..300 { a.dictate(&format!("entry {index} {RAW} {}", index * 7919), CLEAN); }
    a.delete_dictation(removed);
    b.word("Gdynia");
    link.flush().await;
    assert_eq!(a.contents(), b.contents());
    assert_eq!(b.count("SELECT COUNT(*) FROM transcriptions"), 300);
    let place = |entry: &str| b.count(&format!("SELECT id FROM transcriptions WHERE raw_text LIKE '{entry} %'"));
    assert!(place("entry 299") < place("entry 0"), "the oldest came first");

    // The link is back to sending changes one by one, and a new one needs no greeting.
    let before = link.total();
    a.dictate(RAW, CLEAN);
    link.flush().await;
    assert!(link.total() - before < 60, "a dictation took {} bytes", link.total() - before);
    link.close().await;

    let link = join(&a, &b);
    link.flush().await;
    assert_eq!(*link.applied.lock().unwrap(), [0, 0], "nothing is sent twice");
    link.close().await;
}

#[tokio::test]
async fn a_change_between_the_greeting_and_the_first_page_is_not_lost() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..30 { a.word(&format!("Old{index}")); }
    *a.when_ready.lock().unwrap() = Some("Between");
    let link = join(&a, &b);
    link.flush().await;
    a.word("Later");
    link.flush().await;
    link.close().await;
    assert_eq!(b.count("SELECT COUNT(*) FROM dictionary WHERE term IN ('Between','Later')"), 2);
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_to_sync_now_waits_for_the_other_devices_history() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let link = join(&a, &b);
    link.flush().await;
    // Far more than one window, because random text hardly gets smaller.
    for _ in 0..600 { a.dictate(&std::array::from_fn::<_, 6, _>(|_| uuid::Uuid::new_v4().to_string()).join(" "), CLEAN); }
    while b.count("SELECT COUNT(*) FROM transcriptions") == 0 { tokio::time::sleep(Duration::from_millis(1)).await; }
    tokio::time::timeout(Duration::from_secs(20), link.handles[1].flush()).await.unwrap().unwrap();
    assert_eq!(b.count("SELECT COUNT(*) FROM transcriptions"), 600);
    link.close().await;
}

#[tokio::test]
async fn a_device_that_was_removed_meanwhile_gets_no_link() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    a.dictate(RAW, CLEAN);
    b.dictate(RAW, CLEAN);
    sync_store::remove_peer(&a.db.lock().unwrap(), B).unwrap();
    let link = join(&a, &b);
    for (task, expected) in link.tasks.into_iter().zip([Some("not paired with this device"), None]) {
        let error = tokio::time::timeout(Duration::from_secs(20), task).await.expect("the link went on").unwrap().unwrap_err();
        if let Some(expected) = expected { assert_eq!(error.to_string(), expected); }
    }
    assert_eq!((a.count("SELECT COUNT(*) FROM transcriptions"), b.count("SELECT COUNT(*) FROM transcriptions")), (1, 1));
}

#[tokio::test]
async fn nothing_passes_an_open_link_after_a_device_was_removed() {
    for removed_one_speaks in [true, false] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let link = join(&a, &b);
        link.flush().await;
        // As if the order to close the link came a moment later.
        sync_store::remove_peer(&a.db.lock().unwrap(), B).unwrap();
        if removed_one_speaks { b.dictate(RAW, CLEAN); } else { a.dictate(RAW, CLEAN); }
        let ended = tokio::time::timeout(Duration::from_secs(20), link.tasks.into_iter().next().unwrap()).await.expect("the link went on").unwrap();
        assert_eq!(ended.unwrap_err().to_string(), "not paired with this device");
        assert_eq!(a.count("SELECT COUNT(*) FROM transcriptions") + b.count("SELECT COUNT(*) FROM transcriptions"), 1);
    }
}

/// Two devices rename a Context and add a snippet to it. A third hears about both names
/// before it has either snippet, so both changes have to wait there.
#[tokio::test]
async fn of_two_waiting_versions_of_a_row_the_newer_one_wins() {
    let (a, b, c) = (Device::new(A), Device::new(B), Device::new(C));
    b.pair(&a);
    b.pair(&c);
    let shared = db::insert_context_returning(&a.db, "Shared", None, None, None, None, false).unwrap().id;
    for other in [&a, &c, &a] { let link = join(&b, other); link.flush().await; link.close().await; }
    let there = c.count("SELECT id FROM contexts WHERE name='Shared'");
    for (device, id, name, trigger) in [(&a, shared, "Older", "one"), (&c, there, "Newer", "two")] {
        db::insert_snippet_returning(&device.db, trigger, "text", "", Some(id)).unwrap();
        db::update_context(&device.db, id, name).unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let sent = |device: &Device| super::ledger::changes(&device.db.lock().unwrap(), B, 0, 1000).unwrap().0;
    let (from_a, from_c) = (sent(&a), sent(&c));
    let conn = b.db.lock().unwrap();
    for names in [true, false] {
        for (peer, ops) in [(C, &from_c), (A, &from_a)] {
            let ops = ops.iter().filter(|op| if names { op.table == "contexts" } else { op.table == "snippets" }).cloned().collect();
            super::ledger::apply(&conn, b.host.as_ref(), peer, ops).unwrap();
        }
        assert_eq!(count(&conn, "SELECT COUNT(*) FROM sync_waiting"), i64::from(names));
    }
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM contexts WHERE name='Newer'"), 1);
}

#[tokio::test]
async fn a_new_vocabulary_expiration_is_confirmed_by_the_other_device() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let link = join(&a, &b);
    link.flush().await;
    db::set_vocabulary_expiration(&a.db, Some(30)).unwrap();
    a.poke();
    link.flush().await;
    for (device, peer) in [(&a, B), (&b, A)] {
        let confirmed = "SELECT COUNT(*) FROM vocabulary_policy_peer p JOIN sync_setting_meta s ON s.key='vocabulary_expiration_policy' AND s.ts_ms=p.ts_ms AND s.origin=p.origin";
        assert_eq!(device.count(confirmed), 1, "{} waits for {peer}", device.uuid);
    }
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
    let waits = [LockWaits::watch(&a.db), LockWaits::watch(&b.db)];
    let started = std::time::Instant::now();
    if std::env::var("OLDER").is_ok() {
        older_session(&a, &b, u64::MAX).await;
        eprintln!("{rows} dictations, older protocol: {:?}", started.elapsed());
    } else {
        let link = join(&a, &b);
        link.handles[0].flush().await.unwrap();
        eprintln!("{rows} dictations: {:?}, {} bytes, {} messages", started.elapsed(), link.total(), link.messages.load(Ordering::SeqCst));
        link.close().await;
    }
    for (wait, side) in waits.into_iter().zip(["sending", "receiving"]) { eprintln!("{side}: the database made others wait at most {:?}", wait.longest()); }
}

/// Asks for the database again and again, as a dictation would, and keeps the longest wait.
struct LockWaits { done: Arc<std::sync::atomic::AtomicBool>, thread: std::thread::JoinHandle<Duration> }

impl LockWaits {
    fn watch(db: &DbHandle) -> Self {
        let (db, done) = (db.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let stop = done.clone();
        let thread = std::thread::spawn(move || {
            let mut longest = Duration::ZERO;
            while !stop.load(Ordering::SeqCst) {
                let started = std::time::Instant::now();
                drop(db.lock().unwrap());
                longest = longest.max(started.elapsed());
                std::thread::sleep(Duration::from_micros(300));
            }
            longest
        });
        Self { done, thread }
    }

    fn longest(self) -> Duration { self.done.store(true, Ordering::SeqCst); self.thread.join().unwrap() }
}

/// Bytes of one encrypted connection that carries the greeting and `extra`, each way.
async fn encrypted(connector: &tokio_rustls::TlsConnector, acceptor: &tokio_rustls::TlsAcceptor, a: &Device, b: &Device) -> [u64; 2] {
    let (near, near_wire) = tokio::io::duplex(1 << 20);
    let (far, far_wire) = tokio::io::duplex(1 << 20);
    let bytes: Arc<[AtomicU64; 2]> = Arc::default();
    tokio::spawn(carry(near_wire, far_wire, u64::MAX, bytes.clone(), Arc::default()));
    let (dialed, accepted) = tokio::join!(connector.connect(super::transport::server_name_for(b.uuid), near), acceptor.accept(far));
    let (dialed, accepted) = (dialed.unwrap(), accepted.unwrap());
    assert_eq!(dialed.get_ref().1.alpn_protocol(), Some(super::transport::LINK));
    assert!(dialed.get_ref().1.peer_certificates().is_some() && accepted.get_ref().1.peer_certificates().is_some(), "both sides must know who they talk to");
    let kind = dialed.get_ref().1.handshake_kind();
    let hands: Vec<u64> = bytes.iter().map(|bytes| bytes.load(Ordering::SeqCst)).collect();
    let (left, control) = link::control(Box::new(|| None), link::Setup::default());
    let (_right, other) = link::control(Box::new(|| None), link::Setup::default());
    let ((), _, _) = tokio::join!(
        async { left.flush().await.unwrap(); left.close(); },
        link::run(&a.db, a.host.as_ref(), dialed, b.uuid, true, a.changed.subscribe(), control, |_| {}),
        link::run(&b.db, b.host.as_ref(), accepted, a.uuid, false, b.changed.subscribe(), other, |_| {}),
    );
    let total = [bytes[0].load(Ordering::SeqCst), bytes[1].load(Ordering::SeqCst)];
    eprintln!("{kind:?}: handshake {hands:?}, with greeting and goodbye {total:?}");
    total
}

#[tokio::test]
async fn a_reconnect_resumes_the_encrypted_session() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let (own, other) = (super::identity::generate_for_tests(), super::identity::generate_for_tests());
    let connector = super::transport::tls_connector(super::transport::link_client_config(own.cert_der().clone(), own.tls_key()).unwrap());
    let acceptor = tokio_rustls::TlsAcceptor::from(super::transport::server_config(other.cert_der().clone(), other.tls_key()).unwrap());
    for _ in 0..3 { encrypted(&connector, &acceptor, &a, &b).await; }
}

/// Bytes from a change on `from` until `sql` holds on `to`, over a connection of its own.
async fn cost(from: &Device, to: &Device, change: impl FnOnce(), sql: &str) -> u64 {
    let link = join(from, to);
    link.flush().await;
    let before = link.total();
    change();
    from.poke();
    let started = std::time::Instant::now();
    while to.count(sql) == 0 { assert!(started.elapsed() < Duration::from_secs(5), "{sql} did not come true"); tokio::time::sleep(Duration::from_millis(2)).await; }
    tokio::time::sleep(Duration::from_millis(60)).await;
    let bytes = link.total() - before;
    link.close().await;
    bytes
}

#[tokio::test]
async fn an_edit_to_a_big_context_sends_only_the_edit() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let instructions = "Keep the greeting and the closing. Never use bullet points. Write numbers as digits and keep product names exactly as they are written in the vocabulary.";
    let context = db::insert_context_returning(&a.db, "Customer mail", None, Some("formal"), None, Some(instructions), false).unwrap().id;
    for index in 0..300 { db::insert_dictionary_entry_returning(&a.db, &format!("Term {index} {}", index * 7919 % 1000), None, Some(context)).unwrap(); }
    let link = join(&a, &b);
    link.flush().await;
    link.close().await;
    assert_eq!(a.contents(), b.contents());

    let renamed = cost(&a, &b, || { db::update_context(&a.db, context, "Client mail").unwrap(); }, "SELECT COUNT(*) FROM contexts WHERE name='Client mail'").await;
    let word = cost(&a, &b, || { db::insert_dictionary_entry_returning(&a.db, "Szczecin", None, Some(context)).unwrap(); },
        "SELECT COUNT(*) FROM dictionary d JOIN dictionary_contexts x ON x.dictionary_id=d.id WHERE d.term='Szczecin'").await;
    let theirs = b.count("SELECT id FROM contexts WHERE name='Client mail'");
    let back = cost(&b, &a, || { db::update_context(&b.db, theirs, "Mail to clients").unwrap(); }, "SELECT COUNT(*) FROM contexts WHERE name='Mail to clients'").await;
    eprintln!("on fresh connections: rename {renamed} bytes, word {word} bytes, rename from the other side {back} bytes");
    assert!(renamed < 45 && word < 60 && back < 45, "{renamed} {word} {back}");
    assert_eq!(a.contents(), b.contents());

    // Without the shared version, the other device asks for the row and gets it whole.
    b.db.lock().unwrap().execute("DELETE FROM sync_shapes", []).unwrap();
    let whole = cost(&a, &b, || { db::update_context(&a.db, context, "Work mail").unwrap(); }, "SELECT COUNT(*) FROM contexts WHERE name='Work mail'").await;
    eprintln!("asked for the whole row: {whole} bytes");
    assert_eq!(b.count("SELECT COUNT(*) FROM sync_wanted"), 0);
    assert_eq!(a.contents(), b.contents());
}

#[tokio::test]
async fn edits_that_cross_end_the_same_on_both_devices() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let context = db::insert_context_returning(&a.db, "Shared", None, None, None, Some("Use short sentences and plain words whenever that is possible."), false).unwrap().id;
    let link = join(&a, &b);
    link.flush().await;
    let theirs = b.count("SELECT id FROM contexts WHERE name='Shared'");
    for round in 0..12 {
        db::update_context(&a.db, context, &format!("From a {round}")).unwrap();
        db::insert_dictionary_entry_returning(&a.db, &format!("Aword{round}"), None, Some(context)).unwrap();
        db::update_context(&b.db, theirs, &format!("From b {round}")).unwrap();
        a.poke();
        b.poke();
        if round % 4 == 3 { link.flush().await; }
    }
    link.flush().await;
    assert_eq!(a.contents(), b.contents());
    link.close().await;
}

#[test]
fn new_rows_are_named_by_time_and_place_and_never_twice() {
    let a = Device::new(A);
    for index in 0..300 { a.dictate(&format!("{index} {RAW}"), CLEAN); a.word(&format!("Word{index}")); }
    let conn = a.db.lock().unwrap();
    for table in ["transcriptions", "api_calls", "dictionary"] {
        let ids: Vec<String> = conn.prepare(&format!("SELECT uuid FROM {table}")).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert!(ids.iter().all(|id| uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.get_version_num() == 8 && parsed.to_string() == *id) && id.ends_with("1111111111")), "{table}: {:?}", ids.first());
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), ids.len());
    }
    // Rows that are not logged would not move the log number on, so they are named at random.
    conn.execute("UPDATE sync_state SET applying=1", []).unwrap();
    for index in 0..50 { conn.execute("INSERT INTO dictionary(term) VALUES (?1)", [format!("quiet {index}")]).unwrap(); }
    let quiet = "SELECT COUNT(DISTINCT uuid) FROM dictionary WHERE term LIKE 'quiet %' AND uuid NOT LIKE '%1111111111'";
    assert_eq!(count(&conn, quiet), 50);
}

/// A repeatable stream of random numbers.
struct Chance(u64);

impl Chance {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % limit
    }
}

/// Something a person does on one device. Returns the dictation it deleted.
fn work(device: &Device, chance: &mut Chance, step: u64) -> Option<String> {
    let pick = |chance: &mut Chance, sql: &str| {
        let ids: Vec<i64> = device.db.lock().unwrap().prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        (!ids.is_empty()).then(|| ids[chance.below(ids.len() as u64) as usize])
    };
    let mut deleted = None;
    match chance.below(10) {
        0..=3 => { for part in 0..=chance.below(4) { device.dictate(&format!("step {step} part {part} {RAW}"), &format!("Step {step} part {part}. {CLEAN}")); } }
        4 => { let _ = db::insert_dictionary_entry_returning(&device.db, &format!("Word{}", chance.below(40)), None, None); }
        5 => { let _ = db::insert_context_returning(&device.db, &format!("Context {step}"), None, Some("formal"), None, Some("Write numbers as digits and never use bullet points."), false); }
        6 => if let Some(id) = pick(chance, "SELECT id FROM contexts WHERE NOT is_everywhere") { let _ = db::update_context(&device.db, id, &format!("Renamed {step}")); }
        7 => if let Some(id) = pick(chance, "SELECT id FROM contexts WHERE NOT is_everywhere") {
            if chance.below(4) == 0 { db::delete_context(&device.db, id).unwrap(); } else { let _ = db::insert_dictionary_entry_returning(&device.db, &format!("Word{}", chance.below(40)), None, Some(id)); }
        }
        8 => if let Some(id) = pick(chance, "SELECT id FROM dictionary") { db::delete_dictionary_entry(&device.db, id).unwrap(); }
        _ => if let Some(id) = pick(chance, "SELECT id FROM transcriptions") {
            deleted = Some(device.db.lock().unwrap().query_row("SELECT raw_text FROM transcriptions WHERE id=?1", [id], |r| r.get(0)).unwrap());
            device.delete_dictation(id);
        }
    }
    device.poke();
    deleted
}

/// One session of the older protocol, which a device falls back to, cut after `limit` bytes.
async fn older_session(a: &Device, b: &Device, limit: u64) {
    let (mut near, near_wire) = tokio::io::duplex(1 << 20);
    let (mut far, far_wire) = tokio::io::duplex(1 << 20);
    tokio::spawn(carry(near_wire, far_wire, limit, Arc::default(), Arc::default()));
    let peer = |device: &Device, other: &Device| sync_store::get_peer(&device.db.lock().unwrap(), other.uuid).unwrap().unwrap();
    let (to_b, to_a) = (peer(a, b), peer(b, a));
    let (left, right) = tokio::join!(
        async { let result = super::engine::run_session(&a.db, a.host.as_ref(), &mut near, true, &to_b).await; drop(near); result.is_ok() },
        async { let result = super::engine::run_session(&b.db, b.host.as_ref(), &mut far, false, &to_a).await; drop(far); result.is_ok() },
    );
    if left || right { a.poke(); b.poke(); }
}

/// Three devices work, and links between them open, break anywhere, and fall back to the
/// older protocol, all at random. `VERENU_SYNC_SEEDS=first..last` runs more of them.
#[tokio::test]
async fn three_devices_agree_after_random_work_and_random_cuts() {
    let seeds = std::env::var("VERENU_SYNC_SEEDS").ok().and_then(|range| { let (first, last) = range.split_once("..")?; Some(first.parse().ok()?..last.parse().ok()?) }).unwrap_or(0..2u64);
    for seed in seeds {
        let mut chance = Chance(seed);
        let devices = [Device::new(A), Device::new(B), Device::new(C)];
        let pairs = [(0, 1), (1, 2), (0, 2)];
        // Every other time, the first and the last device only know each other through the second.
        let pairs = &pairs[..if seed % 2 == 0 { 2 } else { 3 }];
        for &(a, b) in pairs { devices[a].pair(&devices[b]); }
        let mut links: Vec<Option<Joined>> = pairs.iter().map(|_| None).collect();
        let (mut made, mut deleted) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        for step in 0..60 {
            for turn in 0..=chance.below(2) { deleted.extend(work(&devices[chance.below(3) as usize], &mut chance, step * 3 + turn)); }
            for device in &devices {
                let conn = device.db.lock().unwrap();
                made.extend(conn.prepare("SELECT raw_text FROM transcriptions").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap));
            }
            let chosen = chance.below(pairs.len() as u64) as usize;
            let (a, b) = (&devices[pairs[chosen].0], &devices[pairs[chosen].1]);
            match chance.below(5) {
                0 | 1 => { if let Some(link) = links[chosen].take() { link.close().await; } links[chosen] = Some(join_until(a, b, 200 + chance.below(9000))); }
                2 => { if let Some(link) = links[chosen].take() { link.close().await; } older_session(a, b, 500 + chance.below(60_000)).await; }
                3 => tokio::time::sleep(Duration::from_millis(chance.below(12))).await,
                _ => {}
            }
        }
        for link in links.into_iter().flatten() { link.close().await; }
        // Two rounds, so that what the last pair learns also reaches the first.
        for &(a, b) in pairs.iter().chain(pairs) { let link = join(&devices[a], &devices[b]); link.flush().await; link.close().await; }
        let expected: Vec<String> = made.difference(&deleted).cloned().collect();
        let only = |x: &[String], y: &[String]| x.iter().filter(|row| !y.contains(row)).cloned().collect::<Vec<_>>();
        for device in &devices {
            let texts: Vec<String> = device.db.lock().unwrap().prepare("SELECT raw_text FROM transcriptions ORDER BY raw_text").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
            assert!(texts == expected, "seed {seed}: {} lacks {:#?}, has too much {:#?}, {} for {}", device.uuid, only(&expected, &texts), only(&texts, &expected), texts.len(), expected.len());
            assert_eq!(device.count("SELECT COUNT(*) FROM api_calls"), expected.len() as i64 * device.count("SELECT COALESCE(MAX(n),0) FROM (SELECT COUNT(*) n FROM api_calls GROUP BY transcription_id)"), "seed {seed}");
            // Two differences are older than the link and the same without it. A word that one device
            // removed and another used at the same time waits for the person's review on some devices.
            // A word that is gone may be remembered by its text alone.
            let shared = |device: &Device| device.contents().into_iter().filter(|row| !row.starts_with("member ") && !(row.starts_with("stamp dictionary") && row.contains("delete"))).collect::<Vec<_>>();
            let (mine, first) = (shared(device), shared(&devices[0]));
            assert!(mine == first, "seed {seed}: {} has {:#?}, the first has {:#?}", device.uuid, only(&mine, &first), only(&first, &mine));
        }
    }
}

/// An update that renames the link format must not end a pair. The two then use the JSON
/// messages, and each still sees the certificate it was paired with.
#[tokio::test]
async fn builds_with_other_link_formats_still_talk_and_know_each_other() {
    use super::transport::{client_config, link_client_config, peer_fingerprint, server_config, server_name_for, tls_connector, LINK};
    let (own, other) = (super::identity::generate_for_tests(), super::identity::generate_for_tests());
    let formats = |names: &[&[u8]]| names.iter().map(|name| name.to_vec()).collect::<Vec<_>>();
    // What an earlier, a later, and a build from before the link offer.
    for offered in [formats(&[b"s1", b"j"]), formats(&[b"s9", b"j"]), formats(&[])] {
        for we_dial in [true, false] {
            let mut client = Arc::unwrap_or_clone(if we_dial { link_client_config(own.cert_der().clone(), own.tls_key()) } else { client_config(own.cert_der().clone(), own.tls_key()) }.unwrap());
            let mut server = Arc::unwrap_or_clone(server_config(other.cert_der().clone(), other.tls_key()).unwrap());
            if we_dial { server.alpn_protocols = offered.clone() } else { client.alpn_protocols = offered.clone() }
            let (near, far) = tokio::io::duplex(1 << 16);
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
            let connector = tls_connector(Arc::new(client));
            let (dialed, accepted) = tokio::join!(connector.connect(server_name_for(B), near), acceptor.accept(far));
            let (dialed, accepted) = (dialed.unwrap(), accepted.unwrap());
            assert_ne!(dialed.get_ref().1.alpn_protocol(), Some(LINK));
            assert_ne!(accepted.get_ref().1.alpn_protocol(), Some(LINK));
            assert_eq!(peer_fingerprint(dialed.get_ref().1.peer_certificates().unwrap()).unwrap(), other.cert_fingerprint());
            assert_eq!(peer_fingerprint(accepted.get_ref().1.peer_certificates().unwrap()).unwrap(), own.cert_fingerprint());
        }
    }
}

/// The percentages one device showed, checked to never go back, and whether it said that it was done.
fn percents(views: &[View], from: u8) -> (Vec<u8>, bool) {
    let found: Vec<u8> = views.iter().filter(|view| !view.done).map(|view| view.percent.expect("the other device said how much there is")).collect();
    assert!(found.iter().all(|percent| *percent < 100) && std::iter::once(&from).chain(&found).is_sorted(), "from {from}: {found:?}");
    assert!(views.iter().rev().skip(1).all(|view| !view.done));
    (found, views.last().is_some_and(|view| view.done))
}

fn fill(device: &Device, dictations: usize) {
    for index in 0..dictations { device.dictate(&format!("entry {index} {RAW} {}", index * 7919), &format!("Entry {index}. {CLEAN}")); }
}

#[tokio::test]
async fn a_big_sync_shows_how_far_it_is_and_goes_on_after_a_cut() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    fill(&a, 1100);
    // One dictation makes two or three records, so this is over the limit.
    assert!(a.count("SELECT (SELECT COUNT(*) FROM transcriptions)+(SELECT COUNT(*) FROM api_calls)") >= i64::from(super::catch_up::BIG));
    fill(&b, 5);

    // About half of it.
    let limit = 5000;
    let link = join_until(&a, &b, limit);
    let seen = link.seen.clone();
    let cut = async { while link.bytes.iter().map(|bytes| bytes.load(Ordering::SeqCst)).sum::<u64>() < limit { tokio::time::sleep(Duration::from_millis(20)).await; } };
    tokio::time::timeout(Duration::from_secs(60), cut).await.expect("the link reaches its limit");
    link.breaks().await;
    let before = seen.lock().unwrap().clone();
    // The cut may come before the first device has written its first burst and says anything.
    let [_, last] = before.each_ref().map(|views| { let (found, done) = percents(views, 0); assert!(!done); found.last().copied() });
    let last = last.expect("something to see");
    assert!(last > 0);

    // A new link knows only what the database knows, as after a restart.
    let saved = catch_up_percent(&b);
    assert!(saved >= last, "{saved} after {last}");
    let link = join(&a, &b);
    link.flush().await;
    let seen = link.seen.lock().unwrap().clone();
    // The device that only sends saves less often, and counts again before it goes on.
    assert!(percents(&seen[0], 0).1);
    assert!(percents(&seen[1], last).1);
    assert_eq!(a.contents(), b.contents());

    // The rest of the day is quiet.
    link.seen.lock().unwrap().iter_mut().for_each(Vec::clear);
    for index in 0..60 { a.dictate(&format!("later {index}"), CLEAN); }
    link.flush().await;
    assert!(link.seen.lock().unwrap().iter().all(Vec::is_empty));
    link.close().await;

    // Pairing again: both have all of it, so nothing is shown.
    for (device, other) in [(&a, B), (&b, A)] { sync_store::remove_peer(&device.db.lock().unwrap(), other).unwrap(); }
    a.pair(&b);
    for (device, other) in [(&a, B), (&b, A)] { super::ledger::forget(&device.db.lock().unwrap(), other).unwrap(); }
    let link = join(&a, &b);
    link.flush().await;
    assert!(link.seen.lock().unwrap().iter().all(Vec::is_empty), "{:?}", link.seen.lock().unwrap());
    assert!(link.total() < 2000, "{} bytes", link.total());
    link.close().await;
}

fn catch_up_percent(device: &Device) -> u8 {
    let peer = if device.uuid == A { B } else { A };
    super::catch_up::load(&device.db.lock().unwrap(), peer).unwrap().view().unwrap().percent.unwrap()
}

#[tokio::test]
async fn a_device_that_does_not_say_how_much_is_left_gets_no_percent() {
    let (mut a, b) = (Device::new(A), Device::new(B));
    // B takes A for a version that would not understand the number, so it does not send one.
    let mut older = TestHost::new(A);
    older.set_data_versions((2, 1));
    a.host = Arc::new(older);
    a.pair(&b);
    fill(&b, 1200);
    let link = join(&a, &b);
    link.flush().await;
    let seen = link.seen.lock().unwrap().clone();
    let (last, views) = seen[0].split_last().expect("something to see");
    assert!(last.done && !views.is_empty());
    assert!(views.iter().all(|view| view.percent.is_none() && view.records >= super::catch_up::BIG), "{views:?}");
    assert!(percents(&seen[1], 0).1, "the device that sends knows");
    assert_eq!(a.contents(), b.contents());
    link.close().await;
}

/// What is counted is what is sent, from any place on.
#[test]
fn the_count_agrees_with_what_is_sent() {
    let a = Device::new(A);
    a.pair(&Device::new(B));
    fill(&a, 40);
    for word in ["Gdynia", "Sopot", "Oliwa"] { a.word(word); }
    for id in [3, 9] { a.delete_dictation(id); }
    let conn = a.db.lock().unwrap();
    let mut place = super::ledger::Backfill::new(0, super::ledger::log_head(&conn).unwrap());
    let mut lefts = vec![place.left(&conn, B).unwrap()];
    let mut sent = Vec::new();
    while !place.done() {
        let mut next = place;
        sent.push(next.next(&conn, B, 7).unwrap().len() as u32);
        place = next;
        lefts.push(place.left(&conn, B).unwrap());
    }
    assert_eq!(lefts.last(), Some(&0));
    // An entry whose row is gone is counted and not sent. The first page also has the Context that
    // every device starts with, which is in no log.
    for (index, pair) in lefts.windows(2).enumerate() { assert!((pair[0] - pair[1]).abs_diff(sent[index]) <= 1, "page {index}: {sent:?} of {lefts:?}"); }
}
