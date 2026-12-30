//! Loads WebKit when the first page opens, not when Verenu starts.
//!
//! Linked the usual way, WebKit and the hundred libraries it brings cost more than
//! 30 MB in every Verenu, also in one that only sits in the tray. So the program has
//! its own small function for every WebKit function it calls. Each jumps to the real
//! one, and the first call loads the library. The linker then finds nothing left to
//! take from WebKit and leaves it out of the list of libraries to load at start.
//!
//! A function missing from `FUNCTIONS` still works, but brings the library back into
//! that list. `is_loaded` notices at start, and Verenu writes a warning to its log.
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

const LIBRARIES: [&CStr; 3] = [c"libwebkit2gtk-4.1.so.0", c"libjavascriptcoregtk-4.1.so.0", c"libsoup-3.0.so.0"];

macro_rules! functions {
    ($($name:literal)*) => {
        const FUNCTIONS: &[&CStr] = &[$(match CStr::from_bytes_with_nul(concat!($name, "\0").as_bytes()) {
            Ok(name) => name,
            Err(_) => panic!("not a function name"),
        }),*];

        // The number of a function in the list is counted by the assembler.
        std::arch::global_asm!(
            ".pushsection .text.verenu_lazy_webkit,\"ax\",@progbits",
            ".set .Lverenu_lazy_index, 0",
            $(
                ".p2align 4",
                concat!(".globl ", $name),
                // Hidden: other libraries have to find WebKit's own functions.
                concat!(".hidden ", $name),
                concat!(".type ", $name, ",@function"),
                concat!($name, ":"),
                "movq {found} + .Lverenu_lazy_index * 8(%rip), %r11",
                "testq %r11, %r11",
                "jz 2f",
                "jmp *%r11",
                "2: pushq $.Lverenu_lazy_index",
                "jmp .Lverenu_lazy_find",
                concat!(".size ", $name, ", . - ", $name),
                ".set .Lverenu_lazy_index, .Lverenu_lazy_index + 1",
            )*
            // Finds the function with every argument kept: seven registers, the eight for
            // floating point numbers, and whatever lies on the stack.
            ".p2align 4",
            ".Lverenu_lazy_find:",
            "pushq %rdi", "pushq %rsi", "pushq %rdx", "pushq %rcx", "pushq %r8", "pushq %r9", "pushq %rax",
            "subq $136, %rsp",
            "movups %xmm0, 0(%rsp)", "movups %xmm1, 16(%rsp)", "movups %xmm2, 32(%rsp)", "movups %xmm3, 48(%rsp)",
            "movups %xmm4, 64(%rsp)", "movups %xmm5, 80(%rsp)", "movups %xmm6, 96(%rsp)", "movups %xmm7, 112(%rsp)",
            "movq 192(%rsp), %rdi",
            "call {find}",
            "movq %rax, %r11",
            "movups 0(%rsp), %xmm0", "movups 16(%rsp), %xmm1", "movups 32(%rsp), %xmm2", "movups 48(%rsp), %xmm3",
            "movups 64(%rsp), %xmm4", "movups 80(%rsp), %xmm5", "movups 96(%rsp), %xmm6", "movups 112(%rsp), %xmm7",
            "addq $136, %rsp",
            "popq %rax", "popq %r9", "popq %r8", "popq %rcx", "popq %rdx", "popq %rsi", "popq %rdi",
            "addq $8, %rsp",
            "jmp *%r11",
            ".popsection",
            found = sym FOUND,
            find = sym find,
            options(att_syntax),
        );
    };
}

functions! {
    "jsc_value_to_json" "jsc_value_to_string" "soup_cookie_free" "soup_cookie_get_domain" "soup_cookie_get_expires"
    "soup_cookie_get_http_only" "soup_cookie_get_name" "soup_cookie_get_path" "soup_cookie_get_same_site_policy"
    "soup_cookie_get_secure" "soup_cookie_get_value" "soup_cookie_new" "soup_cookie_set_expires"
    "soup_cookie_set_http_only" "soup_cookie_set_same_site_policy" "soup_cookie_set_secure"
    "soup_message_headers_append" "soup_message_headers_foreach" "soup_message_headers_new" "soup_message_headers_ref"
    "soup_message_headers_unref" "webkit_application_info_new" "webkit_application_info_set_name"
    "webkit_application_info_set_version" "webkit_application_info_unref"
    "webkit_automation_session_set_application_info" "webkit_autoplay_policy_get_type"
    "webkit_cookie_manager_add_cookie" "webkit_cookie_manager_add_cookie_finish" "webkit_cookie_manager_delete_cookie"
    "webkit_cookie_manager_delete_cookie_finish" "webkit_cookie_manager_get_all_cookies"
    "webkit_cookie_manager_get_all_cookies_finish" "webkit_cookie_manager_get_cookies"
    "webkit_cookie_manager_get_cookies_finish" "webkit_cookie_manager_set_persistent_storage" "webkit_download_cancel"
    "webkit_download_get_destination" "webkit_download_get_request" "webkit_download_set_destination"
    "webkit_get_major_version" "webkit_get_micro_version" "webkit_get_minor_version"
    "webkit_input_method_context_set_enable_preedit" "webkit_javascript_result_get_js_value"
    "webkit_javascript_result_unref" "webkit_memory_pressure_settings_copy" "webkit_memory_pressure_settings_free"
    "webkit_memory_pressure_settings_get_type" "webkit_memory_pressure_settings_new"
    "webkit_memory_pressure_settings_set_conservative_threshold" "webkit_memory_pressure_settings_set_memory_limit"
    "webkit_memory_pressure_settings_set_poll_interval" "webkit_memory_pressure_settings_set_strict_threshold"
    "webkit_navigation_action_copy" "webkit_navigation_action_free" "webkit_navigation_action_get_request"
    "webkit_navigation_policy_decision_get_navigation_action" "webkit_navigation_policy_decision_get_type"
    "webkit_network_proxy_settings_free" "webkit_network_proxy_settings_new" "webkit_policy_decision_ignore"
    "webkit_policy_decision_use" "webkit_print_operation_new" "webkit_print_operation_run_dialog"
    "webkit_security_manager_register_uri_scheme_as_secure"
    "webkit_settings_set_enable_back_forward_navigation_gestures" "webkit_settings_set_enable_developer_extras"
    "webkit_settings_set_enable_javascript" "webkit_settings_set_enable_page_cache"
    "webkit_settings_set_enable_webaudio" "webkit_settings_set_enable_webgl"
    "webkit_settings_set_javascript_can_access_clipboard" "webkit_settings_set_user_agent"
    "webkit_uri_request_get_http_headers" "webkit_uri_request_get_type" "webkit_uri_request_get_uri"
    "webkit_uri_scheme_request_finish_error" "webkit_uri_scheme_request_finish_with_response"
    "webkit_uri_scheme_request_get_http_body" "webkit_uri_scheme_request_get_http_headers"
    "webkit_uri_scheme_request_get_http_method" "webkit_uri_scheme_request_get_uri"
    "webkit_uri_scheme_request_get_web_view" "webkit_uri_scheme_response_new"
    "webkit_uri_scheme_response_set_content_type" "webkit_uri_scheme_response_set_http_headers"
    "webkit_uri_scheme_response_set_status" "webkit_user_content_manager_add_script"
    "webkit_user_content_manager_get_type" "webkit_user_content_manager_new"
    "webkit_user_content_manager_register_script_message_handler"
    "webkit_user_content_manager_unregister_script_message_handler" "webkit_user_script_new"
    "webkit_user_script_unref" "webkit_web_context_get_security_manager" "webkit_web_context_get_type"
    "webkit_web_context_get_website_data_manager" "webkit_web_context_new_ephemeral"
    "webkit_web_context_register_uri_scheme" "webkit_web_context_set_automation_allowed"
    "webkit_web_context_set_cache_model" "webkit_web_context_set_use_system_appearance_for_scrollbars"
    "webkit_web_context_set_web_extensions_directory" "webkit_website_data_manager_clear"
    "webkit_website_data_manager_clear_finish" "webkit_website_data_manager_get_cookie_manager"
    "webkit_website_data_manager_get_type" "webkit_website_data_manager_set_network_proxy_settings"
    "webkit_website_policies_get_type" "webkit_web_view_get_context" "webkit_web_view_get_input_method_context"
    "webkit_web_view_get_settings" "webkit_web_view_get_title" "webkit_web_view_get_type" "webkit_web_view_get_uri"
    "webkit_web_view_get_user_content_manager" "webkit_web_view_get_website_data_manager" "webkit_web_view_load_html"
    "webkit_web_view_load_request" "webkit_web_view_load_uri" "webkit_web_view_reload"
    "webkit_web_view_run_javascript" "webkit_web_view_run_javascript_finish" "webkit_web_view_set_background_color"
    "webkit_web_view_set_zoom_level" "webkit_web_view_terminate_web_process"
}

static FOUND: [AtomicPtr<c_void>; FUNCTIONS.len()] = [const { AtomicPtr::new(std::ptr::null_mut()) }; FUNCTIONS.len()];

extern "C" fn find(index: usize) -> *mut c_void {
    let name = FUNCTIONS[index];
    load();
    // Itself uses WebKit, so this comes after the loading and not as a part of it.
    static SET_UP: AtomicBool = AtomicBool::new(false);
    if !SET_UP.swap(true, Ordering::AcqRel) {
        super::linux_webview::install_memory_release_policy();
    }
    // Not from one library, so a test can put its own function before WebKit's.
    let function = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if function.is_null() {
        give_up(&format!("{} is missing", name.to_string_lossy()));
    }
    FOUND[index].store(function, Ordering::Release);
    function
}

fn load() {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let begun = std::time::Instant::now();
        for library in LIBRARIES {
            if unsafe { libc::dlopen(library.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) }.is_null() {
                give_up(&error());
            }
        }
        log::debug!("loaded WebKit in {} ms", begun.elapsed().as_millis());
    });
}

fn error() -> String {
    let text: *const c_char = unsafe { libc::dlerror() };
    if text.is_null() { "unknown error".into() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() }
}

/// Without WebKit the program could not even start when it was linked the usual way.
fn give_up(reason: &str) -> ! {
    log::error!("WebKit cannot be used: {reason}");
    log::logger().flush();
    eprintln!("Verenu cannot open its window. WebKitGTK 4.1 is not usable: {reason}");
    std::process::abort()
}

pub(crate) fn is_loaded() -> bool {
    const NO_LOAD: c_int = libc::RTLD_NOLOAD | libc::RTLD_LAZY;
    LIBRARIES.iter().any(|library| {
        let handle = unsafe { libc::dlopen(library.as_ptr(), NO_LOAD) };
        if handle.is_null() {
            return false;
        }
        unsafe { libc::dlclose(handle) };
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_results_pass_through() {
        extern "C" {
            fn webkit_get_major_version() -> u32;
            fn webkit_memory_pressure_settings_new() -> *mut c_void;
            fn webkit_memory_pressure_settings_set_conservative_threshold(settings: *mut c_void, value: f64);
            fn webkit_memory_pressure_settings_set_memory_limit(settings: *mut c_void, limit: u32);
            fn webkit_memory_pressure_settings_free(settings: *mut c_void);
        }
        assert!(unsafe { webkit_get_major_version() } == 2);
        type Read<T> = unsafe extern "C" fn(*mut c_void) -> T;
        let read = |name: &CStr| unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        let threshold = read(c"webkit_memory_pressure_settings_get_conservative_threshold");
        let limit = read(c"webkit_memory_pressure_settings_get_memory_limit");
        assert!(!threshold.is_null() && !limit.is_null());
        unsafe {
            let settings = webkit_memory_pressure_settings_new();
            webkit_memory_pressure_settings_set_memory_limit(settings, 321);
            webkit_memory_pressure_settings_set_conservative_threshold(settings, 0.25);
            assert_eq!(std::mem::transmute::<*mut c_void, Read<u32>>(limit)(settings), 321);
            assert_eq!(std::mem::transmute::<*mut c_void, Read<f64>>(threshold)(settings), 0.25);
            webkit_memory_pressure_settings_free(settings);
        }
    }

    #[test]
    fn every_function_exists() {
        load();
        for name in FUNCTIONS {
            assert!(!unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }.is_null(), "{name:?}");
        }
    }
}
