//! Bridge routes for `VerenuDictateActivity`, which dictates for another Android app.
//! Kotlin asks Android who the caller is and sends a digest of its package and signer.
use crate::{
    app_access::{self, AppAccess, Digest, Grant, NewGrant},
    app_dictation::{self, CancelReason, StartError},
};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::AppHandle;

const MAX_STATUS_WAIT: Duration = Duration::from_secs(1);

type Answer = Result<Value, Refusal>;

#[derive(Debug, PartialEq)]
pub(super) struct Refusal {
    pub(super) code: &'static str,
    pub(super) reason: Option<&'static str>,
}

const fn refuse(code: &'static str) -> Refusal {
    Refusal { code, reason: None }
}

fn text<'a>(body: &'a Value, field: &str) -> &'a str {
    body.get(field).and_then(Value::as_str).unwrap_or("")
}

fn caller(body: &Value) -> Result<Digest, Refusal> {
    let hex = text(body, "app");
    let mut digest = Digest::default();
    if hex.len() != digest.len() * 2 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(refuse("invalid"));
    }
    for (byte, pair) in digest.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        let pair = std::str::from_utf8(pair).map_err(|_| refuse("invalid"))?;
        *byte = u8::from_str_radix(pair, 16).map_err(|_| refuse("invalid"))?;
    }
    Ok(digest)
}

fn granted(access: &AppAccess, digest: &Digest) -> Option<Grant> {
    access.get(digest).filter(|grant| grant.allows(app_access::DICTATION))
}

fn approve(access: &AppAccess, digest: Digest, name: &str) -> Result<(), String> {
    access
        .insert(NewGrant {
            digest,
            name: name.to_owned(),
            kind: app_access::KIND_ANDROID_APP,
            scopes: vec![app_access::DICTATION.to_owned()],
            lifetime: None,
        })
        .map(|_| ())
}

/// The name to show and store: the app's label, or its package name if the label could mislead.
fn display_name(label: &str, package: &str) -> String {
    let length = package.chars().count();
    let package = match length.checked_sub(40) {
        None | Some(0) => package.to_owned(),
        Some(extra) => format!("…{}", package.chars().skip(extra + 1).collect::<String>()),
    };
    [label, &package]
        .into_iter()
        .find_map(|name| app_access::clean_name(name, app_access::KIND_ANDROID_APP))
        .unwrap_or_else(|| "Unnamed app".into())
}

/// `None` for a path that is not ours.
pub(super) async fn handle(app: Option<&AppHandle>, path: &str, body: &Value) -> Option<Answer> {
    let action = path.strip_prefix("/v1/app-dictation/")?;
    Some(answer(app, action, body).await)
}

async fn answer(app: Option<&AppHandle>, action: &str, body: &Value) -> Answer {
    let digest = caller(body)?;
    let app = app.ok_or(refuse("internal"))?;
    let access = app_access::store(app).map_err(|_| refuse("internal"))?;
    let grant = granted(&access, &digest);
    match action {
        "check" => {
            let ready = {
                let app = app.clone();
                tokio::task::spawn_blocking(move || app_dictation::readiness(&app)).await.map_err(|_| refuse("internal"))?
            };
            Ok(json!({
                "name": display_name(text(body, "name"), text(body, "package")),
                "approved": grant.is_some(),
                "ready": ready.is_ok(),
                "reason": ready.err().map(|reason| reason.as_str()),
            }))
        }
        "approve" => {
            approve(&access, digest, text(body, "name")).map_err(|error| {
                log::warn!("android app dictation: approval not saved: {error}");
                refuse("internal")
            })?;
            app_access::emit_changed(app);
            Ok(json!({}))
        }
        "start" => {
            let grant = grant.ok_or(refuse("permission_required"))?;
            if app_dictation::is_busy(app) {
                return Err(refuse("busy"));
            }
            // Picks the user's Context for the calling app.
            super::bridge::set_dictation_target(text(body, "package"), "");
            access.touch(&digest);
            let session = app_dictation::start(app.clone(), grant, None).await.map_err(|error| match error {
                StartError::Busy => refuse("busy"),
                StartError::NotReady(reason) => Refusal { code: "not_ready", reason: Some(reason.as_str()) },
                StartError::Revoked => refuse("revoked"),
                StartError::Internal => refuse("internal"),
            })?;
            Ok(json!({ "session": session.id().to_string() }))
        }
        "status" | "stop" => {
            let grant = grant.ok_or(refuse("revoked"))?;
            let session = uuid::Uuid::parse_str(text(body, "session"))
                .ok()
                .and_then(|id| app_dictation::find(app, &grant.id, id))
                .ok_or(refuse("not_found"))?;
            if action == "stop" {
                app_dictation::stop(app, &session);
                return Ok(json!({}));
            }
            let wait = Duration::from_millis(body.get("waitMs").and_then(Value::as_u64).unwrap_or(0)).min(MAX_STATUS_WAIT);
            let status = session.poll(body.get("since").and_then(Value::as_u64), wait).await;
            serde_json::to_value(status).map_err(|_| refuse("internal"))
        }
        "cancel" => {
            if let Some(grant) = grant {
                app_dictation::cancel_owned_by(app, &grant.id, CancelReason::ByUser);
            }
            Ok(json!({}))
        }
        _ => Err(refuse("not_found")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDatabase(std::path::PathBuf);

    impl Drop for TempDatabase {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn access() -> (TempDatabase, AppAccess) {
        let file = TempDatabase(std::env::temp_dir().join(format!("verenu-android-access-{}.db", uuid::Uuid::new_v4())));
        let access = AppAccess::open(&file.0).unwrap();
        (file, access)
    }

    #[test]
    fn a_caller_is_a_full_sha256_digest() {
        assert_eq!(caller(&json!({ "app": "0f".repeat(32) })), Ok([15; 32]));
        for bad in [json!({}), json!({ "app": "0f" }), json!({ "app": "zz".repeat(32) }), json!({ "app": "é".repeat(32) })] {
            assert_eq!(caller(&bad), Err(refuse("invalid")), "{bad}");
        }
    }

    #[test]
    fn approval_covers_one_signer_and_only_dictation() {
        let (_file, access) = access();
        assert!(granted(&access, &[1; 32]).is_none());
        approve(&access, [1; 32], "Notes").unwrap();
        let grant = granted(&access, &[1; 32]).unwrap();
        assert!(!grant.allows("metadata") && !grant.allows("history_text"));
        assert!(granted(&access, &[2; 32]).is_none());
        let listed = serde_json::to_value(access.list()).unwrap();
        assert_eq!((&listed[0]["kind"], &listed[0]["name"], &listed[0]["persistent"]), (&json!("android_app"), &json!("Notes"), &json!(true)));
        access.revoke_id(&grant.id, |_| {}).unwrap();
        assert!(granted(&access, &[1; 32]).is_none());
    }

    #[test]
    fn approval_rejects_a_misleading_name() {
        let (_file, access) = access();
        assert!(approve(&access, [1; 32], "Notes\u{202E}").is_err());
        assert!(granted(&access, &[1; 32]).is_none());
    }

    #[test]
    fn a_misleading_label_gives_way_to_the_package_name() {
        assert_eq!(display_name("Timer Tabata", "com.example.timer"), "Timer Tabata");
        for label in ["", "Timer · Tabata", "Verenu", "V\u{435}renu Settings", "a\u{202E}b"] {
            assert_eq!(display_name(label, "com.example.timer"), "com.example.timer", "{label:?}");
        }
        let long = display_name("", &format!("com.{}.end", "a".repeat(80)));
        assert!(long.chars().count() == 40 && long.ends_with(".end"));
        let (_file, access) = access();
        for name in [long, display_name("Verenu", "com.example.verenu")] {
            approve(&access, [1; 32], &name).unwrap();
        }
    }

    #[test]
    fn other_paths_are_left_alone() {
        assert!(tauri::async_runtime::block_on(handle(None, "/v1/recording/start", &Value::Null)).is_none());
    }
}
