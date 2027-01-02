use super::binary::runtime_binary_name;
use super::model::{manifest_by_id, LocalLlmModelManifest, LocalLlmPromptFamily};
use serde::{Deserialize, Serialize};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

pub struct ManagedLocalLlmServer {
    child: Child,
    pub endpoint: String,
}

impl Drop for ManagedLocalLlmServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(not(target_os = "android"))]
pub fn bundled_runtime(app: &AppHandle) -> PathBuf {
    app.path()
        .resolve(
            PathBuf::from("bin").join(runtime_binary_name()),
            tauri::path::BaseDirectory::Resource,
        )
        .unwrap_or_else(|_| PathBuf::from(runtime_binary_name()))
}

fn resolve_llama_server_binary(app: &AppHandle) -> anyhow::Result<PathBuf> {
    #[cfg(target_os = "android")]
    {
        let _ = app;
        return crate::android::local_ai::llama_binary();
    }

    #[cfg(not(target_os = "android"))]
    {
        if let Some(path) = std::env::var_os("VERENU_LLAMA_SERVER_PATH") {
            return Ok(PathBuf::from(path));
        }

        let bin_dir = super::binary::runtime_root();
        #[cfg(target_os = "macos")]
        {
            if super::binary::is_runtime_installed(&bin_dir)
                && !bin_dir.join("libllama-common.0.dylib").exists()
            {
                log::warn!("local-llm: local runtime dynamic library libllama-common.0.dylib not found, deleting corrupt runtime directory to force download repair");
                let _ = std::fs::remove_dir_all(&bin_dir);
            }
        }

        for candidate in [bin_dir.join(runtime_binary_name()), bundled_runtime(app)] {
            let unfinished = candidate.parent().is_some_and(|dir| super::binary::unfinished_marker(dir).exists());
            if candidate.is_file() && !unfinished {
                return Ok(candidate);
            }
        }

        anyhow::bail!(
        "Local cleanup runtime not installed. Go to Settings \u{2192} Models \u{2192} Cleanup downloads to download it."
    )
    }
}

fn pick_local_port() -> anyhow::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

fn server_command(binary: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // llama-server is a console program and release Verenu has no console to
        // share, so Windows would open a window that can take focus from the
        // paste target. Windows ignores this flag if DETACHED_PROCESS or
        // CREATE_NEW_CONSOLE is also set.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn start_server_process(
    binary: &Path,
    model_path: &Path,
    port: u16,
) -> anyhow::Result<Child> {
    let mut command = server_command(binary);
    #[cfg(target_os = "android")]
    {
        command.env(
            "LD_LIBRARY_PATH",
            crate::android::local_ai::native_library_dir()?,
        );
        command.args([
            "--threads", "2", "--threads-batch", "2", "--poll", "0", "--poll-batch", "0",
            "--parallel", "1", "--batch-size", "128", "--ubatch-size", "128",
            "--n-gpu-layers", "0", "--no-warmup",
        ]);
    }
    command
        .arg("-m")
        .arg(model_path)
        .args(["--host", "127.0.0.1", "--port"])
        .arg(port.to_string())
        .args(["--ctx-size", "4096", "--reasoning", "off", "--reasoning-budget", "0"]);
    Ok(command.spawn()?)
}

async fn wait_until_ready(
    endpoint: &str,
    child: &mut Child,
) -> anyhow::Result<()> {
    let _consent = crate::legal_consent::network_permit().await?;
    let started_at = Instant::now();
    let url = format!("{endpoint}/v1/models");
    loop {
        crate::legal_consent::require_network()?;
        if started_at.elapsed() > Duration::from_secs(45) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("local cleanup runtime timed out while starting")
        }
        if let Some(status) = child.try_wait()? {
            anyhow::bail!(
                "local cleanup runtime exited during startup with status {status}"
            )
        }

        match crate::legal_consent::while_network_allowed(crate::api::client::get().get(&url).send()).await? {
            Ok(resp) if resp.status().is_success() => return Ok(()),
            Ok(_) | Err(_) => {
                crate::legal_consent::while_network_allowed(tokio::time::sleep(Duration::from_millis(250))).await?;
            }
        }
    }
}

pub async fn start_server(
    app: &AppHandle,
    manifest: &LocalLlmModelManifest,
    root: &Path,
) -> anyhow::Result<ManagedLocalLlmServer> {
    let _consent = crate::legal_consent::network_permit().await?;
    let binary = resolve_llama_server_binary(app)?;
    let model_path = manifest.primary_model_path(root);
    if !model_path.is_file() {
        anyhow::bail!("Downloaded local cleanup model is missing its primary GGUF file.")
    }
    let port = pick_local_port()?;
    let endpoint = format!("http://127.0.0.1:{port}");
    let child = start_server_process(&binary, &model_path, port)?;
    let mut server = ManagedLocalLlmServer {
        child,
        endpoint,
    };
    wait_until_ready(&server.endpoint, &mut server.child).await?;
    Ok(server)
}

#[derive(Serialize)]
struct ChatReq {
    model: String,
    messages: Vec<Msg>,
    max_tokens: u32,
    cache_prompt: bool,
    temperature: f32,
    repeat_penalty: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    stop: Vec<&'static str>,
}

#[derive(Serialize)]
struct Msg {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct ChatResp {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: MsgResp,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct MsgResp {
    #[serde(default)]
    content: String,
}

fn stop_sequence(family: LocalLlmPromptFamily) -> &'static str {
    match family {
        LocalLlmPromptFamily::Gemma4 => "<end_of_turn>",
        LocalLlmPromptFamily::Qwen25 | LocalLlmPromptFamily::Smollm2 => "<|im_end|>",
        LocalLlmPromptFamily::Phi3 => "<|end|>",
        LocalLlmPromptFamily::Granite33 => "<|end_of_text|>",
    }
}

struct ChatAttempt {
    content: Option<String>,
    finish_reason: Option<String>,
}

async fn send_chat_completion(endpoint: &str, body: &ChatReq) -> anyhow::Result<ChatAttempt> {
    let _consent = crate::legal_consent::network_permit().await?;
    let url = format!("{endpoint}/v1/chat/completions");
    let request = crate::api::client::get()
        .post(&url)
        .json(body)
        .send();
    let response = crate::legal_consent::while_network_allowed(request).await??;
    let status = response.status();
    let response = response.error_for_status()?;
    let parsed: ChatResp = crate::legal_consent::while_network_allowed(response.json()).await??;
    let choice = parsed.choices.into_iter().next();
    let content = choice
        .as_ref()
        .map(|c| c.message.content.trim().to_string())
        .filter(|s| !s.is_empty());
    let finish_reason = choice.as_ref().and_then(|c| c.finish_reason.clone());

    log::debug!(
        "local-llm: chat completion status={status} finish_reason={finish_reason:?} content_chars={}",
        content.as_ref().map(|s| s.chars().count()).unwrap_or(0),
    );

    Ok(ChatAttempt {
        content,
        finish_reason,
    })
}

fn looks_truncated(attempt: &ChatAttempt, input_chars: usize) -> bool {
    attempt.finish_reason.as_deref() == Some("length") && attempt.content.is_some() && input_chars > 20
}

fn retry_reason(attempt: &ChatAttempt, input_texts: &[&str]) -> Option<&'static str> {
    let primary = input_texts.first().copied().unwrap_or_default();
    if looks_truncated(attempt, primary.chars().count()) {
        return Some(
            "looks truncated (finish_reason=length — generation was cut off at the token budget)",
        );
    }
    if let Some(content) = attempt.content.as_deref() {
        if input_texts
            .iter()
            .all(|input| crate::api::prompts::looks_like_fabricated_content(input, content))
        {
            return Some("looks fabricated (output shares almost no words with the input)");
        }
        if input_texts
            .iter()
            .any(|input| crate::api::prompts::looks_like_perspective_flip(input, content))
        {
            return Some("looks like a perspective flip (you/I swapped)");
        }
    }
    None
}

fn cleanup_request_body(
    model_id: &str,
    prompt: &str,
    primary_text: &str,
    alternate_text: Option<&str>,
    max_tokens: u32,
) -> ChatReq {
    // Folded into a single "user" turn rather than a separate "system" role:
    // several local chat templates (Gemma's notably) don't define a system
    // slot at all, and llama-server can silently produce an empty completion
    // instead of erroring when one is sent. A single user turn works
    // regardless of whether the model's template supports a system role.
    let stop = manifest_by_id(model_id)
        .map(|manifest| stop_sequence(manifest.prompt_family))
        .into_iter()
        .collect();
    ChatReq {
        model: model_id.to_string(),
        messages: vec![Msg {
            role: "user".into(),
            content: format!(
                "{prompt}\n\n{}",
                crate::api::cleanup::format_transcript_input(primary_text, alternate_text)
            ),
        }],
        max_tokens,
        cache_prompt: true,
        temperature: 0.15,
        repeat_penalty: 1.1,
        stop,
    }
}

/// Has the engine read `prompt` before there is a transcript, so its prompt
/// cache covers the shared beginning of the first real cleanup. The reply and
/// any failure are ignored, and the request is dropped once `still_wanted` says
/// the dictation is over.
pub async fn read_prompt_ahead(
    endpoint: &str,
    model_id: &str,
    prompt: &str,
    still_wanted: impl Fn() -> bool,
) {
    let body = cleanup_request_body(model_id, prompt, "", None, 1);
    let abandoned = async {
        while still_wanted() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        biased;
        () = abandoned => log::debug!("local-llm: reading the prompt ahead was dropped"),
        result = send_chat_completion(endpoint, &body) => {
            if let Err(error) = result {
                log::debug!("local-llm: reading the prompt ahead failed: {error}");
            }
        }
    }
}

pub async fn request_cleanup_with_alternate(
    endpoint: &str,
    model_id: &str,
    prompt: &str,
    primary_text: &str,
    alternate_text: Option<&str>,
    max_tokens: u32,
) -> anyhow::Result<String> {
    let body = cleanup_request_body(model_id, prompt, primary_text, alternate_text, max_tokens);
    crate::api::cleanup_capture::request(|| serde_json::json!(body));
    let mut attempt = send_chat_completion(endpoint, &body).await?;
    let input_texts: Vec<&str> = std::iter::once(primary_text).chain(alternate_text).collect();
    if let Some(reason) = retry_reason(&attempt, &input_texts) {
        log::warn!("local-llm: completion {reason} — retrying once");
        crate::api::cleanup_capture::resend(attempt.content.as_deref(), reason);
        attempt = send_chat_completion(endpoint, &body).await?;
        if let Some(reason) = retry_reason(&attempt, &input_texts) {
            log::warn!("local-llm: retry also {reason}");
        }
    }
    if attempt.finish_reason.as_deref() == Some("length") {
        anyhow::bail!("Cleanup returned no complete final text (finish_reason=length); the original transcript was preserved.");
    }

    attempt.content.ok_or_else(|| {
        anyhow::anyhow!(
            "local cleanup runtime returned no choices (finish_reason={:?})",
            attempt.finish_reason
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{cleanup_request_body, looks_truncated, read_prompt_ahead, ChatAttempt};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const MODEL: &str = "qwen2.5-0.5b-instruct";

    async fn engine() -> (tokio::net::TcpListener, String) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        (listener, endpoint)
    }

    async fn read_request(stream: &mut tokio::net::TcpStream) -> serde_json::Value {
        let mut bytes = Vec::new();
        loop {
            assert_ne!(stream.read_buf(&mut bytes).await.unwrap(), 0);
            let text = String::from_utf8_lossy(&bytes);
            if let Some((_, body)) = text.split_once("\r\n\r\n") {
                if let Ok(json) = serde_json::from_str(body) {
                    return json;
                }
            }
        }
    }

    #[tokio::test]
    async fn reading_ahead_sends_one_short_request_and_ignores_failure() {
        crate::legal_consent::enable_test_consent();
        let (listener, endpoint) = engine().await;
        let (body, ()) = tokio::join!(
            async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let body = read_request(&mut stream).await;
                stream
                    .write_all(b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                    .await
                    .unwrap();
                body
            },
            read_prompt_ahead(&endpoint, MODEL, "fixed instructions", || true),
        );
        assert_eq!(body["max_tokens"], 1);
        assert_eq!(body["cache_prompt"], true);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err(),
            "a failure must not be retried"
        );
    }

    #[tokio::test]
    async fn cancelling_drops_the_request() {
        crate::legal_consent::enable_test_consent();
        let (listener, endpoint) = engine().await;
        let wanted = AtomicBool::new(true);
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                async {
                    let (mut stream, _) = listener.accept().await.unwrap();
                    read_request(&mut stream).await;
                    wanted.store(false, Ordering::SeqCst);
                    assert_eq!(stream.read(&mut [0; 8]).await.unwrap_or(0), 0);
                },
                read_prompt_ahead(&endpoint, MODEL, "fixed instructions", || {
                    wanted.load(Ordering::SeqCst)
                }),
            )
        })
        .await
        .expect("the engine never saw the request close");
    }

    #[tokio::test]
    async fn a_dictation_cancelled_during_loading_sends_nothing() {
        let (listener, endpoint) = engine().await;
        read_prompt_ahead(&endpoint, MODEL, "fixed instructions", || false).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    }

    #[test]
    fn read_ahead_message_starts_like_a_real_cleanup() {
        let message = |text, max_tokens| {
            cleanup_request_body(MODEL, "fixed instructions", text, None, max_tokens).messages[0]
                .content
                .clone()
        };
        let ahead = message("", 1);
        let shared = ahead.split_once("\n\n</raw_dictation>").unwrap().0;
        assert!(shared.starts_with("fixed instructions"));
        assert!(message("a synthetic sentence", 64).starts_with(shared));
    }

    #[test]
    fn output_cut_off_at_the_token_budget_is_truncated_except_for_tiny_inputs() {
        for (output_chars, finish_reason, input_chars, truncated) in [
            (57, "length", 256, true),
            (200, "length", 256, true),
            (57, "stop", 256, false),
            (2, "length", 10, false),
        ] {
            let attempt = ChatAttempt {
                content: Some("x".repeat(output_chars)),
                finish_reason: Some(finish_reason.into()),
            };
            assert_eq!(looks_truncated(&attempt, input_chars), truncated, "{output_chars} {finish_reason} {input_chars}");
        }
    }

    /// The test re-runs its own executable as a parent without a console, like
    /// release Verenu, and that parent starts it again as the console child.
    #[cfg(windows)]
    #[test]
    fn server_command_opens_no_console_window() {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        use std::time::{Duration, Instant};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

        #[link(name = "kernel32")]
        extern "system" {
            fn GetConsoleCP() -> u32;
            fn GetConsoleWindow() -> *mut core::ffi::c_void;
        }

        const ROLE: &str = "VERENU_TEST_CONSOLE_ROLE";
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        // Distinct from libtest's 0 and 101, so a run that matched no test or
        // panicked cannot be read as a result.
        const PARENT_FINISHED: i32 = 40;
        const NO_CONSOLE: i32 = 41;
        const NO_VISIBLE_WINDOW: i32 = 42;
        const VISIBLE_WINDOW: i32 = 43;

        let exe = std::env::current_exe().unwrap();
        let (_, module) = module_path!().split_once("::").unwrap();
        let test_name = format!("{module}::server_command_opens_no_console_window");
        let run_as = |command: &mut Command, role: &str| {
            command
                .args([test_name.as_str(), "--exact", "--nocapture"])
                .env(ROLE, role);
        };

        match std::env::var(ROLE).as_deref() {
            Ok("child") => {
                if unsafe { GetConsoleCP() } == 0 {
                    std::process::exit(NO_CONSOLE);
                }
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    let window = unsafe { GetConsoleWindow() };
                    if !window.is_null() && unsafe { IsWindowVisible(HWND(window)) }.as_bool() {
                        std::process::exit(VISIBLE_WINDOW);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                std::process::exit(NO_VISIBLE_WINDOW);
            }
            Ok("parent") => {
                assert_eq!(unsafe { GetConsoleCP() }, 0, "parent must have no console");

                let mut control = super::server_command(&exe);
                control.creation_flags(0); // replaces the flags, nothing else
                run_as(&mut control, "child");
                assert_eq!(
                    control.status().unwrap().code(),
                    Some(VISIBLE_WINDOW),
                    "control: without the flag the child must show a console window"
                );

                let mut server = super::server_command(&exe);
                run_as(&mut server, "child");
                assert_eq!(
                    server.status().unwrap().code(),
                    Some(NO_VISIBLE_WINDOW),
                    "the server command must give the child a console without a window"
                );
                std::process::exit(PARENT_FINISHED);
            }
            _ => {
                let mut parent = Command::new(&exe);
                parent.creation_flags(DETACHED_PROCESS);
                run_as(&mut parent, "parent");
                let output = parent.output().unwrap();
                assert_eq!(
                    output.status.code(),
                    Some(PARENT_FINISHED),
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        }
    }
}
