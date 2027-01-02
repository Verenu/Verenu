//! Proves that a crash report holds a repository file, a line, and fixed text.
//! Each payload is compared whole, so any new or changed field fails here.

use super::crash_location::CrashMap;
use super::*;

const PERSONAL: [&str; 6] = [
    "sample person",
    "DICTATED_WORDS",
    "sk-live-API_KEY",
    "/home/sample",
    r"C:\Users\sample",
    "sample@example.com",
];

/// The complete request body a crash may produce, apart from random IDs.
#[allow(clippy::too_many_arguments)]
fn expected(name: &str, code: &str, domain: &str, lang: &str, callsite: &str, category: Option<&str>, file: &str, line: u32) -> Value {
    let kind = category.map(|category| format!(":{category}")).unwrap_or_default();
    let title = category.map(|category| format!("{name}: {category}")).unwrap_or_else(|| name.to_owned());
    let place = if line > 0 { format!("{file}:{line}") } else { file.to_owned() };
    let summary = format!("{title} ({place})");
    json!({
        "$exception_fingerprint": format!("verenu:{domain}:{code}:{callsite}{kind}:{file}:{line}"),
        "$issue_name": summary,
        "$issue_description": format!("Verenu {domain} error: {summary}"),
        "$exception_level": "fatal",
        "$exception_list": [{
            "type": format!("Verenu.{name}"),
            "value": summary,
            "mechanism": { "handled": false, "synthetic": false },
            "stacktrace": { "type": "raw", "frames": [{
                "platform": "custom",
                "lang": lang,
                "filename": file,
                "function": callsite,
                "lineno": line,
                "in_app": true
            }] }
        }],
        "error_domain": domain,
        "error_code": code,
        "error_category": category.unwrap_or("none"),
        "error_stage": "unknown",
        "error_severity": "fatal",
        "handled": false,
        "recovered": false,
        "recovery_method": "none",
        "run_id": null,
        "error_callsite": callsite,
        "error_file": file,
        "error_line": line,
        "analytics_schema_version": SCHEMA_VERSION,
        "identity_schema_version": IDENTITY_SCHEMA_VERSION,
        "platform": std::env::consts::OS,
        "os_version": environment::os_version(),
        "arch": std::env::consts::ARCH,
        "app_version": env!("CARGO_PKG_VERSION"),
        "first_seen_version": env!("CARGO_PKG_VERSION"),
        "build_channel": if cfg!(debug_assertions) { "debug" } else { "release" },
        "release_channel": environment::release_channel(),
        "$ip": "0.0.0.0",
        "$geoip_disable": true,
        "$process_person_profile": false,
    })
}

fn expected_panic(file: &str, line: u32) -> Value {
    expected("backend_panic", "backend_panic", "backend", "rust", "panic_hook", None, file, line)
}

/// Checks a queued request against `expected`, allowing only random IDs and a time besides.
#[track_caller]
fn assert_exact(mut body: Value, expected: Value) {
    let text = body.to_string();
    for personal in PERSONAL {
        assert!(!text.contains(personal), "{personal} was sent: {text}");
    }
    let envelope = body.as_object_mut().unwrap();
    assert_eq!(envelope.remove("event"), Some(json!("$exception")));
    assert!(Uuid::parse_str(envelope.remove("uuid").unwrap().as_str().unwrap()).is_ok());
    assert!(chrono::DateTime::parse_from_rfc3339(envelope.remove("timestamp").unwrap().as_str().unwrap()).is_ok());
    assert!(Uuid::parse_str(envelope.remove("distinct_id").unwrap().as_str().unwrap()).is_ok());
    let mut properties = envelope.remove("properties").unwrap();
    assert!(envelope.is_empty(), "unexpected envelope fields: {envelope:?}");
    for id in ["analytics_session_id", "$session_id"] {
        let id = properties.as_object_mut().unwrap().remove(id).unwrap();
        assert!(Uuid::parse_str(id.as_str().unwrap()).is_ok());
    }
    assert_eq!(properties, expected);
}

fn offline(dir: &std::path::Path) -> Analytics {
    Analytics::with_transport(AnalyticsState::Enabled, dir.to_owned(), "http://127.0.0.1:1", "public-token")
}

fn queued(dir: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("analytics_queue.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["body"].take())
        .collect()
}

/// Runs one report through the real boundary and returns the request bodies.
fn sent(report: impl FnOnce(&Analytics)) -> Vec<Value> {
    let dir = std::env::temp_dir().join(format!("verenu-crash-{}", Uuid::new_v4()));
    let analytics = offline(&dir);
    report(&analytics);
    analytics.transport.save();
    let bodies = queued(&dir);
    analytics.set_state(AnalyticsState::OptedOut);
    let _ = std::fs::remove_dir_all(dir);
    bodies
}

/// The sign-in with GitHub is in no event, no crash report, and no line about a crash.
#[test]
fn a_github_sign_in_is_in_no_request() {
    use crate::data::store;
    let without = tests::settings(&[(store::GITHUB_USERNAME, json!("octo-fixture"))]);
    let with = tests::settings(&[
        (store::GITHUB_USERNAME, json!("octo-fixture")),
        (store::GITHUB_SIGN_IN, json!({ "account": "octo-fixture", "reason": "login_expired", "revoked": false })),
        (store::GITHUB_COMMIT_CACHE, json!({ "source": "signed_in", "username": "octo-fixture", "daily": [{ "day": "2026-01-01", "commits": 79_193 }] })),
    ]);
    assert_eq!(setting_facts(&with), setting_facts(&without));
    let bodies = sent(|analytics| {
        analytics.app_launched(&with, 0);
        analytics.settings_changed(&without, &with);
        analytics.settings_snapshot(&with, 0, "app_launched");
        analytics.capture_panic(CrashLocation::from_rust_path("src/github_login/mod.rs", 1));
    });
    assert!(bodies.len() >= 3 && !bodies.iter().any(|body| body["event"] == "setting_changed"), "{bodies:?}");
    for body in &bodies {
        let text = body.to_string().replace("src-tauri/src/github_login/mod.rs", "");
        for private in ["octo", "github", "79193", "login_expired", "sign_in"] { assert!(!text.contains(private), "{private}: {text}"); }
    }
}

#[test]
fn a_panic_sends_only_its_repository_file_and_line() {
    let cases = [
        // What Cargo records for this crate on each platform.
        ("src/pipeline/mod.rs", "src-tauri/src/pipeline/mod.rs"),
        (r"src\pipeline\mod.rs", "src-tauri/src/pipeline/mod.rs"),
        (r"vendor\tauri-runtime-wry-2.11.4\src\lib.rs", "src-tauri/vendor/tauri-runtime-wry-2.11.4/src/lib.rs"),
        // Outside the repository.
        ("/home/sample/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/serde_json-1.0.1/src/value/index.rs", ""),
        (r"C:\Users\sample\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\tokio-1.0.0\src\lib.rs", ""),
        ("/rustc/0123456789abcdef/library/core/src/option.rs", ""),
        (r"/rustc/0123456789abcdef\library\core\src\option.rs", ""),
        // An absolute path to our own source still names the person.
        ("/home/sample/Verenu/src-tauri/src/lib.rs", ""),
        (r"C:\Users\sample\Verenu\src-tauri\src\lib.rs", ""),
        ("C:/Users/sample/Verenu/src-tauri/src/lib.rs", ""),
        (r"\\server\sample\src\lib.rs", ""),
        (r"\\?\C:\Users\sample\src\lib.rs", ""),
        ("/Users/sample/Verenu/src/lib.rs", ""),
        // Shapes that only look relative.
        ("../../home/sample/src/lib.rs", ""),
        (r"src\..\..\sample\lib.rs", ""),
        ("src/../../sample/lib.rs", ""),
        ("src//home/sample/lib.rs", ""),
        ("src/.sample/lib.rs", ""),
        ("src/C:/Users/sample/lib.rs", ""),
        ("sample/src/lib.rs", ""),
        ("src/sample person.rs", ""),
        ("src/lib.rs: DICTATED_WORDS", ""),
        ("src/lib.rs\nDICTATED_WORDS.rs", ""),
        ("src/secrets.txt", ""),
        ("<anon>", ""),
        ("", ""),
    ];
    for (recorded, file) in cases {
        let mut bodies = sent(|analytics| analytics.capture_panic(CrashLocation::from_rust_path(recorded, 42)));
        assert_eq!(bodies.len(), 1, "{recorded}");
        let (file, line) = if file.is_empty() { ("outside_repo", 0) } else { (file, 42) };
        assert_exact(bodies.remove(0), expected_panic(file, line));
    }
    let long = format!("src/{}.rs", "a".repeat(500));
    assert_eq!(CrashLocation::from_rust_path(&long, 1), CrashLocation::OutsideRepo);
    assert_exact(sent(|analytics| analytics.capture_panic(CrashLocation::from_panic(None))).remove(0), expected_panic("unknown", 0));
}

/// A location built by hand still passes the check that runs on send.
#[test]
fn an_unchecked_location_is_replaced_when_sent() {
    for file in ["/home/sample/lib.rs", r"C:\Users\sample\lib.rs", "DICTATED_WORDS", "src/sk-live-API_KEY"] {
        let location = CrashLocation::Source { file: file.to_owned(), line: 9 };
        assert_exact(sent(|analytics| analytics.capture_panic(location)).remove(0), expected_panic("outside_repo", 0));
    }
}

#[test]
fn every_source_file_in_the_repository_can_be_named() {
    fn walk(dir: &std::path::Path, root: &std::path::Path, extensions: &[&str], count: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, extensions, count);
            } else if path.extension().is_some_and(|extension| extensions.iter().any(|known| extension == *known)) {
                let file = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                assert_eq!(CrashLocation::Source { file: file.clone(), line: 1 }.parts(), (file.as_str(), 1));
                *count += 1;
            }
        }
    }
    let tauri = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = tauri.parent().unwrap();
    let mut count = 0;
    walk(&tauri.join("src"), root, &["rs"], &mut count);
    walk(&root.join("src"), root, &["ts", "svelte"], &mut count);
    assert!(count > 300, "only {count} files checked");
}

const CHILD_DIR: &str = "VERENU_CRASH_TEST_DIR";
const CHILD_CASE: &str = "VERENU_CRASH_TEST_CASE";

/// Not a test of its own: `real_panics_reach_the_queue_without_their_message`
/// runs it in a separate process, because a panic hook is process-wide.
#[test]
#[ignore = "run by real_panics_reach_the_queue_without_their_message"]
fn crash_child() {
    let (Ok(dir), Ok(case)) = (std::env::var(CHILD_DIR), std::env::var(CHILD_CASE)) else { return };
    let analytics = offline(std::path::Path::new(&dir));
    if case == "opted_out" {
        analytics.set_state(AnalyticsState::OptedOut);
    }
    analytics.install_panic_hook();
    if case == "dependency" {
        // Panics inside serde_json, whose recorded path is absolute.
        let mut value = json!("sample person said DICTATED_WORDS");
        value["sk-live-API_KEY"] = json!(1);
    }
    std::fs::write(std::path::Path::new(&dir).join("line"), (line!() + 1).to_string()).unwrap();
    panic!("{}", PERSONAL.join(" "));
}

#[test]
fn real_panics_reach_the_queue_without_their_message() {
    for case in ["own_source", "dependency", "opted_out"] {
        let dir = std::env::temp_dir().join(format!("verenu-crash-child-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "analytics::crash_tests::crash_child", "--ignored", "--nocapture"])
            .env(CHILD_DIR, &dir)
            .env(CHILD_CASE, case)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{case} did not panic");
        // The message was really there to leak.
        assert!(String::from_utf8_lossy(&output.stderr).contains("sk-live-API_KEY"), "{case}");
        let mut bodies = queued(&dir);
        match case {
            "own_source" => {
                let line = std::fs::read_to_string(dir.join("line")).unwrap().parse().unwrap();
                assert_eq!(bodies.len(), 1);
                assert_exact(bodies.remove(0), expected_panic("src-tauri/src/analytics/crash_tests.rs", line));
            }
            "dependency" => {
                assert_eq!(bodies.len(), 1);
                assert_exact(bodies.remove(0), expected_panic("outside_repo", 0));
            }
            _ => assert!(bodies.is_empty(), "sent while analytics is off"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn position(chunk: &str, line: u32, column: u32) -> BundlePosition {
    serde_json::from_value(json!({ "chunk": chunk, "line": line, "column": column })).unwrap()
}

/// One minified line: columns 1-10 are a library, 11-20 are App.svelte line 5,
/// and 21 onward are a path that must never be sent. Line 3 is errors.ts line 8.
fn crash_map() -> CrashMap {
    let map = json!({
        "files": ["", "src/App.svelte", "/home/sample/src/lib.ts", "src/lib/errors.ts"],
        "chunks": { "App-a1.js": [0, 0, 0, 0, 0, 10, 1, 5, 0, 10, 1, 1, 2, 4, 1, 2] }
    });
    CrashMap::parse(map.to_string().as_bytes()).unwrap()
}

#[test]
fn an_interface_crash_sends_only_the_file_and_line_from_the_map() {
    let cases = [
        (vec![position("App-a1.js", 1, 11)], "src/App.svelte", 5),
        (vec![position("App-a1.js", 1, 20)], "src/App.svelte", 5),
        (vec![position("App-a1.js", 3, 900)], "src/lib/errors.ts", 8),
        // Library code is skipped in favour of the caller.
        (vec![position("App-a1.js", 1, 3), position("App-a1.js", 1, 15)], "src/App.svelte", 5),
        (vec![position("App-a1.js", 1, 3)], "outside_repo", 0),
        (vec![position("App-a1.js", 1, 25)], "outside_repo", 0),
        (vec![position("sample person DICTATED_WORDS", 1, 11)], "unknown", 0),
        // Line 2, and line 3 before its first mapping, have no source of their own.
        (vec![position("App-a1.js", 2, 1)], "unknown", 0),
        (vec![position("App-a1.js", 3, 4)], "unknown", 0),
        (vec![position("App-a1.js", 0, 0)], "unknown", 0),
        (vec![], "unknown", 0),
    ];
    for (frames, file, line) in cases {
        let location = crash_map().locate(&frames);
        let mut bodies = sent(|analytics| {
            analytics.capture_frontend_exception("frontend_unhandled", false, "TypeError", location);
            // A class from outside the allowlist is dropped too.
            analytics.capture_frontend_exception("frontend_unhandled", false, "sample person", CrashLocation::Unknown);
        });
        assert_eq!(bodies.len(), 2);
        let wanted = |category, file, line| {
            expected("frontend_unhandled", "frontend_unhandled", "frontend", "javascript", "frontend_window", Some(category), file, line)
        };
        assert_exact(bodies.remove(0), wanted("TypeError", file, line));
        assert_exact(bodies.remove(0), wanted("other", "unknown", 0));
    }
}
