//! Runs the real program the way a browser does, against a small loopback server.
#![cfg(desktop)]
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop/";
const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SESSION: &str = "11111111-2222-4333-8444-555555555555";
const INSTANCE: &str = "99999999-2222-4333-8444-555555555555";
const SECRET: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

#[derive(Clone, Debug)]
struct Request {
    path: String,
    query: String,
    headers: HashMap<String, String>,
    body: Value,
}

type Log = Arc<Mutex<Vec<Request>>>;
type Answer = fn(&Request) -> (u16, Value);

fn nonce(request: &Request) -> &str {
    let nonce = request.query.strip_prefix("nonce=").unwrap();
    assert!((16..=64).contains(&nonce.len()) && nonce.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
    nonce
}

fn answer(request: &Request) -> (u16, Value) {
    match request.path.as_str() {
        "/v1/status" => (200, json!({"version": 1, "instance": INSTANCE, "proof": verenu::server_proof(SECRET, nonce(request))})),
        "/v1/authorize" => (200, json!({"code": "A1B2C3D4E5F6", "expires_in_seconds": 120})),
        "/v1/dictation/start" => (200, json!({"version": 1, "session": SESSION, "state": "recording", "max_seconds": 600})),
        "/v1/dictation/status" => {
            std::thread::sleep(Duration::from_millis(request.body["wait_ms"].as_u64().unwrap_or(0)));
            (200, json!({"version": 1, "session": SESSION, "seq": 1, "state": "recording", "level": 0.5}))
        }
        "/v1/dictation/stop" => (200, json!({"version": 1, "session": SESSION, "seq": 2, "state": "processing"})),
        "/v1/dictation/cancel" => (200, json!({"version": 1, "session": SESSION, "seq": 2, "state": "cancelled"})),
        _ => (404, json!({"error": "Unknown", "code": "not_found"})),
    }
}

fn serve_connection(stream: TcpStream, log: Log, answer: Answer) {
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        let target = line.split(' ').nth(1).unwrap();
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let (path, query) = (path.to_owned(), query.to_owned());
        let mut headers = HashMap::new();
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            headers.insert(name.to_lowercase(), value.trim().to_owned());
        }
        let mut body = vec![0; headers["content-length"].parse().unwrap()];
        reader.read_exact(&mut body).unwrap();
        let request = Request { path, query, headers, body: serde_json::from_slice(&body).unwrap_or(Value::Null) };
        log.lock().unwrap().push(request.clone());
        let (status, body) = answer(&request);
        let body = body.to_string();
        if write!(writer, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).is_err() {
            return;
        }
    }
}

struct Server {
    data: PathBuf,
    log: Log,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

fn data_directory() -> PathBuf {
    let data = std::env::temp_dir().join(format!("verenu-host-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&data).unwrap();
    set_mode(&data, 0o700);
    data
}

fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    #[cfg(not(unix))]
    let _ = (path, mode);
}

impl Server {
    fn start(answer: Answer) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let data = data_directory();
        let descriptor = data.join("agent-session.json");
        let port = listener.local_addr().unwrap().port();
        std::fs::write(&descriptor, json!({"version": 1, "port": port, "instance": INSTANCE, "secret": SECRET}).to_string()).unwrap();
        set_mode(&descriptor, 0o600);
        let log = Log::default();
        let shared = log.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let log = shared.clone();
                std::thread::spawn(move || serve_connection(stream, log, answer));
            }
        });
        Self { data, log }
    }

    fn requests(&self, path: &str) -> Vec<Request> {
        self.log.lock().unwrap().iter().filter(|request| request.path == path).cloned().collect()
    }
}

struct Host {
    child: Child,
    input: Option<ChildStdin>,
    output: ChildStdout,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn command(data: &Path, origin: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_verenu"));
    command
        .args([origin, "--parent-window=0"])
        .env("VERENU_APP_DATA_DIR_OVERRIDE", data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

impl Host {
    fn start(data: &Path) -> Self {
        let mut child = command(data, ORIGIN).spawn().unwrap();
        Self { input: child.stdin.take(), output: child.stdout.take().unwrap(), child }
    }

    fn send(&mut self, request: Value) {
        let body = request.to_string();
        let input = self.input.as_mut().unwrap();
        input.write_all(&(body.len() as u32).to_ne_bytes()).unwrap();
        input.write_all(body.as_bytes()).unwrap();
        input.flush().unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut length = [0; 4];
        self.output.read_exact(&mut length).unwrap();
        let mut body = vec![0; u32::from_ne_bytes(length) as usize];
        self.output.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn ask(&mut self, request: Value) -> Value {
        self.send(request);
        self.receive()
    }

    /// Closes stdin and returns the exit code, whatever was left on stdout, and stderr.
    fn close(mut self) -> (i32, Vec<u8>, String) {
        drop(self.input.take());
        let mut rest = Vec::new();
        self.output.read_to_end(&mut rest).unwrap();
        let mut errors = String::new();
        self.child.stderr.take().unwrap().read_to_string(&mut errors).unwrap();
        (self.child.wait().unwrap().code().unwrap(), rest, errors)
    }
}

#[test]
fn relays_pairing_and_dictation_with_the_token_only_where_it_belongs() {
    let server = Server::start(answer);
    let mut host = Host::start(&server.data);
    assert_eq!(host.ask(json!({"id": "a", "op": "hello"})), json!({"id": "a", "ok": true, "result": {"protocol": 1, "running": true}}));
    let pair = host.ask(json!({"id": "b", "op": "pair", "token": TOKEN, "name": "Web notes"}));
    assert_eq!(pair["result"]["code"], "A1B2C3D4E5F6");
    assert_eq!(server.requests("/v1/authorize")[0].body["proof"], verenu::client_proof(SECRET, TOKEN));
    assert_eq!(server.requests("/v1/authorize")[0].body["client"], json!({"name": "Web notes", "kind": "browser_app", "scopes": ["dictation"]}));
    let started = host.ask(json!({"id": "c", "op": "start", "token": TOKEN, "site": "chatgpt.com"}));
    assert_eq!(started["result"]["session"], SESSION);
    assert_eq!(host.ask(json!({"id": "d", "op": "cancel", "token": TOKEN, "session": SESSION}))["result"]["state"], "cancelled");
    let (code, rest, errors) = host.close();
    assert_eq!((code, rest.len(), errors.contains(TOKEN)), (0, 0, false));

    for request in server.log.lock().unwrap().iter() {
        let bearer = request.headers.get("authorization").map(String::as_str);
        let expected = request.path.starts_with("/v1/dictation/").then(|| format!("Bearer {TOKEN}"));
        assert_eq!(bearer, expected.as_deref(), "{}", request.path);
        assert!(!request.headers.contains_key("origin"));
        assert!(request.headers["host"].starts_with("127.0.0.1:"));
    }
    assert_eq!(server.requests("/v1/dictation/start")[0].body, json!({"site": "chatgpt.com"}));
    // The session had already ended, so closing must not cancel it again.
    assert_eq!(server.requests("/v1/dictation/cancel").len(), 1);
}

#[test]
fn a_long_poll_does_not_delay_stop() {
    let server = Server::start(answer);
    let mut host = Host::start(&server.data);
    host.ask(json!({"id": "start", "op": "start", "token": TOKEN}));
    let began = Instant::now();
    host.send(json!({"id": "poll", "op": "status", "token": TOKEN, "session": SESSION, "since": 1, "wait_ms": 2500}));
    let stopped = host.ask(json!({"id": "stop", "op": "stop", "token": TOKEN, "session": SESSION}));
    assert_eq!((&stopped["id"], &stopped["result"]["state"]), (&json!("stop"), &json!("processing")));
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(host.receive()["id"], "poll");
}

#[test]
fn closing_stdin_cancels_running_and_starting_recordings() {
    let running = Server::start(answer);
    let mut host = Host::start(&running.data);
    host.ask(json!({"id": "1", "op": "start", "token": TOKEN}));
    assert_eq!(host.close().0, 0);
    let cancelled = running.requests("/v1/dictation/cancel");
    assert_eq!(cancelled.len(), 1);
    assert_eq!(cancelled[0].body, json!({"session": SESSION}));

    let starting = Server::start(|request| {
        if request.path == "/v1/dictation/start" {
            std::thread::sleep(Duration::from_millis(600));
        }
        answer(request)
    });
    let mut host = Host::start(&starting.data);
    host.send(json!({"id": "1", "op": "start", "token": TOKEN}));
    assert_eq!(host.close().0, 0);
    assert_eq!(starting.requests("/v1/dictation/cancel").len(), 1);
}

#[test]
fn a_missing_or_stale_app_is_not_running() {
    let missing = data_directory();
    let mut host = Host::start(&missing);
    assert_eq!(host.ask(json!({"id": "1", "op": "hello"}))["result"]["running"], false);
    assert_eq!(host.ask(json!({"id": "2", "op": "ready", "token": TOKEN}))["error"]["code"], "not_running");
    drop(host);
    std::fs::remove_dir_all(missing).unwrap();
}

/// Another process can take the port after Verenu exits. It knows everything
/// that `/v1/status` ever showed, but not the secret.
#[test]
fn an_impostor_on_the_port_never_sees_a_token() {
    let impostors: [Answer; 5] = [
        |_| (200, json!({"version": 1, "instance": INSTANCE})),
        |_| (200, json!({"version": 1, "instance": INSTANCE, "proof": ""})),
        |request| (200, json!({"version": 1, "instance": INSTANCE, "proof": verenu::server_proof(INSTANCE, nonce(request))})),
        // A proof seen earlier belongs to another nonce.
        |_| (200, json!({"version": 1, "instance": INSTANCE, "proof": verenu::server_proof(SECRET, "00112233445566778899aabbccddeeff")})),
        |request| {
            let proof = verenu::server_proof(SECRET, nonce(request));
            (200, json!({"version": 1, "instance": "00000000-2222-4333-8444-555555555555", "proof": proof}))
        },
    ];
    for (index, impostor) in impostors.into_iter().enumerate() {
        let server = Server::start(impostor);
        let mut host = Host::start(&server.data);
        assert_eq!(host.ask(json!({"id": "1", "op": "hello"}))["result"]["running"], false, "{index}");
        for op in ["pair", "pair_status", "unpair", "ready", "start"] {
            let mut request = json!({"id": "2", "op": op, "token": TOKEN});
            if op == "pair" {
                request["name"] = "Web notes".into();
            }
            let reply = host.ask(request);
            assert_eq!(reply["error"]["code"], "not_running", "{index} {op}");
        }
        for op in ["status", "stop", "cancel"] {
            let reply = host.ask(json!({"id": "3", "op": op, "token": TOKEN, "session": SESSION}));
            assert_eq!(reply["error"]["code"], "not_running", "{index} {op}");
        }
        assert_eq!(host.close().0, 0);
        let log = server.log.lock().unwrap();
        assert_eq!(log.len(), 9, "{index}");
        assert!(log.iter().all(|request| request.path == "/v1/status" && !format!("{request:?}").contains(TOKEN)), "{index}");
        let nonces: std::collections::HashSet<_> = log.iter().map(nonce).collect();
        assert_eq!(nonces.len(), log.len(), "every connection needs a fresh nonce");
    }
}

#[test]
fn a_descriptor_without_a_secret_is_not_trusted() {
    let server = Server::start(answer);
    let port = server_port(&server);
    std::fs::write(server.data.join("agent-session.json"), json!({"version": 1, "port": port, "instance": INSTANCE}).to_string()).unwrap();
    let mut host = Host::start(&server.data);
    assert_eq!(host.ask(json!({"id": "1", "op": "pair", "token": TOKEN, "name": "Web notes"}))["error"]["code"], "not_running");
    assert!(server.log.lock().unwrap().is_empty());
}

fn server_port(server: &Server) -> Value {
    let descriptor = std::fs::read(server.data.join("agent-session.json")).unwrap();
    serde_json::from_slice::<Value>(&descriptor).unwrap()["port"].clone()
}

#[cfg(unix)]
#[test]
fn a_descriptor_others_could_have_written_is_ignored() {
    let server = Server::start(answer);
    let descriptor = server.data.join("agent-session.json");
    let running = || Host::start(&server.data).ask(json!({"id": "1", "op": "hello"}))["result"]["running"].clone();
    assert_eq!(running(), true);
    set_mode(&descriptor, 0o666);
    assert_eq!(running(), false);
    set_mode(&descriptor, 0o600);
    set_mode(&server.data, 0o777);
    assert_eq!(running(), false);
    set_mode(&server.data, 0o700);
    let target = server.data.join("elsewhere.json");
    std::fs::rename(&descriptor, &target).unwrap();
    std::os::unix::fs::symlink(&target, &descriptor).unwrap();
    assert_eq!(running(), false);
}

#[test]
fn bad_input_is_answered_and_never_reaches_the_app() {
    let server = Server::start(answer);
    let mut host = Host::start(&server.data);
    assert_eq!(host.ask(json!("garbage"))["error"]["code"], "invalid");
    assert_eq!(host.ask(json!({"id": "x", "op": "invoke", "command": "get_all_settings"}))["error"]["code"], "unknown_op");
    host.input.as_mut().unwrap().write_all(&[0; 4]).unwrap();
    assert_eq!(host.receive()["error"]["code"], "invalid");
    assert_eq!(host.ask(json!({"id": "still here", "op": "nope"}))["id"], "still here");
    host.input.as_mut().unwrap().write_all(&u32::MAX.to_ne_bytes()).unwrap();
    assert_eq!(host.receive()["error"]["code"], "invalid");
    assert_eq!(host.close().0, 1);
    assert!(server.log.lock().unwrap().is_empty());
}

#[test]
fn an_invalid_app_id_is_refused_without_output() {
    let server = Server::start(answer);
    let output = command(&server.data, "chrome-extension://not-an-id/").output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(server.log.lock().unwrap().is_empty());
}
