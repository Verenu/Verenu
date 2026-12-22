//! Ordered delivery for analytics events, with a disk copy for events that could
//! not be sent. Events keep their own timestamp and UUID, so a late or repeated
//! delivery lands at the right time and PostHog can drop the duplicate.

use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const MAX_QUEUED_EVENTS: usize = 1_000;
const FIRST_RETRY: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

static DELIVERY_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DeliveryKind {
    Event,
    Exception,
}

impl DeliveryKind {
    pub(super) fn endpoint(self) -> &'static str {
        match self {
            Self::Event => "capture/",
            Self::Exception => "i/v0/e/",
        }
    }

    fn token_key(self) -> &'static str {
        match self {
            Self::Event => "api_key",
            Self::Exception => "token",
        }
    }

    /// The request body without the project token, which is added on send so it
    /// is never written to disk.
    pub(super) fn body(self, event: &str, distinct_id: &str, properties: Value) -> Value {
        let mut body = json!({
            "event": event,
            "uuid": uuid::Uuid::new_v4().to_string(),
            "timestamp": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        });
        match self {
            Self::Event => {
                body["distinct_id"] = json!(distinct_id);
                body["properties"] = properties;
            }
            Self::Exception => {
                let mut properties = match properties {
                    Value::Object(properties) => properties,
                    _ => serde_json::Map::new(),
                };
                properties.insert("distinct_id".into(), json!(distinct_id));
                body["properties"] = Value::Object(properties);
            }
        }
        body
    }
}

#[derive(Clone)]
struct Queued {
    kind: DeliveryKind,
    body: Value,
}

impl Queued {
    fn uuid(&self) -> &str {
        self.body["uuid"].as_str().unwrap_or_default()
    }

    fn to_line(&self) -> String {
        json!({ "exception": self.kind == DeliveryKind::Exception, "body": self.body }).to_string()
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut value: Value = serde_json::from_str(line).ok()?;
        let kind = if value["exception"].as_bool()? {
            DeliveryKind::Exception
        } else {
            DeliveryKind::Event
        };
        let queued = Self { kind, body: value["body"].take() };
        (!queued.uuid().is_empty()).then_some(queued)
    }
}

enum Sent {
    Done,
    Rejected,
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

    pub(super) fn enqueue(&self, kind: DeliveryKind, body: Value) {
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
            queue.push_back(Queued { kind, body });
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

    fn remove(&self, uuid: &str) {
        self.queue().retain(|item| item.uuid() != uuid);
    }

    async fn send(&self, item: &Queued) -> Sent {
        let mut body = item.body.clone();
        body[item.kind.token_key()] = json!(self.token);
        let url = format!("{}/{}", self.host, item.kind.endpoint());
        // Registered before the checks, so turning analytics off at any later point cancels it.
        let stopped = self.stopped.notified();
        tokio::pin!(stopped);
        stopped.as_mut().enable();
        // An opt-out may have cleared this event since the worker copied it.
        if !self.queue().iter().any(|queued| queued.uuid() == item.uuid()) {
            return Sent::Rejected;
        }
        let delivered = tokio::select! {
            biased;
            _ = stopped => return Sent::Retry,
            delivered = deliver_analytics(&url, &body, &self.enabled) => delivered,
        };
        match delivered {
            Some(Ok(_)) => Sent::Done,
            Some(Err(error)) => {
                let status = error.status().map(|status| status.as_u16());
                log::debug!("analytics: delivery failed (status {})", status.unwrap_or(0));
                match status {
                    Some(408 | 429) | None => Sent::Retry,
                    Some(status) if status >= 500 => Sent::Retry,
                    Some(_) => Sent::Rejected,
                }
            }
            None => Sent::Retry,
        }
    }
}

async fn run(inner: Arc<Inner>) {
    let mut delay = FIRST_RETRY;
    loop {
        let next = inner.queue().front().cloned();
        let Some(item) = next else {
            inner.save();
            inner.added.notified().await;
            continue;
        };
        match inner.send(&item).await {
            Sent::Done | Sent::Rejected => {
                inner.remove(item.uuid());
                delay = FIRST_RETRY;
            }
            Sent::Retry => {
                inner.save();
                inner.failed_attempts.fetch_add(1, Ordering::AcqRel);
                let wait = tokio::time::sleep(delay);
                tokio::pin!(wait);
                loop {
                    tokio::select! {
                        _ = &mut wait => {
                            delay = (delay * 2).min(LONGEST_RETRY);
                            break;
                        }
                        _ = inner.retry_now.notified() => {
                            delay = FIRST_RETRY;
                            break;
                        }
                        // Keeps the disk copy complete if the app is killed during an outage.
                        _ = inner.added.notified() => inner.save(),
                    }
                }
            }
        }
    }
}

pub(crate) async fn deliver_analytics(
    url: &str,
    payload: &Value,
    enabled: &AtomicBool,
) -> Option<reqwest::Result<reqwest::Response>> {
    if !enabled.load(Ordering::Acquire) {
        return None;
    }
    let Ok(_consent) = crate::legal_consent::network_permit().await else {
        return None;
    };
    Some(
        DELIVERY_CLIENT
            .get_or_init(|| {
                reqwest::Client::builder()
                    .timeout(Duration::from_secs(10))
                    .build()
                    .expect("analytics client")
            })
            .post(url)
            .json(payload)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    type Requests = Arc<Mutex<Vec<(String, Value)>>>;

    /// Answers each request with the next status, then 200, and records the bodies.
    fn server(statuses: Vec<u16>) -> (String, Requests) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = format!("http://{}", listener.local_addr().unwrap());
        let requests = Requests::default();
        let seen = requests.clone();
        std::thread::spawn(move || {
            let mut statuses = statuses.into_iter();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut received = Vec::new();
                let mut chunk = [0u8; 4096];
                let (path, body) = loop {
                    let count = stream.read(&mut chunk).unwrap_or(0);
                    if count == 0 {
                        break (String::new(), Value::Null);
                    }
                    received.extend_from_slice(&chunk[..count]);
                    let text = String::from_utf8_lossy(&received).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    if let Ok(body) = serde_json::from_str(body) {
                        break (head.split_whitespace().nth(1).unwrap().to_owned(), body);
                    }
                };
                seen.lock().unwrap().push((path, body));
                let status = statuses.next().unwrap_or(200);
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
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
        transport.enqueue(DeliveryKind::Event, DeliveryKind::Event.body(name, "install", json!({})));
    }

    fn wait_for(what: &str, ready: impl Fn() -> bool) {
        let started = Instant::now();
        while !ready() {
            assert!(started.elapsed() < Duration::from_secs(20), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn names(requests: &Requests) -> Vec<String> {
        requests.lock().unwrap().iter().map(|(_, body)| body["event"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn events_arrive_in_order_with_their_own_time_and_id() {
        let (host, requests) = server(vec![]);
        let (transport, ..) = transport(&host);
        for name in ["one", "two", "three"] {
            add(&transport, name);
        }
        wait_for("delivery", || requests.lock().unwrap().len() == 3);
        assert_eq!(names(&requests), ["one", "two", "three"]);
        let requests = requests.lock().unwrap();
        let ids: HashSet<&str> = requests.iter().map(|(_, body)| body["uuid"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), 3);
        for (path, body) in requests.iter() {
            assert_eq!(path, "/capture/");
            assert_eq!(body["api_key"], "public-token");
            assert!(chrono::DateTime::parse_from_rfc3339(body["timestamp"].as_str().unwrap()).is_ok());
        }
    }

    #[test]
    fn a_failed_event_is_kept_on_disk_and_retried_before_later_events() {
        let (host, requests) = server(vec![503]);
        let (transport, path, _) = transport(&host);
        add(&transport, "first");
        wait_for("saved copy", || path.exists());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("first") && !saved.contains("public-token"));
        add(&transport, "second");
        wait_for("event added while waiting to retry", || {
            std::fs::read_to_string(&path).is_ok_and(|saved| saved.contains("second"))
        });
        transport.flush(Duration::from_secs(10));
        assert_eq!(names(&requests), ["first", "first", "second"]);
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0].1["uuid"], requests[1].1["uuid"]);
        assert!(!path.exists());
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
        let copied = Queued { kind: DeliveryKind::Event, body: DeliveryKind::Event.body("old", "install", json!({})) };
        let sent = tauri::async_runtime::block_on(transport.0.send(&copied));
        assert!(matches!(sent, Sent::Rejected));
        assert!(requests.lock().unwrap().is_empty());
    }

    #[test]
    fn a_rejected_event_does_not_block_the_queue() {
        let (host, requests) = server(vec![400]);
        let (transport, ..) = transport(&host);
        add(&transport, "bad");
        add(&transport, "good");
        wait_for("delivery", || names(&requests) == ["bad", "good"]);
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
