use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING};

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

pub fn get() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(120))
            // Some services hang up after 60 seconds. Going first avoids a request that crosses it.
            .pool_idle_timeout(IDLE_LIMIT)
            .build()
            .expect("shared reqwest client")
    })
}

const IDLE_LIMIT: Duration = Duration::from_secs(50);

/// About how long the network takes to answer, in milliseconds. 0 until measured.
static ROUND_TRIP_MS: AtomicU64 = AtomicU64::new(0);

/// Opens the connection that a request to `origin` is about to need, and keeps it open while
/// `needed` says so. On a weak signal the greeting alone takes seconds, which now pass while
/// the user is still talking. The request is empty and carries no key.
pub(crate) async fn keep_open(origin: &'static str, needed: impl Fn() -> bool) {
    const AGAIN: Duration = Duration::from_secs(40);
    const AFTER_FAILURE: Duration = Duration::from_secs(2);
    let mut measured = false;
    while needed() {
        let Ok(permit) = crate::legal_consent::network_permit().await else { return };
        let started = Instant::now();
        // Name, connection, encryption and answer. An open connection only needs the last.
        let round_trip = || started.elapsed().as_millis() as u64 / 4;
        let request = get().head(origin).timeout(Duration::from_secs(30)).send();
        tokio::pin!(request);
        let answered = loop {
            match tokio::time::timeout(Duration::from_millis(500), &mut request).await {
                Ok(answer) => break answer.is_ok(),
                // Still no answer, so the link is at least this slow.
                Err(_) if !measured => { ROUND_TRIP_MS.fetch_max(round_trip(), Ordering::Relaxed); }
                Err(_) => {}
            }
        };
        drop(permit);
        if answered && !measured {
            measured = true;
            ROUND_TRIP_MS.store(round_trip(), Ordering::Relaxed);
        }
        let again = Instant::now() + if answered { AGAIN } else { AFTER_FAILURE };
        while needed() && Instant::now() < again { tokio::time::sleep(Duration::from_millis(500)).await; }
    }
}

/// Seconds to add to a limit that was chosen for a good connection.
pub(crate) fn extra_seconds_for_slow_link() -> u64 { extra_seconds(ROUND_TRIP_MS.load(Ordering::Relaxed)) }

fn extra_seconds(round_trip_ms: u64) -> u64 {
    if round_trip_ms < 200 { 0 } else { (round_trip_ms * 4).div_ceil(1000).min(5) }
}

static HARDENED: OnceLock<reqwest::Client> = OnceLock::new();

pub fn hardened() -> &'static reqwest::Client {
    HARDENED.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("hardened reqwest client")
    })
}

static DOWNLOAD: OnceLock<reqwest::Client> = OnceLock::new();

pub fn download() -> &'static reqwest::Client {
    DOWNLOAD.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .user_agent("Verenu/0.15.0")
            .build()
            .expect("local model download client")
    })
}

const MAX_DECODED_JSON_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug)]
pub enum GzipJsonError {
    Request(reqwest::Error),
    Decode(std::io::Error),
}

impl std::fmt::Display for GzipJsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Request(error) => write!(f, "{error}"),
            Self::Decode(error) => write!(f, "could not decode the response: {error}"),
        }
    }
}

impl std::error::Error for GzipJsonError {}

/// Starts a request that accepts gzip. Read its response with [`gzip_json`].
///
/// This is opt-in per request. Reqwest's `gzip` feature would turn compression
/// on for every client and drop the Content-Length that downloads rely on.
pub fn get_gzip(url: &str) -> reqwest::RequestBuilder {
    get().get(url).header(ACCEPT_ENCODING, "gzip")
}

/// Parses a JSON response to [`get_gzip`], whether or not the server compressed it.
pub async fn gzip_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, GzipJsonError> {
    let compressed = response
        .headers()
        .get(CONTENT_ENCODING)
        .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"gzip"));
    if !compressed {
        return response.json().await.map_err(GzipJsonError::Request);
    }
    let body = response.bytes().await.map_err(GzipJsonError::Request)?;
    let json = decode_gzip(&body, MAX_DECODED_JSON_BYTES).map_err(GzipJsonError::Decode)?;
    serde_json::from_slice(&json).map_err(|error| GzipJsonError::Decode(error.into()))
}

fn decode_gzip(body: &[u8], limit: u64) -> std::io::Result<Vec<u8>> {
    let mut decoded = Vec::new();
    flate2::read::MultiGzDecoder::new(body)
        .take(limit + 1)
        .read_to_end(&mut decoded)?;
    if decoded.len() as u64 > limit {
        return Err(std::io::Error::other("decompressed response is too large"));
    }
    Ok(decoded)
}

#[cfg(test)]
pub(crate) mod test_server {
    use std::io::Write;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub fn gzip(body: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
        encoder.write_all(body).unwrap();
        encoder.finish().unwrap()
    }

    /// Serves one response and returns its URL and the lowercased request head.
    pub async fn serve_once(
        encoding: Option<&str>,
        body: Vec<u8>,
    ) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let encoding = encoding
            .map(|value| format!("Content-Encoding: {value}\r\n"))
            .unwrap_or_default();
        let request = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{encoding}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.write_all(&body).await.unwrap();
            String::from_utf8(head).unwrap().to_ascii_lowercase()
        });
        (url, request)
    }
}

#[cfg(test)]
mod tests {
    use super::test_server::{gzip, serve_once};
    use super::*;

    #[tokio::test]
    async fn other_clients_do_not_negotiate_gzip_and_keep_content_length() {
        // `Client::new()` stands in for the clients built elsewhere in the app.
        // It fails here if a dependency change enables reqwest's gzip feature.
        for client in [get(), hardened(), download(), &reqwest::Client::new()] {
            let body = gzip(b"model bytes");
            let (url, request) = serve_once(Some("gzip"), body.clone()).await;
            let response = client.get(url).send().await.unwrap();

            assert_eq!(response.content_length(), Some(body.len() as u64));
            assert_eq!(response.bytes().await.unwrap(), body);
            assert!(!request.await.unwrap().contains("accept-encoding"));
        }
    }

    #[tokio::test]
    async fn gzip_json_reads_a_response_the_server_did_not_compress() {
        let (url, request) = serve_once(None, b"[1,2]".to_vec()).await;
        let response = get_gzip(&url).send().await.unwrap();

        assert_eq!(gzip_json::<Vec<u8>>(response).await.unwrap(), [1, 2]);
        assert!(request.await.unwrap().contains("accept-encoding: gzip\r\n"));
    }

    #[tokio::test]
    async fn gzip_json_rejects_a_truncated_body() {
        let mut body = gzip(b"[1,2]");
        body.truncate(body.len() - 4);
        let (url, _request) = serve_once(Some("gzip"), body).await;
        let response = get_gzip(&url).send().await.unwrap();

        let error = gzip_json::<Vec<u8>>(response).await.unwrap_err();
        assert!(matches!(error, GzipJsonError::Decode(_)));
    }

    #[tokio::test]
    async fn a_connection_opened_early_carries_the_request() {
        use std::sync::atomic::AtomicUsize;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        static CONNECTIONS: AtomicUsize = AtomicUsize::new(0);
        static HEADS: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        crate::legal_consent::enable_test_consent();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin: &'static str = Box::leak(format!("http://{}/", listener.local_addr().unwrap()).into_boxed_str());
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                CONNECTIONS.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    while let Ok(byte) = stream.read_u8().await {
                        head.push(byte);
                        if head.ends_with(b"\r\n\r\n") {
                            HEADS.lock().unwrap().push_str(&String::from_utf8(std::mem::take(&mut head)).unwrap());
                            stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await.unwrap();
                        }
                    }
                });
            }
        });
        let started = Instant::now();
        keep_open(origin, || started.elapsed() < Duration::from_millis(300)).await;
        assert_eq!(get().get(origin).bearer_auth("key").send().await.unwrap().status(), 404);
        assert_eq!(CONNECTIONS.load(Ordering::SeqCst), 1);
        let heads = HEADS.lock().unwrap().to_ascii_lowercase();
        let (early, request) = heads.split_once("\r\n\r\n").unwrap();
        assert!(early.starts_with("head / ") && !early.contains("authorization"), "{early}");
        assert!(request.contains("authorization: bearer key"));
    }

    #[test]
    fn only_a_slow_link_gets_more_time() {
        assert_eq!([0, 40, 199, 300, 800, 5000].map(extra_seconds), [0, 0, 0, 2, 4, 5]);
    }

    #[test]
    fn decode_gzip_stops_at_the_size_limit() {
        let body = gzip(&[b' '; 100]);
        assert_eq!(decode_gzip(&body, 100).unwrap().len(), 100);
        assert!(decode_gzip(&body, 99).is_err());
    }
}
