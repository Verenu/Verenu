//! The only place that builds api.verenu.com URLs.
//!
//! Debug builds (dev sessions, `tauri dev`, `cargo test`, native WebView tests)
//! and anything launched under CI get no URL, so they cannot send a request.
//! Callers answer with the same empty result the browser mocks give.

pub(crate) fn url(path: &str) -> Option<String> {
    if cfg!(any(test, debug_assertions)) || std::env::var_os("CI").is_some() {
        return None;
    }
    Some(format!("https://api.verenu.com{path}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn test_and_dev_builds_get_no_verenu_url() {
        assert_eq!(super::url("/v1/health"), None);
    }

    /// A URL written anywhere else would skip the guard above.
    #[test]
    fn no_other_source_file_spells_out_the_verenu_origin() {
        fn scan(directory: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan(&path, found);
                } else if std::fs::read_to_string(&path)
                    .is_ok_and(|text| text.contains(concat!("://", "api.verenu.com")))
                    && !path.ends_with("api/verenu.rs")
                {
                    found.push(path.display().to_string());
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = Vec::new();
        scan(&root.join("src"), &mut found);
        scan(&root.join("../src"), &mut found);
        assert!(found.is_empty(), "Use api::verenu::url instead: {found:?}");
    }
}
