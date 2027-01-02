pub fn extract_domain(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_scheme = trimmed
        .find("://")
        .is_some_and(|separator| !trimmed[..separator].contains(['/', '?', '#']));
    let url = if has_scheme {
        reqwest::Url::parse(trimmed).ok()?
    } else {
        reqwest::Url::parse(&format!("https://{trimmed}")).ok()?
    };
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.host_str()?;
    let authority = trimmed.split_once("://").filter(|_| has_scheme)
        .map_or(trimmed, |(_, remainder)| remainder)
        .split(['/', '?', '#']).next()?;
    let host = authority.split('@').next_back()?.split(':').next()?.trim_end_matches('.');
    if host.contains(char::is_whitespace) || !(host.contains('.') || host.eq_ignore_ascii_case("localhost")) || host.split('.').any(str::is_empty) {
        return None;
    }
    Some(host.to_lowercase())
}

#[cfg(windows)]
mod win {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker,
        IUIAutomationValuePattern, UIA_EditControlTypeId, UIA_ValuePatternId,
    };
    const BUDGET: Duration = Duration::from_millis(150);
    const MAX_DEPTH: u32 = 8;
    const MAX_VISITED: u32 = 400;

    struct ComGuard(bool);
    impl ComGuard {
        fn init() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            ComGuard(hr.is_ok())
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct Budget {
        started: Instant,
        visited: u32,
    }
    impl Budget {
        fn exhausted(&self) -> bool {
            self.visited >= MAX_VISITED || self.started.elapsed() > BUDGET
        }
    }

    pub fn read_address_bar_text(window_id: usize) -> Option<String> {
        let _com = ComGuard::init();
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()? };
        let hwnd = HWND(window_id as *mut core::ffi::c_void);
        if hwnd.0.is_null() {
            return None;
        }
        let root = unsafe { automation.ElementFromHandle(hwnd).ok()? };
        let walker: IUIAutomationTreeWalker = unsafe { automation.ControlViewWalker().ok()? };

        let mut budget = Budget {
            started: Instant::now(),
            visited: 0,
        };

        let mut result = AddressBarSearch::default();
        find_address_bar(&walker, &root, 0, &mut budget, &mut result);
        result.exact.or(result.fallback)
    }

    #[derive(Default)]
    struct AddressBarSearch {
        exact: Option<String>,
        fallback: Option<String>,
    }

    fn find_address_bar(
        walker: &IUIAutomationTreeWalker,
        element: &IUIAutomationElement,
        depth: u32,
        budget: &mut Budget,
        result: &mut AddressBarSearch,
    ) {
        if depth > MAX_DEPTH || budget.exhausted() {
            return;
        }
        budget.visited += 1;

        let automation_id = unsafe { element.CurrentAutomationId() }
            .map(|v| v.to_string())
            .unwrap_or_default();
        let control_type = unsafe { element.CurrentControlType() }.ok();
        let is_edit = control_type.map(|v| v.0) == Some(UIA_EditControlTypeId.0);

        if automation_id.eq_ignore_ascii_case("addressEditBox") {
            if let Some(text) = read_value(element) {
                result.exact = Some(text);
                return;
            }
        }

        if is_edit && result.fallback.is_none() {
            result.fallback = read_value(element);
        }

        if let Ok(child) = unsafe { walker.GetFirstChildElement(element) } {
            let mut current = Some(child);
            while let Some(node) = current {
                if budget.exhausted() || result.exact.is_some() {
                    break;
                }
                find_address_bar(walker, &node, depth + 1, budget, result);
                current = unsafe { walker.GetNextSiblingElement(&node) }.ok();
            }
        }
    }

    fn read_value(element: &IUIAutomationElement) -> Option<String> {
        let pattern =
            unsafe { element.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
                .ok()?;
        let value = unsafe { pattern.CurrentValue() }.ok()?.to_string();
        if value.trim().is_empty() {
            None
        } else {
            Some(value)
        }
    }
}

#[cfg(windows)]
use win::read_address_bar_text as platform_read_address_bar_text;
#[cfg(target_os = "android")]
fn platform_read_address_bar_text(_window_id: usize) -> Option<String> {
    crate::android::bridge::dictation_domain()
}
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
fn platform_read_address_bar_text(_window_id: usize) -> Option<String> {
    None
}

pub fn read_browser_domain_for_target(target: &crate::core::window_geometry::WindowTarget) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let window = target.linux.as_ref()?;
        let still_focused = || crate::core::hyprland::active_window()
            .is_some_and(|active| active.address == window.address && active.pid == window.pid);
        if !still_focused() { return None; }
        if crate::core::window_context::is_ardia(&window.class_name) {
            let address = crate::core::atspi::read_ardia_address_for_window(window.pid, &window.title)?;
            // The title says which tab was read, so a new one means that another tab may be in front.
            let same_tab = crate::core::hyprland::active_window()
                .is_some_and(|active| active.address == window.address && active.title == window.title);
            return same_tab.then(|| extract_domain(&address)).flatten();
        }
        // Its settings have no website, and the search for an address bar would only hold up the recording.
        if crate::core::window_context::linux_executable_for_pid(window.pid as usize)
            .is_some_and(|exe| crate::core::window_context::is_ardia(&exe)) { return None; }
        let raw = crate::core::atspi::read_address_bar_for_window(window.pid, &window.title)?;
        still_focused().then(|| extract_domain(&raw)).flatten()
    }
    #[cfg(not(target_os = "linux"))]
    extract_domain(&platform_read_address_bar_text(target.id)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_the_host_without_user_port_path_or_query() {
        for (raw, domain) in [
            ("https://user@mail.google.com:443/mail/u/0?tab=rm#inbox", "mail.google.com"),
            ("Example.com", "example.com"),
            ("https://example.com/redirect?to=https://other.com", "example.com"),
            ("https://example.com/search?q=https://something", "example.com"),
            ("example.com/redirect?to=https://other.com", "example.com"),
            ("example.com?url=http://foo.bar", "example.com"),
            ("localhost:5173/editor", "localhost"),
            ("127.0.0.1:5173", "127.0.0.1"),
            ("https://Example.com./a path", "example.com"),
            ("https://BÜCHER.de/read", "bücher.de"),
        ] {
            assert_eq!(extract_domain(raw).as_deref(), Some(domain), "{raw}");
        }
    }

    #[test]
    fn rejects_search_bar_text() {
        assert_eq!(extract_domain("how to bake bread"), None);
        assert_eq!(extract_domain(""), None);
        assert_eq!(extract_domain("file://example.com/local"), None);
        assert_eq!(extract_domain("chrome://example.com"), None);
        assert_eq!(extract_domain("example..com"), None);
        assert_eq!(extract_domain("javascript://example.com"), None);
    }
}
