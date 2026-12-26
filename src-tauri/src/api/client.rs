use std::io::Read;
use std::sync::OnceLock;

use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING};

static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();

pub fn get() -> &'static reqwest::Client {
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("shared reqwest client")
    })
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

    #[test]
    fn decode_gzip_stops_at_the_size_limit() {
        let body = gzip(&[b' '; 100]);
        assert_eq!(decode_gzip(&body, 100).unwrap().len(), 100);
        assert!(decode_gzip(&body, 99).is_err());
    }
}
