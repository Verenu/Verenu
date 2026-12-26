//! Which Terms and Privacy Policy versions a person has to accept.
//!
//! The app ships with a built-in pair. At launch it asks the server for the current pair and
//! adopts it only when it is valid and newer. Every other answer changes nothing, so a failed
//! check leaves the earlier acceptance in force. The announced pair is held in memory only: a
//! version published by mistake stops applying once the server is corrected and Verenu restarts.

use crate::data::store::SettingsSnapshot;
use crate::legal_consent::{ACCEPTED_PRIVACY, ACCEPTED_TERMS, PRIVACY_VERSION, TERMS_VERSION};
use std::sync::RwLock;
use std::time::Duration;

const VERSIONS_URL: &str = "https://api.verenu.com/v1/legal/versions";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 4 * 1024;
/// Versions are publication dates. One further ahead than this is a mistake, not a new document.
const MAX_DAYS_AHEAD: i64 = 90;

static ANNOUNCED: RwLock<Option<Versions>> = RwLock::new(None);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Versions {
    pub(crate) terms: String,
    pub(crate) privacy: String,
}

#[cfg(test)]
impl Versions {
    pub(crate) fn built_in() -> Self {
        Self { terms: TERMS_VERSION.into(), privacy: PRIVACY_VERSION.into() }
    }
}

type Rank = (chrono::NaiveDate, u32);

/// Orders `YYYY-MM-DD` and `YYYY-MM-DD.N`. Anything else is not a version.
fn rank(version: &str) -> Option<Rank> {
    let (date, revision) = match version.split_once('.') {
        Some((date, revision)) => {
            let digits = revision.bytes().all(|byte| byte.is_ascii_digit());
            if !digits || revision.starts_with('0') || !(1..=4).contains(&revision.len()) {
                return None;
            }
            (date, revision.parse().ok()?)
        }
        None => (version, 0),
    };
    let padded = date.len() == 10
        && date.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if !padded {
        return None;
    }
    Some((chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?, revision))
}

fn newest<'a>(built_in: &'a str, others: [Option<&'a str>; 2]) -> &'a str {
    others.into_iter().flatten().fold(built_in, |best, candidate| {
        if rank(candidate) > rank(best) { candidate } else { best }
    })
}

/// The pair that must be accepted: the newest of the built-in, announced, and accepted versions.
/// Counting the accepted one keeps a newer acceptance valid offline, and when a server falls back
/// to an older version.
fn required_with(settings: &SettingsSnapshot, announced: Option<&Versions>) -> Versions {
    let accepted = |key| settings.get(key).and_then(|value| value.as_str());
    Versions {
        terms: newest(TERMS_VERSION, [announced.map(|v| v.terms.as_str()), accepted(ACCEPTED_TERMS)]).into(),
        privacy: newest(PRIVACY_VERSION, [announced.map(|v| v.privacy.as_str()), accepted(ACCEPTED_PRIVACY)]).into(),
    }
}

pub(crate) fn required(settings: &SettingsSnapshot) -> Versions {
    let announced = ANNOUNCED.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    required_with(settings, announced.as_ref())
}

pub(crate) fn announce(versions: Versions) {
    *ANNOUNCED.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(versions);
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Check {
    /// Valid, and at least one document is newer than the required one.
    Newer(Versions),
    Same,
    /// Unreachable, refused, malformed, or older. Must be treated as if the check never ran.
    Failed(&'static str),
}

fn evaluate(body: &[u8], required: &Versions, today: chrono::NaiveDate) -> Check {
    // A map, because a derived struct would also accept a bare array of two versions.
    let response: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(body).unwrap_or_default();
    let field = |key| response.get(key).and_then(|value| value.as_str());
    let (Some(terms_version), Some(privacy_version)) = (field("termsVersion"), field("privacyVersion")) else {
        return Check::Failed("the response was not a version pair");
    };
    let (Some(terms), Some(privacy)) = (rank(terms_version), rank(privacy_version)) else {
        return Check::Failed("a version was malformed");
    };
    if [terms, privacy].iter().any(|(date, _)| (*date - today).num_days() > MAX_DAYS_AHEAD) {
        return Check::Failed("a version was dated too far ahead");
    }
    let (terms, privacy) = (Some(terms), Some(privacy));
    // The server refuses a pair unless both match, so a half-older pair could never be accepted.
    if terms < rank(&required.terms) || privacy < rank(&required.privacy) {
        return Check::Failed("a version was older than the one in use");
    }
    if terms == rank(&required.terms) && privacy == rank(&required.privacy) {
        return Check::Same;
    }
    Check::Newer(Versions { terms: terms_version.into(), privacy: privacy_version.into() })
}

/// The address to ask, or `None` when this process must not contact the live service.
pub(crate) fn endpoint() -> Option<String> {
    if !crate::is_dev_session() {
        return Some(VERSIONS_URL.into());
    }
    // Browser dev sessions only reach a local stand-in for the service.
    std::env::var("VERENU_DEV_LEGAL_VERSIONS_URL")
        .ok()
        .filter(|url| url.starts_with("http://127.0.0.1:"))
}

/// A plain GET with no identifiers. The caller decides whether consent allows it.
pub(crate) async fn check(url: &str, required: &Versions) -> Check {
    let fetch = async {
        let mut response = crate::api::client::hardened()
            .get(url)
            .header("User-Agent", "verenu")
            .send()
            .await
            .map_err(|_| "the server could not be reached")?;
        if response.status() != reqwest::StatusCode::OK {
            return Err("the server did not return versions");
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "the response was cut off")? {
            if body.len() + chunk.len() > MAX_RESPONSE_BYTES {
                return Err("the response was too large");
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    };
    match tokio::time::timeout(REQUEST_TIMEOUT, fetch).await {
        Ok(Ok(body)) => evaluate(&body, required, chrono::Utc::now().date_naive()),
        Ok(Err(reason)) => Check::Failed(reason),
        Err(_) => Check::Failed("the server took too long"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};

    fn versions(terms: &str, privacy: &str) -> Versions {
        Versions { terms: terms.into(), privacy: privacy.into() }
    }

    fn today() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2027, 1, 10).unwrap()
    }

    fn answer(terms: &str, privacy: &str) -> Check {
        let body = json!({ "termsVersion": terms, "privacyVersion": privacy }).to_string();
        evaluate(body.as_bytes(), &Versions::built_in(), today())
    }

    fn accepted(terms: &str, privacy: &str) -> SettingsSnapshot {
        SettingsSnapshot::from_pairs([
            (ACCEPTED_TERMS.into(), json!(terms)),
            (ACCEPTED_PRIVACY.into(), json!(privacy)),
        ])
    }

    /// Answers one request with `response`, then closes.
    pub(crate) fn serve_once(response: String) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/legal/versions", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                let size = socket.read(&mut buffer).unwrap();
                assert!(size > 0);
                request.extend_from_slice(&buffer[..size]);
            }
            // The client may hang up early on an oversized body.
            let _ = socket.write_all(response.as_bytes());
            String::from_utf8(request).unwrap()
        });
        (url, server)
    }

    pub(crate) fn http(status: &str, body: &str) -> String {
        format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
    }

    #[test]
    fn built_in_versions_are_valid() {
        assert!(rank(TERMS_VERSION).is_some());
        assert!(rank(PRIVACY_VERSION).is_some());
    }

    #[test]
    fn versions_order_by_date_then_revision() {
        for (older, newer) in [
            ("2026-11-03", "2026-11-03.1"),
            ("2026-11-03.9", "2026-11-03.10"),
            ("2026-11-03.10", "2026-11-04"),
            ("2026-12-31", "2027-01-01"),
        ] {
            assert!(rank(older).unwrap() < rank(newer).unwrap(), "{older} < {newer}");
        }
    }

    #[test]
    fn malformed_versions_are_not_versions() {
        for version in [
            "", "old", "latest", "v2", "2027", "2027-1-1", "2027-13-01", "2027-02-30", "2027-01-01.",
            "2027-01-01.0", "2027-01-01.01", "2027-01-01.99999", "2027-01-01.-1", "2027-01-01.1.2",
            " 2027-01-01", "2027-01-01\n", "2027/01/01", "+027-01-01", "2027-01-01/../..", "２027-01-01",
        ] {
            assert_eq!(rank(version), None, "{version:?}");
        }
    }

    #[test]
    fn a_newer_version_of_either_document_is_adopted() {
        assert_eq!(answer("2027-01-05", PRIVACY_VERSION), Check::Newer(versions("2027-01-05", PRIVACY_VERSION)));
        assert_eq!(answer(TERMS_VERSION, "2026-11-03.2"), Check::Newer(versions(TERMS_VERSION, "2026-11-03.2")));
        assert_eq!(answer("2027-01-05", "2027-01-05"), Check::Newer(versions("2027-01-05", "2027-01-05")));
    }

    #[test]
    fn the_same_versions_change_nothing() {
        assert_eq!(answer(TERMS_VERSION, PRIVACY_VERSION), Check::Same);
    }

    #[test]
    fn older_mixed_far_future_and_malformed_answers_are_ignored() {
        for (terms, privacy) in [
            ("2025-01-01", PRIVACY_VERSION),
            (TERMS_VERSION, "2026-11-03"),
            ("2025-01-01", "2027-01-05"),
            ("2072-01-05", PRIVACY_VERSION),
            ("2027-01-05", "latest"),
            ("", ""),
        ] {
            assert!(matches!(answer(terms, privacy), Check::Failed(_)), "{terms} {privacy}");
        }
        for body in [
            "", "null", "[]", "[\"2027-01-05\",\"2027-01-05\"]", "{}", "42", "<!doctype html><title>Sign in</title>", "{\"termsVersion\":\"2027-01-05\"}",
            "{\"termsVersion\":20270105,\"privacyVersion\":20270105}", "{\"termsVersion\":\"2027-01-05\",\"privacyVers", "\u{0}\u{1}",
        ] {
            assert!(matches!(evaluate(body.as_bytes(), &Versions::built_in(), today()), Check::Failed(_)), "{body}");
        }
        assert!(matches!(evaluate(&[0xff, 0xfe], &Versions::built_in(), today()), Check::Failed(_)));
    }

    #[test]
    fn required_versions_are_the_newest_known() {
        let newer = versions("2027-01-05", "2027-01-05");
        let older = versions("2025-01-01", "2025-01-01");
        let empty = SettingsSnapshot::from_pairs([]);
        assert_eq!(required_with(&empty, None), Versions::built_in());
        assert_eq!(required_with(&empty, Some(&newer)), newer);
        assert_eq!(required_with(&empty, Some(&older)), Versions::built_in());
        // Accepted a newer pair, then restarted offline, or the server fell back.
        assert_eq!(required_with(&accepted("2027-01-05", "2027-01-05"), None), newer);
        assert_eq!(required_with(&accepted("2027-01-05", "2027-01-05"), Some(&older)), newer);
        // An outdated or unreadable stored acceptance never lowers the bar.
        assert_eq!(required_with(&accepted("2020-01-01", "old"), None), Versions::built_in());
    }

    #[tokio::test]
    async fn check_reads_the_server_answer_and_sends_no_identifiers() {
        let body = json!({ "termsVersion": TERMS_VERSION, "privacyVersion": "2026-11-03.2" }).to_string();
        let (url, server) = serve_once(http("200 OK", &body));
        assert_eq!(check(&url, &Versions::built_in()).await, Check::Newer(versions(TERMS_VERSION, "2026-11-03.2")));
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /v1/legal/versions http/1.1"));
        assert!(!request.contains("authorization") && !request.contains("cookie"));
    }

    #[tokio::test]
    async fn broken_responses_fail_the_check() {
        let newer = json!({ "termsVersion": "2027-01-05", "privacyVersion": "2027-01-05" }).to_string();
        for response in [
            http("404 Not Found", r#"{"error":"Not found."}"#),
            http("500 Internal Server Error", &newer),
            http("429 Too Many Requests", &newer),
            format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{newer}", newer.len()),
            http("200 OK", "<html>captive portal</html>"),
            http("200 OK", &format!("{newer}{}", " ".repeat(MAX_RESPONSE_BYTES))),
            format!("HTTP/1.1 200 OK\r\nContent-Length: 500\r\nConnection: close\r\n\r\n{newer}"),
            "not http at all".into(),
        ] {
            let (url, server) = serve_once(response.clone());
            assert!(matches!(check(&url, &Versions::built_in()).await, Check::Failed(_)), "{response:.80}");
            server.join().unwrap();
        }
    }

    #[tokio::test]
    async fn an_unreachable_server_fails_the_check() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        assert_eq!(check(&url, &Versions::built_in()).await, Check::Failed("the server could not be reached"));
    }

    #[tokio::test]
    async fn a_silent_server_fails_the_check_in_time() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let started = std::time::Instant::now();
        assert_eq!(check(&url, &Versions::built_in()).await, Check::Failed("the server took too long"));
        assert!(started.elapsed() < REQUEST_TIMEOUT + Duration::from_secs(3));
    }
}
