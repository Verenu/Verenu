//! How Verenu reaches GitHub, and what it does when GitHub says "not now".
//!
//! GitHub's API allows 60 requests an hour for everybody behind one address who has not signed
//! in. An answer of "nothing changed" counts as well. Pages, feeds, and release files on
//! github.com do not use up that hour, so updates and contributions only use those.

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{header::HeaderMap, Response, StatusCode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Site {
    /// Pages, feeds, and release files.
    Web,
    /// Only for the public commit search, when the contribution calendar cannot be read.
    Api,
}

impl Site {
    /// Where to send requests. Dev sessions and tests never reach the real GitHub, because
    /// every page they open would use up the hour of the whole network. `VERENU_DEV_GITHUB`
    /// names a stand-in on this computer, or `live` for the real one.
    pub fn address(self) -> anyhow::Result<String> {
        let real = self.real();
        if cfg!(test) { return stand_in(None, real); }
        #[cfg(feature = "dev-session")]
        if crate::dev_session::enabled() { return stand_in(std::env::var("VERENU_DEV_GITHUB").ok().as_deref(), real); }
        Ok(real.into())
    }

    fn real(self) -> &'static str { match self { Self::Web => "https://github.com", Self::Api => "https://api.github.com" } }

    pub fn is_real(self) -> bool { self.address().is_ok_and(|address| address == self.real()) }
}

#[cfg_attr(not(feature = "dev-session"), allow(dead_code))]
fn stand_in(chosen: Option<&str>, real: &str) -> anyhow::Result<String> {
    match chosen {
        Some("live") => Ok(real.into()),
        Some(url) if reqwest::Url::parse(url).is_ok_and(|url| url.scheme() == "http" && url.host_str() == Some("127.0.0.1")) => Ok(url.trim_end_matches('/').into()),
        _ => anyhow::bail!("GitHub is unavailable in test sessions."),
    }
}

/// Whether requests may leave at all.
pub(crate) fn is_reachable() -> bool { Site::Web.address().is_ok() }

/// Whether Verenu may ask without anybody pressing a button. Builds for development do not,
/// because they start many times a day.
pub(crate) fn may_ask_unprompted() -> bool { is_reachable() && !(cfg!(debug_assertions) && Site::Web.is_real()) }

/// GitHub refuses requests from this network for a while.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limited { until: Option<SystemTime> }

impl std::error::Error for Limited {}

impl std::fmt::Display for Limited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Your network has asked GitHub too often. Try again in ")?;
        let left = self.until.and_then(|until| until.duration_since(SystemTime::now()).ok()).unwrap_or_default();
        match left.as_secs().div_ceil(60) {
            0 => f.write_str("a few minutes."),
            1 => f.write_str("a minute."),
            55..=65 => f.write_str("about an hour."),
            minutes @ ..55 => write!(f, "{minutes} minutes."),
            minutes => write!(f, "about {} hours.", minutes.div_ceil(60)),
        }
    }
}

/// Automatic requests wait until this is over. Somebody who presses a button may be on another
/// network by now, so that always asks.
static WAIT: Mutex<Option<SystemTime>> = Mutex::new(None);

pub(crate) fn must_wait() -> Option<Limited> {
    let until = (*WAIT.lock().unwrap_or_else(|error| error.into_inner()))?;
    (until > SystemTime::now()).then_some(Limited { until: Some(until) })
}

/// Tells whether GitHub refused this request because there were too many, and remembers it.
pub(crate) fn refused(response: &Response) -> Option<Limited> {
    let limited = read_limit(response.status(), response.headers(), SystemTime::now())?;
    // Without a time, GitHub asks for at least a minute.
    let until = limited.until.unwrap_or_else(|| SystemTime::now() + Duration::from_secs(300));
    *WAIT.lock().unwrap_or_else(|error| error.into_inner()) = Some(until);
    log::warn!("GitHub: too many requests from this network, status {}", response.status().as_u16());
    Some(limited)
}

fn read_limit(status: StatusCode, headers: &HeaderMap, now: SystemTime) -> Option<Limited> {
    /// GitHub starts a new hour after an hour. More than a day is no answer.
    const LONGEST: u64 = 24 * 3600;
    let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(str::trim);
    let number = |name: &str| text(name).and_then(|value| value.parse::<u64>().ok());
    let used_up = number("x-ratelimit-remaining") == Some(0);
    let wait = number("retry-after").or_else(|| {
        // GitHub's own clock, because this one may be wrong.
        let clock = text("date").and_then(|date| chrono::DateTime::parse_from_rfc2822(date).ok()).and_then(|date| u64::try_from(date.timestamp()).ok());
        let clock = clock.or_else(|| Some(now.duration_since(UNIX_EPOCH).ok()?.as_secs()))?;
        number("x-ratelimit-reset").filter(|_| used_up)?.checked_sub(clock)
    });
    let limited = status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::FORBIDDEN && (used_up || headers.contains_key("retry-after"));
    limited.then(|| Limited { until: wait.filter(|wait| (1..=LONGEST).contains(wait)).map(|wait| now + Duration::from_secs(wait)) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs.iter().map(|(name, value)| (reqwest::header::HeaderName::from_static(name), value.parse().unwrap())).collect()
    }

    #[test]
    fn a_limit_says_when_to_try_again() {
        let now = SystemTime::now();
        let read = |status: u16, pairs: &[(&'static str, &str)]| read_limit(StatusCode::from_u16(status).unwrap(), &headers(pairs), now).map(|limited| limited.to_string());
        let says = |end: &str| Some(format!("Your network has asked GitHub too often. Try again in {end}"));
        // The API: the hour of this network is used up. This computer's clock does not matter.
        let api = [("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1798762272"), ("date", "Thu, 31 Dec 2026 23:31:12 GMT")];
        assert_eq!(read(403, &api), says("40 minutes."));
        assert_eq!(read(429, &api), says("40 minutes."));
        assert_eq!(read(429, &[("retry-after", "60")]), says("a minute."));
        assert_eq!(read(403, &[("retry-after", "3600")]), says("about an hour."));
        assert_eq!(read(429, &[("retry-after", "7300")]), says("about 3 hours."));
        assert_eq!(read(429, &[]), says("a few minutes."));
        assert_eq!(read(429, &[("retry-after", "999999999")]), says("a few minutes."));
        // Refused for another reason, or not at all.
        assert_eq!(read(403, &[("x-ratelimit-remaining", "12")]), None);
        assert_eq!(read(200, &[("x-ratelimit-remaining", "0")]), None);
        assert_eq!(read(404, &api), None);
    }

    #[test]
    fn tests_and_dev_sessions_never_reach_the_real_github() {
        assert!(Site::Web.address().is_err() && Site::Api.address().is_err() && !is_reachable());
        let real = "https://github.com";
        assert!(stand_in(None, real).is_err());
        assert_eq!(stand_in(Some("live"), real).unwrap(), real);
        assert_eq!(stand_in(Some("http://127.0.0.1:8080/"), real).unwrap(), "http://127.0.0.1:8080");
        for other in ["", "https://example.com", "http://127.0.0.1.example.com", "http://localhost:1", "file:///etc"] { assert!(stand_in(Some(other), real).is_err(), "{other}"); }
    }
}
