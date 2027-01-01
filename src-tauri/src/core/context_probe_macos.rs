#![cfg(target_os = "macos")]

use std::ffi::c_char;

use crate::core::context_probe::{
    stable_metadata_hash, ContextProbeSource, InjectionContextProbe,
    SelectionState,
};
use crate::core::search_field;

/// At most 480 bytes of UTF-8, which fits the 512-byte buffers.
const LOOKBEHIND_CHARS: i32 = 160;

const SOURCE_CARET_LOCAL: i32 = 0;
const SOURCE_EMPTY_FIELD: i32 = 1;
const SOURCE_AMBIGUOUS_SELECTION: i32 = 2;
const SOURCE_PERMISSION_MISSING: i32 = 3;
const SOURCE_UNSUPPORTED_CONTROL: i32 = 4;
const SOURCE_UNAVAILABLE: i32 = 5;
const SOURCE_PASSWORD_FIELD: i32 = 6;

const SELECTION_COLLAPSED: i32 = 0;
const SELECTION_NON_COLLAPSED: i32 = 1;
const SELECTION_UNKNOWN: i32 = 2;

#[repr(C)]
struct MacosContextProbeResult {
    source: i32,
    selection_state: i32,
    pid: i32,
    left_reliable: i32,
    right_reliable: i32,
    control_type: [c_char; 64],
    role: [c_char; 64],
    subrole: [c_char; 64],
    identifier: [c_char; 128],
    title: [c_char; 160],
    tail: [c_char; 512],
    head: [c_char; 512],
    /// The same for every reference to one element, and different for two elements that look alike.
    element_hash: u64,
    description: [c_char; 160],
    placeholder: [c_char; 160],
    in_search_area: i32,
}

#[link(name = "verenu_macos_ax_text_marker", kind = "static")]
unsafe extern "C" {
    fn verenu_macos_read_context_probe(
        lookbehind_chars: i32,
        out_result: *mut MacosContextProbeResult,
    ) -> i32;
    fn verenu_macos_wake_accessibility(pid: i32);
}

/// Ask the app to build its accessibility tree before the text is ready to be
/// inserted. Returns at once.
pub fn prewarm(pid: i32) {
    if pid > 0 {
        std::thread::spawn(move || {
            // SAFETY: the function accepts any process id and keeps nothing.
            unsafe { verenu_macos_wake_accessibility(pid) }
        });
    }
}

fn c_buf_to_string(buf: &[c_char], preserve_whitespace: bool) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let u8_bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, len) };
    let value = String::from_utf8_lossy(u8_bytes).to_string();
    if preserve_whitespace {
        value
    } else {
        value.trim().to_string()
    }
}

fn map_source(source: i32) -> ContextProbeSource {
    match source {
        SOURCE_CARET_LOCAL => ContextProbeSource::CaretLocal,
        SOURCE_EMPTY_FIELD => ContextProbeSource::EmptyField,
        SOURCE_AMBIGUOUS_SELECTION => ContextProbeSource::AmbiguousSelection,
        SOURCE_PERMISSION_MISSING => ContextProbeSource::PermissionMissing,
        SOURCE_UNSUPPORTED_CONTROL => ContextProbeSource::UnsupportedControl,
        SOURCE_UNAVAILABLE => ContextProbeSource::Unavailable,
        SOURCE_PASSWORD_FIELD => ContextProbeSource::PasswordField,
        _ => ContextProbeSource::Unavailable,
    }
}

fn map_selection_state(selection_state: i32) -> SelectionState {
    match selection_state {
        SELECTION_COLLAPSED => SelectionState::CollapsedCaret,
        SELECTION_NON_COLLAPSED => SelectionState::NonCollapsedSelection,
        SELECTION_UNKNOWN => SelectionState::Unknown,
        _ => SelectionState::Unknown,
    }
}

pub fn read_injection_context_probe_sync() -> InjectionContextProbe {
    let mut raw = MacosContextProbeResult {
        source: SOURCE_UNAVAILABLE,
        selection_state: SELECTION_UNKNOWN,
        pid: 0,
        left_reliable: 0,
        right_reliable: 0,
        control_type: [0; 64],
        role: [0; 64],
        subrole: [0; 64],
        identifier: [0; 128],
        title: [0; 160],
        tail: [0; 512],
        head: [0; 512],
        element_hash: 0,
        description: [0; 160],
        placeholder: [0; 160],
        in_search_area: 0,
    };

    let ok = unsafe { verenu_macos_read_context_probe(LOOKBEHIND_CHARS, &mut raw) };
    if ok == 0 {
        return InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "ffi_failed");
    }

    let source = map_source(raw.source);

    if raw.pid < 0 {
        return InjectionContextProbe::unavailable(source, "invalid_pid");
    }

    if !matches!(
        source,
        ContextProbeSource::PermissionMissing | ContextProbeSource::Unavailable
    ) {
        crate::system::mac_app::mark_accessibility_verified();
    }

    let selection_state = map_selection_state(raw.selection_state);
    let control_type = c_buf_to_string(&raw.control_type, false);
    let role = c_buf_to_string(&raw.role, false);
    let subrole = c_buf_to_string(&raw.subrole, false);
    let identifier = c_buf_to_string(&raw.identifier, false);
    let element = raw.element_hash.to_string();
    let tail = c_buf_to_string(&raw.tail, true);
    let head = c_buf_to_string(&raw.head, true);
    let pid = raw.pid.to_string();
    let control_identity_hash = stable_metadata_hash(&[
        pid.as_str(),
        role.as_str(),
        subrole.as_str(),
        identifier.as_str(),
        element.as_str(),
    ]);

    let (title, description, placeholder) = (
        c_buf_to_string(&raw.title, false),
        c_buf_to_string(&raw.description, false),
        c_buf_to_string(&raw.placeholder, false),
    );
    let search = search_field::look(&search_field::Signals {
        kinds: &[&subrole, &identifier],
        labels: &[&title, &description, &placeholder],
        multiline: role == "AXTextArea",
        combobox: role == "AXComboBox",
    })
    .unwrap_or_else(|| search_field::inside_search_area(raw.in_search_area != 0));

    InjectionContextProbe {
        source,
        context_tail: tail,
        context_head: head,
        left_reliable: raw.left_reliable != 0,
        right_reliable: raw.right_reliable != 0,
        selected: None,
        selection_state,
        control_identity_hash,
        control_type: if control_type.is_empty() {
            "unknown".to_string()
        } else {
            control_type
        },
        target_id: raw.pid as usize,
        search,
    }
}
