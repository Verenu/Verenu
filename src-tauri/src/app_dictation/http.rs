//! `/v1/dictation/*`. Handlers stay outside the agent request gate, so a long poll
//! never holds up a stop.
use super::{AppSession, CancelReason, StartError};
use crate::{agent_api::Agent, app_access::Grant, media::audio::MAX_RECORDING_SECONDS};
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::time::Duration;

const MAX_WAIT_MS: u64 = 25_000;
const MAX_SITE_LEN: usize = 253;

pub(crate) fn routes() -> Router<Agent> {
    Router::new()
        .route("/v1/dictation/ready", post(ready))
        .route("/v1/dictation/start", post(start))
        .route("/v1/dictation/status", post(status))
        .route("/v1/dictation/stop", post(stop))
        .route("/v1/dictation/cancel", post(cancel))
}

pub(crate) struct ApiError(StatusCode, Value);

impl ApiError {
    pub(crate) fn new(status: StatusCode, code: &str, message: &str) -> Self {
        Self(status, json!({"error": message, "code": code}))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

impl From<StartError> for ApiError {
    fn from(error: StartError) -> Self {
        match error {
            StartError::Busy => {
                Self::new(StatusCode::CONFLICT, "busy", "Another dictation is running")
            }
            StartError::NotReady(reason) => Self(
                StatusCode::CONFLICT,
                json!({"error": "Verenu cannot record now", "code": "not_ready", "reason": reason.as_str()}),
            ),
            StartError::Revoked => Self::new(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "This app no longer has access",
            ),
            StartError::Internal => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Verenu could not start recording",
            ),
        }
    }
}

type Reply = Result<Response, ApiError>;

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(body).map_err(|_| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "The request body is not valid",
        )
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    site: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Poll {
    session: uuid::Uuid,
    since: Option<u64>,
    #[serde(default)]
    wait_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    session: uuid::Uuid,
}

fn is_site(site: &str) -> bool {
    let (host, port) = site
        .split_once(':')
        .map_or((site, None), |(host, port)| (host, Some(port)));
    site.len() <= MAX_SITE_LEN
        && !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        && port.is_none_or(|port| {
            port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|port| port > 0)
        })
}

fn owned(agent: &Agent, grant: &Grant, id: uuid::Uuid) -> Result<AppSession, ApiError> {
    super::find(agent.app(), &grant.id, id).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "There is no such dictation",
        )
    })
}

async fn ready(State(agent): State<Agent>, headers: HeaderMap, body: Bytes) -> Reply {
    agent.dictation_grant(&headers)?;
    parse::<Ready>(&body)?;
    let app = agent.app().clone();
    let readiness = tokio::task::spawn_blocking(move || super::readiness(&app))
        .await
        .map_err(|_| ApiError::from(StartError::Internal))?;
    let mut reply =
        json!({"version": 1, "ready": readiness.is_ok(), "busy": super::is_busy(agent.app())});
    if let Err(reason) = readiness {
        reply["reason"] = reason.as_str().into();
    }
    Ok(Json(reply).into_response())
}

async fn start(State(agent): State<Agent>, headers: HeaderMap, body: Bytes) -> Reply {
    let grant = agent.dictation_grant(&headers)?;
    let request: Start = parse(&body)?;
    if request.site.as_deref().is_some_and(|site| !is_site(site)) {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "The site must be a bare host name",
        ));
    }
    // Spawned, so a client that disconnects now still gets a supervised session.
    let session = tokio::spawn(super::start(agent.app().clone(), grant, request.site))
        .await
        .map_err(|_| StartError::Internal)??;
    Ok(Json(json!({
        "version": 1,
        "session": session.id().to_string(),
        "state": session.status().state(),
        "max_seconds": MAX_RECORDING_SECONDS,
    }))
    .into_response())
}

async fn status(State(agent): State<Agent>, headers: HeaderMap, body: Bytes) -> Reply {
    let grant = agent.dictation_grant(&headers)?;
    let request: Poll = parse(&body)?;
    if request.wait_ms > MAX_WAIT_MS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "wait_ms must be 25000 or less",
        ));
    }
    let session = owned(&agent, &grant, request.session)?;
    Ok(Json(
        session
            .poll(request.since, Duration::from_millis(request.wait_ms))
            .await,
    )
    .into_response())
}

async fn stop(State(agent): State<Agent>, headers: HeaderMap, body: Bytes) -> Reply {
    let grant = agent.dictation_grant(&headers)?;
    let session = owned(&agent, &grant, parse::<Target>(&body)?.session)?;
    super::stop(agent.app(), &session);
    Ok(Json(session.status()).into_response())
}

async fn cancel(State(agent): State<Agent>, headers: HeaderMap, body: Bytes) -> Reply {
    let grant = agent.dictation_grant(&headers)?;
    let session = owned(&agent, &grant, parse::<Target>(&body)?.session)?;
    super::cancel(agent.app(), &session, CancelReason::ByApp);
    Ok(Json(session.status()).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_a_bare_host_name() {
        for good in [
            "chatgpt.com",
            "localhost:5173",
            "xn--bcher-kva.example",
            "127.0.0.1",
        ] {
            assert!(is_site(good), "{good}");
        }
        let long = "a".repeat(MAX_SITE_LEN + 1);
        for bad in [
            "",
            ":80",
            "https://chatgpt.com",
            "chatgpt.com/path",
            "ChatGPT.com",
            "a b",
            "a.example:",
            "a.example:0",
            "a.example:99999",
            "a.example:+80",
            "a:1:2",
            "bücher.example",
            &long,
        ] {
            assert!(!is_site(bad), "{bad}");
        }
    }

    #[test]
    fn requests_follow_the_contract() {
        assert!(parse::<Ready>(b"{}").is_ok());
        assert!(parse::<Start>(b"{}").is_ok_and(|start| start.site.is_none()));
        assert!(parse::<Start>(br#"{"site":"chatgpt.com","text":"x"}"#).is_err());
        let id = uuid::Uuid::new_v4();
        let poll = parse::<Poll>(format!(r#"{{"session":"{id}"}}"#).as_bytes())
            .ok()
            .unwrap();
        assert_eq!((poll.session, poll.since, poll.wait_ms), (id, None, 0));
        let error = parse::<Target>(br#"{"session":"not-an-id"}"#)
            .err()
            .unwrap();
        assert_eq!(
            (error.0, &error.1["code"]),
            (StatusCode::BAD_REQUEST, &json!("invalid"))
        );
    }
}
