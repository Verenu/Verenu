use std::io::Read;
use std::sync::OnceLock;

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

/// For files and lists of any size. There is no limit for the whole request, only for silence.
pub fn download() -> &'static reqwest::Client {
    DOWNLOAD.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(30))
            .user_agent("Verenu/0.15.0")
            .build()
            .expect("download client")
    })
}

pub(super) const MAX_DECODED_JSON_BYTES: u64 = 32 * 1024 * 1024;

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

pub(super) fn decode_gzip(body: &[u8], limit: u64) -> std::io::Result<Vec<u8>> {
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

    #[test]
    fn decode_gzip_stops_at_the_size_limit() {
        let body = gzip(&[b' '; 100]);
        assert_eq!(decode_gzip(&body, 100).unwrap().len(), 100);
        assert!(decode_gzip(&body, 99).is_err());
    }
}
