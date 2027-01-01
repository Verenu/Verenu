//! Which version is the newest, told over real links.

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
