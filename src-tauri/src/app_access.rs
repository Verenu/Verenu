//! Apps the user has allowed to use Verenu. Shared by the desktop API and Android.
#![cfg_attr(target_os = "android", allow(dead_code))]
use serde::Serialize;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

pub(crate) const DICTATION: &str = "dictation";

pub(crate) const SCOPES: &[&str] = &[
    "metadata", "history_text", "settings_write", "context_write", "library_write", "destructive", "diagnostics", "provider_calls", "credentials", "integrations", DICTATION,
];

pub(crate) const KIND_AGENT: &str = "agent";
pub(crate) const KIND_APP: &str = "app";
pub(crate) const KIND_BROWSER_APP: &str = "browser_app";
pub(crate) const KIND_ANDROID_APP: &str = "android_app";
const KINDS: &[&str] = &[KIND_AGENT, KIND_APP, KIND_BROWSER_APP, KIND_ANDROID_APP];

pub(crate) const AGENT_NAME: &str = "Agent";
pub(crate) const MAX_GRANTS: usize = 128;
const MAX_NAME_CHARS: usize = 40;
const TOUCH_INTERVAL_MS: i64 = 60_000;

/// SHA-256 of the bearer token, or on Android of package name and signing certificate.
pub(crate) type Digest = [u8; 32];

#[derive(Clone, Debug)]
pub(crate) struct Grant {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) scopes: Vec<String>,
    pub(crate) persistent: bool,
    created_at: Option<i64>,
    last_used_at: Option<i64>,
    expires_at: Option<i64>,
    expires: Option<Instant>,
}

impl Grant {
    pub(crate) fn allows(&self, scope: &str) -> bool {
        self.scopes.iter().any(|granted| granted == scope)
    }
}

/// Access until a certain time is never on disk. This is for the next copy of the same process.
#[cfg(lean_tray)]
#[derive(Debug, serde::Deserialize, Serialize)]
pub(crate) struct Kept {
    digest: Digest,
    id: String,
    name: String,
    kind: String,
    scopes: Vec<String>,
    created_at: Option<i64>,
    last_used_at: Option<i64>,
    expires_at: i64,
    left_ms: u64,
}

pub(crate) struct NewGrant {
    pub(crate) digest: Digest,
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) scopes: Vec<String>,
    /// `None` survives restarts until it is revoked.
    pub(crate) lifetime: Option<Duration>,
}

/// Times are Unix milliseconds. `created_at` is null for grants made before it was recorded.
#[derive(Serialize, Debug)]
pub struct AccessEntry {
    id: String,
    name: String,
    kind: String,
    scopes: Vec<String>,
    persistent: bool,
    created_at: Option<i64>,
    last_used_at: Option<i64>,
    expires_at: Option<i64>,
    recording: bool,
}

struct Store {
    grants: HashMap<Digest, Grant>,
    /// Ids of revoked grants whose row is still on disk. They stay refused in this run.
    undeleted: HashMap<Digest, String>,
    recording: Option<String>,
    database: rusqlite::Connection,
}

#[derive(Clone)]
pub(crate) struct AppAccess(Arc<Mutex<Store>>);

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Hidden characters, the separator the pill uses, and stacked accents. Burmese and other
/// scripts write three or four marks in a row, so they get a higher limit.
static MISLEADING_NAME: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(concat!(
        r"[\p{C}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{2800}·]",
        r"|[\p{Latin}\p{Greek}\p{Cyrillic}\p{Common}]\p{M}{3}|\p{M}{6}",
    ))
    .expect("valid pattern")
});

/// Trims a display name and rejects one that could mislead in a dialog or on the pill.
pub(crate) fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    ((1..=MAX_NAME_CHARS).contains(&name.chars().count())
        && !MISLEADING_NAME.is_match(name)
        && !looks_like_verenu(name))
        .then(|| name.to_owned())
}

fn looks_like_verenu(name: &str) -> bool {
    let decomposed = icu_normalizer::DecomposingNormalizerBorrowed::new_nfkd().normalize(name).into_owned();
    // Capitals that stop looking like a Latin letter, or do not change, in lower case.
    let capital = |c| match c {
        'Ν' | 'ꓠ' => 'n',
        'Ꮩ' | 'Ꮴ' | 'ꓦ' => 'v',
        'Ꭼ' | 'ꓰ' => 'e',
        'Ꭱ' | 'Ꮢ' | 'ꓣ' => 'r',
        'Ꮜ' | 'ꓴ' => 'u',
        other => other,
    };
    decomposed.chars().map(capital).flat_map(char::to_lowercase).filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .map(|c| match c {
            'ν' | 'ѵ' | 'ᴠ' => 'v',
            'е' | 'ε' | 'є' | 'ҽ' | 'ɛ' | 'ᴇ' => 'e',
            'г' | 'ᴦ' | 'ʀ' | 'ɾ' => 'r',
            'п' | 'η' | 'ո' | 'ռ' | 'ɴ' => 'n',
            'υ' | 'ս' | 'ц' | 'ʋ' | 'ᴜ' => 'u',
            other => other,
        })
        .collect::<String>()
        .contains("verenu")
}

fn open_database(path: &Path) -> anyhow::Result<rusqlite::Connection> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path)?;
        let metadata = file.metadata()?;
        anyhow::ensure!(metadata.is_file() && metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o077 == 0 && metadata.nlink() == 1, "Agent grant database is not private");
    }
    Ok(rusqlite::Connection::open(path)?)
}

fn migrate(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch("CREATE TABLE IF NOT EXISTS agent_persistent_grants (digest BLOB PRIMARY KEY, scopes TEXT NOT NULL, actor_id TEXT NOT NULL)")?;
    let columns = tx
        .prepare("SELECT name FROM pragma_table_info('agent_persistent_grants')")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Defaults keep inserts from an older Verenu version valid.
    for (column, definition) in [
        ("name", "TEXT NOT NULL DEFAULT 'Agent'"),
        ("kind", "TEXT NOT NULL DEFAULT 'agent'"),
        ("created_at", "INTEGER"),
        ("last_used_at", "INTEGER"),
    ] {
        if !columns.iter().any(|existing| existing == column) {
            tx.execute_batch(&format!("ALTER TABLE agent_persistent_grants ADD COLUMN {column} {definition}"))?;
        }
    }
    tx.commit()
}

fn load(conn: &rusqlite::Connection) -> anyhow::Result<HashMap<Digest, Grant>> {
    let mut stmt = conn.prepare("SELECT digest, scopes, actor_id, name, kind, created_at, last_used_at FROM agent_persistent_grants")?;
    let mut rows = stmt.query([])?;
    let mut grants = HashMap::new();
    while let Some(row) = rows.next()? {
        let digest: Digest = row.get::<_, Vec<u8>>(0)?.try_into().map_err(|_| anyhow::anyhow!("Invalid agent grant"))?;
        let scopes: Vec<String> = serde_json::from_str(&row.get::<_, String>(1)?)?;
        anyhow::ensure!(scopes.iter().all(|scope| SCOPES.contains(&scope.as_str())), "Invalid agent permissions");
        grants.insert(digest, Grant {
            id: row.get(2)?,
            name: row.get(3)?,
            kind: row.get(4)?,
            scopes,
            persistent: true,
            created_at: row.get(5)?,
            last_used_at: row.get(6)?,
            expires_at: None,
            expires: None,
        });
    }
    Ok(grants)
}

impl AppAccess {
    pub(crate) fn open(path: &Path) -> anyhow::Result<Self> {
        let database = open_database(path)?;
        migrate(&database)?;
        let grants = load(&database)?;
        Ok(Self(Arc::new(Mutex::new(Store { grants, undeleted: HashMap::new(), recording: None, database }))))
    }

    #[cfg(lean_tray)]
    pub(crate) fn kept(&self) -> Vec<Kept> {
        Self::kept_of(&self.lock())
    }

    /// The same, at the very end. Whoever wants to give or take access from here on waits
    /// until this copy is gone, instead of being told that it worked.
    #[cfg(lean_tray)]
    pub(crate) fn kept_for_good(&self) -> Vec<Kept> {
        let store = self.lock();
        let kept = Self::kept_of(&store);
        std::mem::forget(store);
        kept
    }

    #[cfg(lean_tray)]
    fn kept_of(store: &Store) -> Vec<Kept> {
        store.grants.iter().filter_map(|(digest, grant)| Some(Kept {
            digest: *digest,
            id: grant.id.clone(),
            name: grant.name.clone(),
            kind: grant.kind.clone(),
            scopes: grant.scopes.clone(),
            created_at: grant.created_at,
            last_used_at: grant.last_used_at,
            expires_at: grant.expires_at?,
            left_ms: grant.expires?.saturating_duration_since(Instant::now()).as_millis() as u64,
        })).collect()
    }

    #[cfg(lean_tray)]
    pub(crate) fn restore(&self, kept: Vec<Kept>) {
        let mut store = self.lock();
        for grant in kept {
            // The clock counts the time in between, unless someone set it back.
            let left = grant.left_ms.min((grant.expires_at - now_ms()).max(0) as u64);
            store.grants.insert(grant.digest, Grant {
                id: grant.id,
                name: grant.name,
                kind: grant.kind,
                scopes: grant.scopes,
                persistent: false,
                created_at: grant.created_at,
                last_used_at: grant.last_used_at,
                expires_at: Some(grant.expires_at),
                expires: Some(Instant::now() + Duration::from_millis(left)),
            });
        }
    }

    /// Whether ended access is still on disk. It would come back with the next copy.
    #[cfg(lean_tray)]
    pub(crate) fn has_undeleted(&self) -> bool {
        !self.lock().undeleted.is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, Store> {
        let mut store = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        store.grants.retain(|_, grant| grant.expires.is_none_or(|expiry| expiry > Instant::now()));
        store
    }

    pub(crate) fn get(&self, digest: &Digest) -> Option<Grant> {
        self.lock().grants.get(digest).cloned()
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.lock().grants.values().any(|grant| grant.id == id)
    }

    pub(crate) fn is_full(&self) -> bool {
        self.lock().grants.len() >= MAX_GRANTS
    }

    /// Replaces a grant with the same digest, under a new id.
    pub(crate) fn insert(&self, new: NewGrant) -> Result<Grant, String> {
        let name = clean_name(&new.name).ok_or("Invalid app name")?;
        if !KINDS.contains(&new.kind) || new.scopes.iter().any(|scope| !SCOPES.contains(&scope.as_str())) {
            return Err("Unknown agent permission".into());
        }
        let now = now_ms();
        let grant = Grant {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            kind: new.kind.to_owned(),
            scopes: new.scopes,
            persistent: new.lifetime.is_none(),
            created_at: Some(now),
            last_used_at: None,
            expires_at: new.lifetime.map(|lifetime| now + lifetime.as_millis() as i64),
            expires: new.lifetime.map(|lifetime| Instant::now() + lifetime),
        };
        let mut store = self.lock();
        if store.undeleted.contains_key(&new.digest) {
            return Err("This access was revoked".into());
        }
        if !store.grants.contains_key(&new.digest) && store.grants.len() >= MAX_GRANTS {
            return Err("Too many apps have access".into());
        }
        if grant.persistent {
            store.database.execute(
                "INSERT OR REPLACE INTO agent_persistent_grants (digest, scopes, actor_id, name, kind, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![new.digest.as_slice(), serde_json::to_string(&grant.scopes).map_err(|_| "Invalid permissions")?, grant.id, grant.name, grant.kind, now],
            ).map_err(|_| "Could not save agent access")?;
        }
        store.grants.insert(new.digest, grant.clone());
        Ok(grant)
    }

    /// Records use of a grant. Writes to disk at most once a minute.
    pub(crate) fn touch(&self, digest: &Digest) {
        let now = now_ms();
        let mut store = self.lock();
        let Some(grant) = store.grants.get_mut(digest) else { return };
        if grant.last_used_at.is_some_and(|last| (0..TOUCH_INTERVAL_MS).contains(&(now - last))) {
            return;
        }
        grant.last_used_at = Some(now);
        if grant.persistent {
            let _ = store.database.execute(
                "UPDATE agent_persistent_grants SET last_used_at = ?2 WHERE digest = ?1",
                rusqlite::params![digest.as_slice(), now],
            );
        }
    }

    pub(crate) fn list(&self) -> Vec<AccessEntry> {
        let store = self.lock();
        let mut entries: Vec<_> = store.grants.values().map(|grant| AccessEntry {
            id: grant.id.clone(),
            name: grant.name.clone(),
            kind: grant.kind.clone(),
            scopes: grant.scopes.clone(),
            persistent: grant.persistent,
            created_at: grant.created_at,
            last_used_at: grant.last_used_at,
            expires_at: grant.expires_at,
            recording: store.recording.as_ref() == Some(&grant.id),
        }).collect();
        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| a.id.cmp(&b.id)));
        entries
    }

    /// Marks whether this grant is recording, for `list`.
    pub(crate) fn set_recording(&self, id: &str, recording: bool) {
        let mut store = self.lock();
        if recording {
            store.recording = Some(id.to_owned());
        } else if store.recording.as_deref() == Some(id) {
            store.recording = None;
        }
    }

    /// Ends access before touching the disk, which can fail. `on_removed` gets the id of a
    /// grant that was in use, and runs without the lock.
    pub(crate) fn revoke(&self, digest: &Digest, on_removed: impl FnOnce(&str)) -> Result<(), String> {
        let removed = {
            let mut store = self.lock();
            let removed = store.grants.remove(digest).map(|grant| grant.id);
            if let Some(id) = &removed {
                store.undeleted.insert(*digest, id.clone());
            }
            removed
        };
        if let Some(id) = removed {
            on_removed(&id);
        }
        let mut store = self.lock();
        store.database.execute("DELETE FROM agent_persistent_grants WHERE digest = ?1", [digest.as_slice()])
            .map_err(|_| "Access has ended, but could not be deleted. It returns when Verenu restarts")?;
        store.undeleted.remove(digest);
        Ok(())
    }

    pub(crate) fn revoke_id(&self, id: &str, on_removed: impl FnOnce(&str)) -> Result<(), String> {
        let digest = {
            let store = self.lock();
            let active = store.grants.iter().find(|(_, grant)| grant.id == id).map(|(digest, _)| *digest);
            active.or_else(|| store.undeleted.iter().find(|(_, other)| *other == id).map(|(digest, _)| *digest))
        };
        digest.map_or(Ok(()), |digest| self.revoke(&digest, on_removed))
    }

    pub(crate) fn revoke_all(&self, on_removed: impl FnOnce()) -> Result<(), String> {
        {
            let mut store = self.lock();
            let removed = std::mem::take(&mut store.grants);
            store.undeleted.extend(removed.into_iter().map(|(digest, grant)| (digest, grant.id)));
        }
        on_removed();
        let mut store = self.lock();
        store.database.execute("DELETE FROM agent_persistent_grants", [])
            .map_err(|_| "Access has ended, but could not be deleted. It returns when Verenu restarts")?;
        store.undeleted.clear();
        Ok(())
    }
}

pub(crate) fn manage(app: &AppHandle) -> anyhow::Result<()> {
    let access = AppAccess::open(&crate::app_data_dir().join("agent-grants.db"))?;
    #[cfg(lean_tray)]
    access.restore(crate::lean_tray::access());
    app.manage(access);
    Ok(())
}

pub(crate) fn store(app: &AppHandle) -> Result<AppAccess, String> {
    app.try_state::<AppAccess>().map(|state| state.inner().clone()).ok_or_else(|| "App access unavailable".into())
}

pub(crate) fn emit_changed(app: &AppHandle) {
    let _ = app.emit("verenu:access-changed", ());
}

#[tauri::command]
pub fn access_list(app: AppHandle) -> Result<Vec<AccessEntry>, String> {
    Ok(store(&app)?.list())
}

#[tauri::command]
pub fn access_revoke(app: AppHandle, id: String) -> Result<(), String> {
    store(&app)?.revoke_id(&id, |id| {
        crate::app_dictation::owner_revoked(&app, Some(id));
        emit_changed(&app);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDatabase(std::path::PathBuf);
    impl TempDatabase {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("verenu-access-test-{}.db", uuid::Uuid::new_v4())))
        }
    }
    impl Drop for TempDatabase {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn dictation_grant(digest: Digest, lifetime: Option<Duration>) -> NewGrant {
        NewGrant { digest, name: " Notes ".into(), kind: KIND_APP, scopes: vec![DICTATION.into()], lifetime }
    }

    #[test]
    fn grants_survive_reopen_and_revocation() {
        let path = TempDatabase::new();
        let saved = AppAccess::open(&path.0).unwrap().insert(dictation_grant([1; 32], None)).unwrap();
        let access = AppAccess::open(&path.0).unwrap();
        let loaded = access.get(&[1; 32]).unwrap();
        assert_eq!((loaded.id.as_str(), loaded.name.as_str(), loaded.kind.as_str()), (saved.id.as_str(), "Notes", KIND_APP));
        assert!(loaded.persistent && loaded.allows(DICTATION) && !loaded.allows("metadata"));
        let removed = std::cell::Cell::new(0);
        access.revoke_id(&saved.id, |_| removed.set(removed.get() + 1)).unwrap();
        access.revoke_id(&saved.id, |_| removed.set(removed.get() + 1)).unwrap();
        assert_eq!(removed.get(), 1);
        assert!(AppAccess::open(&path.0).unwrap().list().is_empty());
    }

    #[test]
    fn rows_from_older_versions_load_as_agents() {
        let path = TempDatabase::new();
        drop(open_database(&path.0).unwrap());
        let conn = rusqlite::Connection::open(&path.0).unwrap();
        conn.execute_batch("CREATE TABLE agent_persistent_grants (digest BLOB PRIMARY KEY, scopes TEXT NOT NULL, actor_id TEXT NOT NULL)").unwrap();
        let old_insert = "INSERT INTO agent_persistent_grants (digest, scopes, actor_id) VALUES (?1, ?2, ?3)";
        conn.execute(old_insert, rusqlite::params![[2u8; 32].as_slice(), "[\"metadata\"]", "old-actor"]).unwrap();
        let access = AppAccess::open(&path.0).unwrap();
        access.touch(&[2; 32]);
        let entry = &access.list()[0];
        assert_eq!((entry.id.as_str(), entry.name.as_str(), entry.kind.as_str()), ("old-actor", AGENT_NAME, KIND_AGENT));
        assert!(entry.persistent && entry.created_at.is_none() && entry.last_used_at.is_some());
        conn.execute(old_insert, rusqlite::params![[3u8; 32].as_slice(), "[]", "downgraded-actor"]).unwrap();
        assert_eq!(AppAccess::open(&path.0).unwrap().list().len(), 2);
    }

    #[test]
    fn temporary_grants_expire_and_are_not_saved() {
        let path = TempDatabase::new();
        let access = AppAccess::open(&path.0).unwrap();
        access.insert(dictation_grant([4; 32], Some(Duration::from_secs(60)))).unwrap();
        access.insert(dictation_grant([5; 32], Some(Duration::ZERO))).unwrap();
        assert!(access.get(&[4; 32]).is_some_and(|grant| !grant.persistent));
        assert!(access.get(&[5; 32]).is_none());
        assert!(AppAccess::open(&path.0).unwrap().list().is_empty());
    }

    #[test]
    #[cfg(lean_tray)]
    fn temporary_grants_reach_the_next_copy_and_still_expire() {
        let path = TempDatabase::new();
        let mut access = AppAccess::open(&path.0).unwrap();
        access.insert(dictation_grant([6; 32], None)).unwrap();
        let granted = access.insert(dictation_grant([7; 32], Some(Duration::from_secs(60)))).unwrap();
        access.insert(dictation_grant([8; 32], Some(Duration::from_millis(300)))).unwrap();
        access.touch(&[7; 32]);
        for _ in 0..3 {
            let luggage = serde_json::to_string(&access.kept()).unwrap();
            access = AppAccess::open(&path.0).unwrap();
            access.restore(serde_json::from_str(&luggage).unwrap());
            let kept = access.get(&[7; 32]).unwrap();
            assert_eq!((kept.id, kept.scopes, kept.expires_at), (granted.id.clone(), granted.scopes.clone(), granted.expires_at));
            assert!(!kept.persistent && kept.last_used_at.is_some());
            // What is left is counted in whole milliseconds of the wall clock.
            let rounding = Duration::from_millis(1);
            assert!(kept.expires <= granted.expires.map(|at| at + rounding), "a restart must not give more time");
        }
        assert_eq!(access.list().len(), 3);
        std::thread::sleep(Duration::from_millis(320));
        assert!(access.get(&[8; 32]).is_none());
        let mut late = access.kept();
        late[0].expires_at = now_ms() - 1;
        let access = AppAccess::open(&path.0).unwrap();
        access.restore(late);
        assert_eq!(access.list().len(), 1, "only the saved one is left");
    }

    #[test]
    fn names_that_could_mislead_are_rejected() {
        let app = clean_name;
        for good in ["Überschrift 日本語", "Notes", "Zażółć", "Việt Notes", "Liver Enumerator", "ကြိုး", "ကျွန်ုပ်တို့", &"a".repeat(40)] {
            assert_eq!(app(good).as_deref(), Some(good));
        }
        for bad in [
            "", "   ", "a\nb", "a\u{202E}b", "a\u{200B}b", "\u{3164}", "a\u{2066}b", "a\u{1D173}b", "a\u{1BCA0}b", "a\u{E0041}b",
            "Notes · chatgpt.com", "e\u{301}\u{301}\u{301}", "日\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}", "Verenu", "My VERENU helper", "Ｖｅｒｅｎｕ", "Vеrеnu", "Vérénu", "νerenυ",
            "VEREΝU", "ꓦꓰꓣꓰꓠꓴ", "ᏙᎬᏒᎬNᏌ", "ᏤᎬᎡᎬNU",
            &"a".repeat(41),
        ] {
            assert!(app(bad).is_none(), "{bad:?}");
        }
        assert!(app("Verenu for Notes").is_none());
    }

    #[test]
    fn a_failed_delete_still_ends_access() {
        let path = TempDatabase::new();
        let access = AppAccess::open(&path.0).unwrap();
        let grant = access.insert(dictation_grant([8; 32], None)).unwrap();
        access.lock().database.execute_batch("CREATE TRIGGER keep BEFORE DELETE ON agent_persistent_grants BEGIN SELECT RAISE(FAIL, 'disk'); END").unwrap();
        let ended_first = std::cell::Cell::new(false);
        let result = access.revoke_id(&grant.id, |id| ended_first.set(id == grant.id && access.get(&[8; 32]).is_none()));
        assert!(result.is_err() && ended_first.get());
        assert!(access.get(&[8; 32]).is_none() && access.list().is_empty());
        assert!(access.insert(dictation_grant([8; 32], None)).is_err());
        access.insert(dictation_grant([9; 32], None)).unwrap();
        assert!(access.revoke_all(|| {}).is_err());
        assert!(access.get(&[9; 32]).is_none());
        access.lock().database.execute_batch("DROP TRIGGER keep").unwrap();
        access.revoke_id(&grant.id, |_| panic!("already ended")).unwrap();
        assert!(access.insert(dictation_grant([8; 32], None)).is_ok());
    }

    #[test]
    fn list_marks_the_recording_grant() {
        let path = TempDatabase::new();
        let access = AppAccess::open(&path.0).unwrap();
        let first = access.insert(dictation_grant([6; 32], None)).unwrap();
        let second = access.insert(dictation_grant([7; 32], None)).unwrap();
        access.set_recording(&first.id, true);
        access.set_recording(&second.id, false);
        assert_eq!(access.list().iter().filter(|entry| entry.recording).map(|entry| &entry.id).collect::<Vec<_>>(), [&first.id]);
        access.revoke_all(|| {}).unwrap();
        assert!(access.list().is_empty());
    }
}
