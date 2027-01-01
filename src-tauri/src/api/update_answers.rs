//! Which version is the newest, and when a device asked GitHub.
//!
//! Paired devices tell each other, so that one request serves all of them. What another device
//! says can only save a request. It never leads to a download: a device that hears of something
//! newer asks GitHub itself, and takes the address and the checksum from there.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::updater::{may_be_newer, release_version, UpdateChannel};

/// How long an answer counts.
pub(crate) const LASTS: i64 = 6 * 60 * 60;
/// A device asks at least this often, whatever the others say.
const OWN_LASTS: i64 = 7 * 24 * 60 * 60;
/// Clocks differ a little.
const CLOCKS: i64 = 10 * 60;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct Answer {
    pub at: i64,
    pub version: String,
    /// When this device last asked GitHub itself.
    #[serde(default)]
    pub own: i64,
}

impl Answer {
    /// Whether this answer makes a request unnecessary.
    pub fn is_enough(&self, current: &str, now: i64) -> bool {
        is_recent(self.at, now) && (-CLOCKS..OWN_LASTS).contains(&(now - self.own)) && !may_be_newer(&self.version, current)
    }
}

pub(crate) fn is_recent(at: i64, now: i64) -> bool { (-CLOCKS..LASTS).contains(&(now - at)) }

fn name(channel: UpdateChannel) -> &'static str {
    match channel { UpdateChannel::Beta => "beta", UpdateChannel::Stable => "stable" }
}

pub(crate) fn read(saved: &Value, channel: UpdateChannel) -> Option<Answer> {
    serde_json::from_value(saved.get(name(channel))?.clone()).ok()
}

fn with(saved: Value, channel: UpdateChannel, answer: Answer) -> Value {
    let mut saved = if saved.is_object() { saved } else { json!({}) };
    saved[name(channel)] = json!(answer);
    saved
}

/// Notes what GitHub said.
pub(crate) fn asked(saved: Value, channel: UpdateChannel, version: String, now: i64) -> Value {
    with(saved, channel, Answer { at: now, version, own: now })
}

/// What paired devices get to know: a time and a version for each channel.
pub(crate) fn told(saved: &Value) -> Vec<(String, Value)> {
    [UpdateChannel::Beta, UpdateChannel::Stable].into_iter()
        .filter_map(|channel| read(saved, channel).map(|answer| (format!("update:{}", name(channel)), json!([answer.at, answer.version])))).collect()
}

/// Takes over what another device said, if it is news.
pub(crate) fn heard(saved: Value, key: &str, value: &Value, now: i64) -> Option<Value> {
    let channel = match key { "update:beta" => UpdateChannel::Beta, "update:stable" => UpdateChannel::Stable, _ => return None };
    let (at, version): (i64, String) = serde_json::from_value(value.clone()).ok()?;
    if at > now + CLOCKS || version.len() > 64 || release_version(&version).as_ref() != Some(&version) { return None; }
    let known = read(&saved, channel);
    if known.as_ref().is_some_and(|known| (known.at, &known.version) >= (at, &version)) { return None; }
    Some(with(saved, channel, Answer { at, version, own: known.map_or(0, |known| known.own) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000;

    #[test]
    fn only_news_from_the_present_is_taken_over() {
        let saved = asked(Value::Null, UpdateChannel::Beta, "0.21.0".into(), NOW - 100);
        let hear = |key: &str, value: Value| heard(saved.clone(), key, &value, NOW);
        let taken = hear("update:beta", json!([NOW, "0.22.0-nightly.20270101"])).unwrap();
        assert_eq!(read(&taken, UpdateChannel::Beta), Some(Answer { at: NOW, version: "0.22.0-nightly.20270101".into(), own: NOW - 100 }));
        assert!(hear("update:stable", json!([NOW, "0.20.0"])).is_some());
        assert_eq!(hear("update:beta", json!([NOW - 101, "0.22.0"])), None, "older than what is known");
        assert_eq!(hear("update:beta", json!([NOW - 100, "0.21.0"])), None, "the same again");
        assert_eq!(hear("update:beta", json!([NOW + CLOCKS + 1, "0.22.0"])), None, "from the future");
        for bad in [json!([NOW, "https://example.com/Verenu.apk"]), json!([NOW, "0.22"]), json!([NOW, "v0.22.0"]), json!([NOW, format!("0.22.0-{}", "9".repeat(80))]), json!([NOW]), json!({"at": NOW}), Value::Null] {
            assert_eq!(hear("update:beta", bad.clone()), None, "{bad}");
        }
        assert_eq!(hear("update:other", json!([NOW, "0.22.0"])), None);
    }

    #[test]
    fn what_others_say_saves_a_request_only_for_a_week_and_never_hides_news() {
        let answer = |at: i64, version: &str, own: i64| Answer { at: NOW - at, version: version.into(), own: NOW - own };
        assert!(answer(60, "0.21.0", 86400).is_enough("0.21.0", NOW));
        assert!(!answer(60, "0.22.0", 86400).is_enough("0.21.0", NOW), "asks GitHub itself");
        assert!(!answer(LASTS, "0.21.0", 86400).is_enough("0.21.0", NOW));
        assert!(!answer(60, "0.21.0", OWN_LASTS).is_enough("0.21.0", NOW));
        assert!(!Answer { at: NOW, version: "0.21.0".into(), own: 0 }.is_enough("0.21.0", NOW), "never asked itself");
    }

    #[test]
    fn what_is_told_is_tiny() {
        let saved = asked(asked(Value::Null, UpdateChannel::Beta, "0.22.0-nightly.20270101".into(), NOW), UpdateChannel::Stable, "0.21.0".into(), NOW);
        let told = told(&saved);
        assert_eq!(told.len(), 2);
        assert!(told.iter().all(|(key, value)| key.len() + value.to_string().len() < 60));
    }
}
