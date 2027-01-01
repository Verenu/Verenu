use super::*;

#[tauri::command]
pub async fn save_api_key(app: AppHandle, provider: String, key: String) -> Result<(), String> {
    let _consent = if !key.trim().is_empty() {
        Some(crate::legal_consent::network_permit().await.map_err(|error| error.to_string())?)
    } else { None };
    let settings = store::settings_handle(&app)?;
    let expected = custom_endpoint(&settings.snapshot()?, &provider);
    let clearing = key.trim().is_empty();
    let (report_app, report_provider) = (app.clone(), provider.clone());
    let result = run_blocking("save_api_key", move || {
        with_custom_endpoint(&settings, &provider, expected.as_ref(), || {
            crate::data::credentials::save(&app, &provider, &key)
        })
    })
    .await;
    if !clearing {
        report_key_result(&report_app, &report_provider, if result.is_ok() { "saved" } else { "storage_failed" });
    }
    result
}

/// Sends only the provider name and the result category, never the key.
pub(crate) fn report_key_result(app: &AppHandle, provider: &str, result: &'static str) {
    let during_setup = crate::analytics::during_setup(app);
    crate::analytics::with(app, |analytics| analytics.api_key_checked(provider, result, during_setup));
}

#[tauri::command]
pub async fn delete_api_key(app: AppHandle, provider: String) -> Result<(), String> {
    let settings = store::settings_handle(&app)?;
    let expected = custom_endpoint(&settings.snapshot()?, &provider);
    run_blocking("delete_api_key", move || {
        with_custom_endpoint(&settings, &provider, expected.as_ref(), || {
            crate::data::credentials::delete_saved(&app, &provider)
        })
    })
    .await
}

pub(super) fn custom_endpoint(
    settings: &store::SettingsSnapshot,
    provider: &str,
) -> Option<crate::api::custom::CustomProvider> {
    crate::api::custom::parse_stored(settings.get(store::CUSTOM_PROVIDERS))
        .into_iter()
        .find(|p| p.id == provider)
}

pub(super) fn with_custom_endpoint<T>(
    settings: &store::SettingsHandle,
    provider: &str,
    expected: Option<&crate::api::custom::CustomProvider>,
    action: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if !crate::api::custom::is_custom_id(provider) {
        return action();
    }
    settings.with_snapshot(|current| {
        let current = custom_endpoint(current, provider);
        if !expected.zip(current.as_ref()).is_some_and(|(old, now)| {
            old.base_url == now.base_url && old.protocol == now.protocol && old.auth_header == now.auth_header
        }) {
            return Err("This provider endpoint changed or was removed. Save the key again for the current endpoint.".into());
        }
        action()
    })
}

#[tauri::command]
pub async fn get_api_key_status(app: AppHandle) -> Result<serde_json::Value, String> {
    use crate::data::{credentials, store};
    let customs = crate::api::custom::parse_stored(
        store::settings_snapshot(&app)?.get(store::CUSTOM_PROVIDERS),
    );
    run_blocking("get_api_key_status", move || {
        let mut status = serde_json::json!({
            "groq":       credentials::has(store::GROQ),
            "openai":     credentials::has(store::OPENAI),
            "google":     credentials::has(store::GOOGLE),
            "assemblyai": credentials::has(store::ASSEMBLYAI),
            "openrouter": credentials::has(store::OPENROUTER),
            "xai":        credentials::has(store::XAI),
        });
        for provider in customs {
            status[&provider.id] = serde_json::json!(
                crate::api::custom::native_credentials_available()
                    && credentials::has(&provider.id)
            );
        }
        Ok(status)
    })
    .await
}

#[derive(serde::Serialize)]
pub struct KeyValidationResult {
    pub ok: bool,
    pub status: String,
    pub message: String,
}

pub fn classify_validation_response(status: u16, body: &str) -> KeyValidationResult {
    if (200..300).contains(&status) {
        return KeyValidationResult {
            ok: true,
            status: "valid".to_string(),
            message: "Key verified.".to_string(),
        };
    }
    // A restricted key may hear and write without being allowed to list models, which is all this asked for.
    let body_lower = body.to_lowercase();
    if (status == 401 || status == 403) && (body_lower.contains("missing scope") || body_lower.contains("api.model.read")) {
        return KeyValidationResult {
            ok: false,
            status: "unknown".to_string(),
            message: "This key is not allowed to list models, so Verenu could not check it. Try a dictation to be sure.".to_string(),
        };
    }
    // Google and xAI answer a wrong key with a 400.
    let wrong_key = status == 400
        && ["api key not valid", "api_key_invalid", "incorrect api key"].iter().any(|sign| body_lower.contains(sign));
    if status == 401 || status == 403 || wrong_key {
        let message = match crate::api::classify_unauthorized_body(body) {
            crate::api::AuthErrorCategory::InvalidOrRevokedKey => {
                "This key looks invalid or revoked. Replace it with an active key from your provider account.".to_string()
            }
            crate::api::AuthErrorCategory::ScopeOrAccountRestriction => {
                "This key was rejected for account or model access. Check its permissions and your provider account's access to the selected model.".to_string()
            }
            crate::api::AuthErrorCategory::UnknownUnauthorized => {
                "The provider rejected this key. Check that you copied the full key from the correct provider account, then try again.".to_string()
            }
        };
        return KeyValidationResult {
            ok: false,
            status: "invalid".to_string(),
            message,
        };
    }
    KeyValidationResult {
        ok: false,
        status: "unknown".to_string(),
        message: format!(
            "The key could not be verified. {}",
            crate::api::user_facing_message(&format!("status={status}"))
        ),
    }
}

#[tauri::command]
pub async fn validate_api_key(
    app: AppHandle,
    provider: String,
    key: String,
) -> Result<KeyValidationResult, String> {
    let result = check_api_key(&app, &provider, &key).await;
    let status = match result.as_ref().map(|result| result.status.as_str()) {
        Ok("valid") => "valid",
        Ok("invalid") => "invalid",
        _ => "unverified",
    };
    report_key_result(&app, &provider, status);
    result
}

async fn check_api_key(app: &AppHandle, provider: &str, key: &str) -> Result<KeyValidationResult, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|error| error.to_string())?;
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Ok(KeyValidationResult {
            ok: false,
            status: "invalid".to_string(),
            message: "Key is empty.".to_string(),
        });
    }

    if crate::api::custom::is_custom_id(provider) {
        let customs = crate::api::custom::parse_stored(
            store::settings_snapshot(app)?.get(store::CUSTOM_PROVIDERS),
        );
        let custom = customs
            .iter()
            .find(|p| p.id == provider)
            .ok_or_else(|| "This provider was removed.".to_string())?;
        let wire = custom.wire();
        let response = wire
            .apply(wire.client().get(custom.models_url()), trimmed)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await;
        return Ok(match response {
            Ok(response) => classify_validation_response(response.status().as_u16(), ""),
            Err(_) => KeyValidationResult {
                ok: false,
                status: "unknown".into(),
                message:
                    "Could not reach this endpoint to verify the key. The key can still be saved."
                        .into(),
            },
        });
    }
    let client = crate::api::client::get();
    let request = match provider {
        store::ASSEMBLYAI => client
            .get("https://api.assemblyai.com/v2/transcript?limit=1")
            .header("authorization", trimmed),
        store::OPENROUTER => client
            .get("https://openrouter.ai/api/v1/key")
            .bearer_auth(trimmed),
        _ => match models_list_request(client, provider, trimmed, None) {
            Some(request) => request,
            None => return Err(format!("Unknown provider: {provider}")),
        },
    };

    let response = match request
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => {
            return Ok(KeyValidationResult {
                ok: false,
                status: "unknown".to_string(),
                message: "The provider could not be reached to verify this key. Check your internet connection and try verifying it again.".to_string(),
            })
        }
    };

    let status = response.status().as_u16();
    let body = response
        .text()
        .await
        .map_err(|_| "Couldn't read the provider response to verify the key.".to_string())?;
    Ok(classify_validation_response(status, &body))
}

const ASSEMBLYAI_MODELS: &[&str] = &[store::ASSEMBLYAI_SYNC_MODEL, store::ASSEMBLYAI_STT_MODEL, "universal-2"];

const GOOGLE_PAGE_SIZE: usize = 1000;
const GOOGLE_MAX_PAGES: usize = 20;

fn models_list_request(
    client: &reqwest::Client,
    provider: &str,
    key: &str,
    page_token: Option<&str>,
) -> Option<reqwest::RequestBuilder> {
    Some(match provider {
        store::GROQ => client
            .get("https://api.groq.com/openai/v1/models")
            .bearer_auth(key),
        store::OPENAI => client
            .get("https://api.openai.com/v1/models")
            .bearer_auth(key),
        store::XAI => client.get("https://api.x.ai/v1/models").bearer_auth(key),
        store::GOOGLE => {
            let mut request = client
                .get("https://generativelanguage.googleapis.com/v1beta/models")
                .header("x-goog-api-key", key)
                .query(&[("pageSize", GOOGLE_PAGE_SIZE.to_string())]);
            if let Some(token) = page_token {
                request = request.query(&[("pageToken", token)]);
            }
            request
        }
        _ => return None,
    })
}

/// `{"data":[{"id":"…"}]}` — Groq and OpenAI both speak the OpenAI shape.
pub fn parse_openai_models(body: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("Malformed model list: {e}"))?;
    openai_model_ids(&value)
}

fn openai_model_ids(list: &serde_json::Value) -> Result<Vec<String>, String> {
    let data = list
        .get("data")
        .and_then(|d| d.as_array())
        .ok_or_else(|| "Model list had no `data` array.".to_string())?;
    Ok(data
        .iter()
        .filter_map(|entry| entry.get("id").and_then(|id| id.as_str()))
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect())
}

pub fn parse_google_models_page(body: &str) -> Result<(Vec<String>, Option<String>), String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("Malformed model list: {e}"))?;
    let models = value
        .get("models")
        .and_then(|m| m.as_array())
        .ok_or_else(|| "Model list had no `models` array.".to_string())?;

    let ids = models
        .iter()
        .filter(|entry| {
            entry
                .get("supportedGenerationMethods")
                .and_then(|m| m.as_array())
                .is_none_or(|methods| {
                    methods
                        .iter()
                        .any(|m| m.as_str() == Some("generateContent"))
                })
        })
        .filter_map(|entry| entry.get("name").and_then(|n| n.as_str()))
        .map(|name| {
            name.strip_prefix("models/")
                .unwrap_or(name)
                .trim()
                .to_string()
        })
        .filter(|id| !id.is_empty())
        .collect();

    let next = value
        .get("nextPageToken")
        .and_then(|t| t.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string);

    Ok((ids, next))
}

fn dedupe(ids: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    ids.into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

#[tauri::command]
pub async fn list_provider_models(
    _app: AppHandle,
    provider: String,
) -> Result<Vec<String>, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|error| error.to_string())?;
    if provider == store::ASSEMBLYAI {
        return Ok(ASSEMBLYAI_MODELS.iter().map(|m| m.to_string()).collect());
    }
    if provider == store::LOCAL {
        return Err("Local models are not listed by a provider.".to_string());
    }
    if provider == store::OPENROUTER {
        let models = crate::api::openrouter::models().await.map_err(|_| format!("Couldn't reach {provider} to list models."))?;
        return Ok(dedupe(openai_model_ids(&models)?));
    }

    let key = crate::data::credentials::get(&provider);
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err(format!("No saved API key for {provider}."));
    }

    let client = crate::api::client::get();
    let mut ids: Vec<String> = Vec::new();
    let mut page_token: Option<String> = None;

    for page in 0..GOOGLE_MAX_PAGES {
        let request = models_list_request(client, &provider, &key, page_token.as_deref())
            .ok_or_else(|| format!("Unknown provider: {provider}"))?;

        let response = request
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|_| format!("Couldn't reach {provider} to list models."))?;

        let status = response.status().as_u16();
        let body = response.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err(format!(
                "{provider} returned status {status} listing models."
            ));
        }

        if provider != store::GOOGLE {
            ids.extend(parse_openai_models(&body)?);
            return Ok(dedupe(ids));
        }

        let (page_ids, next) = parse_google_models_page(&body)?;
        ids.extend(page_ids);
        match next {
            None => return Ok(dedupe(ids)),
            Some(token) => page_token = Some(token),
        }
        if page + 1 == GOOGLE_MAX_PAGES {
            return Err("Google model list did not finish paginating.".to_string());
        }
    }

    Err(format!("Could not finish listing {provider} models."))
}

#[cfg(test)]
mod model_list_tests {
    use super::*;

    #[test]
    fn parses_openai_shape() {
        let body =
            r#"{"object":"list","data":[{"id":"whisper-large-v3"},{"id":" gpt-4o "},{"id":""}]}"#;
        assert_eq!(
            parse_openai_models(body).unwrap(),
            vec!["whisper-large-v3".to_string(), "gpt-4o".to_string()]
        );
    }

    #[test]
    fn rejects_openai_body_without_data() {
        assert!(parse_openai_models(r#"{"error":"nope"}"#).is_err());
        assert!(parse_openai_models("not json").is_err());
    }

    #[test]
    fn strips_google_prefix_and_filters_methods() {
        let body = r#"{"models":[
            {"name":"models/gemini-3.7-flash","supportedGenerationMethods":["generateContent"]},
            {"name":"models/embedding-001","supportedGenerationMethods":["embedContent"]},
            {"name":"models/unknown-methods"}
        ]}"#;
        let (ids, next) = parse_google_models_page(body).unwrap();
        assert_eq!(
            ids,
            vec![
                "gemini-3.7-flash".to_string(),
                "unknown-methods".to_string()
            ]
        );
        assert!(next.is_none());
    }

    #[test]
    fn surfaces_google_next_page_token() {
        let body = r#"{"models":[{"name":"models/a","supportedGenerationMethods":["generateContent"]}],"nextPageToken":"tok"}"#;
        let (ids, next) = parse_google_models_page(body).unwrap();
        assert_eq!(ids, vec!["a".to_string()]);
        assert_eq!(next.as_deref(), Some("tok"));
    }

    #[test]
    fn treats_blank_page_token_as_last_page() {
        let body = r#"{"models":[{"name":"models/a"}],"nextPageToken":"  "}"#;
        assert!(parse_google_models_page(body).unwrap().1.is_none());
    }

    #[test]
    fn rejects_google_body_without_models() {
        assert!(parse_google_models_page(r#"{"error":"nope"}"#).is_err());
    }

    #[test]
    fn dedupes_accumulated_pages() {
        let ids = dedupe(vec!["a".into(), "b".into(), "a".into()]);
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);
    }
}
