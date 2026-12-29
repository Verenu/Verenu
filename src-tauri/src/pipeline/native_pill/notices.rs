//! Port of `src/lib/pill/notices.ts` and of what it uses from `src/lib/errors.ts`:
//! the few words for everything that can go wrong or needs a choice, and the
//! longer explanation the pill shows when someone points at it. Pure.
use super::card::why_no_text;
use super::controller::{State, View};
use super::glyphs::Glyph;
use super::layout::Tone;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "lowercase"))]
pub(super) enum Action {
    Retry, Resume, Copy,
}

#[derive(Clone, Debug)]
#[cfg_attr(test, derive(serde::Serialize))]
pub(super) struct Notice {
    /// Fits on one line on every edge.
    pub(super) text: String,
    /// Empty if there is nothing to add.
    pub(super) detail: String,
    pub(super) sign: Glyph,
    pub(super) tone: Tone,
    pub(super) action: Option<Action>,
}

fn notice(text: &str, detail: &str, sign: Glyph, tone: Tone, action: Option<Action>) -> Notice {
    Notice { text: text.into(), detail: detail.into(), sign, tone, action }
}

/// What the pipeline says in its own words. Without a detail, its sentence is the detail.
struct Known {
    any: &'static [&'static str],
    text: &'static str,
    detail: Option<&'static str>,
    sign: Option<Glyph>,
    tone: Option<Tone>,
}

const fn known(any: &'static [&'static str], text: &'static str, detail: Option<&'static str>, sign: Option<Glyph>, tone: Option<Tone>) -> Known {
    Known { any, text, detail, sign, tone }
}

const NO_AUDIO: &str = "did not send any audio";
const KNOWN: [Known; 28] = {
    const MIC: Option<Glyph> = Some(Glyph::Micoff);
    const FLAT: Option<Glyph> = Some(Glyph::Flat);
    const WARNING: Option<Tone> = Some(Tone::Warning);
    const INK: Option<Tone> = Some(Tone::Ink);
    [
        known(&[NO_AUDIO], "No mic input", Some("Your microphone did not send any sound. Check it, then start a new dictation."), MIC, None),
        known(&["microphone input stopped"], "Mic stopped working", None, MIC, None),
        known(&["no internet connection"], "No connection", Some("Check your network, then try again."), None, WARNING),
        known(&["audio fell behind"], "Recording was cut off", None, None, None),
        known(&["no speech was found"], "Didn’t hear anything", Some("There was no speech in this recording. Check your microphone, then start a new dictation."), None, WARNING),
        known(&["no text was left"], "No text left", Some("Cleanup removed everything in this recording. Retry it, or choose a lighter cleanup."), None, WARNING),
        known(&["too old to retry"], "Recording is gone", None, None, None),
        known(&["already running"], "Already dictating", None, None, None),
        known(&["could not read its settings"], "Couldn’t read settings", None, None, None),
        // The provider's answer, already put into a sentence by the backend.
        known(&["took too long to respond"], "Took too long", None, None, WARNING),
        known(&["could not connect to the provider"], "No connection", None, None, WARNING),
        known(&["temporarily unavailable"], "Service isn’t answering", None, None, WARNING),
        known(&["verenu could not read", "did not return a usable"], "No usable answer", None, None, WARNING),
        known(&["rejected access"], "API key not accepted", None, None, None),
        known(&["model or download was not found"], "Model not available", None, None, WARNING),
        known(&["recording this large"], "Recording is too long", None, None, None),
        known(&["rejected the request"], "Request was refused", None, None, WARNING),
        known(&["failed to save transcription"], "Couldn’t save the text", Some("The text could not be added to your history. Try again. If it keeps happening, restart Verenu."), None, None),
        known(&["failed to prepare recording"], "Couldn’t read the recording", Some("The recording could not be prepared for transcription. Try again, or start a new dictation."), None, None),
        known(&["hold to talk"], "Hold to talk, or double-tap", Some("Hold the shortcut while you speak, or double-tap it to go hands-free."), FLAT, INK),
        known(&["inserted without cleanup"], "Pasted without cleanup", Some("Your words and the clipboard text went in without being cleaned up."), None, None),
        known(&["enter was not pressed"], "Pasted, not sent", Some("Verenu could not see your text arrive in the same field, so it did not press Enter."), FLAT, INK),
        known(&["no text to send"], "Nothing to send", Some("You only said the send phrase."), FLAT, INK),
        known(&["no text in clipboard"], "No text to paste", Some("The clipboard had no text, so only your words went in."), None, None),
        known(&["failed to copy"], "Couldn’t copy", Some("Open Verenu and copy the text from your history."), Some(Glyph::Bang), WARNING),
        known(&["nothing to copy"], "Nothing to copy yet", Some(""), FLAT, None),
        known(&["copied last dictation"], "Copied last dictation", Some(""), None, None),
        known(&["press ctrl+v"], "Copied, press Ctrl+V", Some(""), None, None),
    ]
};

fn find(lower: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.any.iter().any(|words| lower.contains(words)))
}

const UNKNOWN: &str = "Verenu could not complete this action. Try again. If it keeps happening, restart Verenu.";

/// The first of these names in `text`, as it is written there. It has to be a word of its own.
fn service_in(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    let part_of_word = |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
    (0..lower.len()).find_map(|at| {
        ["groq", "openai", "google", "gemini", "assemblyai", "openrouter", "xai"].into_iter().find_map(|name| {
            let end = at + name.len();
            let bytes = lower.as_bytes();
            let fits = bytes.get(at..end) == Some(name.as_bytes())
                && !part_of_word(at.checked_sub(1).and_then(|at| bytes.get(at)))
                && !part_of_word(bytes.get(end));
            fits.then(|| &text[at..end])
        })
    })
}

/// What kind of problem a message describes: the words for the pill, the full sentence, and how it looks.
struct Kind {
    /// `None` is a kind the pill has no words of its own for.
    words: Option<&'static str>,
    message: Option<&'static str>,
    warning: bool,
    mic: bool,
}

const fn kind(words: &'static str, message: &'static str) -> Kind {
    Kind { words: Some(words), message: Some(message), warning: false, mic: false }
}
const fn mild(words: &'static str, message: &'static str) -> Kind {
    Kind { warning: true, ..kind(words, message) }
}
const fn mic(words: &'static str, message: &'static str) -> Kind {
    Kind { mic: true, ..kind(words, message) }
}
const fn wordless(message: Option<&'static str>, warning: bool) -> Kind {
    Kind { words: None, message, warning, mic: false }
}

const QUOTA: Kind = Kind { words: Some("Request limit reached"), message: None, warning: true, mic: false };
const AUTH: Kind = Kind { words: Some("API key not accepted"), message: None, warning: false, mic: false };
const OTHER: Kind = wordless(None, false);
const TIMEOUT: Kind = mild("Took too long", "The request took too long to finish. Check your connection, then try again.");
const UNAVAILABLE: Kind = mild("Service isn’t answering", "The provider is temporarily unavailable. Wait a moment, then try again or choose another provider.");
const NO_ANSWER: Kind = mild("No usable answer", "The provider did not return a usable result. Try again, or choose another model in Settings > Models & providers.");
const NO_MODEL: Kind = mild("Model not available", "The selected model is not available. Choose another model in Settings > Models & providers.");
const TOO_LARGE: Kind = kind("Recording is too long", "The provider could not accept a recording this large. Try a shorter dictation or choose another transcription provider.");
const NO_SERVICE: &str = "Verenu could not reach the other device. Open Verenu on both devices and check that they share the same local network or a saved Tailscale connection. A firewall may be blocking sync. Allow Verenu through both firewalls, then try again.";

const TOO_QUIET: &str = "The microphone captured very quiet audio. Check that it is unmuted, move closer, or raise its gain in Settings > Microphone & sound.";

/// The first kind with a hint in the message wins, so the order matters.
const KINDS: [(Kind, &[&str]); 34] = [
    (wordless(Some("Accept the Terms and Privacy Policy to use product analytics and Verenu service checks. Everything else keeps working."), true),
        &["consent_required", "accept the current terms and privacy policy", "accept the terms and privacy policy to use"]),
    (kind("Already recording", "Already recording. Finish or cancel the current recording before starting another."), &["already recording"]),
    (mic("Mic access is blocked", "Microphone access is blocked. Allow microphone access for Verenu in your system privacy settings, then try again."),
        &["microphone access is blocked", "microphone access denied", "microphone permission"]),
    (kind("Can’t type into apps", "Verenu cannot insert text. Enable Verenu in System Settings > Privacy & Security > Accessibility, then try again."), &["accessibility permission"]),
    (AUTH, &["auth_401", "invalid or revoked", "rejected this key", "rejected authentication"]),
    (QUOTA, &["quota exceeded", "quota reached", "request limit reached", "request limit was reached"]),
    (mild("Didn’t hear anything", "No speech was detected in this recording. Check that your microphone is unmuted, move closer, then try again."), &["no speech detected"]),
    (mild("Didn’t catch any words", "No speech was transcribed. Check your microphone and selected language, then try again."), &["nothing was transcribed", "nothing transcribed"]),
    (mild("Too short", "That was too quick. Hold the shortcut until you finish speaking, or double-tap it for hands-free."), &["too short"]),
    (mild("Too quiet to hear", TOO_QUIET), &["too quiet"]),
    (mild("Model not downloaded", "The selected local model is not ready. Download it in Settings > Models & providers, or choose a cloud model."),
        &["download the selected local model", "download the selected local cleanup model", "local model is not loaded", "local cleanup model is not loaded"]),
    (mild("No model chosen", "No transcription model is available. Choose a model in Settings > Models & providers and add its API key if it uses a cloud provider."),
        &["no configured transcription backend", "no model in chain produced output"]),
    (wordless(Some("That file isn't a valid Verenu backup."), false), &["invalid backup"]),
    (wordless(Some("This backup was made by a newer Verenu version and can't be read. Update Verenu to import it."), false), &["unsupported backup"]),
    (wordless(Some("An entry with that value already exists. Edit the existing entry or use a different value."), false), &["unique constraint"]),
    (kind("Storage is full", "There is not enough free storage to complete this action. Free up space, then try again."),
        &["storage_full", "storage is full", "disk is full", "disk full", "no space left on device", "not enough space", "not enough disk space", "insufficient disk space", "os error 112", "error 112"]),
    (mic("No microphone found", "No microphone detected. Reconnect your mic or choose another input in Settings > General."),
        &["no microphone detected", "no input device available", "no audio input device"]),
    (kind("Mic is busy", "The audio device is busy. Stop other apps using it, then try recording again."), &["device or resource busy", "devicebusy", "microphone is in use"]),
    (mic("Couldn’t open the mic", "The audio system could not open the microphone. Reconnect it or choose another input in Settings > General."),
        &["snd_pcm_", "alsa::", "unsupported sample format", "audio device reported zero channels", "the requested device is no longer available"]),
    (mild("API key is missing", "No API key is saved for the selected provider. Add it in Settings > Models & providers, or choose a local model."),
        &["no api key saved", "no saved api key", "api key is not configured"]),
    (kind("Recording is gone", "This recording is no longer available to retry or resume. Start a new dictation."), &["retry window expired", "no retry available", "nothing to resume"]),
    (kind("Recording was cut off", "The recording could not be completed. Check your microphone connection, then start a new dictation."),
        &["recording thread", "failed to stop recording", "no active recording", "no audio captured"]),
    (wordless(Some("The pairing code did not match. Enter the six-digit code shown on the other device, or start pairing again."), false),
        &["that code didn't match", "pairing code must", "incorrect pairing code"]),
    (wordless(Some("The devices could not complete a secure sync. Update Verenu on both devices and try again. If it persists, remove and pair the device again."), false),
        &["peer identity", "pairing handshake", "unexpected pairing message", "unexpected pairing response", "unexpected message during pull", "expected hello", "expected meta", "expected sync completion", "peer ended sync", "invalid dictionary payload", "invalid snippet payload", "invalid context payload", "bad nonce length", "bad key length"]),
    (wordless(Some(NO_SERVICE), false),
        &["no reachable address", "could not bind sync listener", "mdns", "sync session with", "didn't complete the pairing in time"]),
    (mild("Cleanup couldn’t start", "The local cleanup engine could not start. Check its installation in Settings > Models & providers, or choose a cloud cleanup model."),
        &["local cleanup runtime unavailable", "local cleanup runtime not installed", "local cleanup runtime timed out", "local cleanup runtime exited", "runtime is not installed", "llama-server", "missing its primary gguf file"]),
    (mild("Download didn’t work", "The downloaded model failed its integrity check. Retry the download in Settings > Models & providers."),
        &["checksum mismatch", "sha256 mismatch", "hash mismatch", "failed checksum verification", "another local model download", "another local cleanup model download"]),
    (NO_MODEL, &["unknown local model", "unknown local cleanup model", "invalid model identifier"]),
    (kind("Couldn’t reach your data", "Verenu could not access its local data. Try again. If it keeps happening, restart Verenu."),
        &["database is locked", "database lock", "database disk image is malformed", "no such table", "sqlite"]),
    (kind("Couldn’t read saved keys", "Verenu could not access secure key storage. Unlock your system keyring or approve the credential access prompt, then try again."),
        &["keychain", "secret service", "credential store", "credential manager", "secure credential backend", "keystore"]),
    (kind("Clipboard is blocked", "Verenu could not access the clipboard. Check your system clipboard permissions, then try again."),
        &["wayland clipboard unavailable", "could not write wayland clipboard", "could not read wayland clipboard", "clipboard access denied", "on 'clipboard'"]),
    (kind("Shortcut not available", "Verenu could not register that shortcut. Choose a different key combination in Settings > General."),
        &["unrecognized key code", "hotkey may already be in use", "failed to save hotkey"]),
    (kind("File access is blocked", "Verenu does not have permission to access the file or folder. Check its permissions or choose another location, then try again."),
        &["permission denied", "access is denied", "os error 5", "os error 13"]),
    (kind("File is missing", "The required file or folder could not be found. Select an existing file, or download it again if it is a model or update."),
        &["no such file or directory", "os error 2", "system cannot find the file", "downloaded update installer is missing"]),
];
const LATE_KINDS: [(Kind, &[&str]); 3] = [
    (TIMEOUT, &["timed out", "timeout"]),
    (mild("No connection", "Verenu could not connect to the service. Check your internet connection and any VPN or firewall, then try again."),
        &["error sending request", "dns error", "failed to resolve host", "failed to resolve address", "connection refused", "network is unreachable", "could not resolve host", "couldn't reach", "could not reach", "could not connect to", "connection reset", "tls handshake"]),
    (NO_ANSWER, &["no choices in", "no candidates", "no transcript", "response parse error", "finish_reason", "gemini blocked"]),
];

/// Cuts what only a log needs.
fn without_markers(message: &str) -> String {
    let mut text = message;
    for marker in ["— recent runtime log:", "- recent runtime log:", "body_preview="] {
        text = text.split(marker).next().unwrap_or_default();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("request_id=") {
        let after = &rest[at + "request_id=".len()..];
        let end = after.find(|c: char| c.is_whitespace() || c == '|').unwrap_or(after.len());
        // Without a value it is no marker.
        out.push_str(&rest[..if end == 0 { at + "request_id=".len() } else { at }]);
        rest = &after[end..];
    }
    out.push_str(rest);
    let blank = |c: char| c == ' ' || c == '\t';
    let mut clean = String::with_capacity(out.len());
    let mut chars = out.chars().peekable();
    while let Some(c) = chars.next() {
        if blank(c) && chars.peek().is_some_and(|next| blank(*next)) {
            while chars.next_if(|next| blank(*next)).is_some() {}
            clean.push(' ');
        } else {
            clean.push(c);
        }
    }
    let clean = clean.trim();
    match clean.char_indices().nth(600) {
        None => clean.to_string(),
        Some((end, _)) => {
            let cut = &clean[..end];
            let kept = cut.rfind(char::is_whitespace).map_or(cut, |at| cut[..at].trim_end());
            format!("{kept}…")
        }
    }
}

/// An HTTP status between 400 and 599 that the message names.
fn http_status(lower: &str) -> Option<u16> {
    let bytes = lower.as_bytes();
    let digits = |at: usize| {
        let code = bytes.get(at..at + 3)?;
        let ends = bytes.get(at + 3).is_none_or(|next| !next.is_ascii_alphanumeric() && *next != b'_');
        (matches!(code[0], b'4' | b'5') && code[1..].iter().all(u8::is_ascii_digit) && ends)
            .then(|| code.iter().fold(0, |sum, digit| sum * 10 + u16::from(digit - b'0')))
    };
    (0..bytes.len()).find_map(|at| {
        let rest = &bytes[at..];
        let blanks = |from: usize| bytes[from..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        if rest.starts_with(b"http") {
            let gap = blanks(at + 4);
            return if gap > 0 { digits(at + 4 + gap) } else { None };
        }
        if !rest.starts_with(b"status") {
            return None;
        }
        let sign = usize::from(matches!(bytes.get(at + 6), Some(b'=' | b':')));
        let gap = blanks(at + 6 + sign);
        if sign + gap == 0 { None } else { digits(at + 6 + sign + gap) }
    })
}

/// `a.*b` in one line.
fn in_order(text: &str, a: &str, b: &str) -> bool {
    text.lines().any(|line| line.find(a).is_some_and(|at| line[at + a.len()..].contains(b)))
}

/// Mirrors `classifyIpcError`.
fn classify(raw: &str) -> (Kind, String) {
    let raw = if raw.trim().is_empty() { UNKNOWN } else { raw.trim() };
    let safe = without_markers(raw);
    let lower = safe.to_lowercase();
    if let Some(code) = http_status(&lower).filter(|_| !lower.contains("auth_401")) {
        return match code {
            401 | 403 => (AUTH, "The provider rejected access. Check your API key and account access in Settings > Models & providers.".into()),
            429 => (QUOTA, String::new()),
            408 | 504 => with_message(TIMEOUT),
            500.. => with_message(UNAVAILABLE),
            404 => (NO_MODEL, "The requested model or download was not found. Refresh the model list in Settings > Models & providers and choose an available model.".into()),
            413 => with_message(TOO_LARGE),
            _ => (NO_ANSWER, format!("The provider rejected the request (HTTP {code}). Check the selected model and language in Settings > Models & providers, then try again.")),
        };
    }
    for (kind, hints) in KINDS.into_iter().chain(LATE_KINDS) {
        if hints.iter().any(|hint| lower.contains(hint)) {
            let special = special_message(&kind, &safe, &lower);
            let message = special.unwrap_or_else(|| kind.message.map_or_else(|| safe.clone(), str::to_string));
            return (kind, message);
        }
    }
    let internal = ["panicked", "task failed", "invalid args", "[object object]"].iter().any(|words| lower.contains(words))
        || in_order(&lower, "lock", "poison")
        || in_order(&lower, "channel", "closed")
        || in_order(&lower, "command", "not found");
    if internal {
        return (OTHER, UNKNOWN.into());
    }
    if raw.contains("body_preview=") || raw.contains("request_id=") {
        return with_message(NO_ANSWER);
    }
    (OTHER, safe)
}

fn with_message(kind: Kind) -> (Kind, String) {
    let message = kind.message.unwrap_or_default().into();
    (kind, message)
}

/// The kinds that say more, depending on the message.
fn special_message(kind: &Kind, safe: &str, lower: &str) -> Option<String> {
    let has = |words: &str| lower.contains(words);
    let fixed = match kind.words {
        Some("API key not accepted") if safe.contains("AUTH_401") => {
            let provider = lower.find("provider=").and_then(|at| {
                let after = safe.get(at + "provider=".len()..)?;
                service_in(after).filter(|name| after.starts_with(name))
            });
            let provider = provider.unwrap_or("The provider");
            return Some(if has("category=invalid_or_revoked_key") {
                format!("{provider} API key looks invalid or revoked. Replace it in Settings > Models & providers.")
            } else if has("category=scope_or_account_restriction") {
                format!("{provider} rejected this key for account or model access. Check the key's permissions and your provider account's access to the selected model.")
            } else {
                format!("{provider} rejected authentication. Replace the key in Settings > Models & providers and check your provider account's access.")
            });
        }
        Some("Download didn’t work") if has("another local") =>
            "Another model download is already running. Wait for it to finish or cancel it before starting this download.",
        Some("Didn’t catch any words") if has("too quiet") => TOO_QUIET,
        Some("Couldn’t reach your data") if has("malformed") =>
            "Verenu could not read its local database because it appears damaged. Restart Verenu. If it persists, restore a Verenu backup in Settings > Privacy.",
        Some("Couldn’t read saved keys") => {
            if has("no secure credential backend") {
                "This build cannot store API keys securely. Install a supported Verenu release, then save your key again."
            } else if has("entitlement") || has("-34018") {
                "macOS rejected secure key storage for this Verenu build. Install the signed Verenu release, then save your key again."
            } else if has("secret service") {
                "Verenu could not access your system keyring. Unlock GNOME Keyring or KWallet, then try again."
            } else if has("verify") || has("verification") {
                "Verenu could not verify that your API key was saved. Unlock secure key storage and save the key again before dictating."
            } else {
                return None;
            }
        }
        Some("Recording was cut off") if has("no active recording") => "There is no recording to stop. Start a new dictation first.",
        Some("File is missing") if has("downloaded update installer") =>
            "The downloaded update installer is missing. Check for updates again in Settings > About to download a fresh installer.",
        _ => return None,
    };
    Some(fixed.into())
}

/// The people who read this do not call it a provider.
fn plain(message: &str) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = rest.find("provider") {
        let (before, after) = (&rest[..at], &rest[at + "provider".len()..]);
        let alone = !word(before.chars().last().or(out.chars().last())) && !word(after.chars().next());
        out.push_str(before);
        out.push_str(if alone { "service" } else { "provider" });
        rest = after;
    }
    out + rest
}

fn explain(raw: &str) -> Notice {
    let (kind, message) = classify(raw);
    let message = plain(&message);
    let tone = if kind.warning { Tone::Warning } else { Tone::Danger };
    let lower = raw.to_lowercase();
    if let Some(known) = find(&lower) {
        return notice(known.text, known.detail.unwrap_or(&message), known.sign.unwrap_or(Glyph::Bang), known.tone.unwrap_or(tone), None);
    }
    if kind.words == QUOTA.words {
        let detail = format!(
            "{} has reached its request limit. Wait a while, or choose another service in Settings.",
            service_in(raw).unwrap_or("The service")
        );
        return notice("Request limit reached", &detail, Glyph::Bang, tone, None);
    }
    let text = kind.words.unwrap_or(if lower.starts_with("cleanup failed") { "Cleanup didn’t work" } else { "Something went wrong" });
    notice(text, &message, if kind.mic { Glyph::Micoff } else { Glyph::Bang }, tone, None)
}

/// What the pill has to say in this state, or `None` while everything is going well.
pub(super) fn notice_of(view: &View) -> Option<Notice> {
    let lower = view.message.to_lowercase();
    Some(match view.state {
        State::Error => {
            let why = why_no_text(&view.steps);
            if !why.is_empty() {
                return Some(notice("Couldn’t get the text", &format!("{why} Try again, or check your services in Settings."), Glyph::Bang, Tone::Warning, Some(Action::Retry)));
            }
            // Trying again cannot find words in a recording without any sound.
            Notice { action: (!lower.contains(NO_AUDIO)).then_some(Action::Retry), ..explain(&view.message) }
        }
        State::ClipboardWarning => {
            let mut said = explain(&view.message);
            if said.tone != Tone::Ink {
                said.tone = Tone::Warning;
            }
            said
        }
        State::Copied => match find(&lower) {
            Some(known) => notice(known.text, known.detail.unwrap_or_default(), known.sign.unwrap_or(Glyph::Check), known.tone.unwrap_or(Tone::Ink), None),
            None => notice(&view.message, "", Glyph::Check, Tone::Ink, None),
        },
        State::PasteFailed if view.copied => notice("Copied", "", Glyph::Check, Tone::Ink, None),
        State::PasteFailed => {
            let (text, detail) = if lower.contains("partly") {
                ("Partly pasted", "Only some of the text went in. Copy all of it to paste it yourself.")
            } else {
                ("Not pasted", "The text could not go into the app. Copy it to paste it yourself.")
            };
            notice(text, detail, Glyph::Bang, Tone::Warning, Some(Action::Copy))
        }
        State::Cancelled => notice("Cancelled", "Your recording is still here. Undo to keep going.", Glyph::Flat, Tone::Ink, Some(Action::Resume)),
        State::Interrupted => notice("Interrupted", "The recording stopped early. Undo to keep going.", Glyph::Broken, Tone::Ink, Some(Action::Resume)),
        _ => return None,
    })
}
