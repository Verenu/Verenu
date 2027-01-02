//! What one device learned from GitHub, told over real links.

use super::link_tests::{join, Device, A, B, C};
use crate::api::update_answers::{asked, read, Answer};
use crate::api::updater::UpdateChannel::Beta;

const OLD: &str = "0.21.0-nightly.20261230";
const NEW: &str = "0.21.0-nightly.20261231";

fn now() -> i64 { chrono::Utc::now().timestamp() }

impl Device {
    fn answer(&self) -> Option<Answer> { read(&self.host.answers.lock().unwrap(), Beta) }
    /// Asks a GitHub that says `version`.
    fn ask(&self, version: &str, at: i64) {
        let mut answers = self.host.answers.lock().unwrap();
        *answers = asked(answers.clone(), Beta, version.into(), at);
        drop(answers);
        self.poke();
    }
    fn needs_to_ask(&self, running: &str) -> bool { self.answer().is_none_or(|answer| !answer.is_enough(running, now())) }
    fn news_sent(&self) -> i64 { self.count("SELECT COUNT(*) FROM sync_known_items WHERE item LIKE 'news:%' AND sent IS NOT NULL") }
}

async fn sync(a: &Device, b: &Device) {
    let link = join(a, b);
    link.flush().await;
    link.close().await;
}

#[tokio::test]
async fn one_device_asks_for_all() {
    let (a, b, c) = (Device::new(A), Device::new(B), Device::new(C));
    a.pair(&b);
    b.pair(&c);
    for device in [&a, &b, &c] { device.ask(OLD, now() - 7 * 3600); }
    assert!([&a, &b, &c].iter().all(|device| device.needs_to_ask(OLD)));
    a.ask(OLD, now());
    sync(&a, &b).await;
    // The third one never meets the first.
    sync(&b, &c).await;
    assert!(![&a, &b, &c].iter().any(|device| device.needs_to_ask(OLD)));
    // Something newer: each still has to ask GitHub itself before it offers anything.
    a.ask(NEW, now() + 1);
    sync(&a, &b).await;
    assert_eq!(b.answer().unwrap().version, NEW);
    assert!(b.needs_to_ask(OLD) && !b.needs_to_ask(NEW));
}

#[tokio::test]
async fn nobody_else_online_means_asking_alone() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    b.ask(OLD, now());
    assert!(a.needs_to_ask(OLD));
}

#[tokio::test]
async fn two_devices_that_ask_at_once_agree_and_fall_silent() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let link = join(&a, &b);
    link.flush().await;
    let at = now();
    a.ask(OLD, at);
    b.ask(NEW, at);
    link.flush().await;
    assert_eq!((a.answer().unwrap().version, b.answer().unwrap().version), (NEW.into(), NEW.into()));
    let quiet = link.total();
    a.poke();
    b.poke();
    link.flush().await;
    let again = link.total();
    a.ask(NEW, at + 1);
    link.flush().await;
    let bytes = link.total() - again;
    assert!(bytes < 400, "{bytes} bytes for one answer, after {quiet}");
    assert_eq!(b.answer().unwrap().at, at + 1);
    link.close().await;
}

#[tokio::test]
async fn an_older_version_is_not_told_until_it_is_updated() {
    let (a, mut old) = (Device::new(A), Device::new(B));
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((4, 1));
    a.pair(&old);
    a.ask(NEW, now());
    a.word("Kowalski");
    sync(&a, &old).await;
    assert_eq!((a.news_sent(), old.answer()), (0, None));
    assert_eq!(old.count("SELECT COUNT(*) FROM dictionary"), 1, "everything else still syncs");
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((super::compat::DATA_VERSION, 1));
    sync(&a, &old).await;
    assert_eq!(old.answer().unwrap().version, NEW);
}

fn contributions(name: &str, count: u64) -> serde_json::Value {
    let here = crate::commands::github::Here::read();
    let value = serde_json::json!([name, here.now, here.today.to_string(), vec![count; 90]]);
    crate::commands::github::heard(None, name, &value, &here).unwrap()
}

#[tokio::test]
async fn a_username_and_its_contributions_reach_every_device() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    // From before usernames were synced.
    a.host.set_github_username("octocat", (1, A));
    *a.host.contributions.lock().unwrap() = Some(contributions("octocat", 3));
    sync(&a, &b).await;
    assert_eq!(b.host.github_username(), "octocat");
    assert_eq!(*b.host.contributions.lock().unwrap(), *a.host.contributions.lock().unwrap(), "in the same step");
    // A later choice wins, and so does disconnecting.
    b.host.set_github_username("", (now() * 1000, B));
    sync(&a, &b).await;
    assert_eq!(a.host.github_username(), "");
}

#[tokio::test]
async fn another_username_keeps_its_own_contributions() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for device in [&a, &b] { super::store::set_setting_stamp(&device.db.lock().unwrap(), crate::data::store::GITHUB_USERNAME, 50, B).unwrap(); device.host.set_github_username("other", (50, B)); }
    *a.host.contributions.lock().unwrap() = Some(contributions("octocat", 3));
    *b.host.contributions.lock().unwrap() = Some(contributions("other", 5));
    let before = b.host.contributions.lock().unwrap().clone();
    sync(&a, &b).await;
    assert_eq!(*b.host.contributions.lock().unwrap(), before);
}

#[tokio::test]
async fn an_older_version_gets_the_username_once_it_is_updated() {
    let (a, mut old) = (Device::new(A), Device::new(B));
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((5, 1));
    a.pair(&old);
    a.host.set_github_username("octocat", (1, A));
    sync(&a, &old).await;
    assert_eq!(a.count("SELECT COUNT(*) FROM sync_known_items WHERE item='setting:github_username' AND sent IS NOT NULL"), 0);
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((super::compat::DATA_VERSION, 1));
    sync(&a, &old).await;
    assert_eq!(old.host.github_username(), "octocat");
}

#[tokio::test]
async fn an_older_version_hears_that_the_group_offer_is_over_once_it_is_updated() {
    use crate::data::store::GROUP_SUGGESTION_DONE;
    let (a, mut old) = (Device::new(A), Device::new(B));
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((5, 1));
    a.pair(&old);
    a.host.settings.lock().unwrap().insert(GROUP_SUGGESTION_DONE.into(), true.into());
    a.host.stamps.lock().unwrap().insert(GROUP_SUGGESTION_DONE.into(), (1, A.into()));
    sync(&a, &old).await;
    assert_eq!(a.count("SELECT COUNT(*) FROM sync_known_items WHERE item='setting:group_suggestion_done' AND sent IS NOT NULL"), 0);
    std::sync::Arc::get_mut(&mut old.host).unwrap().set_data_versions((super::compat::DATA_VERSION, 1));
    sync(&a, &old).await;
    assert_eq!(old.host.settings.lock().unwrap().get(GROUP_SUGGESTION_DONE), Some(&true.into()));
}

#[tokio::test]
async fn pairing_does_not_keep_out_the_answer_to_the_group_offer() {
    use crate::data::store::GROUP_SUGGESTION_DONE;
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    a.host.settings.lock().unwrap().insert(GROUP_SUGGESTION_DONE.into(), true.into());
    a.host.stamps.lock().unwrap().insert(GROUP_SUGGESTION_DONE.into(), (1, A.into()));
    // What pairing does on a device that is set up and never got an answer.
    for key in super::engine::settings_chosen_by_pairing() { b.host.stamps.lock().unwrap().insert(key, (50, B.into())); }
    super::store::seed_setting_stamps(&b.db.lock().unwrap(), B, &super::engine::settings_chosen_by_pairing()).unwrap();
    sync(&a, &b).await;
    assert_eq!(b.host.settings.lock().unwrap().get(GROUP_SUGGESTION_DONE), Some(&true.into()));
}

/// What the page of somebody who signed in shows, in its saved form.
fn private_counts(name: &str, count: u64) -> serde_json::Value {
    let mut cache = contributions(name, count);
    cache["source"] = "signed_in".into();
    cache
}

#[tokio::test]
async fn private_contributions_reach_nobody_and_are_not_replaced() {
    use super::compat::DATA_VERSION;
    const PRIVATE: u64 = 79_193;
    for (ours, theirs) in [(DATA_VERSION, DATA_VERSION), (DATA_VERSION, 5), (5, DATA_VERSION), (DATA_VERSION, 4)] {
        let (mut signed_in, mut other) = (Device::new(A), Device::new(B));
        for (device, version) in [(&mut signed_in, ours), (&mut other, theirs)] { std::sync::Arc::get_mut(&mut device.host).unwrap().set_data_versions((version, 1)); }
        signed_in.pair(&other);
        for device in [&signed_in, &other] { device.host.set_github_username("octocat", (1, A)); }
        let private = private_counts("octocat", PRIVATE);
        *signed_in.host.contributions.lock().unwrap() = Some(private.clone());
        // First alone, then with public counts of the other one, which are newer.
        sync(&signed_in, &other).await;
        assert!(other.host.contributions.lock().unwrap().is_none(), "{ours} {theirs}");
        let mut public = contributions("octocat", 3);
        public["fetched_at"] = (now() + 5).into();
        *other.host.contributions.lock().unwrap() = Some(public.clone());
        sync(&signed_in, &other).await;
        sync(&other, &signed_in).await;
        assert!(*signed_in.host.contributions.lock().unwrap() == Some(private), "{ours} {theirs}");
        assert_eq!(*other.host.contributions.lock().unwrap(), Some(public));
        let received = other.host.received.lock().unwrap().join("\n");
        assert!(!received.contains("79193") && !received.contains("signed_in"), "{received}");
    }
}

#[test]
fn nothing_about_a_sign_in_is_a_setting_that_syncs() {
    use crate::data::store::{GITHUB_COMMIT_CACHE, GITHUB_SIGN_IN};
    for key in [GITHUB_SIGN_IN, GITHUB_COMMIT_CACHE] {
        assert!(!super::engine::SYNCABLE_SETTINGS.contains(&key));
        assert!(crate::commands::settings::validate_setting(key, &serde_json::json!({ "account": "octocat" })).is_err(), "another device cannot set it");
    }
}
