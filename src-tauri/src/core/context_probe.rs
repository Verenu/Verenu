#[cfg(target_os = "macos")]
pub use super::context_probe_macos::prewarm;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionState {
    CollapsedCaret,
    NonCollapsedSelection,
    Unknown,
}

impl SelectionState {
    pub fn as_str(self) -> &'static str {
        match self {
            SelectionState::CollapsedCaret => "collapsed_caret",
            SelectionState::NonCollapsedSelection => "non_collapsed_selection",
            SelectionState::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ContextProbeSource {
    CaretLocal,
    EmptyField,
    AmbiguousSelection,
    PermissionMissing,
    UnsupportedControl,
    /// A password field. The text is pasted exactly as it is.
    PasswordField,
    Unavailable,
}

impl ContextProbeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ContextProbeSource::CaretLocal => "caret_local",
            ContextProbeSource::EmptyField => "empty_field",
            ContextProbeSource::AmbiguousSelection => "ambiguous_selection",
            ContextProbeSource::PermissionMissing => "permission_missing",
            ContextProbeSource::UnsupportedControl => "unsupported_control",
            ContextProbeSource::PasswordField => "password_field",
            ContextProbeSource::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjectionContextProbe {
    pub source: ContextProbeSource,
    pub context_tail: String,
    pub context_head: String,
    pub left_reliable: bool,
    pub right_reliable: bool,
    /// The text a paste will replace, when the app shows it.
    pub selected: Option<String>,
    pub selection_state: SelectionState,
    pub control_identity_hash: String,
    pub control_type: String,
    pub target_id: usize,
    /// Whether this is a search box. Says nothing about what is in it.
    pub search: crate::core::search_field::Evidence,
}

impl InjectionContextProbe {
    pub fn unavailable(source: ContextProbeSource, control_type: impl Into<String>) -> Self {
        Self {
            source,
            context_tail: String::new(),
            context_head: String::new(),
            left_reliable: false,
            right_reliable: false,
            selected: None,
            selection_state: SelectionState::Unknown,
            control_identity_hash: source.as_str().to_string(),
            control_type: control_type.into(),
            target_id: 0,
            search: crate::core::search_field::Evidence::None,
        }
    }
}

pub(crate) fn stable_metadata_hash(parts: &[&str]) -> String {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    for part in parts {
        for byte in part.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash ^= u64::from(b'|');
        hash = hash.wrapping_mul(FNV_PRIME);
    }

    format!("{hash:016x}")
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) fn describe_selection_state(range_seen: bool, range_collapsed: bool) -> SelectionState {
    if range_seen && range_collapsed {
        SelectionState::CollapsedCaret
    } else if range_seen {
        SelectionState::NonCollapsedSelection
    } else {
        SelectionState::Unknown
    }
}

#[cfg(target_os = "macos")]
const MACOS_PROBE_TIMEOUT_MS: u64 = 120;

#[cfg(target_os = "macos")]
static BASE_INSTANT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[cfg(target_os = "macos")]
fn get_monotonic_ms() -> u64 {
    let base = *BASE_INSTANT.get_or_init(std::time::Instant::now);
    (std::time::Instant::now()
        .duration_since(base)
        .as_millis()
        .min(u64::MAX as u128) as u64)
        .saturating_add(1)
}

#[cfg(target_os = "macos")]
static MACOS_PROBE_START_TIME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "macos")]
struct MacosProbeGuard {
    start_time: u64,
}

#[cfg(target_os = "macos")]
impl MacosProbeGuard {
    fn acquire() -> Option<Self> {
        use std::sync::atomic::Ordering;

        let now = get_monotonic_ms();

        let mut active_time = MACOS_PROBE_START_TIME.load(Ordering::SeqCst);
        loop {
            if active_time != 0 && (now < active_time || now - active_time < 2000) {
                return None;
            }

            match MACOS_PROBE_START_TIME.compare_exchange(
                active_time,
                now,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return Some(Self { start_time: now }),
                Err(actual) => active_time = actual,
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for MacosProbeGuard {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering;
        let _ = MACOS_PROBE_START_TIME.compare_exchange(
            self.start_time,
            0,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }
}

#[cfg(not(target_os = "linux"))]
pub async fn read_injection_context_probe() -> InjectionContextProbe {
    #[cfg(windows)]
    {
        windows_worker::read().await
    }

    #[cfg(target_os = "macos")]
    {
        let Some(guard) = MacosProbeGuard::acquire() else {
            return InjectionContextProbe::unavailable(
                ContextProbeSource::Unavailable,
                "probe_busy",
            );
        };

        let task = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            crate::core::context_probe_macos::read_injection_context_probe_sync()
        });

        match tokio::time::timeout(
            tokio::time::Duration::from_millis(MACOS_PROBE_TIMEOUT_MS),
            task,
        )
        .await
        {
            Ok(Ok(probe)) => probe,
            Ok(Err(err)) => {
                log::debug!("context probe join failed: {err}");
                InjectionContextProbe::unavailable(
                    ContextProbeSource::Unavailable,
                    "probe_join_failed",
                )
            }
            Err(_) => {
                log::debug!("context probe timed out after {MACOS_PROBE_TIMEOUT_MS}ms");
                InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "probe_timeout")
            }
        }
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    {
        InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "unavailable")
    }
}

/// UI Automation has no time limit of its own, so a frozen app could hold the
/// paste forever. One thread keeps the UI Automation client and answers requests.
#[cfg(windows)]
mod windows_worker {
    use super::*;
    use std::sync::{mpsc, Mutex};
    use tokio::sync::oneshot;

    const TIMEOUT_MS: u64 = 500;
    type Reply = oneshot::Sender<InjectionContextProbe>;
    static WORKER: Mutex<Option<mpsc::Sender<Reply>>> = Mutex::new(None);

    fn send(reply: Reply) -> bool {
        let mut worker = WORKER.lock().unwrap_or_else(|e| e.into_inner());
        let mut reply = reply;
        if let Some(sender) = worker.as_ref() {
            match sender.send(reply) {
                Ok(()) => return true,
                Err(mpsc::SendError(unsent)) => reply = unsent,
            }
        }
        start(&mut worker).is_some_and(|sender| sender.send(reply).is_ok())
    }

    fn start(worker: &mut Option<mpsc::Sender<Reply>>) -> Option<mpsc::Sender<Reply>> {
        let (sender, requests) = mpsc::channel::<Reply>();
        std::thread::Builder::new()
            .name("verenu-caret-probe".into())
            .spawn(move || {
                for reply in requests {
                    // The caller gave up while an earlier read was stuck.
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(crate::api::auto_learn::read_injection_context_probe());
                }
            })
            .ok()?;
        *worker = Some(sender.clone());
        Some(sender)
    }

    pub(super) async fn read() -> InjectionContextProbe {
        let (reply, answer) = oneshot::channel();
        if !send(reply) {
            return InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "probe_worker_failed");
        }
        match tokio::time::timeout(std::time::Duration::from_millis(TIMEOUT_MS), answer).await {
            Ok(Ok(probe)) => probe,
            Ok(Err(_)) => InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "probe_worker_failed"),
            Err(_) => InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "probe_timeout"),
        }
    }
}

#[cfg(target_os = "linux")]
pub async fn read_linux_injection_context_probe_async(pid: u32) -> InjectionContextProbe {
    const LINUX_PROBE_TIMEOUT_MS: u64 = 400;
    let task = tokio::task::spawn_blocking(move || read_linux_injection_context_probe(pid));
    match tokio::time::timeout(std::time::Duration::from_millis(LINUX_PROBE_TIMEOUT_MS), task).await {
        Ok(Ok(probe)) => probe,
        Ok(Err(_)) => InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "probe_join_failed"),
        Err(_) => InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "probe_timeout"),
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn read_linux_injection_context_probe(pid: u32) -> InjectionContextProbe {
    use crate::core::atspi::caret::{read_caret, CaretProbe};

    /// Enough for the current paragraph and the start of a code block or quote.
    const CARET_CHARS: usize = 1000;

    let caret = match read_caret(pid, CARET_CHARS) {
        CaretProbe::Text(caret) => caret,
        CaretProbe::Password => {
            return InjectionContextProbe::unavailable(ContextProbeSource::PasswordField, "password")
        }
        CaretProbe::Hidden(why) => {
            return InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, why)
        }
    };
    let (left, right) = (caret.left, caret.right);
    let field_empty = left.text.is_empty()
        && right.text.is_empty()
        && left.complete
        && right.complete
        && caret.selected.is_none();
    InjectionContextProbe {
        source: if field_empty { ContextProbeSource::EmptyField } else { ContextProbeSource::CaretLocal },
        left_reliable: left.complete || !left.text.is_empty(),
        right_reliable: right.complete || !right.text.is_empty(),
        selection_state: describe_selection_state(true, caret.selected.is_none()),
        selected: caret.selected,
        context_tail: left.text,
        context_head: right.text,
        control_identity_hash: caret.identity,
        control_type: caret.control_type,
        target_id: pid as usize,
        search: caret.search,
    }
}
