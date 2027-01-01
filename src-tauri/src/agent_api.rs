//! Opt-in local script API. Native command handlers remain the write boundary.
use crate::{
    app_dictation::{self, http::ApiError},
    app_access::{self, AppAccess, Digest as TokenDigest, NewGrant, DICTATION, SCOPES},
    commands,
    data::{db, store},
    native_host,
};
use axum::{
    extract::{DefaultBodyLimit, Query, Request as HttpRequest, State},
    http::{header::HOST, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    task::Poll,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone)]
pub(crate) struct Agent {
    app: AppHandle,
    identity: Arc<Identity>,
    access: AppAccess,
    approvals: Arc<Mutex<Approvals>>,
    gate: Arc<tokio::sync::Semaphore>,
}

/// Lets one request at a time change something.
#[cfg(lean_tray)]
struct Gate(Arc<tokio::sync::Semaphore>);

impl Agent {
    pub(crate) fn app(&self) -> &AppHandle {
        &self.app
    }

    pub(crate) fn dictation_grant(&self, headers: &HeaderMap) -> Result<app_access::Grant, ApiError> {
        if is_browser(headers) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "forbidden", "Forbidden"));
        }
        let is_environment_token = self.approvals.lock()
            .is_ok_and(|approvals| approvals.legacy_token.as_ref().is_some_and(|token| authenticated(headers, token)));
        dictation_grant(&self.access, headers, is_environment_token)
    }
}

fn dictation_grant(access: &AppAccess, headers: &HeaderMap, is_environment_token: bool) -> Result<app_access::Grant, ApiError> {
    let missing = || ApiError::new(StatusCode::FORBIDDEN, "permission_required", "The user has not allowed this app to dictate");
    if is_environment_token {
        return Err(missing());
    }
    let grant = bearer_grant(access, headers)
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", "Unauthorized"))?;
    if grant.allows(DICTATION) { Ok(grant) } else { Err(missing()) }
}

fn descriptor_path() -> std::path::PathBuf {
    crate::app_data_dir().join("agent-session.json")
}

/// Removes the descriptor on a normal exit, unless a newer Verenu already replaced it.
pub fn withdraw_discovery(app: &AppHandle) {
    if let Some(identity) = app.try_state::<Arc<Identity>>() {
        remove_own_descriptor(&descriptor_path(), &identity.instance);
    }
}

fn remove_own_descriptor(path: &std::path::Path, instance: &str) {
    let is_own = std::fs::read(path).ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|descriptor| descriptor["instance"] == instance);
    if is_own {
        let _ = std::fs::remove_file(path);
    }
}

/// Tells this run of Verenu apart from a program that took over its old port.
struct Identity {
    instance: String,
    secret: String,
}

/// Lets apps that found this run find its fresh copy at the same place, with the same secret.
#[cfg_attr(not(lean_tray), allow(dead_code))]
#[derive(serde::Deserialize, Serialize)]
pub(crate) struct Kept {
    port: u16,
    instance: String,
    secret: String,
    denied: VecDeque<TokenDigest>,
    /// The file that takes connections. Those that come in between wait for the next copy.
    #[serde(default)]
    listener: Option<i32>,
}

#[cfg_attr(not(lean_tray), allow(dead_code))]
struct Port(u16);

/// A second hold on what takes the connections.
#[cfg(lean_tray)]
struct Entrance(std::net::TcpListener);

#[cfg(lean_tray)]
impl Kept {
    /// Programs started from here do not get the port. None if there is no such file.
    pub(crate) fn keep_from_children(&self) -> Option<i32> {
        let number = self.listener.filter(|number| *number > 2)?;
        (unsafe { libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) } >= 0).then_some(number)
    }

    /// None if the file is not what it should be, so it has to be opened again.
    fn entrance(&self) -> Option<std::net::TcpListener> {
        use std::os::fd::{FromRawFd, IntoRawFd};
        let number = self.keep_from_children()?;
        unsafe {
            let listener = std::net::TcpListener::from_raw_fd(number);
            if listener.local_addr().is_ok_and(|address| address.port() == self.port && address.ip().is_loopback()) {
                return Some(listener);
            }
            // Whatever it is, it belongs to somebody else.
            let _ = listener.into_raw_fd();
            None
        }
    }
}

/// The token in the environment. The next copy must not find it once the user took its access away.
pub(crate) const TOKEN: &str = "VERENU_AGENT_TOKEN";
static REVOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(lean_tray)]
pub(crate) fn token_is_revoked() -> bool {
    REVOKED.load(std::sync::atomic::Ordering::Acquire)
}

/// What has to stay open for the next copy. Needs no lock.
#[cfg(lean_tray)]
pub(crate) fn kept_listener(app: &AppHandle) -> Option<i32> {
    use std::os::fd::AsRawFd;
    Some(app.try_state::<Entrance>()?.0.as_raw_fd())
}

/// `last` if this copy ends right after it. Whoever wants to change something then waits
/// until it is gone.
#[cfg(lean_tray)]
pub(crate) fn kept(app: &AppHandle, last: bool) -> Option<Kept> {
    let identity = app.try_state::<Arc<Identity>>()?;
    let approvals = app.try_state::<Arc<Mutex<Approvals>>>()?;
    let approvals = approvals.lock().ok()?;
    let kept = Kept {
        port: app.try_state::<Port>()?.0,
        instance: identity.instance.clone(),
        secret: identity.secret.clone(),
        denied: approvals.denied.clone(),
        listener: kept_listener(app),
    };
    if last {
        std::mem::forget(approvals);
    }
    Some(kept)
}

/// Asks the user nothing new until `ask_again`, or for good if this process turns into its
/// next copy. False while the user has a request to answer, or refused one a moment ago: the
/// limits on new requests count from there and must not start over.
#[cfg(lean_tray)]
pub(crate) fn stop_asking(app: &AppHandle) -> bool {
    let (Some(approvals), Some(gate)) = (app.try_state::<Arc<Mutex<Approvals>>>(), app.try_state::<Gate>()) else { return true };
    // A change that another program asked for has to end first. The next one is told to try again.
    let (Ok(mut approvals), Ok(permit)) = (approvals.lock(), gate.0.clone().try_acquire_owned()) else { return false };
    let stopped = approvals.stop(Instant::now());
    approvals.closed = stopped.then_some(permit);
    stopped
}

#[cfg(lean_tray)]
pub(crate) fn ask_again(app: &AppHandle) {
    if let Some(Ok(mut approvals)) = app.try_state::<Arc<Mutex<Approvals>>>().as_ref().map(|approvals| approvals.lock()) {
        approvals.stopped = false;
        approvals.closed = None;
    }
}

impl Identity {
    fn new() -> Self {
        Self { instance: uuid::Uuid::new_v4().to_string(), secret: native_host::hex(&rand::random::<[u8; 32]>()) }
    }

    /// Shows that this server can read the descriptor. `None` for a malformed nonce.
    fn proof(&self, nonce: &str) -> Option<String> {
        if !(16..=64).contains(&nonce.len()) || !nonce.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return None;
        }
        Some(native_host::server_proof(&self.secret, nonce))
    }

    /// Whether the caller can read the descriptor, which only this user's programs can.
    /// A browser app cannot, even when it removes the headers that give it away.
    fn proves_access(&self, token: &str, proof: &str) -> bool {
        is_same_secret(proof, &native_host::client_proof(&self.secret, token))
    }
}

/// Compares two strings of public length in constant time.
fn is_same_secret(given: &str, expected: &str) -> bool {
    given.len() == expected.len() && given.bytes().zip(expected.bytes()).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

fn publish_discovery(port: u16, identity: &Identity) -> anyhow::Result<()> {
    let path = descriptor_path();
    let descriptor = serde_json::to_vec(
        &json!({"version": 1, "port": port, "instance": identity.instance, "secret": identity.secret}),
    )?;
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let directory = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Missing agent directory"))?;
        native_host::check_private_directory(directory)?;
        anyhow::ensure!(
            !std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()),
            "Agent descriptor cannot be a symbolic link"
        );
        let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| -> anyhow::Result<()> {
            file.write_all(&descriptor)?;
            file.sync_all()?;
            std::fs::rename(&temp, &path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(temp);
        }
        result
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, descriptor)?;
        Ok(())
    }
}

const APPROVAL_LIFETIME: Duration = Duration::from_secs(120);
const DENIAL_WINDOW: Duration = Duration::from_secs(10 * 60);
const MAX_RECENT_REFUSALS: usize = 3;
const PROMPT_WINDOW: Duration = Duration::from_secs(60);
const MAX_RECENT_PROMPTS: usize = 3;
const MAX_REMEMBERED_DENIALS: usize = 64;

#[derive(Default)]
struct Approvals {
    pending: Option<Pending>,
    legacy_token: Option<String>,
    /// Tokens the user denied. They are not asked about again in this run.
    denied: VecDeque<TokenDigest>,
    /// When requests were denied, withdrawn or left to expire.
    refusals: VecDeque<Instant>,
    prompts: VecDeque<Instant>,
    /// This process turns into its next copy, which would not know of a new request.
    stopped: bool,
    /// Keeps changes away for as long.
    #[cfg(lean_tray)]
    closed: Option<tokio::sync::OwnedSemaphorePermit>,
}

struct Pending {
    /// Random, so an answer to one request never fits the next one for the same token.
    id: String,
    digest: TokenDigest,
    expires: Instant,
    persistent: bool,
    client: Option<Client>,
}

/// An app that asks for named access. An agent sends none and is asked to choose permissions.
#[derive(Clone, Serialize)]
pub struct Client {
    name: String,
    kind: &'static str,
    scopes: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum ApprovalError {
    AnotherPending,
    RateLimited,
}

impl Client {
    fn parse(value: Value) -> Option<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw { name: String, kind: String, scopes: Vec<String> }
        let raw: Raw = serde_json::from_value(value).ok()?;
        let kind = [app_access::KIND_APP, app_access::KIND_BROWSER_APP].into_iter().find(|kind| *kind == raw.kind)?;
        (raw.scopes == [DICTATION]).then_some(())?;
        Some(Self { name: app_access::clean_name(&raw.name)?, kind, scopes: raw.scopes })
    }
}

impl Approvals {
    #[cfg(lean_tray)]
    fn stop(&mut self, now: Instant) -> bool {
        self.expire(now);
        self.stopped = !(self.pending.is_some()
            || self.refusals.iter().any(|at| now.duration_since(*at) < DENIAL_WINDOW)
            || self.prompts.iter().any(|at| now.duration_since(*at) < PROMPT_WINDOW));
        self.stopped
    }

    fn request(&mut self, digest: TokenDigest, persistent: bool, client: Option<Client>, now: Instant) -> Result<(), ApprovalError> {
        self.expire(now);
        self.refusals.retain(|at| now.duration_since(*at) < DENIAL_WINDOW);
        self.prompts.retain(|at| now.duration_since(*at) < PROMPT_WINDOW);
        if self.refusals.len() >= MAX_RECENT_REFUSALS || self.denied.contains(&digest) {
            return Err(ApprovalError::RateLimited);
        }
        if self.stopped || self.pending.is_some() {
            return Err(ApprovalError::AnotherPending);
        }
        if self.prompts.len() >= MAX_RECENT_PROMPTS {
            return Err(ApprovalError::RateLimited);
        }
        self.prompts.push_back(now);
        self.pending = Some(Pending { id: uuid::Uuid::new_v4().to_string(), digest, expires: now + APPROVAL_LIFETIME, persistent, client });
        Ok(())
    }

    fn expire(&mut self, now: Instant) {
        if let Some(pending) = self.pending.take_if(|pending| pending.expires <= now) {
            self.refusals.push_back(pending.expires);
        }
    }

    fn withdraw(&mut self, digest: &TokenDigest, now: Instant) {
        self.expire(now);
        if self.pending.take_if(|pending| pending.digest == *digest).is_some() {
            self.refusals.push_back(now);
        }
    }

    /// Returns the grant to store when the user approved.
    fn respond(&mut self, id: &str, approve: bool, scopes: Option<Vec<String>>, now: Instant) -> Result<Option<NewGrant>, String> {
        let pending = self.pending.as_ref().ok_or("Request expired")?;
        if pending.expires <= now || pending.id != id {
            return Err("Request expired or changed".into());
        }
        let requested = pending.client.as_ref().map(|client| &client.scopes);
        let scopes = scopes.or_else(|| requested.cloned()).unwrap_or_default();
        if scopes.iter().any(|scope| !SCOPES.contains(&scope.as_str())) {
            return Err("Unknown agent permission".into());
        }
        if requested.is_some_and(|requested| scopes.iter().any(|scope| !requested.contains(scope))) {
            return Err("The app did not ask for this permission".into());
        }
        let pending = self.pending.take().ok_or("Request expired")?;
        if !approve {
            self.refusals.push_back(now);
            self.denied.push_back(pending.digest);
            if self.denied.len() > MAX_REMEMBERED_DENIALS {
                self.denied.pop_front();
            }
            return Ok(None);
        }
        let (name, kind) = pending.client.map_or((app_access::AGENT_NAME.into(), app_access::KIND_AGENT), |client| (client.name, client.kind));
        Ok(Some(NewGrant {
            digest: pending.digest,
            name,
            kind,
            scopes,
            lifetime: (!pending.persistent).then(|| Duration::from_secs(3600)),
        }))
    }
}

#[derive(Serialize)]
pub struct ApprovalRequest {
    code: String,
    id: String,
    persistent: bool,
    client: Option<Client>,
}

fn approval_code(hash: &TokenDigest) -> String {
    hash[..6].iter().map(|byte| format!("{byte:02X}")).collect()
}

fn digest(token: &str) -> TokenDigest {
    Sha256::digest(token.as_bytes()).into()
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

#[tauri::command]
pub fn agent_pending_request(app: AppHandle) -> Option<ApprovalRequest> {
    let state = app.try_state::<Arc<Mutex<Approvals>>>()?;
    let mut approvals = state.lock().ok()?;
    approvals.expire(Instant::now());
    approvals.pending.as_ref().map(|p| ApprovalRequest {
        code: approval_code(&p.digest),
        id: p.id.clone(),
        persistent: p.persistent,
        client: p.client.clone(),
    })
}

#[tauri::command]
pub fn agent_respond(app: AppHandle, id: String, approve: bool, scopes: Option<Vec<String>>) -> Result<(), String> {
    let state = app
        .try_state::<Arc<Mutex<Approvals>>>()
        .ok_or("Agent access unavailable")?;
    let mut approvals = state.lock().map_err(|_| "Agent access unavailable")?;
    if let Some(grant) = approvals.respond(&id, approve, scopes, Instant::now())? {
        app_access::store(&app)?.insert(grant)?;
        app_access::emit_changed(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn agent_revoke_all(app: AppHandle) -> Result<(), String> {
    let state = app
        .try_state::<Arc<Mutex<Approvals>>>()
        .ok_or("Agent access unavailable")?;
    let mut approvals = state.lock().map_err(|_| "Agent access unavailable")?;
    approvals.pending = None;
    approvals.legacy_token = None;
    REVOKED.store(true, std::sync::atomic::Ordering::Release);
    let deleted = app_access::store(&app)?.revoke_all(|| app_dictation::owner_revoked(&app, None));
    app_access::emit_changed(&app);
    deleted
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    command: String,
    #[serde(default = "empty_args")]
    args: Value,
}
fn empty_args() -> Value {
    json!({})
}

fn required_scopes(request: &Request) -> Vec<&'static str> {
    let mut scopes = Vec::new();
    match request.command.as_str() {
        "history.page" if request.args.get("include_text") == Some(&Value::Bool(true)) => scopes.extend(["metadata", "history_text"]),
        "save_setting" | "save_hotkey" | "set_autostart" | "delete_custom_provider" => scopes.push("settings_write"),
        "credentials.save" | "credentials.delete" => scopes.push("credentials"),
        "t3.connect" | "sync_set_device_name" | "sync_set_peer_address" | "sync_pair_connection" | "sync_start_pairing" | "sync_respond_to_pairing" | "sync_cancel_pairing" | "sync_remove_device" | "sync_now" | "sync_pair_again" | "sync_restart" | "sync_link_through" | "sync_decline_link" | "pull_t3_skills" | "select_t3_catalog" | "disconnect_t3" => scopes.push("integrations"),
        "create_context" | "duplicate_context" | "update_context" | "update_context_settings"
        | "context.patch_settings" | "context.set_pinned" | "save_context_if_unchanged" | "create_sub_app" | "assign_sub_app" | "delete_sub_app" | "update_context_color" | "set_context_pinned"
        | "delete_context" | "assign_context_target" | "remove_context_target"
        | "assign_context_website" | "remove_context_website" => scopes.push("context_write"),
        "create_dictionary_entry" | "edit_dictionary_entry" | "rename_dictionary_entry_global" | "remove_dictionary_entry"
        | "create_snippet" | "edit_snippet" | "remove_snippet"
        | "set_dictionary_context_assignment" | "set_snippet_context_assignment" | "move_dictionary_entry_to_context" | "move_dictionary_entry_by_term_to_context" | "move_snippet_entry_to_context" | "move_snippet_context_assignment" | "library.apply_delete" | "library.undo_delete" => scopes.push("library_write"),
        "diagnostics.snapshot" | "diagnostics.dictations" | "diagnostics.logs" | "diagnostics.top" | "diagnostics.retention" => scopes.push("diagnostics"),
        "test_cleanup_prompt" => scopes.push("provider_calls"),
        "describe" => {},
        "get_all_settings" | "get_setting" | "get_microphones" | "get_contexts"
        | "get_context_stats" | "get_context_targets" | "get_context_websites" | "get_sub_apps"
        | "get_dictionary" | "get_snippets" | "get_context_dictionary" | "get_context_snippets"
        | "get_dictionary_entry_contexts" | "get_snippet_entry_contexts" | "prompts.lint"
        | "history.page" | "history.report" | "history.usage" | "get_api_key_status" | "sync_get_status" | "get_t3_skills" | "library.usage" | "library.items" | "library.preview_delete" | "audit.page" => scopes.push("metadata"),
        _ => scopes.push("unsupported"),
    }
    if matches!(request.command.as_str(), "delete_context" | "remove_dictionary_entry" | "remove_snippet" | "edit_dictionary_entry" | "rename_dictionary_entry_global" | "edit_snippet" | "library.apply_delete" | "library.undo_delete" | "update_context_settings" | "save_context_if_unchanged" | "move_dictionary_entry_to_context" | "move_dictionary_entry_by_term_to_context" | "move_snippet_entry_to_context" | "move_snippet_context_assignment" | "credentials.save" | "assign_context_target" | "remove_context_target" | "assign_context_website" | "remove_context_website")
        || (request.command == "save_setting" && request.args.get("key").and_then(Value::as_str) == Some(store::HISTORY_RETENTION))
        || (request.command == "context.patch_settings" && request.args.get("settings").and_then(Value::as_object).is_some_and(|patch| patch.values().any(|value| value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty()))))
        || matches!(request.command.as_str(), "credentials.delete" | "delete_custom_provider" | "assign_sub_app" | "delete_sub_app" | "sync_remove_device" | "disconnect_t3")
        || (request.command == "update_context_color" && request.args.get("color").is_none_or(|value| value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty())))
        || (matches!(request.command.as_str(), "set_dictionary_context_assignment" | "set_snippet_context_assignment")
            && request.args.get("assigned") == Some(&Value::Bool(false)))
        || (request.command == "diagnostics.retention" && request.args.get("days") == Some(&json!(0)))
    {
        scopes.push("destructive");
    }
    if request.command == "diagnostics.retention" && request.args.get("days").is_some() {
        scopes.push("settings_write");
    }
    scopes
}

pub fn start(app: AppHandle) -> anyhow::Result<()> {
    // Taken over first, so whatever goes wrong from here on also closes the port.
    #[cfg(lean_tray)]
    let kept = crate::lean_tray::agents();
    #[cfg(not(lean_tray))]
    let kept: Option<Kept> = None;
    #[cfg(lean_tray)]
    let entrance = kept.as_ref().and_then(Kept::entrance);
    #[cfg(not(lean_tray))]
    let entrance = None;
    let access = app_access::store(&app).map_err(anyhow::Error::msg)?;
    let token = std::env::var(TOKEN).ok();
    let port: u16 = if let Some(ref token) = token {
        anyhow::ensure!(
            valid_token(token),
            "VERENU_AGENT_TOKEN must be 32 random bytes encoded as 64 hex characters"
        );
        let port = std::env::var("VERENU_AGENT_PORT")?.parse()?;
        anyhow::ensure!(port > 0, "VERENU_AGENT_PORT must be 1..65535");
        port
    } else {
        0
    };
    let bind = |port| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port));
    // Another program can have taken the port meanwhile. Then this run gets a new secret too.
    let kept = kept.and_then(|kept| entrance.or_else(|| bind(kept.port).ok()).map(|listener| (listener, kept)));
    let (listener, identity, denied) = match kept {
        Some((listener, kept)) => (listener, Identity { instance: kept.instance, secret: kept.secret }, kept.denied),
        None => (bind(port)?, Identity::new(), VecDeque::new()),
    };
    listener.set_nonblocking(true)?;
    let actual_port = listener.local_addr()?.port();
    #[cfg(lean_tray)]
    let entrance = Entrance(listener.try_clone()?);
    let listener = {
        let _runtime = tauri::async_runtime::handle().inner().enter();
        LimitedListener::new(tokio::net::TcpListener::from_std(listener)?, MAX_CONNECTIONS, IDLE_LIMIT)
    };
    app.manage(Port(actual_port));
    let identity = Arc::new(identity);
    publish_discovery(actual_port, &identity)?;
    app.manage(identity.clone());
    let approvals = Arc::new(Mutex::new(Approvals { legacy_token: token, denied, ..Default::default() }));
    app.manage(approvals.clone());
    // Last, so a server that could not start leaves nothing open.
    #[cfg(lean_tray)]
    app.manage(entrance);
    let gate = Arc::new(tokio::sync::Semaphore::new(1));
    #[cfg(lean_tray)]
    app.manage(Gate(gate.clone()));
    let state = Agent {
        app,
        identity,
        access,
        approvals,
        gate,
    };
    tauri::async_runtime::spawn(async move {
        let routes = Router::new()
            .route("/v1/invoke", post(invoke))
            .route("/v1/status", get(status).post(status))
            .route("/v1/authorize", post(authorize))
            .route("/v1/authorization-status", post(authorization_status))
            .route("/v1/revoke", post(revoke))
            .merge(app_dictation::http::routes())
            .layer(DefaultBodyLimit::max(64 * 1024))
            .layer(middleware::from_fn_with_state(actual_port, require_loopback_host))
            .with_state(state);
        if axum::serve(listener, routes).await.is_err() {
            log::error!("Agent API stopped");
        }
    });
    Ok(())
}

/// Stops a website from reaching the API through DNS rebinding.
async fn require_loopback_host(State(port): State<u16>, request: HttpRequest, next: Next) -> Response {
    if !is_loopback_host(request.headers(), port) {
        return (StatusCode::FORBIDDEN, Json(json!({"error":"Forbidden","code":"forbidden"}))).into_response();
    }
    next.run(request).await
}

fn is_loopback_host(headers: &HeaderMap, port: u16) -> bool {
    let mut hosts = headers.get_all(HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else { return false };
    host.to_str().ok().and_then(|host| host.rsplit_once(':')).is_some_and(|(name, given)| {
        given == port.to_string() && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
    })
}

#[derive(Deserialize)]
struct StatusQuery {
    nonce: Option<String>,
}

async fn status(State(agent): State<Agent>, headers: HeaderMap, Query(query): Query<StatusQuery>) -> (StatusCode, Json<Value>) {
    if is_browser(&headers) {
        return (StatusCode::FORBIDDEN, Json(json!({"error":"Forbidden","code":"forbidden"})));
    }
    let mut reply = json!({"version":1, "instance":agent.identity.instance});
    if let Some(nonce) = query.nonce {
        let Some(proof) = agent.identity.proof(&nonce) else {
            return (StatusCode::BAD_REQUEST, Json(json!({"error":"The nonce must be 16 to 64 lowercase hex characters","code":"invalid"})));
        };
        reply["proof"] = proof.into();
    }
    (StatusCode::OK, Json(reply))
}

/// Accepts a new connection only while fewer than this many are open, so that a local
/// program cannot use up Verenu's file descriptors.
const MAX_CONNECTIONS: usize = 64;
/// Closes a silent connection, so that idle ones cannot use up the limit for good. Longer
/// than the slowest answer, which is a 60 second `/v1/invoke`.
const IDLE_LIMIT: Duration = Duration::from_secs(90);

struct LimitedListener {
    listener: tokio::net::TcpListener,
    permits: Arc<tokio::sync::Semaphore>,
    idle_limit: Duration,
}

impl LimitedListener {
    fn new(listener: tokio::net::TcpListener, limit: usize, idle_limit: Duration) -> Self {
        Self { listener, permits: Arc::new(tokio::sync::Semaphore::new(limit)), idle_limit }
    }
}

impl axum::serve::Listener for LimitedListener {
    type Io = LimitedStream;
    type Addr = std::net::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let permit = self.permits.clone().acquire_owned().await.ok();
        let (stream, address) = axum::serve::Listener::accept(&mut self.listener).await;
        (LimitedStream { stream, idle: Box::pin(tokio::time::sleep(self.idle_limit)), idle_limit: self.idle_limit, _permit: permit }, address)
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.listener.local_addr()
    }
}

struct LimitedStream {
    stream: tokio::net::TcpStream,
    idle: Pin<Box<tokio::time::Sleep>>,
    idle_limit: Duration,
    _permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

impl LimitedStream {
    /// Restarts the idle limit after progress, and fails the connection once it runs out.
    fn check_idle<T>(&mut self, cx: &mut std::task::Context<'_>, progress: Poll<std::io::Result<T>>) -> Poll<std::io::Result<T>> {
        if progress.is_ready() {
            let deadline = tokio::time::Instant::now() + self.idle_limit;
            self.idle.as_mut().reset(deadline);
        } else if self.idle.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()));
        }
        progress
    }
}

impl AsyncRead for LimitedStream {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let progress = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.check_idle(cx, progress)
    }
}

impl AsyncWrite for LimitedStream {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        let progress = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.check_idle(cx, progress)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authorization {
    token: String,
    #[serde(default, rename = "persistent")]
    _persistent: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessRequest {
    token: String,
    #[serde(default)]
    persistent: bool,
    client: Option<Value>,
    #[serde(default)]
    proof: String,
}

fn is_browser(headers: &HeaderMap) -> bool {
    headers.contains_key("origin") || headers.contains_key("sec-fetch-site")
}

async fn authorize(
    State(agent): State<Agent>,
    headers: HeaderMap,
    Json(request): Json<AccessRequest>,
) -> (StatusCode, Json<Value>) {
    if is_browser(&headers) || !valid_token(&request.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Unauthorized","code":"unauthorized"})),
        );
    }
    if !agent.identity.proves_access(&request.token, &request.proof) {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"The request has no valid proof. Update the app or the Verenu skill that sent it","code":"forbidden"})),
        );
    }
    let hash = digest(&request.token);
    let client = match request.client.map(Client::parse) {
        Some(None) => return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"The client needs a readable name, a known kind and the dictation scope","code":"invalid"})),
        ),
        client => client.flatten(),
    };
    {
        let Ok(mut approvals) = agent.approvals.lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":"Unavailable"})),
            );
        };
        if agent.access.get(&hash).is_some() {
            return (StatusCode::CONFLICT, Json(json!({"error":"Token already has access"})));
        }
        if agent.access.is_full() {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({"error":"Too many active agents"})),
            );
        }
        match approvals.request(hash, request.persistent, client, Instant::now()) {
            Ok(()) => {}
            Err(ApprovalError::AnotherPending) => return (
                StatusCode::CONFLICT,
                Json(json!({"error":"Another approval is pending","code":"busy"})),
            ),
            Err(ApprovalError::RateLimited) => return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({"error":"Verenu is not asking the user again now","code":"rate_limited"})),
            ),
        }
    }
    crate::app_setup::show_main_window(&agent.app);
    let _ = agent.app.emit("verenu:agent-request", ());
    (
        StatusCode::OK,
        Json(json!({"code":approval_code(&hash), "expires_in_seconds":APPROVAL_LIFETIME.as_secs()})),
    )
}

async fn authorization_status(
    State(agent): State<Agent>,
    headers: HeaderMap,
    Json(request): Json<Authorization>,
) -> (StatusCode, Json<Value>) {
    if is_browser(&headers) || !valid_token(&request.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Unauthorized"})),
        );
    }
    let hash = digest(&request.token);
    let Ok(approvals) = agent.approvals.lock() else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error":"Unavailable"})),
        );
    };
    let status = if agent.access.get(&hash).is_some() {
        "approved"
    } else if approvals
        .pending
        .as_ref()
        .is_some_and(|p| p.digest == hash && p.expires > Instant::now())
    {
        "pending"
    } else {
        "denied_or_expired"
    };
    (StatusCode::OK, Json(json!({"status":status})))
}

async fn revoke(
    State(agent): State<Agent>,
    headers: HeaderMap,
    Json(request): Json<Authorization>,
) -> (StatusCode, Json<Value>) {
    if is_browser(&headers) || !valid_token(&request.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Unauthorized"})),
        );
    }
    if let Ok(mut approvals) = agent.approvals.lock() {
        let hash = digest(&request.token);
        approvals.withdraw(&hash, Instant::now());
        let deleted = agent.access.revoke(&hash, |id| {
            app_dictation::owner_revoked(&agent.app, Some(id));
            app_access::emit_changed(&agent.app);
        });
        if let Err(error) = deleted {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": error, "code": "internal"})));
        }
    } else { return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error":"Unavailable"}))); }
    (StatusCode::OK, Json(json!({"revoked":true})))
}

fn authenticated(headers: &HeaderMap, token: &str) -> bool {
    if is_browser(headers) {
        return false;
    }
    let Some(value) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return false;
    };
    is_same_secret(value, token)
}

fn bearer_grant(access: &AppAccess, headers: &HeaderMap) -> Option<app_access::Grant> {
    let token = headers.get("authorization")?.to_str().ok()?.strip_prefix("Bearer ")?;
    if !valid_token(token) {
        return None;
    }
    let digest = digest(token);
    let grant = access.get(&digest)?;
    access.touch(&digest);
    Some(grant)
}

fn spawn_with_permit<F, T>(
    permit: tokio::sync::OwnedSemaphorePermit,
    future: F,
) -> tokio::task::JoinHandle<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    tokio::spawn(async move {
        let _permit = permit;
        future.await
    })
}

/// An app approved for dictation gets nothing else, not even commands without a permission.
fn is_dictation_only(scopes: &[String]) -> bool {
    matches!(scopes, [scope] if scope == DICTATION)
}

async fn invoke(
    State(agent): State<Agent>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let grant = (!is_browser(&headers)).then(|| agent.approvals.lock().ok()).flatten().and_then(|approvals| {
            if approvals.legacy_token.as_ref().is_some_and(|token| authenticated(&headers, token)) {
                Some((SCOPES.iter().filter(|scope| **scope != DICTATION).map(|scope| (*scope).to_string()).collect::<Vec<_>>(), "environment-grant".to_string()))
            } else {
                bearer_grant(&agent.access, &headers).map(|grant| (grant.scopes, grant.id))
            }
        });
    let Some((scopes, actor_id)) = grant else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "Unauthorized"})),
        );
    };
    let request: Request = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "Expected {command, args} JSON"})),
            )
        }
    };
    let required = required_scopes(&request);
    if is_dictation_only(&scopes) || required.iter().any(|scope| !scopes.iter().any(|granted| granted == scope)) {
        return (StatusCode::FORBIDDEN, Json(json!({"error": "Agent access does not include the permission required for this operation"})));
    }
    let Ok(permit) = agent.gate.clone().try_acquire_owned() else {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "Agent API busy; retry after the current request"})),
        );
    };
    // Keep the permit inside the spawned task: timeout or client disconnect must
    // not allow another request to overlap a still-running blocking mutation.
    let app = agent.app.clone();
    let is_write = required.iter().any(|scope| matches!(*scope, "settings_write" | "context_write" | "library_write" | "credentials" | "integrations"));
    let changes_contexts = required.contains(&"context_write");
    let task = spawn_with_permit(permit, async move {
        if !is_write {
            return dispatch(&app, request).await;
        }
        let target = ["id", "contextId", "context_id", "dictionaryId", "snippetId"]
            .iter().find_map(|key| request.args.get(*key).and_then(Value::as_i64));
        let db = app.state::<crate::DbHandle>().inner().clone();
        let db_for_start = db.clone();
        let command = request.command.clone();
        let audit_id = tokio::task::spawn_blocking(move || db::begin_agent_change(&db_for_start, &command, target, &actor_id))
            .await.map_err(|_| "Audit worker unavailable".to_string())?
            .map_err(|_| "Could not start the agent change audit".to_string())?;
        let result = dispatch(&app, request).await;
        if result.is_ok() && changes_contexts {
            let _ = app.emit("verenu:context-updated", ());
        }
        let succeeded = result.is_ok();
        tokio::task::spawn_blocking(move || db::finish_agent_change(&db, audit_id, succeeded))
            .await.map_err(|_| "Audit outcome unavailable; read state before retrying".to_string())?
            .map_err(|_| "Audit outcome unavailable; read state before retrying".to_string())?;
        result
    });
    match tokio::time::timeout(Duration::from_secs(60), task).await {
        Ok(Ok(Ok(value))) => (StatusCode::OK, Json(json!({"version": 1, "result": value}))),
        // Native errors can contain user input. Returned only to the explicitly
        // authorized local caller, never written to ordinary transport logs.
        Ok(Ok(Err(error))) => (StatusCode::BAD_REQUEST, Json(json!({"error": error}))),
        Ok(Err(_)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "Agent request failed"}))),
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(
                json!({"error": "Timed out; mutation outcome uncertain. Read state before retrying."}),
            ),
        ),
    }
}

pub(crate) const WRITABLE_SETTINGS: &[&str] = &[
    store::MUTE_AUDIO,
    store::MICROPHONE_DEVICE,
    store::NOISE_REDUCTION,
    store::ECHO_CANCELLATION,
    store::DUCK_AUDIO,
    store::DUCK_TARGET,
    store::DUCK_FADE_DOWN_MS,
    store::DUCK_FADE_UP_MS,
    store::DUCK_FADE_DOWN_CURVE,
    store::DUCK_FADE_UP_CURVE,
    store::CLEANUP_ENABLED,
    store::CONTEXTUAL_CAPS,
    store::AUTO_SPACING,
    store::CONTEXTUAL_FORMATTING,
    store::CAPS_LOCK_UPPERCASE,
    store::AUTO_LEARN_ENABLED,
    store::PAUSE_MEDIA_DURING_DICTATION,
    store::PLAY_START_STOP_SOUNDS,
    store::SOUND_EFFECTS_VOLUME,
    store::MIC_GAIN,
    store::TRANSCRIPTION_PROVIDER,
    store::TRANSCRIPTION_MODEL,
    store::TRANSCRIPTION_LANGUAGE,
    store::CLEANUP_PROVIDER,
    store::CLEANUP_MODEL,
    store::CLEANUP_PROMPT_OVERRIDE,
    store::HISTORY_RETENTION,
    store::VOICE_COMMANDS_ENABLED,
    store::SEND_PHRASE_ENABLED,
    store::SEND_PHRASE,
    store::CUSTOM_PROVIDERS,
    store::MODEL_SELECTION_MODE,
    store::TRANSCRIPTION_MODELS_BY_PROVIDER,
    store::CLEANUP_MODELS_BY_PROVIDER,
    store::TRANSCRIPTION_DEFAULT_MODEL,
    store::CLEANUP_DEFAULT_MODEL,
    store::TRANSCRIPTION_FALLBACK_MODELS,
    store::CLEANUP_FALLBACK_MODELS,
    store::DUAL_TRANSCRIPTION_ENABLED,
    store::CLEANUP_CACHE_ENABLED,
    store::SUB_APP_CAPTURE_HOTKEY,
    store::LINUX_CANCEL_KEY,
    store::LINUX_HANDSFREE_KEY,
    store::DEFAULT_TONE,
    store::CLEANUP_INTENSITY,
    store::MIC_MUTE_BUTTON_DICTATION,
    store::EXCLUSIVE_MIC,
    store::AUTO_LEARN_EVENT_MODE,
    store::APPEARANCE_MODE,
    store::ACCENT_COLOR,
    store::CUSTOM_THEME,
    store::CUSTOM_THEMES,
    store::INTERFACE_FONT,
    store::NIGHTLY_ART_ENABLED,
    store::PILL_EDGE,
    store::ANDROID_PILL_POSITION,
    store::ANDROID_PILL_DOCK_POSITION,
    store::ANDROID_PILL_COVER_KEYBOARD_MIC,
    store::ANDROID_PILL_HIDE_OFFLINE,
    store::ADVANCED_MODEL_UI,
    store::STYLE_PROMPT_INSTRUCTIONS,
    store::BETA_UPDATES_ENABLED,
    store::ANALYTICS_ENABLED,
    store::VERENU_SERVICE_CHECKS_ENABLED,
    store::GITHUB_USERNAME,
    store::LOCAL_MODEL_MEMORY_POLICY,
    store::CLIPBOARD_PHRASE_ENABLED,
    store::CLIPBOARD_PHRASE,
    store::LEGACY_FEATURES_ENABLED,
    store::SYNC_ENABLED,
    store::SYNC_MUTING_ENABLED,
    store::SYNC_MUTE_ALLOWED,
    store::SYNC_PAUSE_MEDIA,
];

// One registry generates argument discovery and dispatch. Calling the existing
// native handlers preserves validation, database transactions and runtime effects.
macro_rules! native_commands {
    ($mode:ident, $app:ident, $request:ident, $( $name:ident { $( $field:ident : $ty:ty ),* $(,)? } ),* $(,)?) => {
        native_commands!(@$mode, $app, $request, $( $name { $( $field : $ty ),* } ),*)
    };
    (@describe, $app:ident, $request:ident, $( $name:ident { $( $field:ident : $ty:ty ),* } ),*) => {{
        let entries = vec![$(json!({"command": stringify!($name), "arguments": { $( camel_case(stringify!($field)): stringify!($ty) ),* },
            "argument_schema": { "type": "object", "properties": { $( camel_case(stringify!($field)): argument_schema(stringify!($ty)) ),* },
                "required": Vec::<(String, &str)>::from([$( (camel_case(stringify!($field)), stringify!($ty)) ),*]).into_iter().filter_map(|(field, ty)| (!ty.replace(' ', "").starts_with("Option<")).then_some(field)).collect::<Vec<_>>(),
                "additionalProperties": false } })),*];
        entries
    }};
    (@dispatch, $app:ident, $request:ident, $( $name:ident { $( $field:ident : $ty:ty ),* } ),*) => {
        match $request.command.as_str() {
            $(stringify!($name) => {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase", deny_unknown_fields)]
                struct Args { $( $field: $ty ),* }
                let args: Args = serde_json::from_value($request.args).map_err(|e| e.to_string())?;
                let Args { $( $field ),* } = args;
                serde_json::to_value(commands::$name($app.clone(), $( $field ),*).await?).map_err(|e| e.to_string())
            }),*
            _ => Err("Unsupported command; use describe".into())
        }
    };
}

fn argument_schema(ty: &str) -> Value {
    let compact = ty.replace(' ', "");
    let (inner, optional) = compact.strip_prefix("Option<").and_then(|s| s.strip_suffix('>'))
        .map_or((compact.as_str(), false), |s| (s, true));
    if inner == "db::ExpectedSnippet" {
        let schema = json!({"type":"object", "properties": {"trigger":{"type":"string"}, "expansion":{"type":"string"}, "instructions":{"type":"string"}}, "required":["trigger","expansion","instructions"], "additionalProperties":false});
        return if optional { json!({"anyOf":[schema,{"type":"null"}]}) } else { schema };
    }
    if inner == "db::ExpectedDictionaryEntry" {
        let schema = json!({"type":"object", "properties":{"term":{"type":"string"},"mistake":{"type":["string","null"]},"replacement_confidence":{"type":["string","null"],"enum":["low","default","high",null]}},"required":["term"],"additionalProperties":false});
        return if optional { json!({"anyOf":[schema,{"type":"null"}]}) } else { schema };
    }
    let kind = match inner {
        "String" => "string",
        "bool" => "boolean",
        "i64" => "integer",
        _ => return json!({}),
    };
    if optional { json!({"type": [kind, "null"]}) } else { json!({"type": kind}) }
}

fn camel_case(field: &str) -> String {
    let mut parts = field.split('_');
    let mut result = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            result.extend(first.to_uppercase());
            result.extend(chars);
        }
    }
    result
}

fn additional_command_schemas() -> Value {
    let object = |properties: Value, required: Vec<&str>| json!({"type":"object","properties":properties,"required":required,"additionalProperties":false});
    let empty = object(json!({}), vec![]);
    let date = json!({"type":"string","format":"date","description":"UTC date in YYYY-MM-DD form"});
    let range = object(json!({"start":date,"end":date}), vec!["start","end"]);
    let item = json!({"type":"object","properties":{"kind":{"enum":["dictionary","snippet"]},"uuid":{"type":"string","format":"uuid"}},"required":["kind","uuid"],"additionalProperties":false});
    let items = json!({"type":"array","minItems":1,"maxItems":100,"uniqueItems":true,"items":item});
    json!({
        "get_microphones":empty, "diagnostics.snapshot":empty, "library.usage":empty, "library.items":empty,
        "history.report":range, "history.usage":range, "diagnostics.top":range,
        "history.page":object(json!({"start":date,"end":date,"after_id":{"type":"integer","default":0},"limit":{"type":"integer","minimum":1,"maximum":500,"default":100},"include_text":{"type":"boolean","default":false}}),vec!["start","end"]),
        "audit.page":object(json!({"limit":{"type":["integer","null"],"minimum":1,"maximum":500,"default":100}}),vec![]),
        "diagnostics.retention":object(json!({"days":{"type":["integer","null"],"minimum":0,"maximum":365}}),vec![]),
        "diagnostics.dictations":object(json!({"limit":{"type":["integer","null"],"minimum":1,"maximum":100,"default":20},"since_ms":{"type":["integer","null"],"minimum":0},"problems_only":{"type":"boolean","default":false}}),vec![]),
        "diagnostics.logs":object(json!({"since_ms":{"type":["integer","null"],"minimum":0},"until_ms":{"type":["integer","null"],"minimum":0},"subsystem":{"type":["string","null"]},"level":{"enum":["error","warn","info","debug","trace",null]},"limit":{"type":["integer","null"],"minimum":1,"maximum":1000}}),vec![]),
        "prompts.lint":object(json!({"template":{"type":"string"},"intensity":{"type":["string","null"]},"tone":{"type":["string","null"]}}),vec!["template"]),
        "save_setting":object(json!({"key":{"type":"string","enum":WRITABLE_SETTINGS},"value":{"description":"See writable_setting_schemas for the selected key"},"expected":{"type":"object"}}),vec!["key","value","expected"]),
        "context.patch_settings":object(json!({"contextId":{"type":"integer"},"expected":{"type":"object","description":"Complete object returned by get_contexts"},"settings":{"type":"object","properties":{"icon":{"type":["string","null"]},"tone":{"type":["string","null"]},"cleanupIntensity":{"type":["string","null"]},"customInstructions":{"type":["string","null"]},"contextualFormattingOverride":{"type":["boolean","null"]},"sendPhraseOverride":{"type":["boolean","null"],"description":"Whether the send phrase works here. null follows Everywhere, then send_phrase_enabled."},"pasteInChunks":{"type":"boolean"}},"additionalProperties":false}}),vec!["contextId","expected","settings"]),
        "library.preview_delete":object(json!({"items":items}),vec!["items"]),
        "library.apply_delete":object(json!({"items":items,"basis":{"type":"string"},"request_id":{"type":"string","format":"uuid"}}),vec!["items","basis","request_id"]),
        "library.undo_delete":object(json!({"request_id":{"type":"string","format":"uuid"}}),vec!["request_id"])
    })
}

macro_rules! registry {
    ($mode:ident, $app:ident, $request:ident) => {
        native_commands!($mode, $app, $request,
            get_all_settings {}, get_setting { key: String },
            test_cleanup_prompt { provider: String, model: String, template: String, intensity: Option<String>, tone: Option<String> },
            get_contexts {},
            create_context { name: String, icon: Option<String>, tone: Option<String>, cleanup_intensity: Option<String>, custom_instructions: Option<String>, contextual_formatting_disabled: Option<bool>, contextual_formatting_override: Option<bool>, paste_in_chunks: Option<bool> },
            duplicate_context { context_id: i64 },
            save_context_if_unchanged { original: db::Context, updated: db::Context },
            delete_context { context_id: i64 },
            get_context_stats { context_id: i64 }, get_context_targets { context_id: Option<i64> },
            assign_context_target { context_id: i64, executable: String, app_name: Option<String>, developer: Option<String> },
            remove_context_target { context_id: i64, executable: String },
            get_context_websites { context_id: Option<i64> },
            assign_context_website { context_id: i64, domain: String }, remove_context_website { context_id: i64, domain: String },
            rename_dictionary_entry_global { id: i64, term: String, expected_term: String },
            get_context_dictionary { context_id: i64 }, get_context_snippets { context_id: i64 },
            get_dictionary {},
            create_dictionary_entry { term: String, mistake: Option<String>, context_id: Option<i64> },
            edit_dictionary_entry { id: i64, term: String, mistake: Option<String>, context_id: Option<i64>, expected: Option<db::ExpectedDictionaryEntry>, replacement_confidence: Option<String> },
            remove_dictionary_entry { id: i64, context_id: Option<i64> },
            move_dictionary_entry_to_context { dictionary_id: i64, source_context_id: i64, target_context_id: i64 },
            get_dictionary_entry_contexts { term: String },
            move_dictionary_entry_by_term_to_context { term: String, context_id: i64 },
            set_dictionary_context_assignment { context_id: i64, dictionary_id: i64, assigned: bool },
            get_snippets {},
            create_snippet { trigger: String, expansion: String, instructions: String, context_id: Option<i64> },
            edit_snippet { id: i64, trigger: String, expansion: String, instructions: String, expected: Option<db::ExpectedSnippet> },
            remove_snippet { id: i64 },
            get_snippet_entry_contexts { trigger: String },
            move_snippet_entry_to_context { trigger: String, context_id: i64, edit: Option<db::SnippetMoveEdit> },
            set_snippet_context_assignment { context_id: i64, snippet_id: i64, assigned: bool },
            move_snippet_context_assignment { source_id: i64, target_id: i64, snippet_id: i64 },
            get_sub_apps {},
            create_sub_app { executable: String, app_name: Option<String>, label: String, icon: Option<String>, title_pattern: String, match_mode: String },
            assign_sub_app { id: i64, context_id: Option<i64> }, delete_sub_app { id: i64 },
            get_api_key_status {}, delete_custom_provider { provider: String },
            sync_get_status {}, sync_set_device_name { name: String },
            sync_set_peer_address { device_uuid: String, address: String },
            sync_pair_connection { details: String }, sync_start_pairing { device_uuid: String },
            sync_respond_to_pairing { code: String, approve: bool }, sync_cancel_pairing {},
            sync_remove_device { device_uuid: String }, sync_now { device_uuid: Option<String> }, sync_pair_again { device_uuid: String }, sync_restart {},
            sync_link_through { device_uuid: String }, sync_decline_link { device_uuid: String },
            get_t3_skills {}, pull_t3_skills { force: Option<bool> },
            select_t3_catalog { catalog_id: String }, disconnect_t3 {}
        )
    };
}

async fn dispatch(app: &AppHandle, request: Request) -> Result<Value, String> {
    if !request.args.is_object() {
        return Err("args must be an object".into());
    }
    if matches!(
        request.command.as_str(),
        "describe" | "get_microphones" | "diagnostics.snapshot"
    ) && request
        .args
        .as_object()
        .is_some_and(|args| !args.is_empty())
    {
        return Err("This command does not accept arguments".into());
    }
    if request.command == "describe" {
        let mut native = registry!(describe, app, request);
        native.push(json!({"command": "save_hotkey", "arguments": {"keys": "Vec<String>", "expected": "raw hotkey value from get_setting"}}));
        native.push(json!({"command": "set_autostart", "arguments": {"enabled": "bool", "expected": "raw autostart_enabled value from get_setting"}}));
        for entry in &mut native {
            if matches!(entry["command"].as_str(), Some("edit_dictionary_entry" | "edit_snippet")) {
                entry["arguments"]["expected"] = json!("required original editable fields");
                let schema = &mut entry["argument_schema"];
                schema["required"].as_array_mut().unwrap().push(json!("expected"));
                let expected = &mut schema["properties"]["expected"];
                *expected = expected["anyOf"][0].clone();
            }
        }
        return Ok(
            json!({"version": 1, "native_commands": native,
            "argument_naming": "Native command fields use camelCase; optional fields may be omitted. edit_dictionary_entry and edit_snippet require expected snapshots. Use context.patch_settings for partial edits or save_context_if_unchanged for replacements.",
            "writable_settings": WRITABLE_SETTINGS,
            "writable_setting_schemas": WRITABLE_SETTINGS.iter().filter_map(|key| commands::settings::agent_setting_schema(key).map(|schema| ((*key).to_string(), schema))).collect::<serde_json::Map<String, Value>>(),
            "additional_command_schemas": additional_command_schemas(),
            "permissions": {
                "available": SCOPES,
                "description": "Metadata reads, history text, settings writes, Context writes, library writes, destructive changes, diagnostics and provider calls are separately granted. Some operations require more than one permission.",
                "additional_destructive_permission": "Deletes, library edits, Context settings replacement or clearing, application and website assignment changes, history retention changes, and clearing diagnostics require destructive access in addition to the relevant write permission."
            },
            "additional_commands": {
                "save_setting": {"key": "writable setting", "value": "native validated JSON", "expected": "object mapping affected keys to values read with get_setting; contextual_formatting_enabled also requires contextual_caps_enabled and auto_spacing_enabled; on Linux duck_target requires duck_audio and mute_audio, and duck_audio requires mute_audio"},
                "credentials.save": {"provider": "string", "key": "secret; supply through private stdin"},
                "credentials.delete": {"provider": "string"},
                "t3.connect": {"pairingLink": "private pairing link; supply through stdin"},
                "context.patch_settings": {"contextId": "integer", "expected": "original Context returned by get_contexts", "settings": "object: icon, tone, cleanupIntensity, customInstructions, contextualFormattingOverride, sendPhraseOverride, pasteInChunks; omitted fields are preserved, null clears nullable fields"},
                "context.set_pinned": {"contextId": "integer", "pinned": "boolean", "expected": "original Context returned by get_contexts"},
                "get_microphones": {}, "diagnostics.snapshot": {"description": "Start here when something is wrong. `problems` lists what Verenu found, with the next step for each"},
                "diagnostics.dictations": {"description": "What happened to each recent dictation, newest first, without its text", "limit": "1..100 (default 20)", "since_ms": "optional inclusive UTC milliseconds", "problems_only": "boolean, default false"},
                "diagnostics.logs": {"since_ms": "optional inclusive UTC milliseconds", "until_ms": "optional exclusive UTC milliseconds", "subsystem": "optional substring", "level": "optional exact level: error, warn, info, debug, trace", "limit": "1..1000 (default 200); newest matches"},
                "prompts.lint": {"template": "string", "intensity": "optional string", "tone": "optional string"},
                "history.report": {"start": "YYYY-MM-DD UTC inclusive", "end": "YYYY-MM-DD UTC exclusive"},
                "history.usage": {"start": "YYYY-MM-DD UTC inclusive", "end": "YYYY-MM-DD UTC exclusive"},
                "library.usage": {"coverage": "Local mechanical matches only; zero does not prove non-use"},
                "library.items": {"description": "List UUIDs for library preview"},
                "library.preview_delete": {"items": "1..100 objects with kind dictionary or snippet and UUID"},
                "library.apply_delete": {"items": "same objects as preview", "basis": "preview basis", "request_id": "unique UUID"},
                "library.undo_delete": {"request_id": "original request UUID, recoverable for 30 days"},
                "audit.page": {"limit": "1..500 (default 100); newest first"},
                "history.page": {"start": "date", "end": "date", "after_id": "optional integer", "limit": "1..500 (default 100)", "include_text": "boolean, default false"},
                "diagnostics.top": {"start": "date", "end": "date"},
                "diagnostics.retention": {"days": "optional 0..365; 0 disables and clears"}
            },
            "security": "Agents have selected scopes. Temporary grants expire after one hour or when Verenu quits; explicitly approved long-term grants persist until revoked. Loopback only; no credential reads, SQL, shell, audio capture, or injection operations."}),
        );
    }
    match request.command.as_str() {
        "save_hotkey" | "set_autostart" => {
            if !request.args.as_object().is_some_and(|args| args.contains_key("expected")) {
                return Err("Expected current setting is required; read it before editing".into());
            }
            if request.command == "save_hotkey" {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args { keys: Vec<String>, expected: Value }
                let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
                commands::save_hotkey_for_agent(app.clone(), args.keys, args.expected).await?;
            } else {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args { enabled: bool, expected: Value }
                let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
                commands::set_autostart_for_agent(app.clone(), args.enabled, args.expected).await?;
            }
            Ok(Value::Null)
        }
        "t3.connect" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct Args {
                pairing_link: String,
            }
            let args: Args = serde_json::from_value(request.args)
                .map_err(|_| "Expected pairingLink string".to_string())?;
            let result = commands::connect_t3(app.clone(), args.pairing_link)
                .await
                .map_err(|_| "Could not connect T3".to_string())?;
            // The pairing is saved either way. A failed refresh is reported in the status.
            let result = commands::pull_t3_skills(app.clone(), Some(true)).await.unwrap_or(result);
            serde_json::to_value(result).map_err(|_| "Could not encode T3 status".to_string())
        }
        "credentials.save" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                provider: String,
                key: String,
            }
            let args: Args = serde_json::from_value(request.args)
                .map_err(|_| "Expected provider and key strings".to_string())?;
            commands::save_api_key(app.clone(), args.provider, args.key)
                .await
                .map_err(|_| "Could not save credential".to_string())?;
            let _ = app.emit("verenu:agent-settings-changed", ());
            Ok(Value::Null)
        }
        "credentials.delete" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                provider: String,
            }
            let args: Args = serde_json::from_value(request.args)
                .map_err(|_| "Expected provider string".to_string())?;
            commands::delete_api_key(app.clone(), args.provider)
                .await
                .map_err(|_| "Could not delete credential".to_string())?;
            let _ = app.emit("verenu:agent-settings-changed", ());
            Ok(Value::Null)
        }
        "context.set_pinned" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct Args { context_id: i64, pinned: bool, expected: db::Context }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            if args.expected.id != args.context_id { return Err("Expected Context does not match contextId".to_string()); }
            let db = app.state::<crate::DbHandle>().inner().clone();
            tokio::task::spawn_blocking(move || db::set_context_pinned_if_unchanged(&db, args.context_id, args.pinned, args.expected.pinned_at))
                .await.map_err(|_| "Context worker unavailable".to_string())?.map_err(|e| e.to_string())?;
            let _ = app.emit("verenu:agent-contexts-changed", ());
            Ok(Value::Null)
        }
        "context.patch_settings" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct Args {
                context_id: i64,
                settings: db::ContextSettingsPatch,
                expected: db::Context,
            }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            let context = tokio::task::spawn_blocking(move || {
                db::patch_context_settings_if_unchanged(&db, args.context_id, args.settings, args.expected)
            })
            .await
            .map_err(|_| "Context worker unavailable".to_string())?
            .map_err(|e| e.to_string())?;
            let _ = app.emit("verenu:agent-contexts-changed", ());
            serde_json::to_value(context).map_err(|e| e.to_string())
        }
        "library.items" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {}
            let _: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            tokio::task::spawn_blocking(move || db::list_library_items(&db)).await.map_err(|_| "Library worker unavailable".to_string())?.map_err(|e| e.to_string())
        }
        "library.preview_delete" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args { items: Vec<db::LibraryItem> }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            tokio::task::spawn_blocking(move || db::preview_library_delete(&db, args.items)).await.map_err(|_| "Library worker unavailable".to_string())?.map_err(|e| e.to_string())
        }
        "library.apply_delete" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args { items: Vec<db::LibraryItem>, basis: String, request_id: String }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            let result = tokio::task::spawn_blocking(move || db::apply_library_delete(&db, args.items, &args.basis, &args.request_id)).await.map_err(|_| "Library worker unavailable".to_string())?.map_err(|e| e.to_string())?;
            let _ = app.emit("verenu:dictionary-updated", json!({"context_id":null,"dictionary_id":null}));
            let _ = app.emit("verenu:snippets-updated", ());
            Ok(result)
        }
        "library.undo_delete" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args { request_id: String }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            let result = tokio::task::spawn_blocking(move || db::undo_library_delete(&db, &args.request_id)).await.map_err(|_| "Library worker unavailable".to_string())?.map_err(|e| e.to_string())?;
            let _ = app.emit("verenu:dictionary-updated", json!({"context_id":null,"dictionary_id":null}));
            let _ = app.emit("verenu:snippets-updated", ());
            Ok(result)
        }
        "audit.page" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args { limit: Option<usize> }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            tokio::task::spawn_blocking(move || db::query_agent_changes(&db, args.limit.unwrap_or(100)))
                .await.map_err(|_| "Audit worker unavailable".to_string())?
                .map_err(|e| e.to_string())
        }
        "library.usage" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {}
            let _: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            let db = app.state::<crate::DbHandle>().inner().clone();
            tokio::task::spawn_blocking(move || db::query_library_usage(&db))
                .await.map_err(|_| "Library usage worker unavailable".to_string())?
                .map_err(|e| e.to_string())
        }
        "save_setting" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                key: String,
                value: Value,
                expected: serde_json::Map<String, Value>,
            }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            if !WRITABLE_SETTINGS.contains(&args.key.as_str()) {
                return Err("Setting is not agent-writable; use describe".into());
            }
            // Another username ends the sign-in, and only the person at this device may do that.
            if args.key == store::GITHUB_USERNAME && app.try_state::<std::sync::Arc<crate::github_login::Desk>>().is_some_and(|desk| desk.holds_username()) {
                return Err("Somebody is signed in with GitHub on this device. Only they can change the GitHub username, in Settings > Integrations.".into());
            }
            if args.key == store::SUB_APP_CAPTURE_HOTKEY {
                commands::save_sub_app_shortcut_for_agent(app.clone(), args.value, args.expected).await?;
            } else {
                commands::save_setting_if_unchanged(app.clone(), args.key.clone(), args.value, args.expected).await?;
                let _ = app.emit("verenu:agent-settings-changed", vec![args.key]);
            }
            Ok(Value::Null)
        }
        "get_microphones" => {
            serde_json::to_value(commands::get_microphones().await).map_err(|e| e.to_string())
        }
        "prompts.lint" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Args {
                template: String,
                intensity: Option<String>,
                tone: Option<String>,
            }
            let args: Args = serde_json::from_value(request.args).map_err(|e| e.to_string())?;
            Ok(json!(commands::lint_cleanup_prompt(
                args.template,
                args.intensity,
                args.tone
            )))
        }
        "diagnostics.snapshot" => crate::agent_diagnostics::snapshot(app).await,
        "diagnostics.logs" => crate::system::diagnostics::query_logs(
            serde_json::from_value(request.args).map_err(|e| e.to_string())?,
        ),
        "history.report"
        | "history.usage"
        | "history.page"
        | "diagnostics.dictations"
        | "diagnostics.top"
        | "diagnostics.retention" => {
            let db = app.state::<crate::DbHandle>().inner().clone();
            tokio::task::spawn_blocking(move || -> anyhow::Result<Value> {
                match request.command.as_str() {
                    "history.report" => {
                        db::agent_history_report(&db, serde_json::from_value(request.args)?)
                    }
                    "history.usage" => {
                        db::agent_history_usage(&db, serde_json::from_value(request.args)?)
                    }
                    "history.page" => {
                        db::agent_history_page(&db, serde_json::from_value(request.args)?)
                    }
                    "diagnostics.dictations" => {
                        crate::agent_diagnostics::dictations(&db, serde_json::from_value(request.args)?)
                    }
                    "diagnostics.top" => {
                        let mut result =
                            db::diagnostic_top(&db, serde_json::from_value(request.args)?)?;
                        result["dropped_this_process"] =
                            json!(crate::system::diagnostic_journal::dropped());
                        Ok(result)
                    }
                    _ => {
                        #[derive(Deserialize)]
                        #[serde(deny_unknown_fields)]
                        struct Retention {
                            days: Option<u32>,
                        }
                        let args: Retention = serde_json::from_value(request.args)?;
                        Ok(json!({"retention_days": db::diagnostic_retention(&db, args.days)?}))
                    }
                }
            })
            .await
            .map_err(|_| "History worker unavailable".to_string())?
            .map_err(|e| e.to_string())
        }
        _ => {
            if matches!(request.command.as_str(), "edit_dictionary_entry" | "edit_snippet")
                && request.args.get("expected").is_none_or(Value::is_null) {
                return Err("Expected original entry is required; read the entry before editing".into());
            }
            let refresh_settings = matches!(request.command.as_str(),
                "delete_custom_provider" | "save_hotkey" | "set_autostart");
            let refresh_contexts = matches!(request.command.as_str(),
                "create_context" | "duplicate_context" | "update_context" | "save_context_if_unchanged"
                | "update_context_color" | "set_context_t3_skill_mentions" | "set_context_pinned" | "delete_context"
                | "assign_context_target" | "remove_context_target" | "assign_context_website" | "remove_context_website"
                | "create_dictionary_entry" | "edit_dictionary_entry" | "remove_dictionary_entry" | "move_dictionary_entry_to_context"
                | "move_dictionary_entry_by_term_to_context" | "set_dictionary_context_assignment"
                | "create_snippet" | "edit_snippet" | "remove_snippet" | "move_snippet_entry_to_context" | "set_snippet_context_assignment" | "move_snippet_context_assignment"
                | "create_sub_app" | "assign_sub_app" | "delete_sub_app");
            let result = registry!(dispatch, app, request);
            if refresh_contexts && result.is_ok() {
                let _ = app.emit("verenu:agent-contexts-changed", ());
            }
            if refresh_settings && result.is_ok() {
                let _ = app.emit("verenu:agent-settings-changed", ());
            }
            result
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn timed_out_request_keeps_the_gate_until_work_finishes() {
        let gate = Arc::new(tokio::sync::Semaphore::new(1));
        let permit = gate.clone().try_acquire_owned().unwrap();
        let (finish, waiting) = tokio::sync::oneshot::channel::<()>();
        let task = spawn_with_permit(permit, async move { waiting.await.unwrap() });
        assert!(tokio::time::timeout(Duration::from_millis(10), task).await.is_err());
        assert!(gate.clone().try_acquire_owned().is_err());
        finish.send(()).unwrap();
        let permit = tokio::time::timeout(Duration::from_secs(1), gate.clone().acquire_owned())
            .await
            .unwrap()
            .unwrap();
        drop(permit);
    }
    #[cfg(lean_tray)]
    #[test]
    fn the_next_copy_takes_over_the_open_port_and_nothing_else() {
        use std::os::fd::{AsRawFd, IntoRawFd};
        let entrance = |port, listener| {
            Kept { port, instance: String::new(), secret: String::new(), denied: VecDeque::new(), listener }.entrance()
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let number = listener.into_raw_fd();
        // A program that calls in between is answered by the next copy.
        let waiting = std::net::TcpStream::connect(address).unwrap();
        let next = entrance(address.port(), Some(number)).unwrap();
        assert_eq!(next.accept().unwrap().1, waiting.local_addr().unwrap());
        assert!(entrance(address.port() ^ 1, Some(number)).is_none());
        let stray = std::fs::File::open("/dev/null").unwrap();
        assert!(entrance(address.port(), Some(stray.as_raw_fd())).is_none());
        assert!(entrance(address.port(), None).is_none());
        assert_eq!(next.local_addr().unwrap(), address);
        assert!(stray.metadata().is_ok());
    }

    #[test]
    fn commands_have_explicit_permission_classification() {
        let commands = registry!(describe, unused_app, unused_request);
        for entry in &commands {
            let name = entry["command"].as_str().unwrap();
            let request = Request { command: name.into(), args: json!({}) };
            assert!(!required_scopes(&request).contains(&"unsupported"), "missing permission classification for {name}");
        }
        let request = Request { command: "history.page".into(), args: json!({"include_text": true}) };
        assert_eq!(required_scopes(&request), vec!["metadata", "history_text"]);
        for command in ["diagnostics.snapshot", "diagnostics.dictations", "diagnostics.logs", "diagnostics.top"] {
            let request = Request { command: command.into(), args: json!({}) };
            assert_eq!(required_scopes(&request), vec!["diagnostics"]);
        }
        let request = Request { command: "remove_dictionary_entry".into(), args: json!({"id": 1}) };
        assert_eq!(required_scopes(&request), vec!["library_write", "destructive"]);
        let request = Request { command: "move_snippet_context_assignment".into(), args: json!({}) };
        assert_eq!(required_scopes(&request), vec!["library_write", "destructive"]);
        for context_id in [json!(null), json!(42)] {
            let request = Request { command: "assign_sub_app".into(), args: json!({"id": 1, "contextId": context_id}) };
            assert_eq!(required_scopes(&request), vec!["context_write", "destructive"]);
        }
        for value in [json!(null), json!(""), json!("  ")] {
            let request = Request { command: "context.patch_settings".into(), args: json!({"settings": {"customInstructions": value}}) };
            assert_eq!(required_scopes(&request), vec!["context_write", "destructive"]);
            let request = Request { command: "update_context_color".into(), args: json!({"color": value}) };
            assert_eq!(required_scopes(&request), vec!["context_write", "destructive"]);
        }
        let request = Request { command: "update_context_color".into(), args: json!({}) };
        assert_eq!(required_scopes(&request), vec!["context_write", "destructive"]);
        let request = Request { command: "update_context_color".into(), args: json!({"color": "blue"}) };
        assert_eq!(required_scopes(&request), vec!["context_write"]);
        let request = Request { command: "future_command".into(), args: json!({}) };
        assert_eq!(required_scopes(&request), vec!["unsupported"]);
    }

    #[test]
    fn every_writable_setting_has_a_schema() {
        for key in WRITABLE_SETTINGS {
            assert!(commands::settings::agent_setting_schema(key).is_some(), "missing setting schema for {key}");
        }
    }

    #[test]
    fn agent_context_commands_advertise_nullable_formatting_overrides() {
        let described = registry!(describe, app, request);
        for command in ["create_context"] {
            let entry = described
                .iter()
                .find(|entry| entry["command"] == command)
                .unwrap();
            for field in [
                "contextualFormattingDisabled",
                "contextualFormattingOverride",
            ] {
                let argument_type = entry["arguments"][field].as_str().unwrap();
                assert_eq!(argument_type.replace(' ', ""), "Option<bool>");
            }
        }
    }

    #[test]
    fn agent_api_rejects_browser_origins_and_invalid_tokens() {
        let token = "a".repeat(64);
        let mut headers = HeaderMap::new();
        assert!(!authenticated(&headers, &token));
        headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
        assert!(authenticated(&headers, &token));
        headers.insert("origin", "http://localhost".parse().unwrap());
        assert!(!authenticated(&headers, &token));
        headers.remove("origin");
        headers.insert(
            "authorization",
            format!("Bearer {}", "b".repeat(64)).parse().unwrap(),
        );
        assert!(!authenticated(&headers, &token));
    }

    fn notes_client() -> Option<Client> {
        Client::parse(json!({"name": " Web notes ", "kind": "browser_app", "scopes": ["dictation"]}))
    }

    #[test]
    fn an_app_never_gets_more_than_it_asked_for() {
        let now = Instant::now();
        let mut approvals = Approvals::default();
        approvals.request([1; 32], true, notes_client(), now).unwrap();
        let id = pending_id(&approvals);
        for scopes in [vec!["metadata"], vec!["dictation", "history_text"]] {
            let scopes = scopes.into_iter().map(String::from).collect();
            assert!(approvals.respond(&id, true, Some(scopes), now).is_err());
        }
        let grant = approvals.respond(&id, true, None, now).unwrap().unwrap();
        assert_eq!((grant.name.as_str(), grant.kind), ("Web notes", app_access::KIND_BROWSER_APP));
        assert_eq!(grant.scopes, [DICTATION]);
        assert!(grant.lifetime.is_none());

        approvals.request([2; 32], false, None, now).unwrap();
        let grant = approvals.respond(&pending_id(&approvals), true, Some(vec!["metadata".into()]), now).unwrap().unwrap();
        assert_eq!((grant.name.as_str(), grant.kind), (app_access::AGENT_NAME, app_access::KIND_AGENT));
    }

    #[test]
    fn client_details_that_do_not_fit_the_contract_are_rejected() {
        assert!(notes_client().is_some());
        for client in [
            json!({"name": "", "kind": "app", "scopes": ["dictation"]}),
            json!({"name": "Notes", "kind": "agent", "scopes": ["dictation"]}),
            json!({"name": "Notes", "kind": "app", "scopes": []}),
            json!({"name": "Notes", "kind": "app", "scopes": ["dictation", "metadata"]}),
            json!({"name": "Notes", "kind": "app", "scopes": ["dictation"], "id": 1}),
        ] {
            assert!(Client::parse(client.clone()).is_none(), "{client}");
        }
    }

    fn pending_id(approvals: &Approvals) -> String {
        approvals.pending.as_ref().unwrap().id.clone()
    }

    #[test]
    fn an_answer_does_not_fit_the_next_request_for_the_same_token() {
        let now = Instant::now();
        let mut approvals = Approvals::default();
        approvals.request([1; 32], false, None, now).unwrap();
        let first = pending_id(&approvals);
        approvals.withdraw(&[1; 32], now);
        approvals.request([1; 32], true, notes_client(), now).unwrap();
        assert_ne!(pending_id(&approvals), first);
        for approve in [true, false] {
            assert!(approvals.respond(&first, approve, None, now).is_err());
        }
        assert!(approvals.pending.is_some());
    }

    #[test]
    fn withdrawn_expired_and_frequent_requests_are_rate_limited() {
        let start = Instant::now();
        let mut approvals = Approvals::default();
        approvals.request([1; 32], true, None, start).unwrap();
        approvals.withdraw(&[2; 32], start);
        assert!(approvals.pending.is_some() && approvals.refusals.is_empty());
        approvals.withdraw(&[1; 32], start);
        approvals.request([1; 32], true, None, start).unwrap();
        let expired = start + APPROVAL_LIFETIME;
        approvals.request([1; 32], true, None, expired).unwrap();
        approvals.withdraw(&[1; 32], expired);
        assert_eq!(approvals.request([3; 32], true, None, expired), Err(ApprovalError::RateLimited));
        assert_eq!(approvals.request([1; 32], true, None, expired + DENIAL_WINDOW), Ok(()));

        let mut approvals = Approvals::default();
        for token in 1..=MAX_RECENT_PROMPTS as u8 {
            approvals.request([token; 32], true, notes_client(), start).unwrap();
            approvals.respond(&pending_id(&approvals), true, None, start).unwrap();
        }
        assert_eq!(approvals.request([50; 32], true, None, start), Err(ApprovalError::RateLimited));
        assert_eq!(approvals.request([50; 32], true, None, start + PROMPT_WINDOW), Ok(()));
    }

    #[test]
    fn the_proof_needs_the_secret_from_the_descriptor() {
        let identity = Identity { instance: "mine".into(), secret: "0b".repeat(32) };
        // HMAC-SHA256 with the secret's text as the key.
        assert_eq!(identity.proof("0123456789abcdef").unwrap(), "7c49e617ef33038b3887bbe02d5d6ce32e671f6418a5c1db29af81a1998ef9db");
        for bad in ["", "0123456789abcde", "0123456789ABCDEF", "0123456789abcdeg", &"a".repeat(65)] {
            assert!(identity.proof(bad).is_none(), "{bad}");
        }
        // A server hands out proofs of any nonce, so none of them may work as a client's proof.
        let token = "c".repeat(64);
        assert!(identity.proves_access(&token, &native_host::client_proof(&identity.secret, &token)));
        for wrong in [String::new(), identity.proof(&token).unwrap(), native_host::client_proof(&identity.secret, &"d".repeat(64)), native_host::client_proof("mine", &token)] {
            assert!(!identity.proves_access(&token, &wrong), "{wrong}");
        }
        let (a, b) = (Identity::new(), Identity::new());
        assert!(a.secret.len() == 64 && a.secret != b.secret && a.instance != b.instance);
    }

    #[test]
    fn only_our_own_descriptor_is_removed() {
        let path = std::env::temp_dir().join(format!("verenu-descriptor-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(&path, json!({"version": 1, "instance": "newer"}).to_string()).unwrap();
        remove_own_descriptor(&path, "older");
        assert!(path.exists());
        remove_own_descriptor(&path, "newer");
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn connections_beyond_the_limit_wait() {
        use axum::serve::Listener;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut limited = LimitedListener::new(listener, 1, IDLE_LIMIT);
        let _clients = [tokio::net::TcpStream::connect(address).await.unwrap(), tokio::net::TcpStream::connect(address).await.unwrap()];
        let (first, _) = limited.accept().await;
        assert!(tokio::time::timeout(Duration::from_millis(50), limited.accept()).await.is_err());
        drop(first);
        assert!(tokio::time::timeout(Duration::from_secs(5), limited.accept()).await.is_ok());
    }

    #[tokio::test]
    async fn a_silent_connection_is_closed() {
        use axum::serve::Listener;
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut limited = LimitedListener::new(listener, 1, Duration::from_millis(300));
        let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
        let (mut stream, _) = limited.accept().await;
        let mut byte = [0; 1];
        // Activity restarts the limit.
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(150)).await;
            tokio::io::AsyncWriteExt::write_all(&mut client, b"x").await.unwrap();
            assert_eq!(stream.read(&mut byte).await.unwrap(), 1);
        }
        assert_eq!(stream.read(&mut byte).await.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_dictation_grant_cannot_invoke_anything() {
        assert!(is_dictation_only(&[DICTATION.into()]));
        assert!(!is_dictation_only(&[]) && !is_dictation_only(&["metadata".into(), DICTATION.into()]));
    }

    #[test]
    #[cfg(lean_tray)]
    fn no_request_is_taken_on_during_a_restart_and_an_open_one_holds_it_back() {
        let now = Instant::now();
        let mut approvals = Approvals::default();
        approvals.request([1; 32], false, None, now).unwrap();
        assert!(!approvals.stop(now));
        assert!(!approvals.stop(now + APPROVAL_LIFETIME), "one that nobody answered counts as refused");
        let later = now + APPROVAL_LIFETIME + DENIAL_WINDOW + PROMPT_WINDOW;
        assert!(approvals.stop(later));
        assert!(matches!(approvals.request([2; 32], false, None, later), Err(ApprovalError::AnotherPending)));
        assert!(!approvals.pending.as_ref().is_some_and(|pending| pending.digest == [2; 32]));
        approvals.stopped = false;
        approvals.request([2; 32], false, None, later).unwrap();
    }

    #[test]
    fn denied_requests_are_remembered_and_rate_limited() {
        let start = Instant::now();
        let mut approvals = Approvals::default();
        for token in 1..=MAX_RECENT_REFUSALS as u8 {
            approvals.request([token; 32], true, notes_client(), start).unwrap();
            assert_eq!(approvals.request([99; 32], true, None, start), Err(ApprovalError::AnotherPending));
            assert!(approvals.respond(&pending_id(&approvals), false, None, start).unwrap().is_none());
            assert_eq!(approvals.request([token; 32], true, None, start), Err(ApprovalError::RateLimited));
        }
        assert_eq!(approvals.request([50; 32], true, None, start), Err(ApprovalError::RateLimited));
        let later = start + DENIAL_WINDOW;
        assert_eq!(approvals.request([1; 32], true, None, later), Err(ApprovalError::RateLimited));
        assert_eq!(approvals.request([50; 32], true, None, later), Ok(()));
    }

    #[test]
    fn only_a_dictation_grant_may_dictate() {
        let path = std::env::temp_dir().join(format!("verenu-dictation-grant-{}.db", uuid::Uuid::new_v4()));
        let access = AppAccess::open(&path).unwrap();
        let headers = |token: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("authorization", format!("Bearer {token}").parse().unwrap());
            headers
        };
        let status = |token: &str, is_environment_token| dictation_grant(&access, &headers(token), is_environment_token)
            .err().map(|error| error.into_response().status());
        let tokens = ["a", "b", "c"].map(|c| c.repeat(64));
        let every_agent_scope = SCOPES.iter().filter(|scope| **scope != DICTATION).map(ToString::to_string).collect();
        for (token, scopes) in [(&tokens[0], vec![DICTATION.to_string()]), (&tokens[1], every_agent_scope)] {
            access.insert(NewGrant { digest: digest(token), name: "Notes".into(), kind: app_access::KIND_APP, scopes, lifetime: None }).unwrap();
        }
        assert_eq!(status(&tokens[0], false), None);
        assert_eq!(status(&tokens[1], false), Some(StatusCode::FORBIDDEN));
        assert_eq!(status(&tokens[2], false), Some(StatusCode::UNAUTHORIZED));
        assert_eq!(status(&tokens[0], true), Some(StatusCode::FORBIDDEN));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn only_loopback_hosts_reach_the_api() {
        let allowed = |hosts: &[&str]| {
            let mut headers = HeaderMap::new();
            for host in hosts { headers.append(HOST, host.parse().unwrap()); }
            is_loopback_host(&headers, 4242)
        };
        assert!(allowed(&["127.0.0.1:4242"]) && allowed(&["localhost:4242"]));
        for hosts in [&[][..], &["127.0.0.1"], &["127.0.0.1:80"], &["evil.example:4242"], &["localhost.evil.example:4242"], &["127.0.0.1:4242", "evil.example"]] {
            assert!(!allowed(hosts), "{hosts:?}");
        }
    }

    #[test]
    fn agent_context_library_operations_are_discoverable() {
        let described = registry!(describe, unused_app, unused_request);
        let commands = &described;
        for command in [
            "get_dictionary",
            "get_snippets",
            "create_dictionary_entry",
            "edit_dictionary_entry",
            "remove_dictionary_entry",
            "create_snippet",
            "edit_snippet",
            "remove_snippet",
            "get_dictionary_entry_contexts",
            "get_snippet_entry_contexts",
            "set_dictionary_context_assignment",
            "set_snippet_context_assignment",
        ] {
            assert!(
                commands.iter().any(|entry| entry["command"] == command),
                "missing {command}"
            );
        }
        let remove = commands.iter().find(|entry| entry["command"] == "remove_dictionary_entry").unwrap();
        let schema = &remove["argument_schema"];
        assert_eq!(schema["properties"]["id"]["type"], "integer");
        assert_eq!(schema["properties"]["contextId"]["type"], json!(["integer", "null"]));
        assert_eq!(schema["required"], json!(["id"]));
        assert_eq!(schema["additionalProperties"], false);
        assert!(schema["properties"].get("correctionId").is_none());
    }
}
