//! The optional sign-in with GitHub, which lets the contribution graph count private work.
//!
//! - `secret`: tokens as a type that does not print, serialize, or stay in memory.
//! - `vault`: the system's secret store, the only place where a login is kept.
//! - `wire`: the only requests that carry a token, and where they go.
//! - here: who is signed in, one sign-in at a time, one refresh at a time, and how a login ends.
//!
//! The page learns whether somebody is signed in, the account's name, and the short code while
//! somebody enters it. Updates and the public calendar never use any of this.

mod secret;
mod vault;
mod wire;
#[cfg(test)]
mod tests;

use std::sync::{atomic::{AtomicUsize, Ordering}, Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::github::{ActivitySource, CommitDay, CommitSnapshot, HISTORY_DAYS};
use crate::data::store::{self, SettingsHandle};
pub(crate) use secret::Secret;
use secret::Login;
use vault::{Kept, StoreProblem, Vault};
use wire::{Grant, NoCode, Place, Poll, Problem, Refresh, Unfit};

/// Verenu's OAuth app at GitHub. It is public and no secret. While this is empty, nobody is
/// offered to sign in, so emptying it switches the sign-in off everywhere.
const CLIENT_ID: &str = "Ov23liueJnoUtRaG2sUa";
/// Dev sessions and tests use this one, and only with a stand-in for GitHub.
#[cfg(any(test, feature = "dev-session"))]
const MADE_UP_CLIENT_ID: &str = "Ov00MadeUpForTests00";

/// A login this close to its end is refreshed before it is used.
const SOON: i64 = 300;

/// The app to sign in to, or `None` where nobody can sign in.
fn client_id() -> Option<&'static str> {
    // A test session with the real GitHub must not start a real sign-in either.
    #[cfg(feature = "dev-session")]
    if crate::dev_session::enabled() {
        let stand_in = crate::api::github_access::is_reachable() && !crate::api::github_access::Site::Web.is_real();
        return stand_in.then_some(MADE_UP_CLIENT_ID);
    }
    usable_client_id(CLIENT_ID)
}

fn usable_client_id(id: &'static str) -> Option<&'static str> { (!id.is_empty()).then_some(id) }

/// Why somebody is not signed in any more, or never was. Saved by name, so the message survives
/// a restart.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    SignedOut, Canceled,
    Denied, CodeExpired, Offline, NotSetUp, TooWide, NoProfile, NeverExpires, Unexpected, AccountUnknown,
    StoreMissing, StoreLocked, StoreFailed, SettingsFailed,
    UsernameChanged, LoginExpired, LoginGone, OtherAccount, NotSaved, Interrupted, EarlierLogin,
}

impl Reason {
    fn text(self) -> &'static str {
        match self {
            Self::SignedOut => "You signed out. Your GitHub username stays, with public contributions.",
            Self::Canceled => "You canceled the sign-in, but GitHub had already allowed it.",
            Self::Denied => "The sign-in was canceled at GitHub.",
            Self::CodeExpired => "The code has expired. Sign in again to get a new one.",
            Self::Offline => "Could not reach GitHub. Check your connection and try again.",
            Self::NotSetUp => "GitHub does not offer this sign-in right now. Your username still works.",
            Self::TooWide => "GitHub gave Verenu more access than it asked for. Verenu did not keep the login.",
            Self::NoProfile => "GitHub did not allow Verenu to read your profile information, so it cannot count private contributions. Verenu did not keep the login.",
            Self::NeverExpires => "GitHub gave Verenu a login that never expires. Verenu only accepts logins that do, so it did not keep it.",
            Self::Unexpected => "GitHub sent an answer that Verenu does not understand. Nobody was signed in.",
            Self::AccountUnknown => "GitHub did not say whose account this is. Nobody was signed in.",
            Self::StoreMissing => "Verenu found no place on this device to keep a login safely. Your username still works.",
            Self::StoreLocked => "The password store of this device is locked. Unlock it and try again.",
            Self::StoreFailed => "The password store of this device could not save the login. Nobody was signed in.",
            Self::SettingsFailed => "Verenu could not save its settings. Nobody was signed in.",
            Self::UsernameChanged => "The GitHub username changed, so the sign-in ended.",
            Self::LoginExpired => "Your GitHub sign-in has ended. The graph shows public contributions until you sign in again. If you did not end it yourself, check Verenu on GitHub's page.",
            Self::LoginGone => "Your GitHub login is no longer on this device. Sign in again to count private contributions.",
            Self::OtherAccount => "GitHub answered for a different account, so Verenu signed out.",
            Self::NotSaved => "The password store of this device could not save the renewed login, so Verenu signed out. Sign in again.",
            Self::Interrupted => "The sign-in was interrupted. Sign in again.",
            Self::EarlierLogin => "An earlier GitHub login ended.",
        }
    }
}

impl From<StoreProblem> for Reason {
    fn from(problem: StoreProblem) -> Self {
        match problem { StoreProblem::Missing => Self::StoreMissing, StoreProblem::Locked | StoreProblem::Hidden => Self::StoreLocked, StoreProblem::Failed => Self::StoreFailed }
    }
}

impl From<Unfit> for Reason {
    fn from(unfit: Unfit) -> Self {
        match unfit { Unfit::TooWide => Self::TooWide, Unfit::NoProfile => Self::NoProfile, Unfit::NeverExpires => Self::NeverExpires, Unfit::Unexpected => Self::Unexpected }
    }
}

/// What the settings know about a login. Never the login itself.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
struct Mark {
    /// The account whose login is in the secret store.
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    /// The login has to go, or nobody finished saving it. It is not used any more, and it is
    /// removed as soon as the secret store can be reached.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    leaving: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<Reason>,
    /// Whether GitHub took the request to cancel the login. `None` if there was none to cancel.
    #[serde(skip_serializing_if = "Option::is_none")]
    revoked: Option<bool>,
}

impl Mark {
    fn read(settings: &SettingsHandle) -> Self { Self::from_value(settings.get(store::GITHUB_SIGN_IN)) }
    fn from_value(value: Option<Value>) -> Self { value.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default() }
    fn value(&self) -> Value { if *self == Self::default() { Value::Null } else { json!(self) } }

    /// What is left of it once something new starts. That GitHub may still know a login stays,
    /// until somebody has read it.
    fn carried(&self) -> Self { if self.revoked == Some(false) { Self { reason: Some(Reason::EarlierLogin), revoked: Some(false), ..Default::default() } } else { Self::default() } }
}

fn username(settings: &SettingsHandle) -> String { settings.get(store::GITHUB_USERNAME).and_then(|name| name.as_str().map(str::to_owned)).unwrap_or_default() }

/// The account that is signed in on this device. A login for anybody but the current username is
/// not used, however the username came to change.
pub(crate) fn signed_in(settings: &SettingsHandle) -> Option<String> {
    let mark = Mark::read(settings);
    mark.account.filter(|account| !mark.leaving && !account.is_empty() && account.eq_ignore_ascii_case(&username(settings)))
}

/// Whether saved counts are the ones that only the person who signed in may see.
pub(crate) fn is_private(cache: &Value) -> bool {
    cache.get("source").is_some_and(|source| *source == json!(ActivitySource::SignedIn))
}

/// What has to be saved together with another GitHub username: the counts belong to the old one,
/// and so does the login. Whoever saves this calls `username_changed` afterwards.
pub(crate) fn with_new_username(settings: &SettingsHandle) -> Vec<(&'static str, Value)> {
    let mut mark = Mark::read(settings);
    let mut values = vec![(store::GITHUB_COMMIT_CACHE, Value::Null)];
    if mark.account.is_some() {
        mark.leaving = true;
        mark.reason = Some(Reason::UsernameChanged);
    } else if mark.revoked != Some(false) {
        mark = Mark::default();
    }
    if mark.value() != settings.get(store::GITHUB_SIGN_IN).unwrap_or_default() { values.push((store::GITHUB_SIGN_IN, mark.value())); }
    values
}

/// Everything the page learns.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    available: bool,
    signed_in: bool,
    login: Option<String>,
    /// The short code, only while it can be entered.
    code: Option<String>,
    notice: Option<Notice>,
    /// GitHub's page for taking the access away.
    manage_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Notice { text: String, problem: bool, manage: bool }

impl Notice {
    fn of(mark: &Mark) -> Option<Self> {
        let reason = mark.reason?;
        let mut text = reason.text().to_owned();
        if mark.leaving { text.push_str(" The old login is still in this device's password store, which Verenu cannot reach. Verenu no longer uses it and removes it as soon as it can."); }
        match mark.revoked {
            Some(true) => text.push_str(" The login is gone from this device, and GitHub accepted the request to cancel it. GitHub may send you a message about that."),
            Some(false) => text.push_str(" The login is gone from this device, but GitHub did not confirm that it is canceled. Remove Verenu on GitHub's page to be sure."),
            None => {}
        }
        Some(Self { text, problem: reason != Reason::SignedOut || mark.leaving || mark.revoked == Some(false), manage: mark.leaving || mark.revoked.is_some() || reason == Reason::LoginExpired })
    }
}

/// Something the rest of the app has to know.
pub(crate) enum News {
    /// The page should ask for the state again. It carries nothing.
    State,
    /// The username was set to the account that signed in, and paired devices should hear it.
    Username,
}

/// The sign-in that somebody is in the middle of.
struct Attempt { number: u64, code: Option<String>,
    /// The GitHub username at the start. Once it is another one, this sign-in is over.
    username: String }

/// Everything about the sign-in of this process.
pub(crate) struct Desk {
    /// `None` while nobody can sign in.
    client: Option<&'static str>,
    settings: SettingsHandle,
    vault: Arc<Vault>,
    place: Place,
    tell: Box<dyn Fn(News) + Send + Sync>,
    attempt: Mutex<Option<Attempt>>,
    /// Goes up with every start and cancel. Whatever belongs to an older number is over.
    number: tokio::sync::watch::Sender<u64>,
    /// Held while the login in the store is read, renewed, saved, or removed.
    turn: tokio::sync::Mutex<()>,
    working: AtomicUsize,
    /// A second, or less in tests.
    second: Duration,
}

/// The right to touch the login, in this process and in every other Verenu of this user.
struct Turn<'a> { _here: tokio::sync::MutexGuard<'a, ()>, _everywhere: std::fs::File }

/// Keeps Verenu from restarting itself to save memory in the middle of something.
struct Work<'a>(&'a AtomicUsize);
impl Drop for Work<'_> { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }

const BUSY: &str = "Verenu is still working on your GitHub sign-in. Try again in a moment.";

impl Desk {
    pub(crate) fn of_app(app: &tauri::AppHandle, settings: SettingsHandle) -> Arc<Self> {
        use tauri::{Emitter, Manager};
        let owner = app.clone();
        Self::new(client_id(), settings, vault(app), Place::GitHub, Duration::from_secs(1), Box::new(move |news| {
            if let News::Username = news {
                let stamped = owner.try_state::<crate::DbHandle>().is_some_and(|db| db.lock().is_ok_and(|conn| crate::sync::engine::record_local_setting_change(&conn, store::GITHUB_USERNAME).is_ok()));
                if !stamped { log::warn!("GitHub sign-in: paired devices will not hear the new username yet"); }
                if let Some(manager) = owner.try_state::<crate::sync::SyncManager>() { manager.mark_dirty(); }
            }
            let _ = owner.emit("verenu:github-sign-in", ());
        }))
    }

    fn new(client: Option<&'static str>, settings: SettingsHandle, vault: Vault, place: Place, second: Duration, tell: Box<dyn Fn(News) + Send + Sync>) -> Arc<Self> {
        Arc::new(Self { client, settings, vault: Arc::new(vault), place, tell, attempt: Mutex::default(), number: tokio::sync::watch::channel(0).0, turn: Default::default(), working: AtomicUsize::new(0), second })
    }

    fn attempt(&self) -> MutexGuard<'_, Option<Attempt>> { self.attempt.lock().unwrap_or_else(|error| error.into_inner()) }
    fn work(&self) -> Work<'_> { self.working.fetch_add(1, Ordering::AcqRel); Work(&self.working) }
    fn is_current(&self, number: u64) -> bool { self.attempt().as_ref().is_some_and(|attempt| attempt.number == number) }

    /// Whether a restart would lose something.
    #[cfg_attr(not(lean_tray), allow(dead_code))]
    pub(crate) fn is_busy(&self) -> bool { self.working.load(Ordering::Acquire) > 0 || self.attempt().is_some() }

    /// Whether nobody but the user may change the GitHub username right now.
    pub(crate) fn holds_username(&self) -> bool { self.attempt().is_some() || Mark::read(&self.settings).account.is_some() }

    pub(crate) fn state(&self) -> State {
        let Some(client) = self.client else { return State::default() };
        let (login, mark) = (signed_in(&self.settings), Mark::read(&self.settings));
        State {
            available: true,
            signed_in: login.is_some(),
            login,
            code: self.attempt().as_ref().and_then(|attempt| attempt.code.clone()),
            notice: Notice::of(&mark),
            manage_url: Some(format!("https://github.com/settings/connections/applications/{client}")),
        }
    }

    /// Waits until nothing is under way, such as the answer to a question from before a cancel.
    pub(crate) async fn settled(&self) { while self.working.load(Ordering::Acquire) > 0 { tokio::time::sleep(Duration::from_millis(20)).await; } }

    async fn turn(&self) -> Result<Turn<'_>, String> {
        let here = tokio::time::timeout(Duration::from_secs(30), self.turn.lock()).await.map_err(|_| BUSY)?;
        let directory = self.settings.data_directory().ok_or(BUSY)?;
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(directory.join("github-sign-in.lock")).map_err(|_| "Verenu could not use its data folder.")?;
        for _ in 0..300 {
            if fs2::FileExt::try_lock_exclusive(&file).is_ok() { return Ok(Turn { _here: here, _everywhere: file }); }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(BUSY.into())
    }

    /// The store blocks, and on Linux it starts a runtime of its own.
    async fn store<T: Send + 'static>(&self, work: impl FnOnce(&Vault) -> Result<T, StoreProblem> + Send + 'static) -> Result<T, StoreProblem> {
        let vault = self.vault.clone();
        tokio::task::spawn_blocking(move || work(&vault)).await.unwrap_or(Err(StoreProblem::Failed))
    }

    fn mark(&self, mark: &Mark) -> Result<(), String> { self.settings.save_value(store::GITHUB_SIGN_IN, mark.value()) }

    /// Tells GitHub to cancel tokens, each in a request of its own. GitHub documents the one for
    /// access tokens, and not clearly the one for refresh tokens of this kind of app.
    async fn revoke(&self, tokens: &[Secret]) -> bool {
        let mut all = true;
        for token in tokens { all &= self.place.revoke(token).await; }
        all
    }

    // ---- Signing in ----

    /// Gets a code from GitHub and waits in the background until somebody enters it.
    pub(crate) async fn start(self: &Arc<Self>) -> Result<(), String> {
        let client = self.client.ok_or(NOT_OFFERED)?;
        let _work = self.work();
        if signed_in(&self.settings).is_some() { return Err("You are already signed in with GitHub.".into()); }
        let number = self.begin();
        let code = self.ask(client, number).await;
        let code = match code {
            Ok(code) => code,
            Err(error) => { self.finish_attempt(number); return Err(error); }
        };
        let until = tokio::time::Instant::now() + self.second * u32::try_from(code.lasts).unwrap_or(900);
        {
            let mut attempt = self.attempt();
            let Some(attempt) = attempt.as_mut().filter(|attempt| attempt.number == number) else { return Err(CANCELED.into()) };
            attempt.code = Some(code.user);
        }
        let desk = self.clone();
        tokio::spawn(async move { desk.wait(client, number, code.device, code.pause, until).await });
        (self.tell)(News::State);
        Ok(())
    }

    async fn ask(&self, client: &str, number: u64) -> Result<wire::Code, String> {
        self.reconcile().await;
        {
            let turn = self.turn().await?;
            let mark = Mark::read(&self.settings);
            if mark.account.is_some() { return Err(format!("{} The old login has to go first.", Reason::StoreLocked.text())); }
            self.mark(&mark.carried()).map_err(|_| Reason::SettingsFailed.text())?;
            let words = |reason| match reason {
                Reason::StoreFailed => "The password store of this device does not work, so Verenu cannot keep a login safely. Your username still works.",
                other => other.text(),
            };
            self.end_unknown(&turn).await.map_err(words)?;
            self.store(Vault::check).await.map_err(|problem| words(problem.into()))?;
        }
        if !self.is_current(number) { return Err(CANCELED.into()); }
        self.place.code(client).await.map_err(|problem| match problem {
            NoCode::Unreachable => Reason::Offline.text().into(),
            NoCode::NotSetUp => Reason::NotSetUp.text().into(),
            NoCode::Unexpected => Reason::Unexpected.text().into(),
            NoCode::WrongPage => "GitHub named a page that Verenu does not know, so the sign-in was stopped.".into(),
        })
    }

    fn begin(&self) -> u64 {
        let mut attempt = self.attempt();
        self.number.send_modify(|number| *number += 1);
        let number = *self.number.borrow();
        *attempt = Some(Attempt { number, code: None, username: username(&self.settings) });
        number
    }

    /// Ends the sign-in that is going on. Returns whether it was this one.
    fn finish_attempt(&self, number: u64) -> bool {
        let mut attempt = self.attempt();
        attempt.take_if(|attempt| attempt.number == number).is_some()
    }

    /// Stops waiting for a code. An answer that still arrives signs nobody in.
    pub(crate) fn cancel(&self) {
        let had = {
            let mut attempt = self.attempt();
            self.number.send_modify(|number| *number += 1);
            attempt.take().is_some()
        };
        if had { (self.tell)(News::State); }
    }

    /// Stops waiting, and puts the last message away, because somebody has read it.
    pub(crate) fn close(&self) -> Result<(), String> {
        self.cancel();
        self.dismiss(Mark::read(&self.settings))
    }

    /// Puts away the message of `read`, and not one that came since.
    fn dismiss(&self, read: Mark) -> Result<(), String> {
        if read.leaving || read.reason.is_none() { return Ok(()); }
        let mut changed = false;
        let saved = self.settings.save_values_with_commit([(store::GITHUB_SIGN_IN, Mark { account: read.account.clone(), ..Default::default() }.value())], |current| {
            changed = Mark::from_value(current.get_cloned(store::GITHUB_SIGN_IN)) != read;
            if changed { Err(OVER.into()) } else { Ok(()) }
        }, || Ok(()));
        if changed { return Ok(()); }
        saved?;
        (self.tell)(News::State);
        Ok(())
    }

    async fn wait(self: Arc<Self>, client: &'static str, number: u64, device: Secret, mut pause: u64, until: tokio::time::Instant) {
        let _work = self.work();
        let mut numbers = self.number.subscribe();
        loop {
            // The code must not stay on the page longer than it works.
            let next = (tokio::time::Instant::now() + self.second * u32::try_from(pause.min(900)).unwrap_or(900)).min(until);
            tokio::select! {
                _ = tokio::time::sleep_until(next) => {}
                // A cancel stops the pause, never a question that is already on its way: GitHub
                // may be handing out a login, and that has to be canceled as well.
                _ = numbers.wait_for(|current| *current != number) => return,
            }
            if tokio::time::Instant::now() >= until { return self.fail(number, Reason::CodeExpired, None); }
            let poll = self.place.poll(client, &device);
            tokio::pin!(poll);
            let answer = tokio::select! {
                answer = &mut poll => answer,
                // The code is over. A login that still comes finds nobody waiting, and is canceled.
                _ = tokio::time::sleep_until(until) => { self.fail(number, Reason::CodeExpired, None); poll.await }
            };
            let reason = match answer {
                Poll::Waiting => continue,
                // The connection may come back before the code expires.
                Poll::Unreachable => { pause = pause.max((pause + wire::SHORTEST_PAUSE).min(60)); continue; }
                Poll::SlowDown(named) => { pause = pause.saturating_add(wire::SHORTEST_PAUSE).max(named.unwrap_or(0)).min(900); continue; }
                Poll::Granted(grant) => return self.arrive(number, grant).await,
                Poll::Denied => Reason::Denied,
                Poll::Expired => Reason::CodeExpired,
                Poll::NotSetUp => Reason::NotSetUp,
                Poll::Unexpected => Reason::Unexpected,
            };
            return self.fail(number, reason, None);
        }
    }

    fn fail(&self, number: u64, reason: Reason, revoked: Option<bool>) {
        let mut mark = Mark::read(&self.settings);
        // `accept` said this in case Verenu is closed before GitHub answers. Now it has.
        if mark.reason == Some(Reason::Interrupted) && mark.account.is_none() { mark = Mark::default(); }
        // An earlier login that GitHub may still know outlives this sign-in.
        let earlier = mark.revoked == Some(false);
        if self.finish_attempt(number) {
            // A login that could not be removed keeps its mark.
            (mark.reason, mark.revoked) = (Some(reason), if earlier { Some(false) } else { revoked });
        } else if revoked == Some(false) {
            // Canceled, and a login arrived anyway. It only matters if GitHub may still know it.
            let alone = mark.account.is_none() && self.attempt().is_none();
            mark.reason = mark.reason.or(Some(if alone { Reason::Canceled } else { Reason::EarlierLogin }));
            mark.revoked = revoked;
        } else if mark == Mark::read(&self.settings) { return }
        if self.mark(&mark).is_err() { log::warn!("GitHub sign-in: could not save why it stopped"); }
        (self.tell)(News::State);
    }

    /// Another username was saved while somebody signs in. Theirs must not replace it.
    fn end_attempt_for_another_username(&self) {
        let number = {
            let attempt = self.attempt();
            let Some(attempt) = attempt.as_ref().filter(|attempt| attempt.username != username(&self.settings)) else { return };
            // Under the lock, so it stops this one and never one that starts right after it.
            self.number.send_modify(|number| *number += 1);
            attempt.number
        };
        self.fail(number, Reason::UsernameChanged, None);
    }

    /// Somebody entered the code and GitHub sent a login.
    async fn arrive(self: &Arc<Self>, number: u64, grant: Grant) {
        let tokens = grant.tokens;
        if let Err(reason) = self.accept(number, grant.login).await {
            let revoked = self.revoke(&tokens).await;
            // Another sign-in may be saving its own mark by now.
            let _turn = self.turn().await;
            self.fail(number, reason, Some(revoked));
        }
    }

    async fn accept(&self, number: u64, login: Result<wire::NewLogin, Unfit>) -> Result<(), Reason> {
        // Nobody reads this reason: the attempt it belongs to is over.
        const OVER: Reason = Reason::Interrupted;
        let login = login?;
        if !self.is_current(number) { return Err(OVER); }
        let day = Day::today();
        let viewer = self.place.viewer(login.access(), day.start, day.end).await.map_err(|_| Reason::AccountUnknown)?;
        let (account, login) = (viewer.name.clone(), login.of(viewer.account, now()));
        let counts = crate::commands::github::to_cache(day.snapshot(viewer));
        let _turn = self.turn().await.map_err(|_| OVER)?;
        if !self.is_current(number) { return Err(OVER); }
        let carried = Mark::read(&self.settings).carried();
        // From here until the end, a crash leaves a mark that removes the login at the next start.
        let unfinished = Mark { account: Some(account.clone()), leaving: true, reason: Some(Reason::Interrupted), revoked: carried.revoked };
        self.mark(&unfinished).map_err(|_| Reason::SettingsFailed)?;
        let saved = self.store(move |vault| vault.write(&login)).await.map_err(Reason::from);
        let done = saved.and_then(|()| {
            // A cancel waits for this lock, so it comes either before or after all of it.
            let mut attempt = self.attempt();
            let Some(started) = attempt.as_ref().filter(|attempt| attempt.number == number) else { return Err(OVER) };
            self.save_account(&started.username, &account, &carried, Some(counts.clone()))?;
            *attempt = None;
            Ok(())
        });
        if let Err(reason) = done {
            // If it cannot be removed, the mark stays and the next start tries again.
            if self.store(Vault::remove).await.is_ok() {
                let unsure = Mark { reason: carried.reason.or(Some(Reason::Interrupted)), revoked: Some(false), ..Default::default() };
                let _ = self.mark(&unsure);
            }
            return Err(reason);
        }
        (self.tell)(News::Username);
        Ok(())
    }

    /// Saves whose login it is, unless the username is not `was` any more.
    fn save_account(&self, was: &str, account: &str, mark: &Mark, counts: Option<Value>) -> Result<(), Reason> {
        let (mut moved, counts_are_new) = (false, counts.is_some());
        let values = [(store::GITHUB_USERNAME, json!(account)), (store::GITHUB_SIGN_IN, Mark { account: Some(account.to_owned()), ..mark.clone() }.value())];
        self.settings.save_values_with_commit(values.into_iter().chain(counts.map(|counts| (store::GITHUB_COMMIT_CACHE, counts))), |current| {
            moved = current.get(store::GITHUB_USERNAME).and_then(Value::as_str).unwrap_or_default() != was;
            if moved { return Err(OVER.into()); }
            // While nobody else can save, so public counts that are on their way cannot come after.
            if !account.eq_ignore_ascii_case(was) || counts_are_new { crate::commands::github::invalidate_github_refresh_owner(); }
            Ok(())
        }, || Ok(())).map(|_| ()).map_err(|_| if moved { Reason::UsernameChanged } else { Reason::SettingsFailed })
    }

    // ---- Counts ----

    /// The contributions of the account that is signed in, private ones included.
    pub(crate) async fn counts(self: &Arc<Self>) -> Result<CommitSnapshot, String> {
        // On its own, so nothing stops it between a new login and saving that login.
        let desk = self.clone();
        tokio::spawn(async move { desk.read_counts().await }).await.unwrap_or_else(|_| Err(Problem::Unexpected.text().into()))
    }

    async fn read_counts(&self) -> Result<CommitSnapshot, String> {
        let _work = self.work();
        let day = Day::today();
        let mut refused: Option<Secret> = None;
        for _ in 0..2 {
            let (login, was) = { let turn = self.turn().await?; (self.usable(&turn, refused.as_ref()).await?, username(&self.settings)) };
            let viewer = match self.place.viewer(&login.access, day.start, day.end).await {
                Err(Problem::Refused) => { refused = Some(login.access); continue; }
                answer => answer.map_err(Problem::text)?,
            };
            let turn = self.turn().await?;
            // Somebody else may have signed in since.
            let Some(account) = signed_in(&self.settings).filter(|account| account.eq_ignore_ascii_case(&was)) else { return Err(OVER.into()) };
            if viewer.account != login.account || viewer.name != account {
                // Only the login that gave this answer, in case there is another one by now.
                if !matches!(self.store(Vault::read).await, Ok(Kept::Login(kept)) if kept.account == login.account) { return Err(OVER.into()); }
                if viewer.account != login.account { self.end(&turn, Reason::OtherAccount).await?; return Err(OVER.into()); }
                self.save_account(&was, &viewer.name, &Mark::read(&self.settings), None).map_err(Reason::text)?;
                (self.tell)(News::Username);
            }
            return Ok(day.snapshot(viewer));
        }
        Err("GitHub did not accept your sign-in. Try again later, or sign out and in again.".into())
    }

    /// A login to use now. Renews it if it ends soon, or if GitHub just `refused` it.
    async fn usable(&self, turn: &Turn<'_>, refused: Option<&Secret>) -> Result<Login, String> {
        if signed_in(&self.settings).is_none() { return Err(OVER.into()); }
        let login = match self.store(Vault::read).await {
            Ok(Kept::Login(login)) => login,
            Ok(Kept::Nothing | Kept::Unreadable) => { self.end(turn, Reason::LoginGone).await?; return Err(OVER.into()); }
            // Still signed in. The store may be unlocked later.
            Err(StoreProblem::Locked | StoreProblem::Hidden) => return Err("The password store of this device is locked, so Verenu cannot use your GitHub sign-in. Unlock it and refresh.".into()),
            Err(_) => return Err("The password store of this device does not answer, so Verenu cannot use your GitHub sign-in right now.".into()),
        };
        if refused != Some(&login.access) && login.access_until - now() > SOON { return Ok(login); }
        let client = self.client.ok_or(NOT_OFFERED)?;
        let grant = match self.place.refresh(client, &login.refresh).await {
            Refresh::Granted(grant) => grant,
            Refresh::Bad => { self.end(turn, Reason::LoginExpired).await?; return Err(OVER.into()); }
            Refresh::Problem(problem) => return Err(problem.text().into()),
        };
        // The old login is dead now. The new one is saved before anybody uses it.
        let (tokens, renewed) = (grant.tokens, grant.login.map(|new| new.of(login.account, now())));
        let reason = match renewed {
            Ok(renewed) => {
                let copy = renewed.clone();
                match self.store(move |vault| vault.write(&copy)).await { Ok(()) => return Ok(renewed), Err(_) => Reason::NotSaved }
            }
            Err(unfit) => unfit.into(),
        };
        self.end_with(turn, reason, tokens).await?;
        Err(OVER.into())
    }

    // ---- The end of a login ----

    pub(crate) async fn sign_out(&self) -> Result<(), String> {
        let _work = self.work();
        self.cancel();
        let turn = self.turn().await?;
        if Mark::read(&self.settings).account.is_none() { return Ok(()); }
        // The counts go even if the login cannot, and the login even if they cannot.
        let _ = self.forget_counts();
        self.store(Vault::read).await.map_err(|problem| match problem {
            StoreProblem::Locked | StoreProblem::Hidden => "The password store of this device is locked, so the login is still there and you are still signed in. Unlock it and sign out again.",
            _ => "The password store of this device does not answer, so the login is still there and you are still signed in. Try again later.",
        })?;
        self.end(&turn, Reason::SignedOut).await
    }

    fn forget_counts(&self) -> Result<(), String> {
        crate::commands::github::invalidate_github_refresh_owner();
        if self.settings.get(store::GITHUB_COMMIT_CACHE).is_some_and(|cache| is_private(&cache)) { self.settings.save_value(store::GITHUB_COMMIT_CACHE, Value::Null)?; }
        Ok(())
    }

    async fn end(&self, turn: &Turn<'_>, reason: Reason) -> Result<(), String> { self.end_with(turn, reason, Vec::new()).await }

    /// Removes the login from this device, then tells GitHub to cancel it, along with `more`.
    /// Trouble with the settings file stops neither.
    async fn end_with(&self, _turn: &Turn<'_>, reason: Reason, more: Vec<Secret>) -> Result<(), String> {
        let before = Mark::read(&self.settings);
        let earlier = before.revoked.filter(|revoked| !revoked);
        let forgotten = self.forget_counts();
        // If anything stops this, the next start goes on from here.
        let _ = self.mark(&Mark { leaving: true, reason: Some(reason), revoked: earlier, ..before.clone() });
        let kept = self.store(|vault| { let kept = vault.read()?; vault.remove()?; Ok(kept) }).await;
        let mut tokens = more;
        // After a renewal, or when GitHub has ended the login, the saved tokens are dead already.
        let ended_by_github = reason == Reason::LoginExpired;
        if let (Ok(Kept::Login(login)), true, false) = (&kept, tokens.is_empty(), ended_by_github) { tokens = vec![login.access.clone(), login.refresh.clone()]; }
        // There was a login, and nothing is left to cancel it with.
        let lost = tokens.is_empty() && !ended_by_github && matches!(kept, Ok(Kept::Nothing | Kept::Unreadable));
        let gone = kept.is_ok();
        let account = before.account.filter(|_| !gone);
        // Said before GitHub answers, in case Verenu is closed in the meantime.
        let mut mark = Mark { leaving: !gone, account, reason: Some(reason), revoked: (lost || !tokens.is_empty()).then_some(false).or(earlier) };
        let mut saved = self.mark(&mark);
        if !tokens.is_empty() && self.revoke(&tokens).await && earlier.is_none() {
            mark.revoked = Some(true);
            saved = self.mark(&mark);
        }
        (self.tell)(News::State);
        forgotten.and(saved)?;
        if gone { Ok(()) } else { Err(OVER.into()) }
    }

    /// Ends a login that the settings do not know. They were reset, or an older Verenu that knows
    /// nothing of the sign-in deleted them.
    async fn end_unknown(&self, _turn: &Turn<'_>) -> Result<(), Reason> {
        let tokens = match self.store(Vault::read).await? {
            Kept::Nothing => return Ok(()),
            Kept::Login(login) => vec![login.access, login.refresh],
            Kept::Unreadable => Vec::new(),
        };
        let before = Mark::read(&self.settings);
        // Before it is gone, or nobody would ever hear of it.
        self.mark(&Mark { reason: Some(Reason::EarlierLogin), revoked: Some(false), ..Default::default() }).map_err(|_| Reason::SettingsFailed)?;
        if let Err(problem) = self.store(Vault::remove).await { let _ = self.mark(&before); return Err(problem.into()); }
        if !tokens.is_empty() && self.revoke(&tokens).await { let _ = self.mark(&before); }
        Ok(())
    }

    /// Removes a login that no longer belongs to the username, or that was not saved completely.
    /// Does not touch the secret store of people who never signed in.
    pub(crate) async fn reconcile(&self) {
        // Once the sign-in is switched off, the logins that are left go as well.
        let is_right = |mark: &Mark| mark.account.is_none() || self.client.is_some() && signed_in(&self.settings).is_some();
        if is_right(&Mark::read(&self.settings)) {
            if signed_in(&self.settings).is_none() && self.forget_counts_of_nobody().is_err() { log::warn!("GitHub sign-in: could not remove saved counts"); }
            return;
        }
        let _work = self.work();
        let Ok(turn) = self.turn().await else { return };
        let mark = Mark::read(&self.settings);
        if is_right(&mark) { return; }
        if self.end(&turn, mark.reason.unwrap_or(Reason::UsernameChanged)).await.is_err() { log::warn!("GitHub sign-in: an old login could not be removed yet"); }
    }

    fn forget_counts_of_nobody(&self) -> Result<(), String> {
        if self.settings.get(store::GITHUB_COMMIT_CACHE).is_some_and(|cache| is_private(&cache)) { self.forget_counts() } else { Ok(()) }
    }

    /// Before everything is deleted, while there still is a network. Refused with `NOT_CANCELED`
    /// if GitHub may still know a login, unless it is to go on `anyway`. Refused in any case while
    /// a login cannot be removed here, because `remove_for_deletion` would then wait for that.
    pub(crate) async fn leave(&self, anyway: bool) -> Result<(), String> {
        let all = async {
            let _ = self.sign_out().await;
            // A login may still arrive from a sign-in that was canceled just now.
            self.settled().await;
            let Ok(turn) = self.turn().await else { return false };
            if Mark::read(&self.settings).account.is_some() { return false; }
            matches!(self.end_unknown(&turn).await, Ok(()) | Err(Reason::StoreMissing))
        };
        let done = tokio::time::timeout(Duration::from_secs(40), all).await.unwrap_or(false);
        let mark = Mark::read(&self.settings);
        if mark.account.is_some() { return Err(STILL_HERE.into()); }
        // A login that GitHub refused to renew can have a successor that never got here.
        let canceled = done && mark.revoked != Some(false) && mark.reason != Some(Reason::LoginExpired);
        if !canceled && !anyway { return Err(NOT_CANCELED.into()); }
        removed_for_deletion(self.store(Vault::remove).await, false).map_err(|_| STILL_HERE.into())
    }
}

const NOT_OFFERED: &str = "Signing in with GitHub is not available in this version.";
/// The page knows this one and offers to delete anyway.
const NOT_CANCELED: &str = "github_login_not_canceled";
const STILL_HERE: &str = "Nothing is deleted yet. Verenu could not remove the GitHub login from this device's password store. Unlock the store and try again.";
const CANCELED: &str = "The sign-in was canceled.";
/// Nobody reads this: whoever asked for counts finds out that the login has changed.
const OVER: &str = "You are not signed in with GitHub any more.";

impl Problem {
    fn text(self) -> &'static str {
        match self {
            Self::Unreachable => "Could not reach GitHub. Check your connection and try again.",
            Self::Refused => "GitHub did not accept your sign-in. Try again later, or sign out and in again.",
            Self::Unexpected => "GitHub is unavailable right now. Try again later.",
        }
    }
}

fn now() -> i64 { chrono::Utc::now().timestamp() }

/// The same 90 days as the public calendar.
struct Day { start: NaiveDate, end: NaiveDate, offset: i32 }

impl Day {
    fn today() -> Self {
        let now = chrono::Local::now();
        let end = now.date_naive();
        Self { start: end - chrono::Duration::days(HISTORY_DAYS - 1), end, offset: now.offset().local_minus_utc() }
    }

    fn snapshot(&self, viewer: wire::Viewer) -> CommitSnapshot {
        let daily: Vec<_> = self.start.iter_days().take(HISTORY_DAYS as usize).map(|day| CommitDay { day: day.to_string(), commits: viewer.days.get(&day).copied() }).collect();
        // It can be tomorrow here while GitHub has not started the day yet.
        let complete = daily[..daily.len() - 1].iter().all(|day| day.commits.is_some());
        CommitSnapshot {
            source: ActivitySource::SignedIn,
            username: viewer.name.to_ascii_lowercase(),
            fetched_at: now(),
            start_day: self.start.to_string(),
            end_day: self.end.to_string(),
            utc_offset: self.offset,
            complete,
            daily,
            warning: (!complete).then(|| "GitHub did not send every day. Missing days are unknown.".to_owned()),
        }
    }
}

fn vault(app: &tauri::AppHandle) -> Vault {
    #[cfg(feature = "dev-session")]
    if crate::dev_session::enabled() { return Vault::new(dev_store(app), format!("github_login_dev_{}", std::process::id())); }
    Vault::new(vault::system_store(app), vault::NAME)
}

/// Dev sessions keep a login in memory, so they never touch the one of the installed app.
/// `VERENU_DEV_GITHUB_STORE` plays a store that is `missing` or `locked`, or takes the real one.
#[cfg(feature = "dev-session")]
fn dev_store(app: &tauri::AppHandle) -> Box<dyn vault::Store> {
    static MEMORY: std::sync::LazyLock<vault::MemoryStore> = std::sync::LazyLock::new(|| {
        let store = vault::MemoryStore::default();
        store.lock().broken = match std::env::var("VERENU_DEV_GITHUB_STORE").as_deref() { Ok("missing") => Some(StoreProblem::Missing), Ok("locked") => Some(StoreProblem::Locked), _ => None };
        store
    });
    if std::env::var("VERENU_DEV_GITHUB_STORE").as_deref() == Ok("system") { vault::system_store(app) } else { Box::new(MEMORY.clone()) }
}

/// Another username was saved, here or by a paired device. The login of the old one goes now.
pub(crate) fn username_changed(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(desk) = app.try_state::<Arc<Desk>>() else { return };
    let desk = desk.inner().clone();
    desk.end_attempt_for_another_username();
    tauri::async_runtime::spawn(async move { desk.reconcile().await; });
}

/// Part of "Delete my data". Unlike a sign-out, this has to work, or the deletion waits.
pub(crate) async fn remove_for_deletion(app: &tauri::AppHandle, was_signed_in: bool) -> Result<(), String> {
    let vault = vault(app);
    removed_for_deletion(tokio::task::spawn_blocking(move || vault.remove()).await.unwrap_or(Err(StoreProblem::Failed)), was_signed_in)
}

fn removed_for_deletion(removed: Result<(), StoreProblem>, was_signed_in: bool) -> Result<(), String> {
    match removed {
        // Nothing says that there ever was a login, so nobody has to unlock anything.
        Err(StoreProblem::Missing | StoreProblem::Hidden) if !was_signed_in => Ok(()),
        other => other.map_err(|_| "The GitHub login could not be removed from the password store of this device".into()),
    }
}

/// Whether the settings say that a login is, or may be, in the secret store.
pub(crate) fn may_have_login(mark: Option<&Value>) -> bool { mark.is_some_and(|mark| mark.get("account").is_some_and(|account| !account.is_null())) }
