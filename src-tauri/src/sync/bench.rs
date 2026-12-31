//! One device for `scripts/sync-bench.mjs`. It runs the real `SyncManager` against a
//! temporary data directory and takes commands as JSON lines on stdin. The script puts two
//! of these in separate network namespaces and counts what crosses the link between them.

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::Manager;

use super::SyncManager;
use crate::data::db;
use crate::pipeline::{recording_fixture, state_fixture, DictationLifecycle, SharedState};
use crate::DbHandle;

const TRANSCRIPTION_MODEL: &str = "whisper-large-v3-turbo";
const CLEANUP_MODEL: &str = "openai/gpt-oss-120b";

fn now_us() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros() as u64
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

/// Sentences from a public-domain book, so compression meets ordinary English.
struct Corpus {
    sentences: Vec<String>,
    words: Vec<String>,
    position: usize,
}

impl Corpus {
    fn load(path: &str, start: usize) -> Self {
        let text = std::fs::read_to_string(path).expect("bench corpus");
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut sentences = Vec::new();
        let mut current = String::new();
        for word in flat.split(' ') {
            if !current.is_empty() { current.push(' '); }
            current.push_str(word);
            if word.ends_with(['.', '?', '!']) && word.len() > 3 {
                sentences.push(std::mem::take(&mut current));
            }
        }
        let mut seen = HashSet::new();
        let words = flat.split(' ')
            .map(|word| word.trim_matches(|c: char| !c.is_alphabetic()).to_string())
            .filter(|word| word.len() > 4 && word.chars().all(char::is_alphabetic) && seen.insert(word.to_lowercase()))
            .collect();
        Self { sentences, words, position: start }
    }

    /// What speech recognition heard, and the same text after cleanup.
    fn dictation(&mut self, random: &mut Random) -> (String, String) {
        let mut clean = String::new();
        let target = 12 + random.below(60);
        while clean.split(' ').count() < target {
            if !clean.is_empty() { clean.push(' '); }
            clean.push_str(&self.sentences[self.position % self.sentences.len()]);
            self.position += 1;
        }
        let raw = clean.split(' ').enumerate().map(|(index, word)| {
            if index > 0 && random.below(18) == 0 {
                format!("{} {word}", ["um,", "uh,", "you know,", "like,", "so"][random.below(5)])
            } else if random.below(12) == 0 {
                word.trim_end_matches([',', ';', ':']).to_string()
            } else {
                word.to_string()
            }
        }).collect::<Vec<_>>().join(" ");
        (raw, clean)
    }

    fn term(&self, index: usize) -> String {
        let word = &self.words[index * 7 % self.words.len()];
        format!("{}{}", word[..1].to_uppercase(), &word[1..])
    }
}

struct Bench {
    db: DbHandle,
    db_path: PathBuf,
    sync: SyncManager,
    corpus: Corpus,
    random: Random,
    terms: usize,
    /// Percent of dictations with a second cleanup request.
    retries: usize,
}

impl Bench {
    /// The writes one dictation makes in the pipeline, in the pipeline's order.
    fn dictate(&mut self, age_seconds: i64, app: Option<&str>) -> String {
        let (raw, clean) = self.corpus.dictation(&mut self.random);
        let words = raw.split_whitespace().count() as i64;
        let duration = words * 380 + self.random.below(900) as i64;
        let contexts = self.context_ids();
        let context = contexts[self.random.below(contexts.len())];
        let mut key = [0u8; 32];
        for chunk in key.chunks_mut(8) { chunk.copy_from_slice(&self.random.next().to_le_bytes()); }
        let key = key.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        if age_seconds < 86_400 {
            db::cleanup_cache_insert_new(&self.db, &format!("cleanup-v3:{key}"), &clean,
                &(chrono::Utc::now().naive_utc() + chrono::Duration::days(2)).format("%Y-%m-%d %H:%M:%S").to_string(), false).unwrap();
        }
        let api_used = format!("groq/{TRANSCRIPTION_MODEL};cleanup=groq/{CLEANUP_MODEL}");
        let created = (age_seconds > 0).then(|| (chrono::Utc::now().naive_utc() - chrono::Duration::seconds(age_seconds)).format("%Y-%m-%d %H:%M:%S").to_string());
        // Set along with the row, as in the app. Sync may read the row right after.
        self.db.lock().unwrap().execute_batch("CREATE TEMP TABLE IF NOT EXISTS backdated(raw_text TEXT, created_at TEXT);
            CREATE TEMP TRIGGER IF NOT EXISTS backdate AFTER INSERT ON main.transcriptions WHEN EXISTS(SELECT 1 FROM backdated WHERE raw_text=NEW.raw_text)
            BEGIN UPDATE transcriptions SET created_at=(SELECT created_at FROM backdated) WHERE id=NEW.id; END; DELETE FROM backdated;").unwrap();
        if let Some(created) = &created { self.db.lock().unwrap().execute("INSERT INTO backdated VALUES (?1,?2)", [&raw, created]).unwrap(); }
        let usual = ["firefox", "code", "slack", "org.gnome.Evolution"][self.random.below(4)];
        let mut entry = db::insert_transcription_with_metrics(&self.db, &raw, &clean, 0, duration, &api_used,
            Some(app.unwrap_or(usual)), Some(context), None, Some((0, 0))).unwrap();
        if let Some(created) = created { entry.created_at = created; }
        let mut calls = db::build_api_calls(entry.id, &entry.created_at, &api_used, duration, &raw, &clean);
        // Some cleanups needed a second try with another model.
        if self.random.below(100) < self.retries { calls.extend(calls.last().cloned().map(|call| db::ApiCall { model: "openai/gpt-oss-20b".into(), ..call })); }
        db::insert_api_calls(&self.db, &calls).unwrap();
        db::transcription_uuid(&self.db, entry.id).unwrap().unwrap()
    }

    fn context_ids(&self) -> Vec<i64> {
        let conn = self.db.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id FROM contexts ORDER BY is_everywhere, id").unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<Vec<i64>>>().unwrap();
        rows
    }

    fn seed(&mut self, contexts: usize, terms: usize, dictations: usize) {
        for index in 0..contexts {
            let term = self.corpus.term(5000 + index);
            let ctx = db::insert_context_returning(&self.db, &format!("{term} work"), Some("chat"), Some("formal"), None,
                Some(&self.corpus.sentences[index * 31 % self.corpus.sentences.len()].clone()), false).unwrap();
            db::assign_context_website(&self.db, ctx.id, &format!("{}.example", term.to_lowercase())).unwrap();
        }
        let ids = self.context_ids();
        for _ in 0..terms {
            let term = self.corpus.term(self.terms);
            // Half the words belong to the first Context, the one the script renames.
            let context = if self.terms % 2 == 0 { ids[0] } else { ids[self.terms % ids.len()] };
            self.terms += 1;
            let _ = db::insert_dictionary_entry_returning(&self.db, &term, None, Some(context));
        }
        let span = 24 * 86_400_i64;
        for index in 0..dictations {
            self.dictate(span - span * index as i64 / dictations.max(1) as i64 + 60, None);
        }
    }

    /// What stays of dictations that were deleted long ago: their numbers, without any text.
    fn old_receipts(&mut self, count: usize) {
        let conn = self.db.lock().unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        for index in 0..count {
            let words = 12 + self.random.below(60) as i64;
            tx.execute("INSERT INTO transcription_receipts(uuid, day, hour, context_uuid, words, spoken_words, duration_ms, counted) VALUES (?1, date('now', ?2), ?3, NULL, ?4, ?4, ?5, 1)",
                rusqlite::params![uuid::Uuid::new_v4().to_string(), format!("-{} days", 40 + index % 200), 8 + index as i64 % 12, words, words * 380]).unwrap();
        }
        tx.commit().unwrap();
    }

    /// Bytes this process has caused to be written to the disk, processor time, and memory.
    fn usage(&self) -> Value {
        let field = |file: &str, name: &str| std::fs::read_to_string(file).unwrap_or_default().lines()
            .find_map(|line| line.strip_prefix(name)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
        let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
        let ticks: u64 = stat.rsplit(')').next().unwrap_or("").split_whitespace().skip(11).take(2).filter_map(|part| part.parse::<u64>().ok()).sum();
        json!({ "written": field("/proc/self/io", "write_bytes:"), "cpu_ms": ticks * 10,
            "memory_kb": field("/proc/self/status", "VmRSS:"), "peak_kb": field("/proc/self/status", "VmHWM:"),
            "database": std::fs::metadata(&self.db_path).map_or(0, |file| file.len()) })
    }

    fn reader(&self) -> Connection {
        Connection::open_with_flags(&self.db_path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).unwrap()
    }

    fn run(&mut self, command: &Value) -> Value {
        let text = |key: &str| command[key].as_str().unwrap_or_default().to_string();
        let number = |key: &str| command[key].as_u64().unwrap_or_default() as usize;
        match command["cmd"].as_str().unwrap() {
            "info" => {
                let info = self.sync.device_info();
                json!({ "uuid": info.uuid, "port": info.port, "name": info.name, "has_page": true })
            }
            "seed" => {
                self.retries = number("retries");
                self.seed(number("contexts"), number("terms"), number("dictations"));
                self.old_receipts(number("receipts"));
                json!({})
            }
            // From here on, commits reach the disk as they do in the app. Test databases skip that.
            "measure" => {
                self.db.lock().unwrap().execute_batch("PRAGMA synchronous = FULL; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
                let _ = std::fs::write("/proc/self/clear_refs", "5");
                self.usage()
            }
            "usage" => self.usage(),
            // One word from the Sync page. The app repeats it every ten seconds.
            "page" => { tauri::async_runtime::block_on(self.sync.note_page(command["open"].as_bool().unwrap())); json!({}) }
            "pair" => {
                let code = match command["nearby"].as_str() {
                    Some(uuid) => tauri::async_runtime::block_on(self.sync.start_pairing(uuid.into())),
                    None => tauri::async_runtime::block_on(self.sync.pair_connection(&text("details"))),
                };
                match code { Ok(code) => json!({ "code": code }), Err(error) => json!({ "error": format!("{error:#}") }) }
            }
            "pair again" => match tauri::async_runtime::block_on(self.sync.pair_again(&text("uuid"))) {
                Ok(code) => json!({ "code": code }),
                Err(error) => json!({ "error": format!("{error:#}") }),
            },
            "accept" => {
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    let waiting = self.sync.snapshot().pairing.is_some_and(|pairing| pairing.phase == "awaiting_code");
                    if waiting || Instant::now() > deadline { break; }
                    std::thread::sleep(Duration::from_millis(20));
                }
                let started = now_us();
                match tauri::async_runtime::block_on(self.sync.respond_to_pairing(text("code"), true)) {
                    Ok(()) => json!({ "at": started }),
                    Err(error) => json!({ "at": started, "error": format!("{error:#}") }),
                }
            }
            "link" => match self.sync.link_through(&text("uuid")) { Ok(()) => json!({ "at": now_us() }), Err(error) => json!({ "error": format!("{error:#}") }) },
            "decline" => match self.sync.decline_link(&text("uuid")) { Ok(()) => json!({}), Err(error) => json!({ "error": format!("{error:#}") }) },
            "remove" => match tauri::async_runtime::block_on(self.sync.remove_device(text("uuid"))) { Ok(()) => json!({}), Err(error) => json!({ "error": format!("{error:#}") }) },
            "address" => match self.sync.set_peer_address(&text("uuid"), &text("address")) {
                Ok(()) => json!({}),
                Err(error) => json!({ "error": format!("{error:#}") }),
            },
            "rename" => {
                let id = self.context_ids()[0];
                let at = now_us();
                db::update_context(&self.db, id, &text("name")).unwrap();
                self.sync.mark_dirty();
                json!({ "at": at })
            }
            "word" => {
                let id = self.context_ids()[0];
                let at = now_us();
                db::insert_dictionary_entry_returning(&self.db, &text("term"), None, Some(id)).unwrap();
                self.sync.mark_dirty();
                json!({ "at": at })
            }
            "dictate" => {
                let count = number("count").max(1);
                let at = now_us();
                let mut last = String::new();
                for index in 0..count { last = self.dictate(if count > 1 { (count - index) as i64 } else { 0 }, command["app"].as_str()); }
                json!({ "at": at, "uuid": last })
            }
            // Opens a page that shows this app, and waits until its name and icon are there.
            "app" => {
                let started = Instant::now();
                loop {
                    let icon = self.sync.badges().show(&text("app"));
                    if let Some(name) = self.sync.badges().names().get(&text("app")) { return json!({ "at": now_us(), "name": name, "icon": icon.map(|png| png.len()) }); }
                    if started.elapsed() > Duration::from_millis(number("timeout_ms") as u64) { return json!({ "timeout": true }); }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            "delete" => {
                let conn = self.db.lock().unwrap();
                let id: i64 = conn.query_row("SELECT id FROM transcriptions WHERE uuid=?1", [text("uuid")], |r| r.get(0)).unwrap();
                drop(conn);
                let at = now_us();
                db::delete_history_entry(&self.db, id).unwrap();
                json!({ "at": at })
            }
            // Cleans up by itself what is older than the setting allows, as the app does.
            "retain" => { db::prune_transcriptions_older_than(&self.db, number("days") as i64).unwrap(); json!({}) }
            "export" => {
                let app = self.sync.inner.app.clone();
                match tauri::async_runtime::block_on(crate::commands::settings::export_data(app.clone(), app.state())) { Ok(path) => json!({ "path": path }), Err(error) => json!({ "error": error }) }
            }
            "import" => {
                let app = self.sync.inner.app.clone();
                match tauri::async_runtime::block_on(crate::commands::settings::import_data(app.clone(), app.state(), text("json"))) { Ok(done) => json!(done), Err(error) => json!({ "error": error }) }
            }
            "wait" => self.wait(&text("sql"), &text("value"), Duration::from_millis(number("timeout_ms") as u64)),
            "query" => {
                let conn = self.reader();
                let value: Value = conn.query_row(&text("sql"), [], |r| {
                    Ok(match r.get_ref(0)? {
                        rusqlite::types::ValueRef::Integer(value) => json!(value),
                        rusqlite::types::ValueRef::Text(value) => json!(String::from_utf8_lossy(value)),
                        _ => Value::Null,
                    })
                }).unwrap_or(Value::Null);
                json!({ "value": value })
            }
            "sync" => match tauri::async_runtime::block_on(self.sync.sync_now(None)) {
                Ok(()) => json!({}),
                Err(error) => json!({ "error": format!("{error:#}") }),
            },
            "status" => {
                let snapshot = self.sync.snapshot();
                let problem = snapshot.start_trouble.map(super::failure::Reason::as_str);
                let peers = snapshot.peers.into_iter()
                    .map(|peer| json!({ "uuid": peer.uuid, "introduced_by": peer.introduced_by, "state": peer.state, "reason": peer.reason, "error": peer.error, "last_sync_at": peer.last_sync_at, "route": peer.route, "catch_up": peer.catch_up }))
                    .collect::<Vec<_>>();
                json!({ "introductions": snapshot.introductions, "limits": self.sync.limits_used(), "problem": problem, "peers": peers, "nearby": snapshot.discovered.len(), "pairing": snapshot.pairing.map(|pairing| json!({ "phase": pairing.phase, "error": pairing.error })) })
            }
            "digest" => json!({ "digest": digest(&self.reader()) }),
            "set" => {
                let settings = crate::data::store::settings_handle(&self.sync.inner.app).unwrap();
                settings.save_value(text("key"), command["value"].clone()).unwrap();
                json!({})
            }
            // Speaking, as far as the other devices can tell. No microphone is opened.
            "speak" => {
                let state = self.sync.inner.app.state::<SharedState>();
                state.lock().unwrap().lifecycle = if command["on"] == true { recording_fixture() } else { DictationLifecycle::Idle };
                self.sync.monitor_muting();
                json!({ "at": now_us() })
            }
            // Read as text, because an older build has fewer fields and settings.
            "muting" => {
                let settings = crate::data::store::settings_snapshot(&self.sync.inner.app).unwrap();
                let peer = self.sync.snapshot().peers.into_iter().next().map(|peer| serde_json::to_value(peer).unwrap()).unwrap_or_default();
                json!({ "muted": crate::media::sound::is_muted_by_others(), "pauses": crate::media::sound::pauses_for_others(), "asks": settings.get("sync_muting_enabled"), "allows": settings.get("sync_mute_allowed"), "refused": peer["refuses_mute"], "by": self.sync.muted_by() })
            }
            // A click on the pill that says who muted this device.
            "unmute" => { self.sync.overrule_mutes(self.sync.next_mute()); json!({}) }
            "unpair" => match tauri::async_runtime::block_on(self.sync.remove_device(text("uuid"))) {
                Ok(()) => json!({}),
                Err(error) => json!({ "error": format!("{error:#}") }),
            },
            other => panic!("unknown bench command {other}"),
        }
    }

    /// Polls a separate read-only connection, so watching never holds the app's lock.
    fn wait(&self, sql: &str, value: &str, limit: Duration) -> Value {
        let conn = self.reader();
        let mut stmt = conn.prepare(sql).unwrap();
        let started = Instant::now();
        loop {
            let seen = stmt.query_row([value], |r| r.get::<_, bool>(0)).unwrap_or(false);
            if seen { return json!({ "at": now_us() }); }
            if started.elapsed() > limit { return json!({ "timeout": true }); }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// Everything a person would notice, without local row numbers.
fn digest(conn: &Connection) -> Value {
    let queries = [
        ("dictionary", "SELECT uuid||'|'||term||'|'||created_at FROM dictionary ORDER BY uuid"),
        ("contexts", "SELECT CASE WHEN is_everywhere THEN 'everywhere' ELSE uuid END||'|'||name||'|'||COALESCE(tone,'')||'|'||COALESCE(custom_instructions,'') FROM contexts ORDER BY 1"),
        ("membership", "SELECT CASE WHEN c.is_everywhere THEN 'everywhere' ELSE c.uuid END||'|'||d.uuid FROM dictionary_contexts dc JOIN contexts c ON c.id=dc.context_id JOIN dictionary d ON d.id=dc.dictionary_id ORDER BY 1"),
        ("history", "SELECT t.uuid||'|'||t.raw_text||'|'||t.clean_text||'|'||t.words||'|'||t.duration_ms||'|'||t.api_used||'|'||COALESCE(t.app_name,'')||'|'||COALESCE(CASE WHEN c.is_everywhere THEN 'everywhere' ELSE c.uuid END,'')||'|'||t.created_at FROM transcriptions t LEFT JOIN contexts c ON c.id=t.context_id ORDER BY t.uuid"),
        ("calls", "SELECT a.uuid||'|'||t.uuid||'|'||a.model||'|'||a.provider||'|'||a.task||'|'||a.audio_ms||'|'||a.input_chars||'|'||a.output_chars||'|'||a.created_at FROM api_calls a JOIN transcriptions t ON t.id=a.transcription_id ORDER BY a.uuid"),
        ("cache", "SELECT key||'|'||clean_text FROM cleanup_cache ORDER BY key"),
    ];
    let mut result = serde_json::Map::new();
    for (name, sql) in queries {
        let mut hash = Sha256::new();
        let mut rows = 0;
        let mut stmt = conn.prepare(sql).unwrap();
        let mut cursor = stmt.query([]).unwrap();
        while let Some(row) = cursor.next().unwrap() {
            hash.update(row.get::<_, String>(0).unwrap().as_bytes());
            hash.update(b"\n");
            rows += 1;
        }
        result.insert(name.into(), json!(format!("{rows}:{:x}", hash.finalize())[..24.min(rows.to_string().len() + 17)].to_string()));
    }
    Value::Object(result)
}

#[test]
#[ignore = "one device for scripts/sync-bench.mjs"]
fn device() {
    let root = PathBuf::from(std::env::var_os("VERENU_APP_DATA_DIR_OVERRIDE").expect("bench data directory"));
    std::fs::create_dir_all(&root).unwrap();
    // The log would count as written to disk, so it is only there when asked for.
    if std::env::var("RUST_LOG").is_ok_and(|level| level != "warn") { crate::system::logger::init_early(); }
    let settings = crate::data::store::SettingsHandle::empty_for_test(root.join("settings.json"));
    settings.set(crate::legal_consent::ACCEPTED_TERMS, json!(crate::legal_consent::TERMS_VERSION)).unwrap();
    settings.set(crate::legal_consent::ACCEPTED_PRIVACY, json!(crate::legal_consent::PRIVACY_VERSION)).unwrap();
    settings.set("transcription_language", json!("en")).unwrap();
    settings.set("cleanup_enabled", json!(true)).unwrap();
    settings.set("default_tone", json!("formal")).unwrap();
    settings.set("cleanup_intensity", json!("medium")).unwrap();
    crate::legal_consent::install_network_settings(settings.clone());

    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    let app = tauri::Builder::default().any_thread().build(context).unwrap();
    app.manage(settings);
    app.manage(state_fixture());
    let db_path = root.join("verenu.db");
    let db = db::open(&db_path).unwrap();
    super::store::ensure_self_identity(&db.lock().unwrap(), &std::env::var("VERENU_SYNC_BENCH_UUID").unwrap(), "Bench device").unwrap();
    let seed = std::env::var("VERENU_SYNC_BENCH_SEED").ok().and_then(|seed| seed.parse().ok()).unwrap_or(1);
    let corpus = Corpus::load(&std::env::var("VERENU_SYNC_BENCH_CORPUS").unwrap(), seed as usize * 997);
    let sync = SyncManager::start(app.handle().clone(), db.clone());
    app.manage(sync.clone());
    app.manage(db.clone());
    let deadline = Instant::now() + Duration::from_secs(20);
    while sync.device_info().port == 0 && sync.snapshot().start_trouble.is_none() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(10)); }
    let mut bench = Bench { db, db_path, sync, corpus, random: Random(seed), terms: seed as usize * 400, retries: 0 };

    let mut output = std::fs::File::create(std::env::var("VERENU_SYNC_BENCH_OUT").unwrap()).unwrap();
    writeln!(output, "{}", json!({ "ready": true })).unwrap();
    for line in std::io::stdin().lock().lines() {
        let command: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if command["cmd"] == "quit" { break; }
        let mut reply = bench.run(&command);
        reply["id"] = command["id"].clone();
        writeln!(output, "{reply}").unwrap();
    }
    // Skip the toolkit's teardown. The script removes the directory.
    std::process::exit(0);
}
