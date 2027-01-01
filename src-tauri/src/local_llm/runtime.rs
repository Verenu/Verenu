use super::model::{prompt_family_for_model, LocalLlmModelManifest, LocalLlmPromptFamily};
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

impl ManagedLocalLlmServer {
    pub fn stop(&mut self) -> anyhow::Result<()> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        Ok(())
    }

}

impl Drop for ManagedLocalLlmServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn llama_server_binary_name() -> &'static str {
    #[cfg(windows)]
    {
        "llama-server.exe"
    }
    #[cfg(not(windows))]
    {
        "llama-server"
    }
}

#[cfg(not(target_os = "android"))]
pub fn bundled_runtime(app: &AppHandle) -> PathBuf {
    app.path()
        .resolve(
            std::path::PathBuf::from("bin").join(llama_server_binary_name()),
            tauri::path::BaseDirectory::Resource,
        )
        .unwrap_or_else(|_| PathBuf::from(llama_server_binary_name()))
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

        #[cfg(target_os = "macos")]
        {
            let bin_dir = crate::app_data_dir().join("models").join("bin");
            let candidate = bin_dir.join(llama_server_binary_name());
            if candidate.is_file()
                && !super::binary::unfinished_marker(&bin_dir).exists()
                && !bin_dir.join("libllama-common.0.dylib").exists()
            {
                log::warn!("local-llm: local runtime dynamic library libllama-common.0.dylib not found, deleting corrupt runtime directory to force download repair");
                let _ = std::fs::remove_dir_all(&bin_dir);
            }
        }

        let candidates = [
            crate::app_data_dir()
                .join("models")
                .join("bin")
                .join(llama_server_binary_name()),
            bundled_runtime(app),
        ];

        for candidate in candidates {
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
            "--threads",
            "2",
            "--threads-batch",
            "2",
            "--poll",
            "0",
            "--poll-batch",
            "0",
            "--parallel",
            "1",
            "--batch-size",
            "128",
            "--ubatch-size",
            "128",
            "--n-gpu-layers",
            "0",
            "--no-warmup",
        ]);
    }
    command
        .arg("-m")
        .arg(model_path)
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("--ctx-size")
        .arg("4096")
        .arg("--reasoning")
        .arg("off")
        .arg("--reasoning-budget")
        .arg("0");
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
    stop: Vec<String>,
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

fn stop_sequences_for_family(family: LocalLlmPromptFamily) -> Vec<String> {
    match family {
        LocalLlmPromptFamily::Gemma4 => vec!["<end_of_turn>".to_string()],
        LocalLlmPromptFamily::Qwen25 | LocalLlmPromptFamily::Smollm2 => {
            vec!["<|im_end|>".to_string()]
        }
        LocalLlmPromptFamily::Phi3 => vec!["<|end|>".to_string()],
        LocalLlmPromptFamily::Granite33 => vec!["<|end_of_text|>".to_string()],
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
    attempt.finish_reason.as_deref() == Some("length")
        && attempt
            .content
            .as_deref()
            .is_some_and(|output| input_chars > 20 && !output.is_empty())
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
    let stop = prompt_family_for_model(model_id)
        .map(stop_sequences_for_family)
        .unwrap_or_default();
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

pub async fn request_cleanup(
    endpoint: &str,
    model_id: &str,
    prompt: &str,
    text: &str,
    max_tokens: u32,
) -> anyhow::Result<String> {
    request_cleanup_with_alternate(endpoint, model_id, prompt, text, None, max_tokens).await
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
    let input_texts = alternate_text
        .map(|alternate| vec![primary_text, alternate])
        .unwrap_or_else(|| vec![primary_text]);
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
    use super::{
        cleanup_request_body, looks_truncated, read_prompt_ahead, stop_sequences_for_family,
        ChatAttempt, LocalLlmPromptFamily,
    };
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

    fn attempt(content: Option<&str>, finish_reason: Option<&str>) -> ChatAttempt {
        ChatAttempt {
            content: content.map(str::to_string),
            finish_reason: finish_reason.map(str::to_string),
        }
    }

    #[test]
    fn truncation_detected_when_length_cutoff_and_content_far_shorter_than_input() {
        let result = attempt(Some(&"x".repeat(57)), Some("length"));
        assert!(looks_truncated(&result, 256));
    }

    #[test]
    fn not_flagged_when_finish_reason_is_a_natural_stop() {
        let result = attempt(Some(&"x".repeat(57)), Some("stop"));
        assert!(!looks_truncated(&result, 256));
    }

    #[test]
    fn flagged_even_when_content_is_comparable_length_to_input() {
        let result = attempt(Some(&"x".repeat(200)), Some("length"));
        assert!(looks_truncated(&result, 256));
    }

    #[test]
    fn not_flagged_for_tiny_inputs_even_if_short() {
        let result = attempt(Some("hi"), Some("length"));
        assert!(!looks_truncated(&result, 10));
    }

    #[test]
    fn every_prompt_family_has_a_non_empty_stop_sequence() {
        for family in [
            LocalLlmPromptFamily::Gemma4,
            LocalLlmPromptFamily::Qwen25,
            LocalLlmPromptFamily::Phi3,
            LocalLlmPromptFamily::Smollm2,
            LocalLlmPromptFamily::Granite33,
        ] {
            let stops = stop_sequences_for_family(family);
            assert!(
                !stops.is_empty(),
                "{family:?} has no stop sequence configured"
            );
            assert!(stops.iter().all(|s| !s.trim().is_empty()));
        }
    }

    #[test]
    fn gemma_stop_sequence_matches_its_real_turn_marker() {
        assert_eq!(
            stop_sequences_for_family(LocalLlmPromptFamily::Gemma4),
            vec!["<end_of_turn>".to_string()]
        );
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
