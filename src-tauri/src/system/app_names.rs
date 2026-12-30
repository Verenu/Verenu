//! What an app calls itself, from the window class or program name it runs as.

use std::collections::HashMap;
use std::sync::Mutex;

/// Reads the list of installed apps once per app, so call it off the main path.
pub(crate) fn friendly(process: &str) -> String {
    static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let id = process.trim().to_lowercase();
    if let Some(name) = KNOWN.lock().ok().and_then(|known| known.as_ref()?.get(&id).cloned()) {
        return name;
    }
    let name = listed(&id).unwrap_or_else(|| tidy(&id));
    if let Ok(mut known) = KNOWN.lock() {
        known.get_or_insert_default().insert(id, name.clone());
    }
    name
}

fn listed(id: &str) -> Option<String> {
    let (apps, _) = super::apps::list_installed_apps_cached_with_status();
    apps.iter().find(|app| app.exe == id).map(|app| app.name.clone())
}

/// The name of an app that is installed here, and no guess for any other.
#[cfg(not(target_os = "android"))]
pub(crate) fn installed(id: &str) -> Option<String> {
    let id = id.trim().to_lowercase();
    #[cfg(target_os = "linux")]
    return listed(&id).or_else(|| super::icons::linux_app_display_name(&id));
    #[cfg(not(target_os = "linux"))]
    listed(&id)
}

/// A readable guess for an app that is not listed anywhere.
fn tidy(id: &str) -> String {
    let id = id.strip_suffix(".app").or_else(|| id.strip_suffix(".exe")).unwrap_or(id);
    // Chromium names an installed site `chrome-example.com__-Default`.
    if let Some(site) = id.split_once('-').filter(|(browser, _)| {
        matches!(*browser, "chrome" | "chromium" | "brave" | "msedge" | "vivaldi")
    }).and_then(|(_, rest)| rest.split("__").next()).filter(|site| site.contains('.')) {
        return site.trim_start_matches("www.").to_owned();
    }
    // `com.example.Editor` is an address, and its last part is the name.
    let name = if id.matches('.').count() >= 2 { id.rsplit('.').next().unwrap_or(id) } else { id };
    let words: Vec<String> = name
        .split(['-', '_', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
        })
        .collect();
    if words.is_empty() || id == "unknown" { "the app".into() } else { words.join(" ") }
}

#[cfg(test)]
mod tests {
    use super::tidy;

    #[test]
    fn unlisted_apps_still_get_a_readable_name() {
        for (id, name) in [
            ("foot", "Foot"),
            ("com.mitchellh.ghostty", "Ghostty"),
            ("t3-code", "T3 Code"),
            ("safari.app", "Safari"),
            ("chrome-mail.example.com__-default", "mail.example.com"),
            ("unknown", "the app"),
            ("", "the app"),
        ] {
            assert_eq!(tidy(id), name, "{id}");
        }
    }
}
