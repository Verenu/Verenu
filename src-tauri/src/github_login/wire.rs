//! The only code that talks to GitHub about a sign-in, and the only code that gives a token to
//! anybody. Tokens go to two addresses, which are written out here. Answers are never logged,
//! and every message is a fixed text, because GitHub's own words could repeat what was sent.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use chrono::NaiveDate;
use reqwest::{RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use super::secret::{Login, Secret};

/// The one page where people enter a code. Nothing else is ever shown or opened.
pub(super) const DEVICE_PAGE: &str = "https://github.com/login/device";
/// `read:user` lets GitHub count private contributions. `offline_access` makes the login expire.
const SCOPE: &str = "read:user offline_access";
const READ_USER: &str = "read:user";
/// GitHub's shortest pause between two questions, unless it names a longer one.
pub(super) const SHORTEST_PAUSE: u64 = 5;
/// GitHub's codes last 15 minutes.
const LONGEST_CODE: u64 = 900;
/// GitHub's access tokens last 8 hours. One that lasts much longer is not what was asked for.
const LONGEST_ACCESS: i64 = 24 * 3600;
/// GitHub's refresh tokens last six months without use.
const LONGEST_REFRESH: i64 = 366 * 24 * 3600;
const PATIENCE: Duration = Duration::from_secs(15);

/// Where requests go: GitHub, or a stand-in on this computer in tests and dev sessions.
pub(super) enum Place {
    GitHub,
    #[cfg(test)]
    StandIn(String),
}

/// Why there is no answer to use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    /// No connection, GitHub is down, or it wants to be left alone for a while.
    Unreachable,
    /// GitHub does not accept the token.
    Refused,
    Unexpected,
}

/// Why a login that GitHub handed out is not used. It is revoked right away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unfit { TooWide, NoProfile, NeverExpires, Unexpected }

/// A code for somebody to enter at GitHub.
pub(super) struct Code {
    pub device: Secret,
    pub user: String,
    pub lasts: u64,
    pub pause: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum NoCode { Unreachable, Unexpected, WrongPage, NotSetUp }

pub(super) enum Poll {
    Waiting,
    /// Ask less often. GitHub may name the new pause.
    SlowDown(Option<u64>),
    Granted(Grant),
    Denied,
    Expired,
    NotSetUp,
    Unreachable,
    Unexpected,
}

pub(super) enum Refresh {
    Granted(Grant),
    /// The refresh token is no good any more. Only GitHub's own word for it counts.
    Bad,
    Problem(Problem),
}

/// Tokens that GitHub sent, before anybody checked them.
#[derive(Debug)]
pub(super) struct Grant { pub tokens: Vec<Secret>, pub login: Result<NewLogin, Unfit> }

#[derive(Debug)]
pub(super) struct NewLogin { access: Secret, lasts: i64, refresh: Secret }

impl NewLogin {
    pub fn of(self, account: u64, now: i64) -> Login { Login { account, access: self.access, access_until: now + self.lasts, refresh: self.refresh } }
    pub fn access(&self) -> &Secret { &self.access }
}

/// Whose login it is, and what they did.
pub(super) struct Viewer { pub account: u64, pub name: String, pub days: BTreeMap<NaiveDate, u64> }

#[derive(serde::Deserialize)]
struct CodeAnswer { device_code: Option<Secret>, user_code: Option<String>, verification_uri: Option<String>, expires_in: Option<u64>, interval: Option<u64>, error: Option<String> }

#[derive(serde::Deserialize)]
struct TokenAnswer {
    access_token: Option<Secret>, refresh_token: Option<Secret>,
    #[serde(default, deserialize_with = "if_it_fits")]
    token_type: Option<String>,
    #[serde(default, deserialize_with = "if_it_fits")]
    scope: Option<String>,
    #[serde(default, deserialize_with = "if_it_fits")]
    expires_in: Option<i64>,
    #[serde(default, deserialize_with = "if_it_fits")]
    refresh_token_expires_in: Option<i64>,
    #[serde(default, deserialize_with = "if_it_fits")]
    interval: Option<u64>,
    error: Option<String>,
}

/// Something of another kind counts as missing. The tokens next to it still have to be canceled.
fn if_it_fits<'de, D: serde::Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Option<T>, D::Error> {
    <serde_json::Value as serde::Deserialize>::deserialize(deserializer).map(|value| serde_json::from_value(value).ok())
}

impl TokenAnswer {
    fn grant(self) -> Grant {
        let tokens = self.access_token.iter().chain(&self.refresh_token).cloned().collect();
        Grant { tokens, login: self.check() }
    }

    fn check(self) -> Result<NewLogin, Unfit> {
        let access = self.access_token.filter(Secret::is_plausible).ok_or(Unfit::Unexpected)?;
        if !self.token_type.is_some_and(|kind| kind.eq_ignore_ascii_case("bearer")) { return Err(Unfit::Unexpected); }
        let scope = self.scope.unwrap_or_default();
        let granted: BTreeSet<&str> = scope.split([',', ' ']).filter(|name| !name.is_empty()).collect();
        if granted.iter().any(|name| !SCOPE.split(' ').any(|asked| asked == *name)) { return Err(Unfit::TooWide); }
        if !granted.contains(READ_USER) { return Err(Unfit::NoProfile); }
        let lasts = self.expires_in.filter(|lasts| (1..=LONGEST_ACCESS).contains(lasts)).ok_or(Unfit::NeverExpires)?;
        if !self.refresh_token_expires_in.is_some_and(|lasts| (1..=LONGEST_REFRESH).contains(&lasts)) { return Err(Unfit::NeverExpires); }
        let refresh = self.refresh_token.ok_or(Unfit::NeverExpires)?;
        if !refresh.is_plausible() { return Err(Unfit::Unexpected); }
        Ok(NewLogin { access, lasts, refresh })
    }
}

impl Place {
    fn web(&self) -> Result<String, Problem> { self.address(crate::api::github_access::Site::Web) }
    fn api(&self) -> Result<String, Problem> { self.address(crate::api::github_access::Site::Api) }

    fn address(&self, site: crate::api::github_access::Site) -> Result<String, Problem> {
        match self {
            Self::GitHub => site.address().map_err(|_| Problem::Unreachable),
            #[cfg(test)]
            Self::StandIn(address) => { let _ = site; Ok(address.clone()) }
        }
    }

    /// Asks for a code. Nothing secret is sent.
    pub async fn code(&self, client: &str) -> Result<Code, NoCode> {
        let address = self.web().map_err(|_| NoCode::Unreachable)?;
        let request = post(&format!("{address}/login/device/code")).form(&[("client_id", client), ("scope", SCOPE)]);
        let (status, answer) = send::<CodeAnswer>(request, 16 * 1024).await.map_err(|problem| if problem == Problem::Unreachable { NoCode::Unreachable } else { NoCode::Unexpected })?;
        if let Some(error) = answer.error.as_deref() {
            return Err(if ["device_flow_disabled", "incorrect_client_credentials", "Not Found"].contains(&error) { NoCode::NotSetUp } else { NoCode::Unexpected });
        }
        if status != StatusCode::OK { return Err(if status == StatusCode::NOT_FOUND { NoCode::NotSetUp } else { NoCode::Unexpected }); }
        if answer.verification_uri.as_deref() != Some(DEVICE_PAGE) { return Err(NoCode::WrongPage); }
        let device = answer.device_code.filter(Secret::is_plausible).ok_or(NoCode::Unexpected)?;
        let user = answer.user_code.filter(|code| is_user_code(code)).ok_or(NoCode::Unexpected)?;
        let lasts = answer.expires_in.filter(|lasts| *lasts > 0).ok_or(NoCode::Unexpected)?.min(LONGEST_CODE);
        Ok(Code { device, user, lasts, pause: answer.interval.unwrap_or(0).max(SHORTEST_PAUSE) })
    }

    /// Asks whether somebody has entered the code.
    pub async fn poll(&self, client: &str, device: &Secret) -> Poll {
        let fields = [("client_id", client), ("device_code", device.expose()), ("grant_type", "urn:ietf:params:oauth:grant-type:device_code")];
        let (status, answer) = match self.token(&fields).await {
            Ok(answer) => answer,
            Err(Problem::Unreachable) => return Poll::Unreachable,
            Err(_) => return Poll::Unexpected,
        };
        match answer.error.as_deref() {
            None if status == StatusCode::OK => Poll::Granted(answer.grant()),
            Some("authorization_pending") => Poll::Waiting,
            Some("slow_down") => Poll::SlowDown(answer.interval),
            Some("expired_token" | "incorrect_device_code") => Poll::Expired,
            Some("access_denied") => Poll::Denied,
            Some("device_flow_disabled" | "incorrect_client_credentials" | "unsupported_grant_type") => Poll::NotSetUp,
            _ => Poll::Unexpected,
        }
    }

    /// Trades a refresh token for two new tokens. The old ones stop working.
    pub async fn refresh(&self, client: &str, refresh: &Secret) -> Refresh {
        let fields = [("client_id", client), ("grant_type", "refresh_token"), ("refresh_token", refresh.expose())];
        let (status, answer) = match self.token(&fields).await {
            Ok(answer) => answer,
            Err(problem) => return Refresh::Problem(problem),
        };
        match answer.error.as_deref() {
            None if status == StatusCode::OK => Refresh::Granted(answer.grant()),
            Some("bad_refresh_token") => Refresh::Bad,
            _ => Refresh::Problem(Problem::Unexpected),
        }
    }

    async fn token(&self, fields: &[(&str, &str)]) -> Result<(StatusCode, TokenAnswer), Problem> {
        send(post(&format!("{}/login/oauth/access_token", self.web()?)).form(fields), 16 * 1024).await
    }

    /// Who signed in, and how many contributions they made on each day. Nothing else is asked.
    pub async fn viewer(&self, access: &Secret, start: NaiveDate, end: NaiveDate) -> Result<Viewer, Problem> {
        #[derive(serde::Deserialize)]
        struct Answer { data: Option<Data>, errors: Option<Vec<Failure>> }
        #[derive(serde::Deserialize)]
        struct Failure { #[serde(rename = "type")] kind: Option<String> }
        #[derive(serde::Deserialize)]
        struct Data { viewer: Option<Person> }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Person { database_id: Option<u64>, login: String, contributions_collection: Collection }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Collection { contribution_calendar: Calendar }
        #[derive(serde::Deserialize)]
        struct Calendar { weeks: Vec<Week> }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Week { contribution_days: Vec<Day> }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Day { date: NaiveDate, contribution_count: u64 }

        let question = serde_json::json!({
            "query": "query($from:DateTime!,$to:DateTime!){viewer{databaseId login contributionsCollection(from:$from,to:$to){contributionCalendar{weeks{contributionDays{date contributionCount}}}}}}",
            "variables": { "from": format!("{start}T00:00:00Z"), "to": format!("{end}T23:59:59Z") },
        });
        let request = post(&format!("{}/graphql", self.api()?)).bearer_auth(access.expose()).json(&question);
        let (status, answer) = send::<Answer>(request, 512 * 1024).await?;
        if status != StatusCode::OK { return Err(Problem::Unexpected); }
        if answer.errors.iter().flatten().any(|error| error.kind.as_deref().is_some_and(|kind| kind.starts_with("RATE_LIMIT"))) { return Err(Problem::Unreachable); }
        let person = answer.data.filter(|_| answer.errors.is_none_or(|errors| errors.is_empty())).and_then(|data| data.viewer).ok_or(Problem::Unexpected)?;
        let account = person.database_id.ok_or(Problem::Unexpected)?;
        if !crate::api::github::valid_username(&person.login) { return Err(Problem::Unexpected); }
        let days = person.contributions_collection.contribution_calendar.weeks.into_iter().flat_map(|week| week.contribution_days).map(|day| (day.date, day.contribution_count)).collect();
        Ok(Viewer { account, name: person.login, days })
    }

    /// Asks GitHub to make one token useless. This request must not be signed in, the token in it
    /// is enough. `true` means that GitHub took the request. It does not say what came of it.
    pub async fn revoke(&self, token: &Secret) -> bool {
        let Ok(address) = self.api() else { return false };
        let Ok(_permit) = crate::legal_consent::network_permit().await else { return false };
        let request = post(&format!("{address}/credentials/revoke")).json(&serde_json::json!({ "credentials": [token.expose()] }));
        request.send().await.is_ok_and(|response| response.status() == StatusCode::ACCEPTED)
    }
}

/// `ABCD-1234`, as GitHub describes it.
fn is_user_code(code: &str) -> bool {
    code.split_once('-').is_some_and(|(left, right)| [left, right].iter().all(|half| half.len() == 4 && half.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())))
}

fn post(address: &str) -> RequestBuilder {
    crate::api::client::hardened().post(address).header("User-Agent", "Verenu").header("Accept", "application/json").timeout(PATIENCE)
}

/// Sends a request and reads the answer, up to a size. A redirect is not followed and not an answer.
async fn send<T: DeserializeOwned>(request: RequestBuilder, most: usize) -> Result<(StatusCode, T), Problem> {
    let _permit = crate::legal_consent::network_permit().await.map_err(|_| Problem::Unreachable)?;
    let mut response = request.send().await.map_err(|_| Problem::Unreachable)?;
    let status = response.status();
    if status == StatusCode::UNAUTHORIZED { return Err(Problem::Refused); }
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::FORBIDDEN { return Err(Problem::Unreachable); }
    if status.is_redirection() || response.content_length().is_some_and(|length| length > most as u64) { return Err(Problem::Unexpected); }
    // Wiped at the end. It never grows, so it leaves no copies behind.
    let mut body = Zeroizing::new(Vec::with_capacity(most));
    while let Some(chunk) = response.chunk().await.map_err(|_| Problem::Unreachable)? {
        if body.len() + chunk.len() > most { return Err(Problem::Unexpected); }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map(|answer| (status, answer)).map_err(|_| Problem::Unexpected)
}
