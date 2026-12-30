//! Ordered delivery for analytics events, with a disk copy for events that could
//! not be sent. Events keep their own timestamp and UUID, so a late or repeated
//! delivery lands at the right time and PostHog can drop the duplicate.
//!
//! Events of about a minute travel together in one compressed request. A dictation has around
//! ten, and on a weak signal ten requests would hold up the dictation itself.

use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const MAX_QUEUED_EVENTS: usize = 1_000;
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

/// How long an event waits for others. The disk copy covers an app that is killed meanwhile.
const GATHER: Duration = if cfg!(test) { Duration::from_millis(150) } else { Duration::from_secs(60) };
const MAX_BATCH: usize = 200;

static DELIVERY_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

/// One event as PostHog wants it. The project token is not part of it, so it is never written to disk.
pub(super) fn event_body(event: &str, distinct_id: &str, properties: Value) -> Value {
    json!({
        "event": event,
        "uuid": uuid::Uuid::new_v4().to_string(),
        "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "distinct_id": distinct_id,
        "properties": properties,
    })
}

#[derive(Clone)]
struct Queued(Value);

impl Queued {
    fn uuid(&self) -> &str {
        self.0["uuid"].as_str().unwrap_or_default()
    }

    fn to_line(&self) -> String {
        json!({ "body": self.0 }).to_string()
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut body = serde_json::from_str::<Value>(line).ok()?["body"].take();
        // Versions up to 0.21 kept the ID of an error report among its properties.
        if body["distinct_id"].is_null() { body["distinct_id"] = body.get_mut("properties")?.as_object_mut()?.remove("distinct_id")?; }
        let queued = Self(body);
        (!queued.uuid().is_empty()).then_some(queued)
    }
}

enum Sent {
    /// Finished with these events, stored or not.
    Done(Vec<String>),
    /// PostHog did not accept the request as it is.
    Refused,
    Retry,
}

struct Inner {
    host: String,
    token: String,
    path: PathBuf,
    enabled: Arc<AtomicBool>,
    queue: Mutex<VecDeque<Queued>>,
    on_disk: AtomicBool,
    worker_started: AtomicBool,
    failed_attempts: AtomicU64,
    added: tokio::sync::Notify,
    retry_now: tokio::sync::Notify,
    stopped: tokio::sync::Notify,
}

#[derive(Clone)]
pub(super) struct Transport(Arc<Inner>);

impl Transport {
    pub(super) fn new(host: &str, token: &str, path: PathBuf, enabled: Arc<AtomicBool>) -> Self {
        Self(Arc::new(Inner {
            host: host.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            path,
            enabled,
            queue: Mutex::new(VecDeque::new()),
            on_disk: AtomicBool::new(false),
            worker_started: AtomicBool::new(false),
            failed_attempts: AtomicU64::new(0),
            added: tokio::sync::Notify::new(),
            retry_now: tokio::sync::Notify::new(),
            stopped: tokio::sync::Notify::new(),
        }))
    }

    pub(super) fn configured(&self) -> bool {
        !self.0.token.is_empty()
    }

    pub(super) fn enqueue(&self, body: Value) {
        if !self.configured() {
            return;
        }
        {
            let mut queue = self.0.queue();
            // Checked under the lock so an event cannot slip in behind an opt-out.
            if !self.0.enabled.load(Ordering::Acquire) {
                return;
            }
            if queue.len() >= MAX_QUEUED_EVENTS {
                queue.pop_front();
            }
            queue.push_back(Queued(body));
        }
        self.start_worker();
        self.0.added.notify_one();
    }

    /// Loads events an earlier session could not send and starts delivery.
    pub(super) fn resume(&self) {
        if !self.configured() {
            return;
        }
        let Ok(saved) = std::fs::read_to_string(&self.0.path) else {
            self.0.retry_now.notify_one();
            return;
        };
        {
            let mut queue = self.0.queue();
            let known: HashSet<String> = queue.iter().map(|item| item.uuid().to_owned()).collect();
            let mut loaded: VecDeque<Queued> = saved
                .lines()
                .filter_map(Queued::from_line)
                .filter(|item| !known.contains(item.uuid()))
                .collect();
            loaded.append(&mut queue);
            while loaded.len() > MAX_QUEUED_EVENTS {
                loaded.pop_front();
            }
            *queue = loaded;
        }
        self.0.on_disk.store(true, Ordering::Release);
        self.start_worker();
        self.0.added.notify_one();
        self.0.retry_now.notify_one();
    }

    /// Cancels a request that is still under way. Its event stays queued.
    pub(super) fn stop(&self) {
        self.0.stopped.notify_waiters();
    }

    /// Drops every unsent event, in memory and on disk.
    pub(super) fn clear(&self) {
        let mut queue = self.0.queue();
        queue.clear();
        let _ = std::fs::remove_file(&self.0.path);
        self.0.on_disk.store(false, Ordering::Release);
    }

    pub(super) fn save(&self) {
        self.0.save();
    }

    /// Gives queued events one last chance before the process ends. Whatever is
    /// left stays on disk for the next start.
    pub(super) fn flush(&self, limit: Duration) {
        if !self.configured() || self.0.queue().is_empty() {
            return;
        }
        self.0.save();
        if !self.0.enabled.load(Ordering::Acquire) {
            return;
        }
        let failures = self.0.failed_attempts.load(Ordering::Acquire);
        self.0.retry_now.notify_one();
        let started = Instant::now();
        while started.elapsed() < limit
            && !self.0.queue().is_empty()
            && self.0.failed_attempts.load(Ordering::Acquire) == failures
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        self.0.save();
    }

    fn start_worker(&self) {
        if !self.0.worker_started.swap(true, Ordering::AcqRel) {
            tauri::async_runtime::spawn(run(self.0.clone()));
        }
    }
}

impl Inner {
    fn queue(&self) -> MutexGuard<'_, VecDeque<Queued>> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self) {
        // The lock is held while writing so a concurrent opt-out cannot delete the
        // file and then have it written back.
        let queue = self.queue();
        if queue.is_empty() {
            if self.on_disk.swap(false, Ordering::AcqRel) {
                let _ = std::fs::remove_file(&self.path);
            }
            return;
        }
        let contents = queue.iter().map(Queued::to_line).collect::<Vec<_>>().join("\n");
        let temporary = self.path.with_extension("tmp");
        let written = std::fs::write(&temporary, contents)
            .and_then(|()| std::fs::rename(&temporary, &self.path));
        match written {
            Ok(()) => self.on_disk.store(true, Ordering::Release),
            Err(error) => {
                let _ = std::fs::remove_file(&temporary);
                log::debug!("analytics: could not save unsent events ({:?})", error.kind());
            }
        }
    }

    async fn send(&self, batch: &[Queued]) -> Sent {
        // Registered before the checks, so turning analytics off at any later point cancels it.
        let stopped = self.stopped.notified();
        tokio::pin!(stopped);
        stopped.as_mut().enable();
        // An opt-out may have cleared these events since the worker copied them.
        let batch: Vec<&Value> = {
            let queue = self.queue();
            batch.iter().filter(|item| queue.iter().any(|queued| queued.uuid() == item.uuid())).map(|item| &item.0).collect()
        };
        if batch.is_empty() {
            return Sent::Done(Vec::new());
        }
        let url = format!("{}/i/v1/analytics/events", self.host);
        let delivered = tokio::select! {
            biased;
            _ = stopped => return Sent::Retry,
            delivered = deliver_analytics(&url, &self.token, &batch, &self.enabled) => delivered,
        };
        let results = match delivered {
            Some(Ok(answer)) => answer.json::<Value>().await.unwrap_or_default(),
            Some(Err(error)) => {
                let status = error.status().map(|status| status.as_u16());
                log::debug!("analytics: delivery failed (status {})", status.unwrap_or(0));
                return match status {
                    Some(status) if !matches!(status, 404 | 408 | 429) && status < 500 => Sent::Refused,
                    _ => Sent::Retry,
                };
            }
            None => return Sent::Retry,
        };
        let done = |uuid: &str| results["results"][uuid]["result"] != "retry";
        let done: Vec<String> = batch.iter().filter_map(|event| event["uuid"].as_str()).filter(|uuid| done(uuid)).map(str::to_owned).collect();
        if done.is_empty() { Sent::Retry } else { Sent::Done(done) }
    }

    /// Waits while the disk copy stays complete. Returns true when something wants a try now.
    async fn wait(&self, time: Duration) -> bool {
        self.save();
        let over = tokio::time::sleep(time);
        tokio::pin!(over);
        loop {
            tokio::select! {
                _ = &mut over => return false,
                _ = self.retry_now.notified() => return true,
                _ = self.added.notified() => self.save(),
            }
        }
    }
}

async fn run(inner: Arc<Inner>) {
    let mut delay = FIRST_RETRY;
    let mut size = MAX_BATCH;
    loop {
        inner.wait(GATHER).await;
        loop {
            let batch: Vec<Queued> = inner.queue().iter().take(size).cloned().collect();
            if batch.is_empty() { break; }
            match inner.send(&batch).await {
                Sent::Done(done) => {
                    inner.queue().retain(|item| !done.iter().any(|uuid| uuid == item.uuid()));
                    delay = FIRST_RETRY;
                }
                // One bad event must not cost the others, so they go one by one.
                Sent::Refused if batch.len() > 1 => size = 1,
                Sent::Refused => inner.queue().retain(|item| item.uuid() != batch[0].uuid()),
                Sent::Retry => {
                    inner.failed_attempts.fetch_add(1, Ordering::AcqRel);
                    let hurried = inner.wait(delay).await;
                    delay = if hurried { FIRST_RETRY } else { (delay * 2).min(LONGEST_RETRY) };
                }
            }
        }
        size = MAX_BATCH;
        inner.save();
        while inner.queue().is_empty() { inner.added.notified().await; }
    }
}

/// Sends events to PostHog's batch address, documented at posthog.com/docs/api/capture-v1.
pub(crate) async fn deliver_analytics(
    url: &str,
    token: &str,
    events: &[&Value],
    enabled: &AtomicBool,
) -> Option<reqwest::Result<reqwest::Response>> {
    use std::io::Write;
    if !enabled.load(Ordering::Acquire) {
        return None;
    }
    let Ok(_consent) = crate::legal_consent::verenu_permit().await else {
        return None;
    };
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut body = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    body.write_all(json!({ "created_at": now, "batch": events }).to_string().as_bytes()).ok()?;
    Some(
        DELIVERY_CLIENT
            .get_or_init(|| {
                crate::api::client::builder()
                    .timeout(Duration::from_secs(30))
                    .build()
                    .expect("analytics client")
            })
            .post(url)
            .bearer_auth(token)
            .header("Content-Type", "application/json")
            .header("Content-Encoding", "gzip")
            .header("User-Agent", "verenu")
            .header("PostHog-Sdk-Info", concat!("verenu/", env!("CARGO_PKG_VERSION")))
            .header("PostHog-Request-Id", uuid::Uuid::new_v4().to_string())
            .header("PostHog-Attempt", "1")
            .header("PostHog-Request-Timestamp", now)
            .body(body.finish().ok()?)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Read, Write};

    /// The head of each request and the events in it.
    type Requests = Arc<Mutex<Vec<(String, Vec<Value>)>>>;

    /// Answers each request with the next status, then 200, and records the events.
    fn server(statuses: Vec<u16>) -> (String, Requests) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let requests = Requests::default();
        let seen = requests.clone();
        std::thread::spawn(move || {
            let mut statuses = statuses.into_iter();
            for stream in listener.incoming() {
                let mut stream = std::io::BufReader::new(stream.unwrap());
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") && stream.read_line(&mut head).unwrap() > 0 {}
                let head = head.to_ascii_lowercase();
                let length = head.split_once("content-length: ").unwrap().1.lines().next().unwrap().parse().unwrap();
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let mut body: Value = serde_json::from_reader(flate2::read::GzDecoder::new(&body[..])).unwrap();
                assert!(chrono::DateTime::parse_from_rfc3339(body["created_at"].as_str().unwrap()).is_ok());
                let Value::Array(events) = body["batch"].take() else { panic!("no batch") };
                // PostHog could not store the events with this name for the moment.
                let result = |event: &Value| if event["event"] == "later" && seen.lock().unwrap().is_empty() { "retry" } else { "ok" };
                let results: serde_json::Map<_, _> = events.iter().map(|event| (event["uuid"].as_str().unwrap().to_owned(), json!({ "result": result(event) }))).collect();
                let answer = json!({ "results": results }).to_string();
                seen.lock().unwrap().push((head, events));
                let status = statuses.next().unwrap_or(200);
                let _ = write!(stream.get_mut(), "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            }
        });
        (host, requests)
    }

    fn transport(host: &str) -> (Transport, PathBuf, Arc<AtomicBool>) {
        crate::legal_consent::enable_test_consent();
        let dir = std::env::temp_dir().join(format!("verenu-queue-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("queue.jsonl");
        let enabled = Arc::new(AtomicBool::new(true));
        (Transport::new(host, "public-token", path.clone(), enabled.clone()), path, enabled)
    }

    fn add(transport: &Transport, name: &str) {
        transport.enqueue(event_body(name, "install", json!({})));
    }

    fn wait_for(what: &str, ready: impl Fn() -> bool) {
        let started = Instant::now();
        while !ready() {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The names in each request.
    fn names(requests: &Requests) -> Vec<String> {
        let name = |event: &Value| event["event"].as_str().unwrap().to_owned();
        requests.lock().unwrap().iter().map(|(_, events)| events.iter().map(name).collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn events_travel_together_with_their_own_time_and_id() {
        let (host, requests) = server(vec![]);
        let (transport, path, _) = transport(&host);
        for name in ["one", "two", "three"] {
            add(&transport, name);
        }
        wait_for("saved copy", || std::fs::read_to_string(&path).is_ok_and(|saved| saved.lines().count() == 3));
        wait_for("delivery", || !requests.lock().unwrap().is_empty());
        assert_eq!(names(&requests), ["one two three"]);
        wait_for("clean disk", || !path.exists());
        let (head, events) = requests.lock().unwrap()[0].clone();
        assert!(head.starts_with("post /i/v1/analytics/events http"));
        for header in ["authorization: bearer public-token", "content-encoding: gzip", "content-type: application/json", "user-agent: ", "posthog-sdk-info: verenu/", "posthog-request-id: ", "posthog-attempt: 1", "posthog-request-timestamp: "] {
            assert!(head.contains(&format!("\r\n{header}")), "{header}");
        }
        let ids: HashSet<&str> = events.iter().map(|event| event["uuid"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), 3);
        for event in &events {
            assert_eq!(event["distinct_id"], "install");
            assert!(chrono::DateTime::parse_from_rfc3339(event["timestamp"].as_str().unwrap()).is_ok());
        }
    }

    #[test]
    fn a_failed_request_is_kept_on_disk_and_retried_with_later_events() {
        let (host, requests) = server(vec![503]);
        let (transport, path, _) = transport(&host);
        add(&transport, "first");
        wait_for("the first try", || requests.lock().unwrap().len() == 1);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("first") && !saved.contains("public-token"));
        add(&transport, "second");
        wait_for("event added while waiting to retry", || {
            std::fs::read_to_string(&path).is_ok_and(|saved| saved.contains("second"))
        });
        transport.flush(Duration::from_secs(10));
        assert_eq!(names(&requests), ["first", "first second"]);
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0].1[0]["uuid"], requests[1].1[0]["uuid"]);
    }

    #[test]
    fn only_events_that_were_not_stored_are_sent_again() {
        let (host, requests) = server(vec![]);
        let (transport, ..) = transport(&host);
        for name in ["stored", "later"] {
            add(&transport, name);
        }
        wait_for("delivery", || names(&requests) == ["stored later", "later"]);
    }

    #[test]
    fn turning_analytics_off_cancels_a_request_that_is_under_way() {
        // Accepts the connection and never answers.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let (transport, path, enabled) = transport(&host);
        add(&transport, "waiting");
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        enabled.store(false, Ordering::Release);
        transport.stop();
        // The client hangs up well before its own 10 second timeout.
        std::io::copy(&mut stream, &mut std::io::sink()).unwrap();
        wait_for("the event to stay queued", || path.exists());
    }

    #[test]
    fn an_event_cleared_after_the_worker_copied_it_is_not_sent() {
        let (host, requests) = server(vec![]);
        let (transport, ..) = transport(&host);
        let copied = Queued(event_body("old", "install", json!({})));
        let sent = tauri::async_runtime::block_on(transport.0.send(&[copied]));
        assert!(matches!(sent, Sent::Done(done) if done.is_empty()));
        assert!(requests.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refused_event_does_not_cost_the_others() {
        let (host, requests) = server(vec![400, 400]);
        let (transport, ..) = transport(&host);
        for name in ["bad", "good", "fine"] {
            add(&transport, name);
        }
        wait_for("delivery", || names(&requests) == ["bad good fine", "bad", "good", "fine"]);
    }

    #[test]
    fn a_dictation_costs_one_small_request() {
        let (host, requests) = server(vec![]);
        let (transport, ..) = transport(&host);
        let properties = |step: usize| json!({ "run_id": uuid::Uuid::new_v4().to_string(), "$session_id": uuid::Uuid::new_v4().to_string(), "$ip": "0.0.0.0", "$geoip_disable": true,
            "$process_person_profile": false, "platform": "linux", "os_version": "unknown", "arch": "x86_64", "app_version": "0.21.0", "first_seen_version": "0.20.0", "analytics_schema_version": 12, "duration_ms": step * 731 });
        for step in 0..10 {
            transport.enqueue(event_body("pipeline_stage_completed", "install", properties(step)));
        }
        wait_for("delivery", || !requests.lock().unwrap().is_empty());
        let requests = requests.lock().unwrap();
        assert_eq!((requests.len(), requests[0].1.len()), (1, 10));
        let length: usize = requests[0].0.split_once("content-length: ").unwrap().1.lines().next().unwrap().parse().unwrap();
        assert!(length < 2_000, "{length} bytes");
    }

    #[test]
    fn events_saved_by_an_older_version_are_still_sent() {
        let event = Queued::from_line(r#"{"exception":false,"body":{"event":"app_launched","uuid":"u1","timestamp":"t","distinct_id":"install","properties":{}}}"#).unwrap();
        assert_eq!((event.uuid(), &event.0["distinct_id"]), ("u1", &json!("install")));
        let error = Queued::from_line(r#"{"exception":true,"body":{"event":"$exception","uuid":"u2","timestamp":"t","properties":{"distinct_id":"install","handled":true}}}"#).unwrap();
        assert_eq!((&error.0["distinct_id"], &error.0["properties"]), (&json!("install"), &json!({ "handled": true })));
        for damaged in ["", "{", "{}", r#"{"body":null}"#, r#"{"body":{"event":"x"}}"#] {
            assert!(Queued::from_line(damaged).is_none(), "{damaged}");
        }
    }

    #[test]
    fn unsent_events_survive_a_restart() {
        let (offline, path, _) = transport("http://127.0.0.1:1");
        add(&offline, "offline");
        offline.flush(Duration::from_millis(500));
        assert!(path.exists());

        let (host, requests) = server(vec![]);
        let online = Transport::new(&host, "public-token", path.clone(), Arc::new(AtomicBool::new(true)));
        online.resume();
        wait_for("delivery", || names(&requests) == ["offline"]);
        wait_for("clean disk", || !path.exists());
    }

    #[test]
    fn opting_out_deletes_unsent_events_and_accepts_no_more() {
        let (transport, path, enabled) = transport("http://127.0.0.1:1");
        add(&transport, "queued");
        wait_for("saved copy", || path.exists());
        enabled.store(false, Ordering::Release);
        transport.clear();
        assert!(!path.exists());
        add(&transport, "late");
        assert!(transport.0.queue().is_empty());
    }
}
