//! Reports speech and cleanup model downloads, without naming the model.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadKind {
    SpeechModel,
    CleanupModel,
    CleanupEngine,
}

impl DownloadKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::SpeechModel => "speech_model",
            Self::CleanupModel => "cleanup_model",
            Self::CleanupEngine => "cleanup_engine",
        }
    }
}

/// One download from its start to its single final event.
pub(crate) struct ModelDownload {
    kind: DownloadKind,
    in_setup: bool,
    /// The analytics session that recorded the start, if any did.
    session: Option<String>,
}

impl ModelDownload {
    pub(crate) fn start(app: &tauri::AppHandle, kind: DownloadKind) -> Self {
        let in_setup = during_setup(app);
        let mut download = Self { kind, in_setup, session: None };
        with(app, |analytics| download.begin(analytics));
        download
    }

    pub(crate) fn end<T>(self, app: &tauri::AppHandle, result: &anyhow::Result<T>, cancelled: bool) {
        // Turning downloads off stops one that is running, and looks like a
        // plain cancellation in the error.
        let downloads_off = crate::legal_consent::require_local_download().is_err();
        with(app, |analytics| self.report(analytics, result.as_ref().err(), cancelled, downloads_off));
    }

    fn begin(&mut self, analytics: &Analytics) {
        self.session = active_session(analytics);
        analytics.capture("model_download_started", self.properties());
    }

    fn properties(&self) -> Value {
        json!({ "download_kind": self.kind.as_str(), "during_setup": self.in_setup })
    }

    fn report(&self, analytics: &Analytics, error: Option<&anyhow::Error>, cancelled: bool, downloads_off: bool) {
        // An end is only sent with its start, so not after analytics was switched on or off in between.
        if self.session.is_none() || self.session != active_session(analytics) {
            return;
        }
        let mut properties = self.properties();
        let event = match error {
            None => "model_download_finished",
            Some(_) if cancelled => "model_download_cancelled",
            Some(error) => {
                properties["download_failure"] = json!(if downloads_off { "downloads_off" } else { failure(error) });
                "model_download_failed"
            }
        };
        analytics.capture(event, properties);
    }
}

/// Changes whenever analytics is switched on or off.
fn active_session(analytics: &Analytics) -> Option<String> {
    analytics.enabled().then(|| analytics.session_id.lock().ok().map(|id| id.clone())).flatten()
}

/// Classifies a download error without keeping any of its text.
fn failure(error: &anyhow::Error) -> &'static str {
    use std::io::ErrorKind;
    for cause in error.chain() {
        if let Some(request) = cause.downcast_ref::<reqwest::Error>() {
            return if request.is_timeout() {
                "timeout"
            } else if request.is_status() {
                "source_unavailable"
            } else {
                "network"
            };
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return match io.kind() {
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "disk_full",
                ErrorKind::InvalidData | ErrorKind::UnexpectedEof => "integrity_failed",
                _ => "storage_failed",
            };
        }
    }
    let message = error.to_string().to_ascii_lowercase();
    if message.contains("not enough disk space") {
        "disk_full"
    } else if ["checksum", "integrity", "exceeds expected size", "was not present afterward"]
        .iter()
        .any(|text| message.contains(text))
    {
        "integrity_failed"
    } else {
        "internal"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::tests::{events_named, test_dir};

    #[test]
    fn download_errors_become_fixed_reasons() {
        let io = |kind| anyhow::Error::new(std::io::Error::new(kind, "/home/someone/models"));
        let cases = [
            (io(std::io::ErrorKind::StorageFull), "disk_full"),
            (io(std::io::ErrorKind::PermissionDenied), "storage_failed"),
            (io(std::io::ErrorKind::UnexpectedEof).context("unpack"), "integrity_failed"),
            (anyhow::anyhow!("Not enough disk space to download model. Required: 9 MB, Available: 1 MB"), "disk_full"),
            (anyhow::anyhow!("checksum mismatch for m: expected a, got b"), "integrity_failed"),
            (anyhow::anyhow!("downloaded file failed checksum verification: m"), "integrity_failed"),
            (anyhow::anyhow!("model artifact integrity check failed"), "integrity_failed"),
            (anyhow::anyhow!("model artifact exceeds expected size"), "integrity_failed"),
            (anyhow::anyhow!("something about /home/someone"), "internal"),
        ];
        for (error, expected) in cases {
            assert_eq!(failure(&error), expected, "{error:#}");
        }
    }

    /// Real reqwest errors, from a local server that answers 404, stalls, or is gone.
    #[tokio::test]
    async fn request_errors_become_fixed_reasons() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0; 1024]);
            socket.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").unwrap();
            let (stalled, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(600));
            drop(stalled);
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let missing = client.get(&url).send().await.unwrap().error_for_status().unwrap_err();
        assert_eq!(failure(&missing.into()), "source_unavailable");
        let slow = client.get(&url).timeout(Duration::from_millis(200)).send().await.unwrap_err();
        assert_eq!(failure(&slow.into()), "timeout");
        server.join().unwrap();
        let gone = client.get(&url).send().await.unwrap_err();
        assert_eq!(failure(&gone.into()), "network");
    }

    #[test]
    fn a_download_ends_with_exactly_one_matching_event() {
        let error = anyhow::anyhow!("model download cancelled");
        for (error, cancelled, off, event, reason) in [
            (None, false, false, "model_download_finished", None),
            (Some(&error), true, false, "model_download_cancelled", None),
            (Some(&error), false, true, "model_download_failed", Some("downloads_off")),
            (Some(&error), false, false, "model_download_failed", Some("internal")),
        ] {
            let analytics = Analytics::new(true, test_dir("download"));
            let mut download = ModelDownload { kind: DownloadKind::SpeechModel, in_setup: true, session: None };
            download.begin(&analytics);
            download.report(&analytics, error, cancelled, off);
            let mut expected = json!({
                "download_kind": "speech_model",
                "during_setup": true,
            });
            if let Some(reason) = reason {
                expected["download_failure"] = json!(reason);
            }
            assert_eq!(analytics.captured_events().len(), 2);
            assert_eq!(events_named(&analytics, event), [expected]);
        }
    }

    #[test]
    fn a_download_that_spans_an_analytics_change_has_no_end() {
        let analytics = Analytics::new(true, test_dir("download-span"));
        analytics.set_state(AnalyticsState::Paused);
        let mut download = ModelDownload { kind: DownloadKind::SpeechModel, in_setup: true, session: None };
        download.begin(&analytics);
        analytics.set_state(AnalyticsState::Enabled);
        download.report(&analytics, None, false, false);
        assert!(events_named(&analytics, "model_download_finished").is_empty());

        download.begin(&analytics);
        analytics.set_state(AnalyticsState::OptedOut);
        analytics.set_state(AnalyticsState::Enabled);
        download.report(&analytics, None, false, false);
        assert!(events_named(&analytics, "model_download_finished").is_empty());
    }
}
