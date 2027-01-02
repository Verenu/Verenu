use serde::{Deserialize, Serialize};

use super::verenu;

const PROVIDER_STATUS_PATH: &str = "/v1/provider-status";
const GLOBAL_MESSAGE_PATH: &str = "/v1/global-message";
const HEALTH_PATH: &str = "/v1/health";

const STATUS_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Deserialize)]
struct ProviderStatusEntry {
    id: String,
    name: String,
    status: String,
    #[serde(default)]
    severity: Option<String>,
    #[serde(rename = "showToUsers", default)]
    show_to_users: Option<bool>,
    #[serde(rename = "userMessage", default)]
    user_message: Option<String>,
    #[serde(rename = "detailsUrl", default)]
    details_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ProviderStatusResponse {
    #[serde(default)]
    providers: Vec<ProviderStatusEntry>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatusAlert {
    pub provider_id: String,
    pub provider_name: String,
    pub status: String,
    pub severity: String,
    pub message: String,
    pub details_url: String,
}

#[derive(Debug, Deserialize)]
struct GlobalMessageResponse {
    #[serde(default)]
    message: Option<GlobalMessage>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalMessage {
    pub message: String,
    #[serde(default)]
    pub show_to_users: bool,
    #[serde(default)]
    pub visible_until: Option<i64>,
}

fn filter_global_message(response: GlobalMessageResponse, now_ms: i64) -> Option<GlobalMessage> {
    response.message.filter(|message| {
        !message.message.trim().is_empty()
            && message
                .visible_until
                .is_none_or(|until| normalize_timestamp_millis(until) > now_ms)
    })
}

fn normalize_timestamp_millis(timestamp: i64) -> i64 {
    if timestamp.unsigned_abs() < 100_000_000_000 {
        timestamp.saturating_mul(1_000)
    } else {
        timestamp
    }
}

fn filter_alerts(
    providers: Vec<ProviderStatusEntry>,
    selected_providers: &[String],
) -> Vec<ProviderStatusAlert> {
    providers
        .into_iter()
        .filter(|p| {
            p.show_to_users.unwrap_or(false)
                && !p.status.eq_ignore_ascii_case("operational")
                && !p.status.eq_ignore_ascii_case("unknown")
                && selected_providers
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&p.id))
        })
        .map(|p| ProviderStatusAlert {
            provider_id: p.id,
            provider_name: p.name,
            status: p.status,
            severity: p.severity.unwrap_or_default(),
            message: p.user_message.unwrap_or_default(),
            details_url: p.details_url.unwrap_or_default(),
        })
        .collect()
}

fn request(url: String) -> reqwest::RequestBuilder {
    super::client::get()
        .get(url)
        .header("User-Agent", "verenu")
        .timeout(STATUS_REQUEST_TIMEOUT)
}

async fn fetch<T: serde::de::DeserializeOwned>(url: String) -> anyhow::Result<T> {
    Ok(request(url).send().await?.error_for_status()?.json().await?)
}

pub async fn fetch_relevant_alerts(
    selected_providers: &[String],
) -> anyhow::Result<Vec<ProviderStatusAlert>> {
    let _consent = crate::legal_consent::verenu_permit().await?;
    let Some(url) = verenu::url(PROVIDER_STATUS_PATH) else { return Ok(Vec::new()); };
    let response: ProviderStatusResponse = fetch(url).await?;

    Ok(filter_alerts(response.providers, selected_providers))
}

pub async fn fetch_raw() -> anyhow::Result<serde_json::Value> {
    let _consent = crate::legal_consent::verenu_permit().await?;
    let Some(url) = verenu::url(PROVIDER_STATUS_PATH) else {
        return Ok(serde_json::json!({ "note": "Test or dev build. Nothing was fetched." }));
    };
    fetch(url).await
}

pub async fn fetch_global_message() -> anyhow::Result<Option<GlobalMessage>> {
    let _consent = crate::legal_consent::verenu_permit().await?;
    let Some(url) = verenu::url(GLOBAL_MESSAGE_PATH) else { return Ok(None); };
    let response: GlobalMessageResponse = fetch(url).await?;

    Ok(filter_global_message(
        response,
        chrono::Utc::now().timestamp_millis(),
    ))
}

pub async fn check_health() -> bool {
    let Ok(_consent) = crate::legal_consent::verenu_permit().await else { return false; };
    let Some(url) = verenu::url(HEALTH_PATH) else { return false; };
    request(url).send().await.is_ok_and(|resp| resp.status().is_success())
}

#[cfg(test)]
mod tests {
    use super::{
        filter_alerts, filter_global_message, normalize_timestamp_millis, GlobalMessage,
        GlobalMessageResponse, ProviderStatusEntry, ProviderStatusResponse,
    };

    fn entry(id: &str, status: &str, show_to_users: bool) -> ProviderStatusEntry {
        ProviderStatusEntry {
            id: id.to_string(),
            name: format!("{id} name"),
            status: status.to_string(),
            severity: Some("low".to_string()),
            show_to_users: Some(show_to_users),
            user_message: Some(format!("{id} user message")),
            details_url: Some(format!("https://example.invalid/{id}")),
        }
    }

    #[test]
    fn responses_deserialize_when_optional_fields_are_missing_or_null() {
        for json in [
            r#"{"id":"google","name":"Google","status":"unknown"}"#,
            r#"{"id":"google","name":"Google","status":"unknown","severity":null,"showToUsers":null,"userMessage":null,"detailsUrl":null}"#,
        ] {
            let entry: ProviderStatusEntry = serde_json::from_str(json).expect(json);
            assert_eq!((entry.severity, entry.show_to_users, entry.user_message, entry.details_url), (None, None, None, None));
        }
        let response: ProviderStatusResponse = serde_json::from_str("{}").expect("missing providers key must not fail");
        assert!(response.providers.is_empty());
    }

    #[test]
    fn only_selected_flagged_broken_providers_alert() {
        let selected = ["groq".to_string(), "google".to_string()];
        for (id, status, show_to_users, alerts) in [
            ("groq", "degraded", true, true),
            ("GROQ", "degraded", true, true),
            ("groq", "degraded", false, false),
            ("groq", "operational", true, false),
            ("groq", "Operational", true, false),
            ("google", "UNKNOWN", true, false),
            ("openai", "degraded", true, false),
        ] {
            let found = filter_alerts(vec![entry(id, status, show_to_users), entry("groq", "operational", true)], &selected);
            let found: Vec<_> = found.iter().map(|alert| (alert.provider_id.as_str(), alert.status.as_str())).collect();
            assert_eq!(found, if alerts { vec![(id, status)] } else { vec![] }, "{id} {status} {show_to_users}");
        }
    }

    #[test]
    fn global_message_requires_content_and_non_expired_timestamp() {
        let message = GlobalMessage {
            message: "hello".to_string(),
            show_to_users: true,
            visible_until: Some(2_000_000_000_000),
        };
        let response = GlobalMessageResponse {
            message: Some(message.clone()),
        };
        assert_eq!(
            filter_global_message(response, 1_999_000_000_000)
                .unwrap()
                .message,
            "hello"
        );

        let hidden = GlobalMessageResponse {
            message: Some(GlobalMessage {
                show_to_users: false,
                ..message.clone()
            }),
        };
        assert_eq!(
            filter_global_message(hidden, 1_999_000_000_000)
                .unwrap()
                .message,
            "hello"
        );

        let expired = GlobalMessageResponse {
            message: Some(GlobalMessage {
                visible_until: Some(1_999),
                ..message
            }),
        };
        assert!(filter_global_message(expired, 2_000_000_000_000).is_none());
    }

    #[test]
    fn global_message_accepts_second_based_expiry_timestamps() {
        let response = || GlobalMessageResponse {
            message: Some(GlobalMessage {
                message: "hello".to_string(),
                show_to_users: true,
                visible_until: Some(2_000_000_002),
            }),
        };

        assert!(filter_global_message(response(), 2_000_000_001_999).is_some());
        assert!(filter_global_message(response(), 2_000_000_002_000).is_none());
    }

    #[test]
    fn timestamp_normalization_handles_i64_min_without_panicking() {
        assert_eq!(normalize_timestamp_millis(i64::MIN), i64::MIN);
    }
}
