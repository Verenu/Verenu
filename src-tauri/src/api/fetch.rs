//! Downloads that suit a weak signal: big files go on where they stopped, and public lists
//! are only sent again when they changed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_RANGE, ETAG, IF_NONE_MATCH, RANGE};
use reqwest::{Response, StatusCode};

use super::client::{self, GzipJsonError};

/// Seconds between tries after a connection broke. Any new byte starts the row again.
const WAITS: [u64; 10] = [1, 2, 4, 8, 15, 15, 15, 15, 15, 15];

async fn wait(seconds: u64) {
    let unit = if cfg!(test) { Duration::from_millis(1) } else { Duration::from_secs(1) };
    tokio::time::sleep(unit * seconds as u32).await;
}

/// A file from the internet, read piece by piece. When the connection breaks it asks for the
/// rest. The caller has to check the finished file against a known checksum.
pub(crate) struct Download {
    url: String,
    at: u64,
    total: Option<u64>,
    response: Option<Response>,
    tries: usize,
}

impl Download {
    /// Asks for the file from byte `at` on. [`Download::at`] is 0 if the server only sends
    /// whole files.
    pub async fn start(url: &str, at: u64) -> reqwest::Result<Self> {
        let mut tries = 0;
        let response = loop {
            match request(url, at).await {
                Err(_) if tries < 2 => { wait(WAITS[tries]).await; tries += 1; }
                result => break result?,
            }
        };
        let mut download = Self { url: url.into(), at, total: None, response: None, tries: 0 };
        if response.status() == StatusCode::RANGE_NOT_SATISFIABLE && at > 0 {
            download.total = Some(at);
            return Ok(download);
        }
        let response = response.error_for_status()?;
        if response.status() != StatusCode::PARTIAL_CONTENT { download.at = 0; }
        download.total = response.content_length().map(|rest| rest + download.at);
        download.response = Some(response);
        Ok(download)
    }

    /// How much of the file is already here.
    pub fn at(&self) -> u64 { self.at }

    pub fn total(&self) -> Option<u64> { self.total }

    /// The next piece, or `None` at the end of the file.
    pub async fn chunk(&mut self) -> reqwest::Result<Option<Bytes>> {
        loop {
            let Some(response) = &mut self.response else { return Ok(None) };
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    self.at += chunk.len() as u64;
                    self.tries = 0;
                    return Ok(Some(chunk));
                }
                Ok(None) => { self.response = None; }
                Err(problem) => self.response = Some(self.go_on(problem).await?),
            }
        }
    }

    async fn go_on(&mut self, problem: reqwest::Error) -> reqwest::Result<Response> {
        while let Some(seconds) = WAITS.get(self.tries) {
            wait(*seconds).await;
            self.tries += 1;
            let Ok(response) = request(&self.url, self.at).await else { continue };
            match response.status() {
                StatusCode::PARTIAL_CONTENT if self.is_the_rest(&response) => {
                    log::info!("download: went on after {} bytes", self.at);
                    return Ok(response);
                }
                StatusCode::OK if self.at == 0 => return Ok(response),
                StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS => {}
                status if status.is_server_error() => {}
                _ => break,
            }
        }
        Err(problem)
    }

    fn is_the_rest(&self, response: &Response) -> bool {
        let Some((start, total)) = content_range(response) else { return false };
        start == self.at && self.total.is_none_or(|expected| expected == total)
    }
}

async fn request(url: &str, at: u64) -> reqwest::Result<Response> {
    let mut request = client::download().get(url);
    if at > 0 { request = request.header(RANGE, format!("bytes={at}-")); }
    request.send().await
}

/// Where a part starts and how big the whole file is.
fn content_range(response: &Response) -> Option<(u64, u64)> {
    let range = response.headers().get(CONTENT_RANGE)?.to_str().ok()?.strip_prefix("bytes ")?;
    let (part, total) = range.split_once('/')?;
    Some((part.split_once('-')?.0.parse().ok()?, total.parse().ok()?))
}

/// The size of a file, for the price of its first byte.
pub(crate) async fn size(url: &str) -> reqwest::Result<Option<u64>> {
    let response = client::download().get(url).header(RANGE, "bytes=0-0").send().await?.error_for_status()?;
    Ok(content_range(&response).map(|(_, total)| total).or_else(|| response.content_length()))
}

/// An answer as the server sent it, with the mark that tells whether it is still the same.
#[derive(Clone)]
pub(crate) struct Copy { etag: Option<String>, gzip: bool, body: Bytes }

impl Copy {
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, GzipJsonError> {
        let plain;
        let json: &[u8] = if self.gzip {
            plain = client::decode_gzip(&self.body, client::MAX_DECODED_JSON_BYTES).map_err(GzipJsonError::Decode)?;
            &plain
        } else {
            &self.body
        };
        serde_json::from_slice(json).map_err(|error| GzipJsonError::Decode(error.into()))
    }

    /// The body of an answer that was not packed.
    pub fn text(&self) -> Option<&str> { if self.gzip { None } else { std::str::from_utf8(&self.body).ok() } }
}

/// A page of GitHub, or `None` if there is no such page. With `folder` a copy stays on disk, and
/// GitHub only sends the page again when it changed.
pub(crate) async fn github_page(url: &str, folder: Option<&Path>) -> anyhow::Result<Option<Copy>> {
    let path = folder.map(|folder| folder.join(file_name(url)));
    let known = path.as_deref().and_then(saved).map(|(copy, _)| copy).filter(|copy| copy.text().is_some());
    let mut request = client::download().get(url);
    if let Some(etag) = known.as_ref().and_then(|copy| copy.etag.as_ref()) { request = request.header(IF_NONE_MATCH, etag); }
    let mut response = request.timeout(Duration::from_secs(120)).send().await?;
    if let Some(limited) = super::github_access::refused(&response) { return Err(limited.into()); }
    match response.status() {
        StatusCode::NOT_FOUND => return Ok(None),
        StatusCode::NOT_MODIFIED if known.is_some() => return Ok(known),
        _ => {}
    }
    response = response.error_for_status()?;
    let etag = response.headers().get(ETAG).and_then(|value| value.to_str().ok()).map(str::to_owned);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(body.len() + chunk.len() <= MOST_OF_A_PAGE, "GitHub sent a page that is too large.");
        body.extend_from_slice(&chunk);
    }
    let copy = Copy { etag, gzip: false, body: body.into() };
    if let Some(Err(error)) = path.map(|path| save(&path, &copy)) { log::warn!("lists: could not keep a page: {error}"); }
    Ok(Some(copy))
}
const MOST_OF_A_PAGE: usize = 4 * 1024 * 1024;

/// Asks for a list. A server that still has the known copy answers with a few bytes.
pub(crate) async fn newest(url: &str, known: Option<Copy>) -> Result<Copy, GzipJsonError> {
    let mut request = client::download().get(url).header(ACCEPT_ENCODING, "gzip");
    if let Some(etag) = known.as_ref().and_then(|copy| copy.etag.as_ref()) { request = request.header(IF_NONE_MATCH, etag); }
    let mut response = request.send().await.map_err(GzipJsonError::Request)?;
    if response.status() == StatusCode::NOT_MODIFIED {
        if let Some(copy) = known { return Ok(copy); }
    }
    response = response.error_for_status().map_err(GzipJsonError::Request)?;
    let header = |name| response.headers().get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
    let (etag, gzip) = (header(ETAG), header(CONTENT_ENCODING).is_some_and(|encoding| encoding.eq_ignore_ascii_case("gzip")));
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(GzipJsonError::Request)? {
        if body.len() + chunk.len() > client::MAX_DECODED_JSON_BYTES as usize {
            return Err(GzipJsonError::Decode(std::io::Error::other("the response is too large")));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Copy { etag, gzip, body: body.into() })
}

/// A public list that changes slowly, kept in the app's data folder.
///
/// A copy younger than `fresh_for` is used as it is. Otherwise the server is asked, for at most
/// `patience`. After that an older copy has to do, and the answer is ready the next time.
pub(crate) async fn list(url: &'static str, fresh_for: Duration, patience: Duration) -> Result<serde_json::Value, String> {
    crate::legal_consent::require_network().map_err(|error| error.to_string())?;
    list_in(crate::app_data_dir().join("lists"), url, fresh_for, patience).await
}

async fn list_in(folder: PathBuf, url: &str, fresh_for: Duration, patience: Duration) -> Result<serde_json::Value, String> {
    /// One download of a list at a time, and none right after a failed one.
    static LISTS: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<Option<Instant>>>>> = Mutex::new(BTreeMap::new());
    let path = folder.join(file_name(url));
    if let Some(value) = saved(&path).filter(|(_, age)| *age < fresh_for).and_then(|(copy, _)| copy.json().ok()) { return Ok(value); }

    let turn = LISTS.lock().unwrap_or_else(PoisonError::into_inner).entry(url.to_owned()).or_default().clone();
    let (asked, target) = (url.to_owned(), path.clone());
    let refresh = tokio::spawn(async move {
        let mut failed = turn.lock().await;
        let known = saved(&target);
        if known.as_ref().is_some_and(|(_, age)| *age < fresh_for) || failed.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) { return; }
        // Held until the list is saved, so that deleting all data waits for it or comes first.
        let Ok(_consent) = crate::legal_consent::network_permit().await else { return };
        let known = known.map(|(copy, _)| copy).filter(|copy| copy.json::<serde::de::IgnoredAny>().is_ok());
        *failed = match newest(&asked, known).await {
            Ok(copy) if copy.json::<serde::de::IgnoredAny>().is_ok() => {
                if let Err(error) = save(&target, &copy) { log::warn!("lists: could not keep a list: {error}"); }
                None
            }
            Ok(_) => Some(Instant::now()),
            Err(error) => { log::warn!("lists: {error}"); Some(Instant::now()) }
        };
    });
    let _ = tokio::time::timeout(patience, refresh).await;
    saved(&path).and_then(|(copy, _)| copy.json().ok()).ok_or_else(|| "The list could not be loaded.".into())
}

fn file_name(url: &str) -> String {
    let name: String = url.trim_start_matches("https://").chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("{name}.list")
}

/// The file is one line with the mark and the encoding, then the body as it was sent.
fn save(path: &Path, copy: &Copy) -> std::io::Result<()> {
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let mut file = serde_json::to_vec(&(&copy.etag, copy.gzip))?;
    file.push(b'\n');
    file.extend_from_slice(&copy.body);
    let draft = path.with_extension("new");
    std::fs::write(&draft, file)?;
    std::fs::rename(draft, path)
}

fn saved(path: &Path) -> Option<(Copy, Duration)> {
    let file = std::fs::read(path).ok()?;
    let line = file.iter().position(|byte| *byte == b'\n')?;
    let (etag, gzip) = serde_json::from_slice(&file[..line]).ok()?;
    // A clock that was set back must not keep a copy fresh for ever.
    let age = SystemTime::now().duration_since(std::fs::metadata(path).ok()?.modified().ok()?).unwrap_or(Duration::MAX);
    Some((Copy { etag, gzip, body: Bytes::from(file).slice(line + 1..) }, age))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::api::client::test_server::gzip;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Answers each request with what `answer` makes of its lowercased head, then hangs up.
    /// Returns the address and the heads.
    pub(crate) async fn server(answer: impl Fn(&str) -> Vec<u8> + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let heads = Arc::new(Mutex::new(Vec::new()));
        let seen = heads.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = stream.read_u8().await else { break };
                    head.push(byte);
                }
                let head = String::from_utf8(head).unwrap().to_ascii_lowercase();
                let _ = stream.write_all(&answer(&head)).await;
                seen.lock().unwrap().push(head);
            }
        });
        (url, heads)
    }

    pub(crate) fn answer(status: &str, headers: &str, length: usize, body: &[u8]) -> Vec<u8> {
        let mut bytes = format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {length}\r\nConnection: close\r\n\r\n").into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }

    fn asked_from(head: &str) -> usize {
        head.split_once("range: bytes=").map_or(0, |(_, rest)| rest.split_once('-').unwrap().0.parse().unwrap())
    }

    async fn read(url: &str, at: u64) -> (reqwest::Result<Vec<u8>>, Option<u64>) {
        let mut download = Download::start(url, at).await.unwrap();
        let (mut file, total) = (Vec::new(), download.total());
        loop {
            match download.chunk().await {
                Ok(Some(chunk)) => file.extend_from_slice(&chunk),
                Ok(None) => return (Ok(file), total),
                Err(error) => return (Err(error), total),
            }
        }
    }

    #[tokio::test]
    async fn a_broken_download_goes_on_where_it_stopped() {
        let file: Vec<u8> = (0..300_000u32).map(|index| (index.wrapping_mul(index) >> 7) as u8).collect();
        let whole = file.clone();
        // Every connection breaks after 70 KB, and every third one before it says anything.
        let count = std::sync::atomic::AtomicUsize::new(0);
        let (url, heads) = server(move |head| {
            if count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % 3 == 1 { return Vec::new(); }
            let from = asked_from(head);
            let (rest, piece) = (whole.len() - from, &whole[from..whole.len().min(from + 70_000)]);
            if from == 0 { return answer("200 OK", "", rest, piece); }
            answer("206 Partial Content", &format!("Content-Range: bytes {from}-{}/{}\r\n", whole.len() - 1, whole.len()), rest, piece)
        }).await;
        let (read, total) = read(&url, 0).await;
        assert!(read.unwrap() == file);
        assert_eq!(total, Some(300_000));
        // Nothing arrives twice: each request starts where the last one ended.
        let starts: Vec<usize> = heads.lock().unwrap().iter().map(|head| asked_from(head)).collect();
        assert!(starts.is_sorted() && starts.contains(&70_000), "{starts:?}");
    }

    #[tokio::test]
    async fn a_download_never_mixes_two_files_and_ends_when_nothing_comes() {
        for second in [
            answer("200 OK", "", 100, &[2; 100]),
            answer("206 Partial Content", "Content-Range: bytes 40-119/120\r\n", 80, &[2; 80]),
            answer("206 Partial Content", "Content-Range: bytes 0-99/100\r\n", 100, &[2; 100]),
            answer("404 Not Found", "", 0, b""),
            Vec::new(),
        ] {
            let (url, heads) = server(move |head| if asked_from(head) == 0 { answer("200 OK", "", 100, &[1; 40]) } else { second.clone() }).await;
            assert!(read(&url, 0).await.0.is_err());
            assert!(heads.lock().unwrap().len() <= 1 + WAITS.len() * 2);
        }
    }

    #[tokio::test]
    async fn a_saved_part_is_used_if_the_server_can_send_the_rest() {
        let (url, _) = server(|head| match asked_from(head) {
            0 => answer("200 OK", "", 10, &[1; 10]),
            10 => answer("416 Range Not Satisfiable", "", 0, b""),
            from => answer("206 Partial Content", &format!("Content-Range: bytes {from}-9/10\r\n"), 10 - from, &vec![1; 10 - from]),
        }).await;
        for (at, rest) in [(0, 10), (4, 6), (10, 0)] {
            let (file, total) = read(&url, at).await;
            assert_eq!((file.unwrap().len(), total), (rest, Some(10)), "from {at}");
        }
        let (url, _) = server(|_| answer("200 OK", "", 10, &[1; 10])).await;
        assert_eq!(Download::start(&url, 4).await.unwrap().at(), 0, "a server without ranges starts over");
        assert_eq!(size(&url).await.unwrap(), Some(10));
        let (url, _) = server(|head| { assert!(head.contains("bytes=0-0")); answer("206 Partial Content", "Content-Range: bytes 0-0/123456\r\n", 1, b"x") }).await;
        assert_eq!(size(&url).await.unwrap(), Some(123_456));
    }

    #[tokio::test]
    async fn a_list_is_only_sent_again_when_it_changed() {
        crate::legal_consent::enable_test_consent();
        let folder = std::env::temp_dir().join(format!("verenu-lists-{}", uuid::Uuid::new_v4()));
        let current = Arc::new(Mutex::new(("one", gzip(b"{\"models\":[1]}"))));
        let served = current.clone();
        let (url, heads) = server(move |head| {
            let (etag, body) = served.lock().unwrap().clone();
            if head.contains(&format!("if-none-match: \"{etag}\"")) { return answer("304 Not Modified", "", 0, b""); }
            answer("200 OK", &format!("ETag: \"{etag}\"\r\nContent-Encoding: gzip\r\n"), body.len(), &body)
        }).await;
        let ask = |fresh: u64| list_in(folder.clone(), &url, Duration::from_secs(fresh), Duration::from_secs(5));
        let asked = || heads.lock().unwrap().len();

        assert_eq!(ask(60).await.unwrap()["models"][0], 1);
        assert!(heads.lock().unwrap()[0].contains("accept-encoding: gzip"));
        ask(60).await.unwrap();
        assert_eq!(asked(), 1, "a fresh copy needs no request");
        ask(0).await.unwrap();
        assert_eq!(asked(), 2);
        assert!(heads.lock().unwrap()[1].contains("if-none-match: \"one\""));

        *current.lock().unwrap() = ("two", gzip(b"{\"models\":[2]}"));
        assert_eq!(ask(0).await.unwrap()["models"][0], 2);
        // A page that is no list, such as a hotel login, does not replace the copy.
        *current.lock().unwrap() = ("three", gzip(b"<html>"));
        assert_eq!(ask(0).await.unwrap()["models"][0], 2);
        let before = asked();
        assert_eq!(ask(0).await.unwrap()["models"][0], 2);
        assert_eq!(asked(), before, "no new try right after a failed one");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The permission is process-wide, so this runs in its own process, which has none.
    #[tokio::test]
    async fn a_list_is_neither_asked_for_nor_saved_while_all_data_is_being_deleted() {
        const CHILD: &str = "VERENU_REFUSED_LIST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "api::fetch::tests::a_list_is_neither_asked_for_nor_saved_while_all_data_is_being_deleted"])
                .env(CHILD, "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }
        let folder = std::env::temp_dir().join(format!("verenu-lists-{}", uuid::Uuid::new_v4()));
        let (url, heads) = server(|_| answer("200 OK", "", 3, b"[1]")).await;
        assert!(list_in(folder.clone(), &url, Duration::ZERO, Duration::from_secs(5)).await.is_err());
        assert!(heads.lock().unwrap().is_empty() && !folder.exists());
    }

    #[tokio::test]
    async fn a_slow_list_does_not_hold_up_the_page() {
        crate::legal_consent::enable_test_consent();
        let folder = std::env::temp_dir().join(format!("verenu-lists-{}", uuid::Uuid::new_v4()));
        let (url, _) = server(|_| { std::thread::sleep(Duration::from_millis(300)); answer("200 OK", "", 3, b"[1]") }).await;
        let ask = || list_in(folder.clone(), &url, Duration::from_secs(60), Duration::from_millis(50));
        assert!(ask().await.is_err());
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if ask().await.is_ok_and(|list| list[0] == 1) { std::fs::remove_dir_all(&folder).unwrap(); return; }
        }
        panic!("the list never arrived");
    }
}
