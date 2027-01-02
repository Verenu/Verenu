//! The whole sign-in against a stand-in for GitHub on this computer. It behaves as GitHub's
//! documentation says: a refresh token works once, and a revoked token is refused.

use super::*;
use std::collections::{BTreeSet, VecDeque};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use vault::MemoryStore;
use wire::DEVICE_PAGE;

/// In every token and device code. It must never show up anywhere else.
const CANARY: &str = "CaNaRy";
/// More than anybody does in a day, so it is easy to find.
pub(crate) const PRIVATE_COUNT: u64 = 79_193;
const USER_CODE: &str = "WXYZ-7K2M";

struct Asked { path: String, authorization: Option<String>, body: String, at: tokio::time::Instant }

struct GitHub {
    asked: Vec<Asked>,
    /// Answers to give before the usual ones, by path.
    next: VecDeque<(&'static str, u16, Value)>,
    /// Whether somebody has entered the code.
    approved: bool,
    account: (u64, &'static str),
    scope: &'static str,
    made: u32,
    access: BTreeSet<String>,
    refresh: BTreeSet<String>,
    revoked: Vec<String>,
    revoke_status: u16,
    /// Before an answer, by path.
    slow: Option<(&'static str, Duration)>,
}

#[derive(Clone)]
struct StandIn { address: String, github: Arc<Mutex<GitHub>> }

impl StandIn {
    async fn start() -> Self {
        crate::legal_consent::enable_test_consent();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stand_in = Self { address: format!("http://{}", listener.local_addr().unwrap()), github: Arc::new(Mutex::new(GitHub {
            asked: Vec::new(), next: VecDeque::new(), approved: false, account: (583_231, "Octo-Fixture"), scope: "read:user,offline_access", made: 0,
            access: BTreeSet::new(), refresh: BTreeSet::new(), revoked: Vec::new(), revoke_status: 202, slow: None,
        })) };
        let server = stand_in.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let server = server.clone();
                tokio::spawn(async move { server.serve(stream).await });
            }
        });
        stand_in
    }

    fn lock(&self) -> MutexGuard<'_, GitHub> { self.github.lock().unwrap() }
    fn asked(&self, path: &str) -> usize { self.lock().asked.iter().filter(|asked| asked.path == path).count() }
    fn answer_next(&self, path: &'static str, status: u16, body: Value) { self.lock().next.push_back((path, status, body)); }

    async fn serve(&self, mut stream: tokio::net::TcpStream) {
        let mut bytes = Vec::new();
        let (head, body) = loop {
            let mut chunk = [0; 4096];
            let Ok(read @ 1..) = stream.read(&mut chunk).await else { return };
            bytes.extend_from_slice(&chunk[..read]);
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
            let length = head.lines().find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|length| length.parse::<usize>().ok())).unwrap_or(0);
            if body.len() >= length { break (head.to_owned(), body.to_owned()); }
        };
        let path = head.split(' ').nth(1).unwrap().to_owned();
        let authorization = head.lines().find_map(|line| line.split_once(": ").filter(|(name, _)| name.eq_ignore_ascii_case("authorization")).map(|(_, value)| value.to_owned()));
        let (status, answer, wait) = {
            let mut github = self.lock();
            github.asked.push(Asked { path: path.clone(), authorization: authorization.clone(), body: body.clone(), at: tokio::time::Instant::now() });
            let wait = github.slow.filter(|(slow, _)| *slow == path).map(|(_, wait)| wait);
            let (status, answer) = if let Some(at) = github.next.iter().position(|(next, ..)| *next == path) {
                let (_, status, answer) = github.next.remove(at).unwrap();
                (status, answer)
            } else { github.usual(&path, authorization.as_deref(), &body) };
            (status, answer, wait)
        };
        if let Some(wait) = wait { tokio::time::sleep(wait).await; }
        let (location, answer) = match answer.get("location").and_then(Value::as_str) { Some(to) => (format!("Location: {to}\r\n"), String::new()), None => (String::new(), answer.to_string()) };
        let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\n{location}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes()).await;
    }
}

impl GitHub {
    fn hand_out(&mut self) -> Value {
        self.made += 1;
        let (access, refresh) = (format!("gho_{CANARY}access{}", self.made), format!("ghr_{CANARY}refresh{}", self.made));
        self.access.insert(access.clone());
        self.refresh.insert(refresh.clone());
        json!({ "access_token": access, "expires_in": 28800, "refresh_token": refresh, "refresh_token_expires_in": 15897600, "token_type": "bearer", "scope": self.scope })
    }

    fn usual(&mut self, path: &str, authorization: Option<&str>, body: &str) -> (u16, Value) {
        match path {
            "/login/device/code" => (200, json!({ "device_code": format!("{CANARY}devicecode0123456789"), "user_code": USER_CODE, "verification_uri": DEVICE_PAGE, "expires_in": 900, "interval": 5 })),
            "/login/oauth/access_token" if body.contains("grant_type=refresh_token") => {
                let used = body.split('&').find_map(|field| field.strip_prefix("refresh_token=")).unwrap().to_owned();
                if !self.refresh.remove(&used) { return (200, json!({ "error": "bad_refresh_token", "error_description": format!("no {used}") })); }
                self.access.remove(&used.replace("ghr_", "gho_").replace("refresh", "access"));
                (200, self.hand_out())
            }
            "/login/oauth/access_token" if self.approved => (200, self.hand_out()),
            "/login/oauth/access_token" => (200, json!({ "error": "authorization_pending" })),
            "/graphql" => {
                let token = authorization.and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
                if !self.access.contains(token) { return (401, json!({ "message": "Bad credentials" })); }
                let day = Day::today();
                let days: Vec<_> = day.start.iter_days().take(90).map(|day| json!({ "date": day.to_string(), "contributionCount": PRIVATE_COUNT })).collect();
                (200, json!({ "data": { "viewer": { "databaseId": self.account.0, "login": self.account.1, "contributionsCollection": { "contributionCalendar": { "weeks": days.chunks(7).map(|week| json!({ "contributionDays": week })).collect::<Vec<_>>() } } } } }))
            }
            "/credentials/revoke" => {
                assert_eq!(authorization, None, "GitHub refuses a request that is signed in");
                let sent: Value = serde_json::from_str(body).unwrap();
                let tokens = sent["credentials"].as_array().unwrap();
                assert_eq!(tokens.len(), 1, "each token goes alone");
                if self.revoke_status == 202 {
                    let token = tokens[0].as_str().unwrap().to_owned();
                    self.access.remove(&token);
                    self.refresh.remove(&token);
                    self.revoked.push(token);
                }
                (self.revoke_status, Value::Null)
            }
            other => panic!("unexpected request to {other}"),
        }
    }

    /// Nothing that GitHub handed out still works.
    fn is_all_dead(&self) -> bool { self.access.is_empty() && self.refresh.is_empty() }
}

/// One Verenu with a stand-in for GitHub.
struct Device { desk: Arc<Desk>, settings: SettingsHandle, store: MemoryStore, github: StandIn }

impl Device {
    async fn new() -> Self { Self::with(StandIn::start().await, MemoryStore::default(), std::env::temp_dir().join(format!("verenu-sign-in-{}", uuid::Uuid::new_v4()))) }

    fn with(github: StandIn, store: MemoryStore, directory: std::path::PathBuf) -> Self {
        std::fs::create_dir_all(&directory).unwrap();
        Self::with_settings(github, store, SettingsHandle::empty_for_test(directory.join("settings.json")))
    }

    fn with_settings(github: StandIn, store: MemoryStore, settings: SettingsHandle) -> Self {
        let desk = Desk::new(Some(MADE_UP_CLIENT_ID), settings.clone(), Vault::new(Box::new(store.clone()), vault::NAME), Place::StandIn(github.address.clone()), Duration::from_millis(20), Box::new(|_| {}));
        Self { desk, settings, store, github }
    }

    /// The next start of Verenu on the same device.
    fn restart(&self) -> Self { Self::with_settings(self.github.clone(), self.store.clone(), self.settings.clone()) }

    async fn until(&self, what: impl Fn(&Self) -> bool) {
        let started = tokio::time::Instant::now();
        while !what(self) { assert!(started.elapsed() < Duration::from_secs(20), "{:?} {:?}", self.desk.state(), self.settings.get(store::GITHUB_SIGN_IN)); tokio::time::sleep(Duration::from_millis(5)).await; }
    }

    async fn sign_in(&self) {
        self.github.lock().approved = true;
        self.desk.start().await.unwrap();
        self.until(|device| device.desk.state().signed_in).await;
    }

    /// Starts, and waits until the attempt is over.
    async fn fail(&self) -> String {
        self.desk.start().await.unwrap();
        self.until(|device| device.desk.state().notice.is_some()).await;
        self.desk.state().notice.unwrap().text
    }

    fn kept(&self) -> Option<Login> { match Vault::new(Box::new(self.store.clone()), vault::NAME).read() { Ok(Kept::Login(login)) => Some(login), _ => None } }
    fn is_empty(&self) -> bool { self.store.lock().items.is_empty() }
    fn cache(&self) -> Value { self.settings.get(store::GITHUB_COMMIT_CACHE).unwrap_or_default() }
    fn notice(&self) -> String { self.desk.state().notice.map(|notice| notice.text).unwrap_or_default() }

    /// Makes the access token in the store look old.
    fn age(&self) { let mut login = self.kept().unwrap(); login.access_until = now(); self.store.lock().items.insert(vault::NAME.into(), login.to_record()); }

    fn change_username(&self, name: &str) {
        self.settings.save_values(std::iter::once((store::GITHUB_USERNAME, json!(name))).chain(with_new_username(&self.settings))).unwrap();
    }

    fn assert_signed_out(&self) {
        assert!(!self.desk.state().signed_in && signed_in(&self.settings).is_none());
        assert!(self.is_empty(), "nothing is left in the store");
        assert!(!is_private(&self.cache()), "private counts are gone");
        assert!(!self.desk.holds_username());
    }
}

#[tokio::test]
async fn somebody_signs_in_and_out() {
    let device = Device::new().await;
    device.settings.save_value(store::GITHUB_USERNAME, json!("somebody-else")).unwrap();
    device.desk.start().await.unwrap();
    let state = device.desk.state();
    assert_eq!((state.code.as_deref(), state.signed_in), (Some(USER_CODE), false));
    device.until(|device| device.github.asked("/login/oauth/access_token") > 1).await;
    assert!(!device.desk.state().signed_in && device.is_empty());
    device.github.lock().approved = true;
    device.until(|device| device.desk.state().signed_in).await;
    let state = device.desk.state();
    assert_eq!((state.login.as_deref(), state.code), (Some("Octo-Fixture"), None));
    assert_eq!(device.settings.get(store::GITHUB_USERNAME), Some(json!("Octo-Fixture")));
    assert_eq!(device.kept().unwrap().account, 583_231);
    let saved = device.cache();
    assert!(saved["source"] == "signed_in" && saved["daily"].as_array().unwrap().iter().all(|day| day["commits"] == PRIVATE_COUNT));
    let snapshot = device.desk.counts().await.unwrap();
    assert!(snapshot.source == ActivitySource::SignedIn && snapshot.complete && snapshot.daily.len() == 90);
    {
        let github = device.github.lock();
        // Exactly what was agreed on: the scope, and nothing about repositories.
        assert!(github.asked[0].body.contains("scope=read%3Auser+offline_access"), "{}", github.asked[0].body);
        let question = &github.asked.iter().find(|asked| asked.path == "/graphql").unwrap().body;
        assert!(!question.to_lowercase().contains("repositor") && !question.contains("commit"), "{question}");
        assert!(github.asked.iter().filter(|asked| asked.path != "/graphql").all(|asked| asked.authorization.is_none() && !asked.body.contains("secret")));
    }
    device.desk.sign_out().await.unwrap();
    device.assert_signed_out();
    assert_eq!(device.settings.get(store::GITHUB_USERNAME), Some(json!("Octo-Fixture")), "the username stays");
    assert!(device.github.lock().is_all_dead());
    assert_eq!(device.github.lock().revoked.len(), 2);
    assert!(device.notice().contains("GitHub accepted the request"));
    device.desk.close().unwrap();
    assert_eq!(device.settings.get(store::GITHUB_SIGN_IN), Some(Value::Null), "nothing is left behind");
}

#[tokio::test]
async fn an_empty_client_id_switches_the_sign_in_off() {
    assert_eq!(usable_client_id(""), None);
    assert_eq!(usable_client_id(CLIENT_ID), Some(CLIENT_ID));
    assert!(CLIENT_ID != MADE_UP_CLIENT_ID);
    let device = Device::new().await;
    device.sign_in().await;
    let off = Desk::new(usable_client_id(""), device.settings.clone(), Vault::new(Box::new(device.store.clone()), vault::NAME), Place::StandIn(device.github.address.clone()), Duration::from_millis(20), Box::new(|_| {}));
    assert_eq!(json!(off.state()), json!({ "available": false, "signedIn": false, "login": null, "code": null, "notice": null, "manageUrl": null }));
    let asked = device.github.lock().asked.len();
    assert!(off.start().await.is_err());
    assert_eq!(device.github.lock().asked.len(), asked, "nobody is asked for a code");
    off.reconcile().await;
    device.assert_signed_out();
}

#[tokio::test]
async fn nobody_gets_a_code_without_a_store_that_works() {
    let device = Device::new().await;
    for (problem, text) in [(StoreProblem::Missing, "no place on this device"), (StoreProblem::Locked, "is locked"), (StoreProblem::Failed, "does not work")] {
        device.store.lock().broken = Some(problem);
        let error = device.desk.start().await.unwrap_err();
        assert!(error.contains(text), "{error}");
    }
    device.store.lock().broken = None;
    device.store.lock().full = true;
    assert!(device.desk.start().await.is_err());
    assert!(device.github.lock().asked.is_empty(), "GitHub was not asked");
    assert!(device.desk.state().code.is_none() && !device.desk.is_busy());
}

#[tokio::test]
async fn a_strange_answer_to_the_first_request_stops_everything() {
    let device = Device::new().await;
    let good = || json!({ "device_code": format!("{CANARY}devicecode"), "user_code": USER_CODE, "verification_uri": DEVICE_PAGE, "expires_in": 900, "interval": 5 });
    let with = |key: &str, value: Value| { let mut answer = good(); answer[key] = value; answer };
    let cases = [
        (200, with("verification_uri", json!("https://github.com.example.com/login/device")), "does not know"),
        (200, with("verification_uri", json!("https://github.com/login/device?user_code=WXYZ-7K2M")), "does not know"),
        (200, with("verification_uri", json!("http://github.com/login/device")), "does not know"),
        (200, with("verification_uri", Value::Null), "does not know"),
        (200, with("user_code", json!("<b>call 555-0100</b>")), "does not understand"),
        (200, with("device_code", json!("a b")), "does not understand"),
        (200, with("expires_in", json!(0)), "does not understand"),
        (200, json!("text"), "does not understand"),
        (200, json!({ "padding": "x".repeat(40_000) }), "does not understand"),
        (200, json!({ "error": "device_flow_disabled" }), "does not offer"),
        (404, json!({ "error": "Not Found" }), "does not offer"),
        (503, json!({}), "Could not reach"),
        (302, json!({ "location": format!("{}/login/device/code", device.github.address) }), "does not understand"),
    ];
    for (round, (status, answer, text)) in cases.into_iter().enumerate() {
        device.github.answer_next("/login/device/code", status, answer.clone());
        let error = device.desk.start().await.unwrap_err();
        assert!(error.contains(text), "{answer}: {error}");
        assert_eq!(device.github.lock().asked.len(), round + 1, "one request, no redirect, no poll");
        assert!(device.desk.state().code.is_none());
    }
}

#[tokio::test]
async fn every_documented_answer_while_waiting_is_handled() {
    for (error, text) in [("access_denied", "canceled at GitHub"), ("expired_token", "has expired"), ("incorrect_device_code", "has expired"), ("device_flow_disabled", "does not offer"), ("incorrect_client_credentials", "does not offer"), ("unsupported_grant_type", "does not offer"), ("something_new", "does not understand")] {
        let device = Device::new().await;
        device.github.answer_next("/login/oauth/access_token", 200, json!({ "error": "authorization_pending" }));
        device.github.answer_next("/login/oauth/access_token", 200, json!({ "error": error, "error_description": "words from outside" }));
        let notice = device.fail().await;
        assert!(notice.contains(text) && !notice.contains("outside"), "{error}: {notice}");
        device.assert_signed_out();
        assert!(!device.desk.is_busy(), "{error}");
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(device.github.asked("/login/oauth/access_token"), 2, "{error}: nobody asks again");
    }
}

#[tokio::test]
async fn github_is_asked_no_faster_than_it_wants() {
    let device = Device::new().await;
    device.github.answer_next("/login/device/code", 200, json!({ "device_code": "abc", "user_code": USER_CODE, "verification_uri": DEVICE_PAGE, "expires_in": 900, "interval": 1 }));
    for answer in [json!({ "error": "authorization_pending" }), json!({ "error": "slow_down" }), json!({ "error": "slow_down", "interval": 20 }), json!({ "error": "access_denied" })] { device.github.answer_next("/login/oauth/access_token", 200, answer); }
    device.fail().await;
    let github = device.github.lock();
    let at: Vec<_> = github.asked.iter().map(|asked| asked.at).collect();
    let pauses: Vec<_> = at.windows(2).map(|pair| (pair[1] - pair[0]).as_millis()).collect();
    // A second is 20 ms here: at least 5 seconds, then 5 more, then what GitHub names.
    for (pause, least) in pauses.iter().zip([100, 100, 200, 400]) { assert!(*pause >= least - 5, "{pauses:?}"); }
}

#[tokio::test]
async fn a_code_expires_and_a_lost_connection_does_not_end_the_wait() {
    let device = Device::new().await;
    device.github.answer_next("/login/device/code", 200, json!({ "device_code": "abc", "user_code": USER_CODE, "verification_uri": DEVICE_PAGE, "expires_in": 12, "interval": 600 }));
    let started = tokio::time::Instant::now();
    assert!(device.fail().await.contains("has expired"));
    assert!(started.elapsed() < Duration::from_secs(5), "the code is gone once it does not work");
    // Also while GitHub takes its time with the last question, and even if it says yes in the end.
    let device = Device::new().await;
    device.github.answer_next("/login/device/code", 200, json!({ "device_code": "abc", "user_code": USER_CODE, "verification_uri": DEVICE_PAGE, "expires_in": 12, "interval": 5 }));
    { let mut github = device.github.lock(); (github.approved, github.slow) = (true, Some(("/login/oauth/access_token", Duration::from_millis(1500)))); }
    let started = tokio::time::Instant::now();
    assert!(device.fail().await.contains("has expired") && device.desk.state().code.is_none());
    assert!(started.elapsed() < Duration::from_millis(1400));
    device.until(|device| !device.desk.is_busy()).await;
    device.assert_signed_out();
    assert!(device.github.lock().made == 1 && device.github.lock().is_all_dead());
    let device = Device::new().await;
    device.github.answer_next("/login/device/code", 200, json!({ "device_code": "abc", "user_code": USER_CODE, "verification_uri": DEVICE_PAGE, "expires_in": 900, "interval": 70 }));
    device.github.answer_next("/login/oauth/access_token", 502, json!({}));
    device.sign_in().await;
    let at: Vec<_> = device.github.lock().asked.iter().filter(|asked| asked.path == "/login/oauth/access_token").map(|asked| asked.at).collect();
    assert!(at[1] - at[0] >= Duration::from_millis(1395), "still no faster than GitHub wants");
}

#[tokio::test]
async fn a_login_that_arrives_after_cancel_signs_nobody_in() {
    // GitHub answers the poll, or says whose account it is, only after the cancel.
    for slow in ["/login/oauth/access_token", "/graphql"] {
        let device = Device::new().await;
        device.github.lock().approved = true;
        device.github.lock().slow = Some((slow, Duration::from_millis(200)));
        device.desk.start().await.unwrap();
        device.until(|device| device.github.asked(slow) > 0).await;
        device.desk.close().unwrap();
        assert!(device.desk.state().code.is_none());
        device.until(|device| device.github.lock().revoked.len() == 2).await;
        device.until(|device| !device.desk.is_busy()).await;
        device.assert_signed_out();
        assert!(device.github.lock().is_all_dead() && device.desk.state().notice.is_none(), "{slow}");
        assert_eq!(device.settings.get(store::GITHUB_USERNAME), None);
    }
    // If GitHub does not take the request, the person has to know.
    let device = Device::new().await;
    { let mut github = device.github.lock(); (github.approved, github.revoke_status, github.slow) = (true, 503, Some(("/login/oauth/access_token", Duration::from_millis(100)))); }
    device.desk.start().await.unwrap();
    device.until(|device| device.github.asked("/login/oauth/access_token") > 0).await;
    device.desk.cancel();
    device.until(|device| device.notice().contains("did not confirm")).await;
}

#[tokio::test]
async fn a_second_start_replaces_the_first() {
    let device = Device::new().await;
    device.desk.start().await.unwrap();
    device.desk.start().await.unwrap();
    device.sign_in().await;
    assert_eq!(device.github.lock().made, 1);
}

#[tokio::test]
async fn a_login_that_is_not_what_was_asked_for_is_thrown_away() {
    let grant = |changes: Value| { let mut answer = json!({ "access_token": format!("gho_{CANARY}odd"), "expires_in": 28800, "refresh_token": format!("ghr_{CANARY}odd"), "refresh_token_expires_in": 15897600, "token_type": "bearer", "scope": "read:user,offline_access" }); for (key, value) in changes.as_object().unwrap() { answer[key] = value.clone(); } answer };
    for (changes, text, revoked) in [
        (json!({ "scope": "read:user,offline_access,repo" }), "more access than it asked for", 2),
        (json!({ "scope": "user" }), "more access than it asked for", 2),
        (json!({ "scope": "offline_access" }), "read your profile information", 2),
        (json!({ "scope": "" }), "read your profile information", 2),
        (json!({ "expires_in": null }), "never expires", 2),
        (json!({ "expires_in": 315_360_000 }), "never expires", 2),
        (json!({ "refresh_token": null }), "never expires", 1),
        (json!({ "refresh_token_expires_in": null }), "never expires", 2),
        (json!({ "refresh_token_expires_in": 0 }), "never expires", 2),
        (json!({ "refresh_token_expires_in": 315_360_000 }), "never expires", 2),
        (json!({ "refresh_token_expires_in": "15897600" }), "never expires", 2),
        (json!({ "expires_in": 28800.5 }), "never expires", 2),
        (json!({ "scope": ["read:user"] }), "read your profile information", 2),
        (json!({ "token_type": "mac" }), "does not understand", 2),
    ] {
        let device = Device::new().await;
        device.github.answer_next("/login/oauth/access_token", 200, grant(changes.clone()));
        let notice = device.fail().await;
        assert!(notice.contains(text) && notice.contains("GitHub accepted the request"), "{changes}: {notice}");
        device.assert_signed_out();
        assert_eq!(device.github.lock().revoked.len(), revoked, "{changes}");
        assert_eq!(device.github.asked("/graphql"), 0, "{changes}: it was never used");
    }
}

#[tokio::test]
async fn a_login_that_cannot_be_saved_is_canceled() {
    let device = Device::new().await;
    device.desk.start().await.unwrap();
    device.store.lock().full = true;
    device.github.lock().approved = true;
    device.until(|device| device.notice().contains("could not save the login")).await;
    device.assert_signed_out();
    assert!(device.github.lock().is_all_dead());
}

#[tokio::test]
async fn a_login_is_renewed_once_for_everybody() {
    let device = Device::new().await;
    device.sign_in().await;
    device.age();
    device.github.lock().slow = Some(("/login/oauth/access_token", Duration::from_millis(50)));
    // A second desk, which shares everything but the lock in memory. Only one Verenu runs at a
    // time, so this checks the lock file and nothing about two copies of the settings.
    let other = device.restart();
    let both: Vec<_> = (0..12).map(|index| if index % 2 == 0 { device.desk.clone() } else { other.desk.clone() }).map(|desk| tokio::spawn(async move { desk.counts().await })).collect();
    for counts in both { assert_eq!(counts.await.unwrap().unwrap().source, ActivitySource::SignedIn); }
    assert_eq!(device.github.lock().made, 2, "one sign-in and one renewal");
    assert!(device.desk.state().signed_in && device.notice().is_empty());
    assert_eq!(device.kept().unwrap().access.expose(), device.github.lock().access.first().unwrap());
}

#[tokio::test]
async fn a_refused_login_is_renewed_and_tried_once_more() {
    let device = Device::new().await;
    device.sign_in().await;
    device.github.lock().access.clear();
    device.desk.counts().await.unwrap();
    assert_eq!(device.github.lock().made, 2);
}

#[tokio::test]
async fn a_renewed_login_is_saved_before_it_is_used() {
    let device = Device::new().await;
    device.sign_in().await;
    device.age();
    let asked = device.github.asked("/graphql");
    device.store.lock().full = true;
    assert!(device.desk.counts().await.is_err());
    assert_eq!(device.github.asked("/graphql"), asked, "an unsaved login is not used");
    device.assert_signed_out();
    assert!(device.notice().contains("Sign in again"), "{}", device.notice());
    assert!(device.github.lock().is_all_dead(), "the new pair is canceled");
}

#[tokio::test]
async fn a_crash_between_renewing_and_saving_ends_the_sign_in() {
    let device = Device::new().await;
    device.sign_in().await;
    device.age();
    // GitHub renewed it, and Verenu was gone before it could save the answer.
    let used = device.kept().unwrap().refresh.expose().to_owned();
    device.github.lock().usual("/login/oauth/access_token", None, &format!("grant_type=refresh_token&refresh_token={used}"));
    let next = device.restart();
    assert!(next.desk.counts().await.is_err());
    next.assert_signed_out();
    assert!(next.notice().contains("has ended") && next.notice().contains("public"), "{}", next.notice());
    // Nobody here knows the new pair, so only GitHub's page can end it.
    assert!(!next.github.lock().is_all_dead() && next.desk.state().notice.unwrap().manage);
    assert_eq!(next.settings.get(store::GITHUB_USERNAME), Some(json!("Octo-Fixture")), "the public calendar goes on");
    assert_eq!(next.desk.leave(false).await, Err(NOT_CANCELED.into()), "and nobody deletes their data without hearing it");
}

#[tokio::test]
async fn a_crash_while_signing_in_leaves_nothing() {
    let device = Device::new().await;
    device.sign_in().await;
    // As it looks between saving the login and finishing.
    device.settings.save_value(store::GITHUB_SIGN_IN, json!({ "account": "Octo-Fixture", "leaving": true, "reason": "interrupted" })).unwrap();
    let next = device.restart();
    assert!(!next.desk.state().signed_in);
    next.desk.reconcile().await;
    next.assert_signed_out();
    assert!(next.github.lock().is_all_dead());
}

#[tokio::test]
async fn trouble_with_the_network_or_the_store_is_no_sign_out() {
    let device = Device::new().await;
    device.sign_in().await;
    device.age();
    let before = device.kept();
    for (status, answer) in [(500, json!({})), (429, json!({})), (200, json!("odd")), (200, json!({ "error": "something_new" }))] {
        device.github.answer_next("/login/oauth/access_token", status, answer);
        assert!(device.desk.counts().await.is_err());
    }
    for problem in [StoreProblem::Missing, StoreProblem::Locked, StoreProblem::Hidden, StoreProblem::Failed] {
        device.store.lock().broken = Some(problem);
        assert!(device.desk.counts().await.unwrap_err().contains("password store"));
        device.desk.reconcile().await;
        assert!(device.desk.state().signed_in, "{problem:?} is not signed out");
        assert!(device.desk.start().await.is_err());
        let error = device.desk.sign_out().await.unwrap_err();
        assert!(error.contains("still signed in"), "{error}");
    }
    device.store.lock().broken = None;
    assert_eq!(device.kept(), before, "nothing was deleted");
    assert!(device.desk.state().signed_in && device.github.lock().revoked.is_empty());
    device.desk.counts().await.unwrap();
}

#[tokio::test]
async fn an_answer_for_another_account_ends_the_sign_in() {
    let device = Device::new().await;
    device.sign_in().await;
    device.github.lock().account = (99, "Octo-Fixture");
    assert!(device.desk.counts().await.is_err());
    device.assert_signed_out();
    assert!(device.notice().contains("different account"));
    assert!(device.github.lock().is_all_dead());
}

#[tokio::test]
async fn a_renamed_account_stays_signed_in() {
    let device = Device::new().await;
    device.sign_in().await;
    device.github.lock().account.1 = "Octo-Renamed";
    assert_eq!(device.desk.counts().await.unwrap().username, "octo-renamed");
    assert_eq!(device.desk.state().login.as_deref(), Some("Octo-Renamed"));
    assert_eq!(device.settings.get(store::GITHUB_USERNAME), Some(json!("Octo-Renamed")));
}

#[tokio::test]
async fn signing_out_without_github_says_so() {
    for status in [503, 422] {
        let device = Device::new().await;
        device.sign_in().await;
        device.github.lock().revoke_status = status;
        device.desk.sign_out().await.unwrap();
        device.assert_signed_out();
        let state = json!(device.desk.state());
        assert!(state["notice"]["text"].as_str().unwrap().contains("did not confirm") && state["notice"]["manage"] == true && state["notice"]["problem"] == true, "{state}");
        assert_eq!(state["manageUrl"], format!("https://github.com/settings/connections/applications/{MADE_UP_CLIENT_ID}"));
    }
}

#[tokio::test]
async fn another_username_ends_the_sign_in() {
    for name in ["somebody-else", ""] {
        let device = Device::new().await;
        device.sign_in().await;
        device.change_username(name);
        // From this moment on, even before anything is removed.
        assert!(!device.desk.state().signed_in && signed_in(&device.settings).is_none() && device.cache().is_null());
        device.desk.reconcile().await;
        device.assert_signed_out();
        assert!(device.github.lock().is_all_dead());
        assert_eq!(device.settings.get(store::GITHUB_USERNAME), Some(json!(name)));
    }
}

#[tokio::test]
async fn a_locked_store_keeps_an_old_login_only_until_it_opens() {
    let device = Device::new().await;
    device.sign_in().await;
    device.store.lock().broken = Some(StoreProblem::Locked);
    device.change_username("somebody-else");
    device.desk.reconcile().await;
    assert!(device.notice().contains("removes it as soon as it can"), "{}", device.notice());
    // Going back to the old name does not bring the login back.
    device.change_username("Octo-Fixture");
    assert!(!device.desk.state().signed_in && device.desk.counts().await.is_err());
    assert!(device.desk.start().await.unwrap_err().contains("locked"));
    device.store.lock().broken = None;
    let next = device.restart();
    next.desk.reconcile().await;
    next.assert_signed_out();
    assert!(next.github.lock().is_all_dead());
}

#[tokio::test]
async fn a_token_does_not_follow_a_redirect() {
    let (device, elsewhere) = (Device::new().await, StandIn::start().await);
    device.sign_in().await;
    for status in [301, 302, 307, 308] {
        device.github.answer_next("/graphql", status, json!({ "location": format!("{}/graphql", elsewhere.address) }));
        assert!(device.desk.counts().await.is_err());
        device.age();
        device.github.answer_next("/login/oauth/access_token", status, json!({ "location": format!("{}/login/oauth/access_token", elsewhere.address) }));
        assert!(device.desk.counts().await.is_err());
    }
    device.github.answer_next("/credentials/revoke", 307, json!({ "location": format!("{}/credentials/revoke", elsewhere.address) }));
    device.desk.sign_out().await.unwrap();
    assert!(device.notice().contains("did not confirm"));
    assert!(elsewhere.lock().asked.is_empty());
}

#[tokio::test]
async fn deleting_everything_says_whether_the_login_is_canceled() {
    let device = Device::new().await;
    device.desk.leave(false).await.expect("nobody ever signed in");
    assert!(device.github.lock().asked.is_empty());
    device.sign_in().await;
    assert!(may_have_login(device.settings.get(store::GITHUB_SIGN_IN).as_ref()));
    device.desk.leave(false).await.unwrap();
    device.assert_signed_out();
    assert!(device.github.lock().is_all_dead());
    assert!(!may_have_login(device.settings.get(store::GITHUB_SIGN_IN).as_ref()) && !may_have_login(None));

    device.sign_in().await;
    device.github.lock().revoke_status = 503;
    assert_eq!(device.desk.leave(false).await, Err(NOT_CANCELED.into()), "GitHub did not confirm it");
    device.assert_signed_out();
    assert_eq!(device.desk.leave(false).await, Err(NOT_CANCELED.into()), "nor did it since");
    device.desk.leave(true).await.unwrap();

    let device = Device::new().await;
    device.sign_in().await;
    device.store.lock().broken = Some(StoreProblem::Locked);
    // The deletion would only wait for the store afterwards.
    for anyway in [false, true] { assert_eq!(device.desk.leave(anyway).await, Err(MAY_BE_HERE.into())); }
    device.store.lock().broken = None;
    device.desk.leave(false).await.unwrap();

    // Nothing says that there is a login, and the store cannot tell.
    let device = Device::new().await;
    device.store.lock().broken = Some(StoreProblem::Hidden);
    for anyway in [false, true] { assert_eq!(device.desk.leave(anyway).await, Err(MAY_BE_HERE.into())); }
    device.store.lock().broken = Some(StoreProblem::Missing);
    device.desk.leave(false).await.expect("a device without a store never had one");
}

#[test]
fn deleting_everything_waits_for_a_login_that_may_be_there() {
    for (removed, was_signed_in, done) in [
        (Ok(()), true, true), (Ok(()), false, true),
        (Err(StoreProblem::Missing), false, true), (Err(StoreProblem::Hidden), false, true),
        (Err(StoreProblem::Missing), true, false), (Err(StoreProblem::Hidden), true, false),
        // It said that there is one.
        (Err(StoreProblem::Locked), false, false), (Err(StoreProblem::Failed), false, false),
    ] { assert_eq!(removed_for_deletion(removed, was_signed_in).is_ok(), done, "{removed:?} {was_signed_in}"); }
}

#[tokio::test]
async fn a_login_the_settings_do_not_know_is_canceled_before_it_is_replaced() {
    for (status, confirmed) in [(202, true), (503, false)] {
        let device = Device::new().await;
        device.sign_in().await;
        // The settings were reset, and the secret store was not.
        device.settings.save_values([(store::GITHUB_SIGN_IN, Value::Null), (store::GITHUB_USERNAME, Value::Null)]).unwrap();
        device.github.lock().revoke_status = status;
        device.sign_in().await;
        assert_eq!(device.github.lock().access.len(), if confirmed { 1 } else { 2 });
        assert_eq!(device.notice().contains("did not confirm"), !confirmed, "{}", device.notice());
        device.desk.close().unwrap();
        assert!(device.notice().is_empty() && device.desk.state().signed_in);
    }
    let device = Device::new().await;
    device.sign_in().await;
    device.settings.save_value(store::GITHUB_SIGN_IN, Value::Null).unwrap();
    device.desk.leave(false).await.unwrap();
    assert!(device.is_empty() && device.github.lock().is_all_dead());

    // It is canceled, or mentioned, even if the store breaks just when it is gone.
    for (status, confirmed) in [(202, true), (503, false)] {
        let device = Device::new().await;
        device.sign_in().await;
        device.settings.save_value(store::GITHUB_SIGN_IN, Value::Null).unwrap();
        device.github.lock().revoke_status = status;
        device.store.lock().jams = true;
        assert!(device.desk.start().await.is_err());
        assert!(device.is_empty());
        assert_eq!((device.github.lock().is_all_dead(), device.notice().contains("did not confirm")), (confirmed, !confirmed));
    }

    // If nobody could be told that it may be alive, it stays.
    let device = Device::new().await;
    device.sign_in().await;
    device.settings.save_value(store::GITHUB_SIGN_IN, Value::Null).unwrap();
    device.github.lock().revoke_status = 503;
    std::fs::create_dir(device.settings.data_directory().unwrap().join("settings.json.tmp")).unwrap();
    let asked = device.github.lock().asked.len();
    assert!(device.desk.start().await.unwrap_err().contains("save its settings"));
    assert!(device.kept().is_some() && device.github.lock().asked.len() == asked);
}

#[tokio::test]
async fn a_login_is_canceled_even_if_the_settings_cannot_be_saved() {
    for renewed in [false, true] {
        let device = Device::new().await;
        device.sign_in().await;
        // Nothing can be written next to the settings.
        std::fs::create_dir(device.settings.data_directory().unwrap().join("settings.json.tmp")).unwrap();
        assert!(device.settings.save_value("anything", json!(1)).is_err());
        if renewed {
            device.age();
            device.store.lock().full = true;
            assert!(device.desk.counts().await.is_err());
        } else { assert!(device.desk.sign_out().await.is_err()); }
        assert!(device.is_empty() && device.github.lock().is_all_dead(), "{renewed}");
    }
}

#[tokio::test]
async fn a_login_that_vanished_while_it_was_ended_is_not_called_canceled() {
    for reason in ["signed_out", "interrupted"] {
        let device = Device::new().await;
        device.sign_in().await;
        // It was removed, and Verenu was gone before it could tell GitHub.
        device.store.lock().items.clear();
        device.settings.save_value(store::GITHUB_SIGN_IN, json!({ "account": "Octo-Fixture", "leaving": true, "reason": reason })).unwrap();
        let next = device.restart();
        next.desk.reconcile().await;
        next.assert_signed_out();
        assert!(next.notice().contains("did not confirm"), "{}", next.notice());
    }
}

#[tokio::test]
async fn a_login_that_may_be_alive_is_mentioned_until_somebody_has_read_it() {
    let device = Device::new().await;
    device.sign_in().await;
    device.github.lock().revoke_status = 503;
    device.desk.sign_out().await.unwrap();
    // Disconnecting, and a username from a paired device.
    for name in ["", "somebody-else"] {
        device.change_username(name);
        assert!(device.notice().contains("did not confirm"), "{name}");
    }
    device.github.lock().revoke_status = 202;
    device.sign_in().await;
    assert!(device.notice().contains("did not confirm"));
    device.desk.sign_out().await.unwrap();
    assert!(device.notice().contains("did not confirm"), "that was about the other login");
    device.desk.close().unwrap();
    assert!(device.notice().is_empty());

    // Canceled, and started again before the late login arrives.
    let device = Device::new().await;
    { let mut github = device.github.lock(); (github.approved, github.revoke_status, github.slow) = (true, 503, Some(("/login/oauth/access_token", Duration::from_millis(100)))); }
    device.desk.start().await.unwrap();
    device.until(|device| device.github.asked("/login/oauth/access_token") > 0).await;
    device.desk.cancel();
    device.github.lock().slow = None;
    device.sign_in().await;
    device.until(|device| !device.desk.is_busy()).await;
    assert!(device.desk.state().signed_in && device.notice().contains("did not confirm"), "{}", device.notice());
}

#[tokio::test]
async fn a_message_that_came_since_is_not_dismissed() {
    let device = Device::new().await;
    device.settings.save_value(store::GITHUB_SIGN_IN, json!({ "reason": "earlier_login", "revoked": false })).unwrap();
    device.sign_in().await;
    let read = Mark::read(&device.settings);
    device.desk.sign_out().await.unwrap();
    device.desk.dismiss(read).unwrap();
    device.assert_signed_out();
    assert!(device.notice().contains("You signed out"), "{}", device.notice());
}

#[tokio::test]
async fn a_late_answer_does_not_touch_a_login_that_took_over_its_old_name() {
    let device = Device::new().await;
    device.sign_in().await;
    { let mut github = device.github.lock(); (github.slow, github.account.1) = (Some(("/graphql", Duration::from_millis(600))), "Octo-Renamed"); }
    let (desk, asked) = (device.desk.clone(), device.github.asked("/graphql"));
    let late = tokio::spawn(async move { desk.counts().await });
    device.until(|device| device.github.asked("/graphql") > asked).await;
    device.desk.sign_out().await.unwrap();
    { let mut github = device.github.lock(); (github.slow, github.account) = (None, (99, "Octo-Fixture")); }
    device.sign_in().await;
    assert!(!late.is_finished(), "the first answer comes after the second sign-in");
    assert!(late.await.unwrap().is_err());
    assert_eq!(device.desk.state().login.as_deref(), Some("Octo-Fixture"));
}

#[tokio::test]
async fn a_late_answer_does_not_touch_the_next_login() {
    let device = Device::new().await;
    device.sign_in().await;
    device.github.lock().slow = Some(("/graphql", Duration::from_millis(600)));
    let (desk, asked) = (device.desk.clone(), device.github.asked("/graphql"));
    let late = tokio::spawn(async move { desk.counts().await });
    device.until(|device| device.github.asked("/graphql") > asked).await;
    device.desk.sign_out().await.unwrap();
    { let mut github = device.github.lock(); (github.slow, github.account) = (None, (99, "Hubot")); }
    device.sign_in().await;
    assert!(!late.is_finished(), "the first answer comes after the second sign-in");
    assert!(late.await.unwrap().is_err());
    assert_eq!(device.desk.state().login.as_deref(), Some("Hubot"));
    assert_eq!(device.settings.get(store::GITHUB_USERNAME), Some(json!("Hubot")));
}

#[tokio::test]
async fn closing_waits_for_a_login_that_is_on_its_way() {
    let device = Device::new().await;
    { let mut github = device.github.lock(); (github.approved, github.slow) = (true, Some(("/login/oauth/access_token", Duration::from_millis(200)))); }
    device.desk.start().await.unwrap();
    device.until(|device| device.github.asked("/login/oauth/access_token") > 0).await;
    device.desk.cancel();
    device.desk.settled().await;
    assert_eq!(device.github.lock().made, 1);
    assert!(device.github.lock().is_all_dead());
}

#[tokio::test]
async fn another_username_ends_a_sign_in_that_is_going_on() {
    // Either before anybody entered the code, or while GitHub says whose account it is.
    for late in [false, true] {
        let device = Device::new().await;
        device.desk.start().await.unwrap();
        if late {
            { let mut github = device.github.lock(); (github.approved, github.slow) = (true, Some(("/graphql", Duration::from_millis(150)))); }
            device.until(|device| device.github.asked("/graphql") > 0).await;
        }
        device.change_username("somebody-else");
        if !late { device.desk.end_attempt_for_another_username(); }
        device.until(|device| !device.desk.is_busy()).await;
        device.assert_signed_out();
        assert!(device.desk.state().code.is_none() && device.notice().contains("username changed"), "{}", device.notice());
        assert_eq!(device.settings.get(store::GITHUB_USERNAME), Some(json!("somebody-else")));
        assert!(device.github.lock().is_all_dead());
    }
}

/// The places a login could end up in by accident. The same is checked in a running app by
/// `tests/dev-session/github-sign-in.test.mjs`.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn nothing_but_the_store_ever_holds_a_token() {
    let _logger = crate::system::diagnostics::TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    crate::system::logger::register_for_test();
    crate::system::logger::set_verbose(true);
    *crate::system::logger::HEARD.lock().unwrap() = Some(Vec::new());
    log::debug!("a line that only the most detailed log has");
    let device = Device::new().await;
    let mut seen = Vec::new();
    let directory = device.settings.data_directory().unwrap().to_owned();
    let mut look = |device: &Device| {
        seen.push(json!(device.desk.state()).to_string());
        for file in std::fs::read_dir(&directory).unwrap() { seen.push(String::from_utf8_lossy(&std::fs::read(file.unwrap().path()).unwrap()).into_owned()); }
    };
    device.desk.start().await.unwrap();
    look(&device);
    device.sign_in().await;
    look(&device);
    device.age();
    let counts = device.desk.counts().await.unwrap();
    device.github.answer_next("/graphql", 400, json!({ "message": format!("gho_{CANARY}access1") }));
    let error = device.desk.counts().await.unwrap_err();
    look(&device);
    device.desk.sign_out().await.unwrap();
    look(&device);
    seen.extend([format!("{counts:?}"), error, crate::system::logger::HEARD.lock().unwrap().take().unwrap().join("\n")]);
    crate::system::logger::set_verbose(false);
    assert!(seen.len() > 8 && seen.last().unwrap().contains("a line that only the most detailed log has"));
    for text in &seen { assert!(!text.contains(CANARY), "{text}"); }
    let log = seen.last().unwrap();
    assert!(!log.contains(USER_CODE) && !log.contains(&PRIVATE_COUNT.to_string()), "{log}");
}

/// Agents have the username and nothing else. The other ways into Verenu do not know GitHub.
/// A running agent API is asked in `tests/dev-session/github-sign-in.test.mjs`.
#[test]
fn other_programs_have_no_way_to_a_sign_in() {
    let agents = include_str!("../agent_api.rs");
    for name in ["GITHUB_SIGN_IN", "GITHUB_COMMIT_CACHE", "github_sign_in", "github_sign_out", "get_github_commits", "github_commit_cache"] { assert!(!agents.contains(name), "{name}"); }
    assert_eq!(agents.matches("github_login::").count(), 1, "only to protect the username");
    for (name, code) in [
        ("dictation API", include_str!("../app_dictation/http.rs")), ("dictation API", include_str!("../app_dictation/mod.rs")), ("dictation API", include_str!("../app_dictation/session.rs")),
        ("access for apps", include_str!("../app_access.rs")), ("browser extension host", include_str!("../native_host.rs")), ("browser apps", include_str!("../browser_apps.rs")),
        ("dictation on Android", include_str!("../android/app_dictation.rs")), ("Android bridge", include_str!("../android/bridge.rs")),
    ] { assert!(!code.to_ascii_lowercase().contains("github"), "{name}"); }
}
