//! Native messaging host: a fixed relay from apps that run inside a browser to
//! the loopback API of the running app. Only frames may reach stdout, and tokens
//! must never appear in replies, errors, stderr or argv.
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::Sha256;
use std::{
    collections::HashMap,
    ffi::OsStr,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub(crate) const HOST_NAME: &str = "com.verenu.dictation";

const AUTHORIZE: &str = "/v1/authorize";
const MAX_FRAME: usize = 64 * 1024;
const MAX_TEXT_FRAME: usize = 1024 * 1024;
const MAX_RESPONSE: usize = 2 * MAX_TEXT_FRAME;
const MAX_REQUESTS: usize = 16;
// Stop and cancel keep working when long polls use up every other slot.
const MAX_URGENT_REQUESTS: usize = 32;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Runs the relay when a browser started this process. Returns its exit code,
/// or `None` for an ordinary launch.
pub fn run_native_host() -> Option<i32> {
    match requested_origin(std::env::args_os().skip(1)) {
        Origin::None => None,
        Origin::Refused => {
            eprintln!("Verenu: the browser sent an app ID that is not valid.");
            Some(1)
        }
        Origin::Allowed => {
            let data = crate::app_data_dir();
            Some(serve(io::stdin().lock(), io::stdout(), data))
        }
    }
}

#[derive(Debug, PartialEq)]
enum Origin {
    None,
    Allowed,
    Refused,
}

/// How a Chromium browser names an app: `chrome-extension://`, 32 letters from a to p, `/`.
pub(crate) fn is_app_origin(origin: &str) -> bool {
    origin
        .strip_prefix("chrome-extension://")
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'a'..=b'p')))
}

/// The browser only starts the host for an ID in the manifest, which lists what
/// the user added. Any local program can pass any ID, so it proves nothing here.
fn requested_origin(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Origin {
    let mut origin = Origin::None;
    for arg in args {
        let arg = arg.as_ref().to_string_lossy();
        if !arg.starts_with("chrome-extension://") {
            continue;
        }
        if !is_app_origin(&arg) {
            return Origin::Refused;
        }
        origin = Origin::Allowed;
    }
    origin
}

#[derive(Debug, PartialEq)]
struct Failure {
    code: &'static str,
    message: String,
    reason: Option<String>,
}

fn failure(code: &'static str, message: &str) -> Failure {
    Failure { code, message: message.into(), reason: None }
}

fn not_running() -> Failure {
    failure("not_running", "Verenu is not running.")
}

enum Frame {
    Message(Vec<u8>),
    TooLarge,
    Closed,
}

fn read_frame(input: &mut impl Read) -> Frame {
    let mut length = [0; 4];
    if input.read_exact(&mut length).is_err() {
        return Frame::Closed;
    }
    let length = u32::from_ne_bytes(length) as usize;
    if length > MAX_FRAME {
        return Frame::TooLarge;
    }
    let mut message = vec![0; length];
    match input.read_exact(&mut message) {
        Ok(()) => Frame::Message(message),
        Err(_) => Frame::Closed,
    }
}

fn reply_frame(id: &str, outcome: Result<Value, Failure>) -> Vec<u8> {
    let encode = |outcome: Result<Value, Failure>| match outcome {
        Ok(result) => json!({"id": id, "ok": true, "result": result}),
        Err(error) => {
            let mut body = json!({"code": error.code, "message": error.message});
            if let Some(reason) = error.reason {
                body["reason"] = reason.into();
            }
            json!({"id": id, "ok": false, "error": body})
        }
    }
    .to_string()
    .into_bytes();
    let limit = match &outcome {
        Ok(result) if result["state"] == "done" => MAX_TEXT_FRAME,
        _ => MAX_FRAME,
    };
    let mut body = encode(outcome);
    if body.len() > limit {
        body = encode(Err(failure("internal", "The reply is too large for the browser.")));
    }
    let mut frame = (body.len() as u32).to_ne_bytes().to_vec();
    frame.extend(body);
    frame
}

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Op {
    Hello {},
    Pair { token: String, name: String },
    PairStatus { token: String },
    Unpair { token: String },
    Ready { token: String },
    Start { token: String, site: Option<String> },
    Status { token: String, session: String, since: Option<u64>, wait_ms: Option<u64> },
    Stop { token: String, session: String },
    Cancel { token: String, session: String },
}

const OPS: &[&str] = &[
    "hello", "pair", "pair_status", "unpair", "ready", "start", "status", "stop", "cancel",
];

struct Call {
    path: &'static str,
    token: String,
    bearer: bool,
    body: Value,
    timeout: Duration,
}

impl Op {
    fn session(&self) -> Option<&str> {
        match self {
            Op::Status { session, .. } | Op::Stop { session, .. } | Op::Cancel { session, .. } => Some(session),
            _ => None,
        }
    }

    fn token(&self) -> Option<&str> {
        match self {
            Op::Hello {} => None,
            Op::Pair { token, .. }
            | Op::PairStatus { token }
            | Op::Unpair { token }
            | Op::Ready { token }
            | Op::Start { token, .. }
            | Op::Status { token, .. }
            | Op::Stop { token, .. }
            | Op::Cancel { token, .. } => Some(token),
        }
    }

    fn valid(&self) -> bool {
        self.token().is_none_or(valid_token)
            && self.session().is_none_or(valid_session)
            && match self {
                // The app checks the name properly.
                Op::Pair { name, .. } => name.len() <= 256,
                Op::Start { site: Some(site), .. } => valid_site(site),
                Op::Status { wait_ms: Some(wait), .. } => *wait <= 25_000,
                _ => true,
            }
    }

    /// The only requests this process can ever make.
    fn call(self) -> Option<Call> {
        let mut timeout = ANSWER_TIMEOUT;
        let (path, token, bearer, body) = match self {
            Op::Hello {} => return None,
            Op::Pair { token, name } => {
                let body = json!({
                    "token": token,
                    "persistent": true,
                    "client": {"name": name, "kind": "browser_app", "scopes": ["dictation"]},
                });
                (AUTHORIZE, token, false, body)
            }
            Op::PairStatus { token } => {
                let body = json!({"token": token});
                ("/v1/authorization-status", token, false, body)
            }
            Op::Unpair { token } => {
                let body = json!({"token": token});
                ("/v1/revoke", token, false, body)
            }
            Op::Ready { token } => ("/v1/dictation/ready", token, true, json!({})),
            Op::Start { token, site } => {
                let body = site.map_or_else(|| json!({}), |site| json!({"site": site}));
                ("/v1/dictation/start", token, true, body)
            }
            Op::Status { token, session, since, wait_ms } => {
                timeout += Duration::from_millis(wait_ms.unwrap_or(0));
                let mut body = json!({"session": session});
                if let Some(since) = since {
                    body["since"] = since.into();
                }
                if let Some(wait) = wait_ms {
                    body["wait_ms"] = wait.into();
                }
                ("/v1/dictation/status", token, true, body)
            }
            Op::Stop { token, session } => ("/v1/dictation/stop", token, true, json!({"session": session})),
            Op::Cancel { token, session } => ("/v1/dictation/cancel", token, true, json!({"session": session})),
        };
        Some(Call { path, token, bearer, body, timeout })
    }
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_session(session: &str) -> bool {
    session.len() == 36 && uuid::Uuid::parse_str(session).is_ok()
}

fn valid_site(site: &str) -> bool {
    let (host, port) = site.split_once(':').map_or((site, None), |(host, port)| (host, Some(port)));
    site.len() <= 253
        && !host.is_empty()
        && host.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-'))
        && port.is_none_or(|port| port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok())
}

/// Serde errors can quote the input, so callers only ever see fixed sentences.
fn parse_request(message: &[u8]) -> (String, Result<Op, Failure>) {
    let invalid = |message| Err(failure("invalid", message));
    let Ok(Value::Object(mut request)) = serde_json::from_slice(message) else {
        return (String::new(), invalid("The request is not a JSON object."));
    };
    let id = match request.remove("id") {
        Some(Value::String(id)) if !id.is_empty() && id.len() <= 128 => id,
        _ => return (String::new(), invalid("The request needs a short text id.")),
    };
    if !request.get("op").and_then(Value::as_str).is_some_and(|op| OPS.contains(&op)) {
        return (id, Err(failure("unknown_op", "This operation does not exist.")));
    }
    match serde_json::from_value::<Op>(Value::Object(request)) {
        Ok(op) if op.valid() => (id, Ok(op)),
        _ => (id, invalid("The request has missing, unknown or invalid fields.")),
    }
}

#[derive(Deserialize)]
struct Descriptor {
    version: u32,
    port: u16,
    instance: String,
    secret: String,
}

#[cfg(unix)]
fn open_descriptor(data: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let untrusted = || io::Error::from(io::ErrorKind::PermissionDenied);
    check_private_directory(data).map_err(|_| untrusted())?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(data.join("agent-session.json"))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o077 != 0 {
        return Err(untrusted());
    }
    Ok(file)
}

#[cfg(not(unix))]
fn open_descriptor(data: &Path) -> io::Result<std::fs::File> {
    std::fs::File::open(data.join("agent-session.json"))
}

/// The writer and the readers of `agent-session.json` must agree on this, so
/// another user can never point a client at their own server.
#[cfg(unix)]
pub(crate) fn check_private_directory(directory: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let user = unsafe { libc::geteuid() };
    let metadata = std::fs::symlink_metadata(directory)?;
    anyhow::ensure!(
        metadata.is_dir()
            && !metadata.file_type().is_symlink()
            && metadata.uid() == user
            && metadata.mode() & 0o022 == 0,
        "Agent profile directory is not private to this user"
    );
    let resolved = std::fs::canonicalize(directory)?;
    for ancestor in directory.ancestors().chain(resolved.ancestors()) {
        let entry = std::fs::symlink_metadata(ancestor)?;
        let uid = entry.uid();
        anyhow::ensure!(
            (uid == 0 || uid == user)
                && (!entry.is_dir()
                    || entry.mode() & 0o022 == 0
                    || (uid == 0 && entry.mode() & 0o1000 != 0)),
            "Agent profile has an untrusted ancestor"
        );
    }
    Ok(())
}

struct Connection {
    stream: BufReader<TcpStream>,
    port: u16,
    secret: String,
}

/// Lowercase hex HMAC-SHA256 of the nonce. The key is the secret as written in
/// `agent-session.json`, which only this user's processes can read.
pub fn server_proof(secret: &str, nonce: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    mac.update(nonce.as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// Shows Verenu that a request for access comes from a program that can read
/// `agent-session.json`. The prefix keeps it apart from every `server_proof`.
pub fn client_proof(secret: &str, token: &str) -> String {
    server_proof(secret, &format!("authorize:{token}"))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Connects to the app and checks its proof. The port and instance are public,
/// so another process can copy them after Verenu exits. Send tokens only on the
/// returned connection, because a new one could reach a different process.
fn connect(data: &Path) -> io::Result<Connection> {
    let unusable = || io::Error::from(io::ErrorKind::InvalidData);
    let mut contents = Vec::new();
    open_descriptor(data)?.take(4096).read_to_end(&mut contents)?;
    let descriptor: Descriptor = serde_json::from_slice(&contents).map_err(|_| unusable())?;
    if descriptor.version != 1 || descriptor.port == 0 || !valid_session(&descriptor.instance) || !valid_token(&descriptor.secret) {
        return Err(unusable());
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, descriptor.port));
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
    let mut connection = Connection { stream: BufReader::new(stream), port: descriptor.port, secret: descriptor.secret };
    let mut nonce = [0; 16];
    rand::rngs::OsRng.try_fill_bytes(&mut nonce).map_err(|_| unusable())?;
    let nonce = hex(&nonce);
    let request = format!("GET /v1/status?nonce={nonce}");
    let (status, body) = connection.exchange(&request, None, b"", Duration::from_secs(2))?;
    let reply: Value = serde_json::from_slice(&body).map_err(|_| unusable())?;
    // A server gets one guess per nonce, so comparing in constant time would add nothing.
    let proven = reply["proof"] == server_proof(&connection.secret, &nonce).as_str();
    if status != 200 || reply["instance"] != descriptor.instance.as_str() || !proven {
        return Err(unusable());
    }
    Ok(connection)
}

impl Connection {
    fn exchange(&mut self, request: &str, token: Option<&str>, body: &[u8], timeout: Duration) -> io::Result<(u16, Vec<u8>)> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let bearer = token.map(|token| format!("Authorization: Bearer {token}\r\n")).unwrap_or_default();
        let mut message = format!(
            "{request} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{bearer}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.port,
            body.len()
        )
        .into_bytes();
        message.extend(body);
        self.stream.get_ref().set_read_timeout(Some(timeout))?;
        self.stream.get_mut().write_all(&message)?;

        let mut head = (&mut self.stream).take(16 * 1024);
        let mut line = String::new();
        head.read_line(&mut line)?;
        let status = line
            .strip_prefix("HTTP/1.1 ")
            .and_then(|rest| rest.get(..3))
            .and_then(|status| status.parse().ok())
            .ok_or_else(invalid)?;
        let mut length = None;
        loop {
            line.clear();
            if head.read_line(&mut line)? == 0 {
                return Err(invalid());
            }
            let header = line.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().ok();
                }
            }
        }
        let length = length.filter(|length| *length <= MAX_RESPONSE).ok_or_else(invalid)?;
        let mut body = vec![0; length];
        self.stream.read_exact(&mut body)?;
        Ok((status, body))
    }
}

fn relay(data: &Path, call: &Call) -> Result<Value, Failure> {
    let mut connection = connect(data).map_err(|_| not_running())?;
    let mut body = call.body.clone();
    if call.path == AUTHORIZE {
        body["proof"] = client_proof(&connection.secret, &call.token).into();
    }
    let body = body.to_string();
    let token = call.bearer.then_some(call.token.as_str());
    let (status, body) = connection
        .exchange(&format!("POST {}", call.path), token, body.as_bytes(), call.timeout)
        .map_err(|error| match error.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => failure("internal", "Verenu did not answer in time."),
            io::ErrorKind::InvalidData => failure("internal", "Verenu sent an unexpected answer."),
            _ => not_running(),
        })?;
    let reply = serde_json::from_slice::<Value>(&body).ok().filter(Value::is_object);
    if (200..300).contains(&status) {
        return reply.ok_or_else(|| failure("internal", "Verenu sent an unexpected answer."));
    }
    Err(http_failure(status, reply.unwrap_or_default(), &call.token))
}

fn http_failure(status: u16, reply: Value, token: &str) -> Failure {
    const CODES: &[&str] = &[
        "unauthorized", "forbidden", "permission_required", "not_found", "busy", "not_ready", "invalid",
        "rate_limited", "internal",
    ];
    let code = CODES
        .iter()
        .copied()
        .find(|code| reply["code"] == *code)
        .unwrap_or(match status {
            400 | 413 | 415 | 422 => "invalid",
            401 => "unauthorized",
            403 => "forbidden",
            404 => "not_found",
            409 => "busy",
            429 => "rate_limited",
            _ => "internal",
        });
    let safe = |key: &str, limit: usize| {
        reply[key]
            .as_str()
            .filter(|text| text.len() <= limit && !text.contains(token))
            .map(str::to_owned)
    };
    Failure {
        code,
        message: safe("error", 300).unwrap_or_else(|| "Verenu could not do that.".into()),
        reason: safe("reason", 64),
    }
}

struct State {
    /// Sessions this process started that have not ended, with their token.
    sessions: HashMap<String, String>,
    starting: usize,
    active: usize,
}

struct Host<W> {
    data: PathBuf,
    output: Mutex<W>,
    state: Mutex<State>,
    started: Condvar,
}

impl<W: Write + Send + 'static> Host<W> {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn reply(&self, id: &str, outcome: Result<Value, Failure>) {
        let frame = reply_frame(id, outcome);
        let mut output = self.output.lock().unwrap_or_else(|error| error.into_inner());
        // A closed pipe also ends stdin, which shuts the host down.
        let _ = output.write_all(&frame).and_then(|()| output.flush());
    }

    fn accept(self: &Arc<Self>, message: &[u8]) {
        let (id, op) = parse_request(message);
        let op = match op {
            Ok(op) => op,
            Err(error) => return self.reply(&id, Err(error)),
        };
        let starts = matches!(op, Op::Start { .. });
        let limit = match op {
            Op::Stop { .. } | Op::Cancel { .. } => MAX_URGENT_REQUESTS,
            _ => MAX_REQUESTS,
        };
        {
            let mut state = self.state();
            if state.active >= limit {
                drop(state);
                return self.reply(&id, Err(failure("rate_limited", "Too many requests at once.")));
            }
            state.active += 1;
            state.starting += usize::from(starts);
        }
        let host = self.clone();
        let reply_id = id.clone();
        let spawned = std::thread::Builder::new().spawn(move || {
            let outcome = host.perform(op);
            host.finish(starts);
            host.reply(&reply_id, outcome);
        });
        if spawned.is_err() {
            self.finish(starts);
            self.reply(&id, Err(failure("internal", "Verenu could not handle the request.")));
        }
    }

    fn finish(&self, starts: bool) {
        let mut state = self.state();
        state.active -= 1;
        state.starting -= usize::from(starts);
        self.started.notify_all();
    }

    fn perform(&self, op: Op) -> Result<Value, Failure> {
        let starts = matches!(op, Op::Start { .. });
        let session = op.session().map(str::to_owned);
        let Some(call) = op.call() else {
            return Ok(json!({"protocol": 1, "running": connect(&self.data).is_ok()}));
        };
        let outcome = relay(&self.data, &call);
        if starts {
            if let Some(session) = outcome.as_ref().ok().and_then(|result| result["session"].as_str()) {
                self.state().sessions.insert(session.to_owned(), call.token);
            }
        } else if let Some(session) = session {
            let ended = match &outcome {
                Ok(result) => matches!(result["state"].as_str(), Some("done" | "failed" | "cancelled")),
                Err(error) => error.code == "not_found",
            };
            if ended {
                self.state().sessions.remove(&session);
            }
        }
        outcome
    }

    /// Cancels every recording this process started, including one whose start
    /// request is still being answered.
    fn shut_down(&self) {
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        let mut state = self.state();
        loop {
            let sessions: Vec<_> = state.sessions.drain().collect();
            if sessions.is_empty() {
                let left = deadline.saturating_duration_since(Instant::now());
                if state.starting == 0 || left.is_zero() {
                    return;
                }
                state = self
                    .started
                    .wait_timeout(state, left)
                    .map_or_else(|error| error.into_inner().0, |(state, _)| state);
                continue;
            }
            drop(state);
            for (session, token) in sessions {
                if let Some(mut call) = (Op::Cancel { token, session }).call() {
                    call.timeout = Duration::from_secs(2);
                    let _ = relay(&self.data, &call);
                }
            }
            state = self.state();
        }
    }
}

fn serve(mut input: impl Read, output: impl Write + Send + 'static, data: PathBuf) -> i32 {
    let host = Arc::new(Host {
        data,
        output: Mutex::new(output),
        state: Mutex::new(State { sessions: HashMap::new(), starting: 0, active: 0 }),
        started: Condvar::new(),
    });
    let code = loop {
        match read_frame(&mut input) {
            Frame::Message(message) => host.accept(&message),
            Frame::Closed => break 0,
            Frame::TooLarge => {
                host.reply("", Err(failure("invalid", "The request is too large.")));
                break 1;
            }
        }
    };
    host.shut_down();
    code
}

#[cfg(test)]
#[path = "native_host_tests.rs"]
mod tests;
