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
        let (handle, control) = link::control(Box::new(|| Some(Duration::from_millis(1))));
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
    let (left, control) = link::control(Box::new(|| None));
    let (_right, other) = link::control(Box::new(|| None));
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
