use super::*;
use crate::api::github::{ActivitySource, CommitSnapshot};
use std::sync::atomic::{AtomicU64, Ordering};

/// One device reads the calendar for all with the same username, so this is how often GitHub is asked.
const CACHE_SECONDS: i64 = 60 * 60;
const RETRY_SECONDS: i64 = 15 * 60;
/// Clocks of paired devices differ a little.
const CLOCKS: i64 = 10 * 60;
const REFRESH_COOLDOWN_SECONDS: i64 = 60;
const MAX_TZ_OVERRIDE_BYTES: usize = 4096;

#[derive(Clone, Debug)]
struct RefreshAttempt {
    username: String,
    attempted_at: i64,
    timezone_id: Option<String>,
    utc_offset: i32,
    generation: u64,
}

static REFRESH_GENERATION: AtomicU64 = AtomicU64::new(0);
static REFRESH_GENERATION_CHANGES: std::sync::LazyLock<tokio::sync::watch::Sender<u64>> =
    std::sync::LazyLock::new(|| {
        tokio::sync::watch::channel(REFRESH_GENERATION.load(Ordering::Acquire)).0
    });

fn advance_refresh_generation(generation: &AtomicU64) {
    generation.fetch_add(1, Ordering::AcqRel);
}

pub(crate) fn invalidate_github_refresh_owner() {
    advance_refresh_generation(&REFRESH_GENERATION);
    REFRESH_GENERATION_CHANGES.send_replace(REFRESH_GENERATION.load(Ordering::Acquire));
}

async fn cancel_on_generation_change<Fut, T>(
    expected_generation: u64,
    mut changes: tokio::sync::watch::Receiver<u64>,
    fetch: Fut,
) -> Result<T, String>
where
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let changed = async move {
        loop {
            if *changes.borrow_and_update() != expected_generation {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        biased;
        _ = changed => Err("GitHub refresh was superseded.".to_owned()),
        result = fetch => result,
    }
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
struct CachedCommitSnapshot {
    #[serde(flatten)]
    snapshot: CommitSnapshot,
    #[serde(default)]
    timezone_id: Option<String>,
}

fn timezone_id_for_sources(
    tz_override: Option<&[u8]>,
    system_timezone: Option<&str>,
) -> Option<String> {
    if let Some(tz_override) = tz_override {
        if tz_override.len() > MAX_TZ_OVERRIDE_BYTES {
            return None;
        }
        use sha2::Digest;
        let digest = sha2::Sha256::digest(tz_override);
        let mut identity = String::from("unix-tz-sha256:");
        use std::fmt::Write;
        for byte in digest {
            let _ = write!(identity, "{byte:02x}");
        }
        return Some(identity);
    }
    system_timezone
        .map(str::trim)
        .filter(|timezone| !timezone.is_empty())
        .map(|timezone| format!("iana:{timezone}"))
}

fn current_timezone_id() -> Option<String> {
    #[cfg(unix)]
    let tz_override = std::env::var("TZ").ok();
    #[cfg(not(unix))]
    let tz_override: Option<String> = None;
    let system_timezone = iana_time_zone::get_timezone().ok();
    timezone_id_for_sources(
        tz_override.as_deref().map(str::as_bytes),
        system_timezone.as_deref(),
    )
}

fn cached_snapshot_for_user(
    value: Option<serde_json::Value>,
    username: &str,
) -> Option<CachedCommitSnapshot> {
    value
        .and_then(|value| serde_json::from_value::<CachedCommitSnapshot>(value).ok())
        .filter(|cache| cache.snapshot.username.eq_ignore_ascii_case(username))
        .map(normalize_cached_snapshot)
}

fn normalize_cached_snapshot(mut cache: CachedCommitSnapshot) -> CachedCommitSnapshot {
    if cache.snapshot.source == ActivitySource::PublicCommits && !cache.snapshot.complete {
        for day in &mut cache.snapshot.daily {
            if day.commits == Some(0) {
                day.commits = None;
            }
        }
        let note = "Partial public commit results; days without indexed results are unknown.";
        if !cache
            .snapshot
            .warning
            .as_deref()
            .is_some_and(|warning| warning.contains(note))
        {
            cache.snapshot.warning = Some(match cache.snapshot.warning.take() {
                Some(warning) => format!("{warning} {note}"),
                None => note.to_owned(),
            });
        }
    }
    cache
}

fn cache_is_fresh(
    cache: &CachedCommitSnapshot,
    username: &str,
    today: chrono::NaiveDate,
    current_offset: i32,
    current_timezone_id: Option<&str>,
    now: i64,
) -> bool {
    let timezone_matches = cache
        .timezone_id
        .as_deref()
        .zip(current_timezone_id)
        .is_some_and(|(cached, current)| cached == current);
    timezone_matches
        && cache.snapshot.matches(username, today, current_offset)
        && (-CLOCKS..CACHE_SECONDS).contains(&(now - cache.snapshot.fetched_at))
}

fn refresh_attempt_is_throttled(
    last_attempt: Option<&RefreshAttempt>,
    username: &str,
    now: i64,
    manual_refresh: bool,
    timezone_id: Option<&str>,
    utc_offset: i32,
    generation: u64,
) -> Option<i64> {
    let last_attempt = last_attempt.filter(|last| {
        last.username.eq_ignore_ascii_case(username) && last.generation == generation
    })?;
    let same_timezone_context =
        last_attempt.timezone_id.as_deref() == timezone_id && last_attempt.utc_offset == utc_offset;
    let cooldown = if manual_refresh || !same_timezone_context {
        REFRESH_COOLDOWN_SECONDS
    } else {
        RETRY_SECONDS
    };
    let elapsed = now.checked_sub(last_attempt.attempted_at)?;
    (0..cooldown).contains(&elapsed).then_some(cooldown)
}

/// The saved form of counts that were read just now.
pub(crate) fn to_cache(snapshot: CommitSnapshot) -> serde_json::Value {
    serde_json::json!(CachedCommitSnapshot { snapshot, timezone_id: current_timezone_id() })
}

/// What paired devices get to know: whose contributions, when they were read, the last day, and
/// one number for each day. Only GitHub's own calendar, which is the same for everybody who asks.
pub(crate) fn told(cache: serde_json::Value, username: &str) -> Option<serde_json::Value> {
    let snapshot = cached_snapshot_for_user(Some(cache), username)?.snapshot;
    if snapshot.source != ActivitySource::Contributions || !snapshot.complete { return None; }
    let counts: Vec<u64> = snapshot.daily.iter().map(|day| day.commits).collect::<Option<_>>()?;
    Some(serde_json::json!([snapshot.username, snapshot.fetched_at, snapshot.end_day, counts]))
}

/// Where and when this device is.
pub(crate) struct Here { pub now: i64, pub today: chrono::NaiveDate, pub offset: i32, pub timezone: Option<String> }

impl Here {
    pub fn read() -> Self {
        let now = chrono::Local::now();
        Self { now: now.timestamp(), today: now.date_naive(), offset: now.offset().local_minus_utc(), timezone: current_timezone_id() }
    }
}

/// The saved form of what another device read, if it is about the same user and day, and news.
pub(crate) fn heard(cache: Option<serde_json::Value>, username: &str, value: &serde_json::Value, here: &Here) -> Option<serde_json::Value> {
    use crate::api::github::{CommitDay, HISTORY_DAYS};
    /// More than anybody does in a day.
    const MOST: u64 = 100_000;
    // The public numbers of another device must not replace what this one counts while signed in.
    if cache.as_ref().is_some_and(crate::github_login::is_private) { return None; }
    let (name, fetched_at, end_day, counts): (String, i64, String, Vec<u64>) = serde_json::from_value(value.clone()).ok()?;
    let fits = !username.is_empty() && name.eq_ignore_ascii_case(username) && end_day == here.today.to_string()
        && counts.len() as i64 == HISTORY_DAYS && counts.iter().all(|count| *count <= MOST) && fetched_at <= here.now + CLOCKS;
    let known = cached_snapshot_for_user(cache, username).filter(|cache| cache.snapshot.source == ActivitySource::Contributions && cache.snapshot.end_day == end_day);
    if !fits || known.is_some_and(|known| known.snapshot.fetched_at >= fetched_at) { return None; }
    let start = here.today - chrono::Duration::days(HISTORY_DAYS - 1);
    let snapshot = CommitSnapshot {
        source: ActivitySource::Contributions,
        username: name.to_ascii_lowercase(),
        fetched_at,
        start_day: start.to_string(),
        end_day,
        utc_offset: here.offset,
        complete: true,
        daily: counts.into_iter().zip(0..).map(|(commits, day)| CommitDay { day: (start + chrono::Duration::days(day)).to_string(), commits: Some(commits) }).collect(),
        warning: None,
    };
    serde_json::to_value(CachedCommitSnapshot { snapshot, timezone_id: here.timezone.clone() }).ok()
}

fn saved_username(settings: &store::SettingsHandle) -> Option<String> {
    settings.get(store::GITHUB_USERNAME)?.as_str().filter(|name| !name.is_empty()).map(str::to_owned)
}

pub(crate) fn contributions_to_tell(settings: &store::SettingsHandle) -> Option<serde_json::Value> {
    told(settings.get(store::GITHUB_COMMIT_CACHE)?, &saved_username(settings)?)
}

/// Another device read the contributions of a user.
pub(crate) fn hear_contributions(settings: &store::SettingsHandle, value: &serde_json::Value) -> bool {
    let generation = REFRESH_GENERATION.load(Ordering::Acquire);
    let Some(username) = saved_username(settings) else { return false };
    if crate::github_login::signed_in(settings).is_some() { return false; }
    let Some(cache) = heard(settings.get(store::GITHUB_COMMIT_CACHE), &username, value, &Here::read()) else { return false };
    settings.save_value_if_owner_matches_when(store::GITHUB_USERNAME, &serde_json::json!(username), store::GITHUB_COMMIT_CACHE, cache,
        || REFRESH_GENERATION.load(Ordering::Acquire) == generation).inspect_err(|error| log::warn!("could not save shared contributions: {error}")).unwrap_or(false)
}

fn cached_failure_snapshot(
    mut cache: CachedCommitSnapshot,
    error: &str,
    current_offset: i32,
    current_timezone_id: Option<&str>,
) -> CommitSnapshot {
    let timezone_note = match (cache.timezone_id.as_deref(), current_timezone_id) {
        (Some(cached), Some(current)) if cached != current => {
            " The saved time-zone identity does not match the current setting; the original daily buckets are retained."
        }
        (None, _) | (_, None) => {
            " The time zone identity is missing or unavailable; the original daily buckets are retained."
        }
        _ if cache.snapshot.utc_offset != current_offset => {
            " The local UTC offset changed since this fetch; the original daily buckets are retained."
        }
        _ => "",
    };
    let partial = if cache.snapshot.complete || cache.snapshot.source == ActivitySource::SignedIn {
        ""
    } else {
        " Returned public counts may be incomplete; days without indexed results are unknown."
    };
    cache.snapshot.warning = Some(format!(
        "Showing cached counts. {error}{timezone_note}{partial}"
    ));
    cache.snapshot
}

#[derive(serde::Serialize)]
pub struct GithubUsernameSuggestion {
    username: String,
    source: &'static str,
}

fn parse_username_output(output: &[u8]) -> Option<String> {
    let username = std::str::from_utf8(output).ok()?.trim();
    crate::api::github::valid_username(username).then(|| username.to_owned())
}

#[cfg(not(target_os = "android"))]
fn command_username(program: &str, args: &[&str], seconds: u64) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir(std::env::temp_dir())
        .env("GH_PROMPT_DISABLED", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GH_DEBUG");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(256).read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                return parse_username_output(
                    &receiver.recv_timeout(Duration::from_millis(100)).ok()?,
                );
            }
            Ok(None) if start.elapsed() < Duration::from_secs(seconds) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[tauri::command]
pub async fn get_github_username_suggestion() -> Result<Option<GithubUsernameSuggestion>, String> {
    let consent = crate::legal_consent::network_permit().await.map_err(|error| error.to_string())?;
    run_blocking("github_username_suggestion", move || {
        let _consent = consent;
        #[cfg(not(target_os = "android"))]
        if crate::api::github_access::Site::Web.is_real() {
            let args = ["api", "--hostname", "github.com", "user", "--jq", ".login"];
            let username = command_username("gh", &args, 8);
            #[cfg(target_os = "macos")]
            let username = username.or_else(|| {
                ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"]
                    .iter()
                    .filter(|path| std::path::Path::new(path).is_file())
                    .find_map(|path| command_username(path, &args, 8))
            });
            if let Some(username) = username {
                return Ok(Some(GithubUsernameSuggestion {
                    username,
                    source: "github_cli",
                }));
            }
            if let Some(username) =
                command_username("git", &["config", "--global", "--get", "github.user"], 2)
            {
                return Ok(Some(GithubUsernameSuggestion {
                    username,
                    source: "git_config",
                }));
            }
        }
        Ok(None)
    })
    .await
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;
    #[cfg(all(unix, not(target_os = "android")))]
    #[test]
    fn cli_detection_is_bounded_and_tolerates_missing_or_invalid_tools() {
        assert_eq!(
            command_username("/bin/sh", &["-c", "printf 'fixture-user\\n'"], 1),
            Some("fixture-user".to_owned())
        );
        assert!(command_username("/bin/sh", &["-c", "printf 'not a username'"], 1).is_none());
        assert!(command_username("/bin/sh", &["-c", "while :; do :; done"], 0).is_none());
        assert!(command_username("verenu-fixture-missing-cli", &[], 1).is_none());
    }

    #[test]
    fn suggestion_accepts_only_a_single_valid_login() {
        assert_eq!(
            parse_username_output(b"fixture-user\n"),
            Some("fixture-user".to_owned())
        );
        for output in [
            b"".as_slice(),
            b"A Person",
            b"person@example.com",
            b"user\nother",
            b"--bad",
            b"ghp_secret/invalid",
        ] {
            assert!(parse_username_output(output).is_none());
        }
    }
}
static REFRESH_ATTEMPT: tokio::sync::Mutex<Option<RefreshAttempt>> =
    tokio::sync::Mutex::const_new(None);

async fn run_refresh_attempt<Fut>(
    attempts: &tokio::sync::Mutex<Option<RefreshAttempt>>,
    context: RefreshAttempt,
    manual_refresh: bool,
    fetch: Fut,
) -> Result<CommitSnapshot, String>
where
    Fut: std::future::Future<Output = Result<CommitSnapshot, String>>,
{
    {
        let mut attempt = attempts.lock().await;
        if let Some(cooldown) = refresh_attempt_is_throttled(
            attempt.as_ref(),
            &context.username,
            context.attempted_at,
            manual_refresh,
            context.timezone_id.as_deref(),
            context.utc_offset,
            context.generation,
        ) {
            return Err(if cooldown == RETRY_SECONDS {
                "Automatic refresh is paused for up to 15 minutes after the last attempt."
                    .to_owned()
            } else {
                "Please wait a minute before refreshing GitHub again.".to_owned()
            });
        }
        *attempt = Some(context);
    }
    fetch.await
}

/// Another device answered while this one waited. Nobody reads this, the cache has the answer.
const HEARD: &str = "A paired device already read the contributions.";

/// Right after the start, paired devices need a moment to say what they know.
async fn others_may_know(app: &AppHandle, settings: &store::SettingsHandle, username: &str) -> bool {
    static WAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !app.try_state::<crate::sync::SyncManager>().is_some_and(|manager| manager.has_peers()) || WAITED.swap(true, Ordering::AcqRel) { return false; }
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    fresh_cache(settings, username).is_some()
}

fn fresh_cache(settings: &store::SettingsHandle, username: &str) -> Option<CachedCommitSnapshot> {
    let here = Here::read();
    cached_snapshot_for_user(settings.get(store::GITHUB_COMMIT_CACHE), username)
        .filter(|cache| cache_is_fresh(cache, username, here.today, here.offset, here.timezone.as_deref(), here.now))
}

#[tauri::command]
pub async fn get_github_commits(
    app: AppHandle,
    refresh: Option<bool>,
) -> Result<Option<CommitSnapshot>, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    let settings = store::settings_handle(&app)?;
    let desk = app.try_state::<std::sync::Arc<crate::github_login::Desk>>().map(|desk| desk.inner().clone());
    // A login that no longer fits, or that a locked store kept from being removed.
    if let Some(desk) = &desk { desk.reconcile().await; }
    // Before asking who is signed in: a sign-in that is saved after this makes it an old one.
    let refresh_generation = REFRESH_GENERATION.load(Ordering::Acquire);
    let signed_in = desk.filter(|_| crate::github_login::signed_in(&settings).is_some());
    let username = settings
        .get(store::GITHUB_USERNAME)
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    if username.is_empty() {
        return Ok(None);
    }
    if !crate::api::github::valid_username(&username) {
        return Err("Enter a valid GitHub username.".to_owned());
    }
    let local_now = chrono::Local::now();
    let today = local_now.date_naive();
    let current_offset = local_now.offset().local_minus_utc();
    let timezone_id = current_timezone_id();
    let manual_refresh = refresh.unwrap_or(false);
    let cached = cached_snapshot_for_user(settings.get(store::GITHUB_COMMIT_CACHE), &username)
        .filter(|cache| signed_in.is_some() || cache.snapshot.source != ActivitySource::SignedIn);
    let now = chrono::Utc::now().timestamp();
    if !manual_refresh {
        if let Some(cache) = cached.as_ref().filter(|cache| {
            signed_in.is_some() == (cache.snapshot.source == ActivitySource::SignedIn) && cache_is_fresh(
                cache,
                &username,
                today,
                current_offset,
                timezone_id.as_deref(),
                now,
            )
        }) {
            return Ok(Some(cache.snapshot.clone()));
        }
    }
    let refresh_cancellation = REFRESH_GENERATION_CHANGES.subscribe();
    let timezone_before_fetch = current_timezone_id();
    let result = run_refresh_attempt(
        &REFRESH_ATTEMPT,
        RefreshAttempt {
            username: username.clone(),
            attempted_at: now,
            timezone_id: timezone_id.clone(),
            utc_offset: current_offset,
            generation: refresh_generation,
        },
        manual_refresh,
        cancel_on_generation_change(refresh_generation, refresh_cancellation, async {
            if let Some(desk) = signed_in {
                return tokio::time::timeout(std::time::Duration::from_secs(60), desk.counts()).await.unwrap_or_else(|_| Err("GitHub took too long to respond. Try again later.".to_owned()));
            }
            if !manual_refresh && others_may_know(&app, &settings, &username).await { return Err(HEARD.to_owned()); }
            if let Some(limited) = crate::api::github_access::must_wait().filter(|_| !manual_refresh) { return Err(limited.to_string()); }
            match tokio::time::timeout(
                std::time::Duration::from_secs(60),
                crate::api::github::fetch_commits(&username),
            )
            .await
            {
                Ok(result) => result,
                Err(_) => Err("GitHub took too long to respond. Try again later.".to_owned()),
            }
        }),
    )
    .await;
    match result {
        Ok(snapshot) => {
            let timezone_after_fetch = current_timezone_id();
            let timezone_id = timezone_before_fetch
                .as_deref()
                .zip(timezone_after_fetch.as_deref())
                .filter(|(before, after)| before == after)
                .map(|(timezone, _)| timezone.to_owned());
            let cache = CachedCommitSnapshot {
                snapshot: snapshot.clone(),
                timezone_id,
            };
            let value =
                serde_json::to_value(cache).map_err(|_| "Could not cache GitHub counts.")?;
            let committed = run_blocking("cache_github_commits", move || {
                settings.save_value_if_owner_matches_when(
                    store::GITHUB_USERNAME,
                    &serde_json::json!(username),
                    store::GITHUB_COMMIT_CACHE,
                    value,
                    || REFRESH_GENERATION.load(Ordering::Acquire) == refresh_generation,
                )
            })
            .await?;
            if committed && REFRESH_GENERATION.load(Ordering::Acquire) == refresh_generation {
                if let Some(manager) = app.try_state::<crate::sync::SyncManager>() { manager.mark_dirty(); }
                Ok(Some(snapshot))
            } else {
                Ok(None)
            }
        }
        Err(_error) if REFRESH_GENERATION.load(Ordering::Acquire) != refresh_generation => Ok(None),
        Err(error) if error == HEARD => Ok(fresh_cache(&settings, &username).map(|cache| cache.snapshot)),
        Err(error) => match cached {
            Some(cache) => {
                let current_offset = chrono::Local::now().offset().local_minus_utc();
                let current_timezone_id = current_timezone_id();
                Ok(Some(cached_failure_snapshot(
                    cache,
                    &error,
                    current_offset,
                    current_timezone_id.as_deref(),
                )))
            }
            None => Err(error),
        },
    }
}

type Desk<'a> = State<'a, std::sync::Arc<crate::github_login::Desk>>;

/// Only the page on this device may use these. The agent API, other apps, browser extensions, and
/// the Android bridge have no way to them.
#[tauri::command]
pub(crate) fn github_sign_in_state(desk: Desk<'_>) -> crate::github_login::State { desk.state() }

#[tauri::command]
pub(crate) async fn github_sign_in_start(desk: Desk<'_>) -> Result<crate::github_login::State, String> {
    desk.start().await?;
    Ok(desk.state())
}

/// The form was closed: stops waiting for a code, and puts away what was said about the last one.
#[tauri::command]
pub(crate) fn github_sign_in_close(desk: Desk<'_>) -> Result<(), String> { desk.close() }

#[tauri::command]
pub(crate) async fn github_sign_out(desk: Desk<'_>) -> Result<crate::github_login::State, String> {
    desk.sign_out().await?;
    Ok(desk.state())
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    struct FetchDropped(Option<tokio::sync::oneshot::Sender<()>>);

    impl Drop for FetchDropped {
        fn drop(&mut self) {
            if let Some(sender) = self.0.take() {
                let _ = sender.send(());
            }
        }
    }

    fn cache(username: &str, offset: i32, timezone_id: Option<&str>) -> CachedCommitSnapshot {
        CachedCommitSnapshot {
            snapshot: snapshot(username, offset),
            timezone_id: timezone_id.map(str::to_owned),
        }
    }

    #[test]
    fn legacy_incomplete_public_cache_keeps_source_and_marks_empty_days_unknown() {
        let today = chrono::Local::now().date_naive();
        let value = serde_json::json!({
            "username": "fixture-user", "fetched_at": 100,
            "start_day": (today - chrono::Duration::days(crate::api::github::HISTORY_DAYS - 1)).to_string(),
            "end_day": today.to_string(), "utc_offset": 0, "complete": false,
            "daily": [
                {"day": today.to_string(), "commits": 0},
                {"day": (today - chrono::Duration::days(1)).to_string(), "commits": 3}
            ],
            "warning": null,
            "timezone_id": "iana:fixture"
        });
        let cache = cached_snapshot_for_user(Some(value), "fixture-user").unwrap();
        assert_eq!(cache.snapshot.source, ActivitySource::PublicCommits);
        assert_eq!(cache.snapshot.daily[0].commits, None);
        assert_eq!(cache.snapshot.daily[1].commits, Some(3));
        assert!(cache
            .snapshot
            .warning
            .unwrap()
            .contains("days without indexed results are unknown"));
    }

    #[test]
    fn contribution_cache_preserves_confirmed_zero_days() {
        let mut cache = cache("fixture-user", 0, Some("iana:fixture"));
        cache.snapshot.source = ActivitySource::Contributions;
        cache.snapshot.daily[0].commits = Some(0);
        let normalized = normalize_cached_snapshot(cache);
        assert_eq!(normalized.snapshot.daily[0].commits, Some(0));
    }

    fn snapshot(username: &str, offset: i32) -> CommitSnapshot {
        let today = chrono::Local::now().date_naive();
        CommitSnapshot {
            source: ActivitySource::PublicCommits,
            username: username.to_owned(),
            fetched_at: 100,
            start_day: (today - chrono::Duration::days(crate::api::github::HISTORY_DAYS - 1))
                .to_string(),
            end_day: today.to_string(),
            utc_offset: offset,
            complete: true,
            daily: vec![crate::api::github::CommitDay {
                day: today.to_string(),
                commits: Some(4),
            }],
            warning: None,
        }
    }

    #[test]
    fn automatic_failures_wait_fifteen_minutes_for_unchanged_timezone_context() {
        let known = RefreshAttempt {
            username: "octocat".to_owned(),
            attempted_at: 100,
            timezone_id: Some("iana:America/Los_Angeles".to_owned()),
            utc_offset: -28_800,
            generation: 0,
        };
        for now in [160, 999] {
            assert_eq!(
                refresh_attempt_is_throttled(
                    Some(&known),
                    "OCTOCAT",
                    now,
                    false,
                    Some("iana:America/Los_Angeles"),
                    -28_800,
                    0
                ),
                Some(RETRY_SECONDS),
                "known-zone retries remain throttled at {now}"
            );
        }
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&known),
                "octocat",
                1_000,
                false,
                Some("iana:America/Los_Angeles"),
                -28_800,
                0
            ),
            None,
            "known-zone automatic refresh is allowed at 15 minutes"
        );

        let unknown = RefreshAttempt {
            timezone_id: None,
            ..known
        };
        assert_eq!(
            refresh_attempt_is_throttled(Some(&unknown), "octocat", 999, false, None, -28_800, 0),
            Some(RETRY_SECONDS)
        );
        assert_eq!(
            refresh_attempt_is_throttled(Some(&unknown), "octocat", 1_000, false, None, -28_800, 0),
            None
        );
    }

    #[test]
    fn manual_refresh_and_changed_attempt_context_keep_one_minute_retry() {
        let last = RefreshAttempt {
            username: "octocat".to_owned(),
            attempted_at: 100,
            timezone_id: Some("unix-tz-sha256:new-york".to_owned()),
            utc_offset: -18_000,
            generation: 0,
        };
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&last),
                "octocat",
                159,
                true,
                Some("unix-tz-sha256:new-york"),
                -18_000,
                0
            ),
            Some(REFRESH_COOLDOWN_SECONDS)
        );
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&last),
                "octocat",
                160,
                true,
                Some("unix-tz-sha256:new-york"),
                -18_000,
                0
            ),
            None
        );
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&last),
                "octocat",
                159,
                false,
                Some("unix-tz-sha256:lima"),
                -18_000,
                0
            ),
            Some(REFRESH_COOLDOWN_SECONDS),
            "a zone identity change keeps the short cooldown"
        );
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&last),
                "octocat",
                160,
                false,
                Some("unix-tz-sha256:lima"),
                -18_000,
                0
            ),
            None
        );
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&last),
                "octocat",
                160,
                false,
                Some("unix-tz-sha256:new-york"),
                -25_200,
                0
            ),
            None,
            "an offset change keeps the short cooldown"
        );
        assert_eq!(
            refresh_attempt_is_throttled(Some(&last), "other-user", 101, false, None, -18_000, 0),
            None,
            "a new account is independent of the previous account's attempt"
        );
    }

    #[test]
    fn clock_rollback_expires_old_attempt_then_throttles_from_the_new_attempt() {
        let old_attempt = RefreshAttempt {
            username: "octocat".to_owned(),
            attempted_at: 100,
            timezone_id: Some("iana:America/Los_Angeles".to_owned()),
            utc_offset: -28_800,
            generation: 0,
        };

        for manual_refresh in [false, true] {
            assert_eq!(
                refresh_attempt_is_throttled(
                    Some(&old_attempt),
                    "octocat",
                    99,
                    manual_refresh,
                    Some("iana:America/Los_Angeles"),
                    -28_800,
                    0
                ),
                None,
                "a future timestamp after clock rollback is treated as expired"
            );
        }

        let retried_at_rollback = RefreshAttempt {
            attempted_at: 99,
            ..old_attempt.clone()
        };
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&retried_at_rollback),
                "octocat",
                100,
                true,
                Some("iana:America/Los_Angeles"),
                -28_800,
                0
            ),
            Some(REFRESH_COOLDOWN_SECONDS)
        );
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&retried_at_rollback),
                "octocat",
                100,
                false,
                Some("iana:America/Los_Angeles"),
                -28_800,
                0
            ),
            Some(RETRY_SECONDS)
        );

        let overflowed_attempt = RefreshAttempt {
            attempted_at: i64::MAX,
            ..old_attempt
        };
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&overflowed_attempt),
                "octocat",
                i64::MIN,
                false,
                Some("iana:America/Los_Angeles"),
                -28_800,
                0
            ),
            None
        );
    }

    #[tokio::test]
    async fn owner_change_cancels_old_pages_and_admits_replacement_immediately() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;

        let attempts = Arc::new(tokio::sync::Mutex::new(None));
        let old_attempts = attempts.clone();
        let old_pages = Arc::new(AtomicUsize::new(0));
        let old_pages_for_fetch = old_pages.clone();
        let (started, wait_until_started) = tokio::sync::oneshot::channel();
        let (dropped, wait_until_dropped) = tokio::sync::oneshot::channel();
        let (allow_next_page, wait_for_next_page) = tokio::sync::oneshot::channel::<()>();
        let (changed_tx, changed_rx) = tokio::sync::watch::channel(0);
        let old_request = tokio::spawn(async move {
            run_refresh_attempt(
                &old_attempts,
                RefreshAttempt {
                    username: "octocat".to_owned(),
                    attempted_at: 100,
                    timezone_id: Some("iana:America/Los_Angeles".to_owned()),
                    utc_offset: -28_800,
                    generation: 0,
                },
                false,
                cancel_on_generation_change(0, changed_rx, async move {
                    let _dropped = FetchDropped(Some(dropped));
                    old_pages_for_fetch.fetch_add(1, Ordering::Relaxed);
                    started.send(()).unwrap();
                    let _ = wait_for_next_page.await;
                    old_pages_for_fetch.fetch_add(1, Ordering::Relaxed);
                    Ok(snapshot("octocat", -28_800))
                }),
            )
            .await
        });
        wait_until_started.await.unwrap();

        let duplicate_fetch_started = AtomicBool::new(false);
        let duplicate = run_refresh_attempt(
            &attempts,
            RefreshAttempt {
                username: "octocat".to_owned(),
                attempted_at: 101,
                timezone_id: Some("iana:America/Los_Angeles".to_owned()),
                utc_offset: -28_800,
                generation: 0,
            },
            false,
            async {
                duplicate_fetch_started.store(true, Ordering::Relaxed);
                Ok(snapshot("octocat", -28_800))
            },
        )
        .await;
        assert!(duplicate.is_err());
        assert!(!duplicate_fetch_started.load(Ordering::Relaxed));

        changed_tx.send_replace(1);
        let old_result = tokio::time::timeout(std::time::Duration::from_secs(1), old_request)
            .await
            .expect("account change cancels the old request promptly")
            .expect("old request task completes");
        assert!(old_result.is_err());
        tokio::time::timeout(std::time::Duration::from_secs(1), wait_until_dropped)
            .await
            .expect("cancellation drops the pending page future")
            .expect("drop notification is sent");
        assert_eq!(old_pages.load(Ordering::Relaxed), 1);
        drop(allow_next_page);

        let replacement_cancellation = changed_tx.subscribe();
        let new_snapshot = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            run_refresh_attempt(
                &attempts,
                RefreshAttempt {
                    username: "new-account".to_owned(),
                    attempted_at: 101,
                    timezone_id: Some("iana:America/Los_Angeles".to_owned()),
                    utc_offset: -28_800,
                    generation: 1,
                },
                false,
                cancel_on_generation_change(1, replacement_cancellation, async {
                    Ok(snapshot("new-account", -28_800))
                }),
            ),
        )
        .await
        .expect("new account admission should not wait for the old fetch")
        .unwrap();
        assert_eq!(new_snapshot.username, "new-account");
    }

    #[tokio::test]
    async fn generation_change_before_subscription_cancels_before_fetch_starts() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let (changed_tx, changed_rx) = tokio::sync::watch::channel(0);
        changed_tx.send_replace(1);
        let fetch_started = AtomicBool::new(false);
        let result = cancel_on_generation_change(0, changed_rx, async {
            fetch_started.store(true, Ordering::Relaxed);
            Ok(snapshot("octocat", -28_800))
        })
        .await;

        assert!(result.is_err());
        assert!(!fetch_started.load(Ordering::Relaxed));
    }

    #[test]
    fn reconnect_same_account_bypasses_cooldown_and_rejects_old_cache_write() {
        use crate::data::store::SettingsHandle;
        use serde_json::{json, Value};

        let path = std::env::temp_dir().join(format!(
            "verenu_github_reconnect_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let settings = SettingsHandle::empty_for_test(path.clone());
        let timezone_id = Some("iana:America/Los_Angeles".to_owned());
        settings
            .save_values([
                (store::GITHUB_USERNAME, json!("octocat")),
                (store::GITHUB_COMMIT_CACHE, json!({"daily": ["old"]})),
            ])
            .unwrap();

        let generation = AtomicU64::new(0);
        let old_attempt = RefreshAttempt {
            username: "octocat".to_owned(),
            attempted_at: 100,
            timezone_id: timezone_id.clone(),
            utc_offset: -28_800,
            generation: generation.load(Ordering::Acquire),
        };

        advance_refresh_generation(&generation);
        settings
            .save_values([
                (store::GITHUB_USERNAME, json!("")),
                (store::GITHUB_COMMIT_CACHE, Value::Null),
            ])
            .unwrap();
        advance_refresh_generation(&generation);
        settings
            .save_values([
                (store::GITHUB_USERNAME, json!("octocat")),
                (store::GITHUB_COMMIT_CACHE, Value::Null),
            ])
            .unwrap();
        let current_generation = generation.load(Ordering::Acquire);

        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&old_attempt),
                "octocat",
                160,
                false,
                timezone_id.as_deref(),
                -28_800,
                current_generation
            ),
            None,
            "reconnecting the same account allows its first refresh immediately"
        );

        let saved = settings
            .save_value_if_owner_matches_when(
                store::GITHUB_USERNAME,
                &json!("octocat"),
                store::GITHUB_COMMIT_CACHE,
                json!({"daily": ["late"]}),
                || generation.load(Ordering::Acquire) == old_attempt.generation,
            )
            .unwrap();
        assert!(
            !saved,
            "a response from the pre-disconnect request is discarded"
        );
        assert_eq!(settings.get(store::GITHUB_COMMIT_CACHE), Some(Value::Null));

        let retry = RefreshAttempt {
            username: "octocat".to_owned(),
            attempted_at: 160,
            timezone_id,
            utc_offset: -28_800,
            generation: current_generation,
        };
        assert_eq!(
            refresh_attempt_is_throttled(
                Some(&retry),
                "octocat",
                220,
                false,
                Some("iana:America/Los_Angeles"),
                -28_800,
                current_generation
            ),
            Some(RETRY_SECONDS),
            "a failed post-reconnect automatic attempt uses the 15-minute cooldown"
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn offset_change_forces_refresh_and_failed_refresh_keeps_cached_buckets() {
        let cached = cache("octocat", -28_800, Some("America/Los_Angeles"));
        let today = chrono::Local::now().date_naive();
        assert!(cache_is_fresh(
            &cached,
            "octocat",
            today,
            -28_800,
            Some("America/Los_Angeles"),
            200
        ));
        assert!(!cache_is_fresh(
            &cached,
            "octocat",
            today,
            -25_200,
            Some("America/Los_Angeles"),
            200
        ));

        let stale = cached_failure_snapshot(
            cached.clone(),
            "GitHub is unavailable.",
            -25_200,
            Some("America/Los_Angeles"),
        );
        assert_eq!(stale.utc_offset, cached.snapshot.utc_offset);
        assert_eq!(stale.daily[0].day, cached.snapshot.daily[0].day);
        assert_eq!(stale.daily[0].commits, Some(4));
        let warning = stale.warning.unwrap();
        assert!(warning.contains("Showing cached counts"));
        assert!(warning.contains("UTC offset changed"));
        assert!(warning.contains("original daily buckets are retained"));
    }

    #[test]
    fn same_current_offset_with_different_timezone_rules_forces_refresh_and_warns_on_fallback() {
        let new_york = timezone_id_for_sources(Some(b"America/New_York"), None).unwrap();
        let lima = timezone_id_for_sources(Some(b"America/Lima"), None).unwrap();
        let cached = cache("octocat", -18_000, Some(&new_york));
        let today = chrono::Local::now().date_naive();
        assert!(!cache_is_fresh(
            &cached,
            "octocat",
            today,
            -18_000,
            Some(&lima),
            200
        ));

        let stale = cached_failure_snapshot(
            cached.clone(),
            "GitHub is unavailable.",
            -18_000,
            Some(&lima),
        );
        assert_eq!(stale.utc_offset, -18_000);
        assert_eq!(stale.daily[0].day, cached.snapshot.daily[0].day);
        assert_eq!(stale.daily[0].commits, Some(4));
        let warning = stale.warning.unwrap();
        assert!(warning.contains("time-zone identity does not match"));
        assert!(warning.contains("original daily buckets are retained"));
    }

    #[test]
    fn timezone_identity_distinguishes_overrides_system_zone_and_unknown_values() {
        let new_york = timezone_id_for_sources(Some(b"America/New_York"), Some("Etc/UTC"));
        let lima = timezone_id_for_sources(Some(b"America/Lima"), Some("Etc/UTC"));
        let posix = timezone_id_for_sources(Some(b"EST5EDT,M3.2.0/2,M11.1.0/2"), None);
        let empty_override = timezone_id_for_sources(Some(b""), Some("Etc/UTC"));
        let system = timezone_id_for_sources(None, Some("America/New_York"));

        assert_ne!(new_york, lima);
        assert_ne!(new_york, system);
        assert!(posix.is_some());
        assert!(empty_override.is_some());
        assert_ne!(empty_override, system);
        assert_eq!(
            timezone_id_for_sources(
                Some(&vec![b'x'; MAX_TZ_OVERRIDE_BYTES + 1]),
                Some("Etc/UTC")
            ),
            None
        );
        assert_eq!(timezone_id_for_sources(None, None), None);
    }

    #[test]
    fn legacy_cache_without_timezone_identity_is_stale_but_remains_fallback_data() {
        let old_value = serde_json::to_value(snapshot("octocat", 0)).unwrap();
        let legacy = cached_snapshot_for_user(Some(old_value.clone()), "octocat").unwrap();
        assert!(legacy.timezone_id.is_none());

        let today = chrono::Local::now().date_naive();
        assert!(!cache_is_fresh(
            &legacy,
            "octocat",
            today,
            0,
            Some("America/Los_Angeles"),
            200
        ));
        assert!(!cache_is_fresh(&legacy, "octocat", today, 0, None, 200));

        let stale = cached_failure_snapshot(
            legacy,
            "GitHub is unavailable.",
            0,
            Some("America/Los_Angeles"),
        );
        assert_eq!(stale.daily[0].commits, Some(4));
        let warning = stale.warning.unwrap();
        assert!(warning.contains("identity is missing or unavailable"));
        assert!(warning.contains("original daily buckets are retained"));
    }

    #[test]
    fn older_un_namespaced_timezone_identity_is_stale_with_an_identity_warning() {
        let legacy = cache("octocat", 0, Some("America/Los_Angeles"));
        let today = chrono::Local::now().date_naive();
        assert!(!cache_is_fresh(
            &legacy,
            "octocat",
            today,
            0,
            Some("iana:America/Los_Angeles"),
            200
        ));
        let stale = cached_failure_snapshot(
            legacy,
            "GitHub is unavailable.",
            0,
            Some("iana:America/Los_Angeles"),
        );
        let warning = stale.warning.unwrap();
        assert!(warning.contains("time-zone identity does not match"));
        assert!(warning.contains("original daily buckets are retained"));
    }

    #[test]
    fn unknown_current_timezone_is_never_fresh_and_warns_on_fallback() {
        let cached = cache("octocat", 0, Some("Etc/UTC"));
        let today = chrono::Local::now().date_naive();
        assert!(!cache_is_fresh(&cached, "octocat", today, 0, None, 200));
        let stale = cached_failure_snapshot(cached, "GitHub is unavailable.", 0, None);
        assert!(stale
            .warning
            .unwrap()
            .contains("identity is missing or unavailable"));
    }

    #[test]
    fn cached_snapshot_is_only_reused_for_the_matching_account() {
        let value = serde_json::to_value(cache("octocat", 0, Some("Etc/UTC"))).unwrap();
        assert!(cached_snapshot_for_user(Some(value.clone()), "OCTOCAT").is_some());
        assert!(cached_snapshot_for_user(Some(value), "other-user").is_none());
    }

    #[test]
    fn only_the_same_user_and_day_are_taken_over_from_another_device() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let here = Here { now: 1_800_000_000, today, offset: -25_200, timezone: Some("iana:America/Edmonton".into()) };
        let value = |name: &str, at: i64, day: &str, counts: Vec<u64>| serde_json::json!([name, at, day, counts]);
        let good = value("octocat", here.now - 60, "2026-12-31", (0..90).collect());
        let saved = heard(None, "OctoCat", &good, &here).unwrap();
        let cache = cached_snapshot_for_user(Some(saved.clone()), "octocat").unwrap();
        assert!(cache_is_fresh(&cache, "octocat", today, here.offset, here.timezone.as_deref(), here.now));
        assert_eq!((cache.snapshot.daily[0].day.as_str(), cache.snapshot.daily[89].commits), ("2026-10-03", Some(89)));
        assert_eq!(told(saved.clone(), "octocat").unwrap(), good, "passed on without a change, so it does not go round in circles");
        assert!(good.to_string().len() < 400, "{} bytes", good.to_string().len());
        let days = || vec![1; 90];
        for bad in [value("other", here.now, "2026-12-31", days()), value("octocat", here.now, "2026-12-30", days()), value("octocat", here.now + 601, "2026-12-31", days()),
            value("octocat", here.now, "2026-12-31", vec![1; 89]), value("octocat", here.now, "2026-12-31", vec![u64::MAX; 90]), serde_json::json!({"token": "x"})] {
            assert!(heard(None, "octocat", &bad, &here).is_none(), "{bad}");
        }
        assert!(heard(Some(saved.clone()), "octocat", &good, &here).is_none(), "nothing new");
        assert!(heard(Some(saved.clone()), "octocat", &value("octocat", here.now, "2026-12-31", days()), &here).is_some());
        assert!(heard(None, "", &value("", here.now, "2026-12-31", days()), &here).is_none());
        assert!(told(saved, "other").is_none());
    }
}
