use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

use crate::api::{fetch::Download, model_download::while_wanted};

const LLAMA_CPP_TAG: &str = "b9842";

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LlamaBackend {
    #[cfg_attr(not(windows), allow(dead_code))]
    Cuda,
    #[cfg_attr(not(windows), allow(dead_code))]
    Vulkan,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Metal,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Cpu,
}

impl LlamaBackend {
    pub fn approx_download_mb(self) -> u64 {
        match self {
            LlamaBackend::Cuda => 622,
            LlamaBackend::Vulkan => 30,
            LlamaBackend::Metal => 10,
            LlamaBackend::Cpu => 16,
        }
    }

    fn assets(self) -> Vec<RuntimeAsset> {
        let base =
            format!("https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_CPP_TAG}");
        match self {
            LlamaBackend::Cuda => vec![
                RuntimeAsset {
                    url: format!("{base}/llama-{LLAMA_CPP_TAG}-bin-win-cuda-12.4-x64.zip"),
                    sha256: "0bec7fac740b4baa1ce88b51ada8ec301c4319ee71931ab518dd777ba316bbbe",
                },
                RuntimeAsset {
                    url: format!("{base}/cudart-llama-bin-win-cuda-12.4-x64.zip"),
                    sha256: "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6",
                },
            ],
            LlamaBackend::Vulkan => vec![RuntimeAsset {
                url: {
                    #[cfg(target_os = "linux")]
                    { format!("{base}/llama-{LLAMA_CPP_TAG}-bin-ubuntu-vulkan-x64.tar.gz") }
                    #[cfg(not(target_os = "linux"))]
                    { format!("{base}/llama-{LLAMA_CPP_TAG}-bin-win-vulkan-x64.zip") }
                },
                sha256: {
                    #[cfg(target_os = "linux")]
                    { "79cb630e029a1a0bc1be4342f293850f874a1ffe2453e8dfb1efefcb9789bb9c" }
                    #[cfg(not(target_os = "linux"))]
                    { "8056f5c2fd8863a9b02719db527edd3c51f16567abb26981de4292d8d797444e" }
                },
            }],
            LlamaBackend::Metal => vec![RuntimeAsset {
                url: format!("{base}/llama-{LLAMA_CPP_TAG}-bin-macos-arm64.tar.gz"),
                sha256: "c2903c14b9e0cf60a62fc85b8b8ab379267f5f849b9c6f29c8a4e21d299fa62b",
            }],
            LlamaBackend::Cpu => vec![RuntimeAsset {
                url: {
                    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
                    { format!("{base}/llama-{LLAMA_CPP_TAG}-bin-ubuntu-arm64.tar.gz") }
                    #[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
                    { format!("{base}/llama-{LLAMA_CPP_TAG}-bin-ubuntu-x64.tar.gz") }
                    #[cfg(not(target_os = "linux"))]
                    { format!("{base}/llama-{LLAMA_CPP_TAG}-bin-macos-x64.tar.gz") }
                },
                sha256: {
                    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
                    { "4b058271f177814390a430fb3954240a56301386a4f2d6aea48f8bdd284771a2" }
                    #[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
                    { "0052bb62c9752abf0e4e2412d0a16637b9c8dc02d517572b18ed42b461aebbef" }
                    #[cfg(not(target_os = "linux"))]
                    { "ec167296de6b1e9fd6510c181b6424973515a78dac916d83aad4734b3f89bf2b" }
                },
            }],
        }
    }
}

struct RuntimeAsset {
    url: String,
    sha256: &'static str,
}

pub fn detect_backend() -> LlamaBackend {
    #[cfg(windows)]
    {
        if nvidia_gpu_present() {
            LlamaBackend::Cuda
        } else {
            LlamaBackend::Vulkan
        }
    }
    #[cfg(target_os = "macos")]
    {
        if cfg!(target_arch = "aarch64") {
            LlamaBackend::Metal
        } else {
            LlamaBackend::Cpu
        }
    }
    #[cfg(target_os = "linux")]
    {
        if cfg!(target_arch = "x86_64") && vulkan_gpu_present() { LlamaBackend::Vulkan } else { LlamaBackend::Cpu }
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    { LlamaBackend::Cpu }
}

/// `vulkaninfo` wakes the graphics driver, which takes 0.3 s and several times that when a page asks more than once
/// at the same time. The graphics card does not change while Verenu runs, so the first answer is kept and shared.
#[cfg(target_os = "linux")]
fn vulkan_gpu_present() -> bool {
    static PRESENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PRESENT.get_or_init(|| {
        std::process::Command::new("vulkaninfo").arg("--summary")
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .status().map(|status| status.success()).unwrap_or(false)
    })
}

#[cfg(windows)]
fn nvidia_gpu_present() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    std::process::Command::new("nvidia-smi")
        .arg("--query-gpu=name")
        .arg("--format=csv,noheader")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub(crate) fn runtime_binary_name() -> &'static str {
    #[cfg(windows)]
    {
        "llama-server.exe"
    }
    #[cfg(not(windows))]
    {
        "llama-server"
    }
}

pub fn runtime_root() -> PathBuf {
    #[cfg(target_os = "android")]
    return crate::android::local_ai::native_library_dir()
        .unwrap_or_else(|_| Path::new(""))
        .to_path_buf();
    #[cfg(not(target_os = "android"))]
    super::LocalLlmManager::shared_models_root().join("bin")
}

/// An engine can run here: the downloaded one, one named by `VERENU_LLAMA_SERVER_PATH`, or one shipped with the app.
/// `runtime::resolve_llama_server_binary` picks between the same three.
pub fn is_runtime_available() -> bool {
    if is_runtime_installed(&runtime_root()) {
        return true;
    }
    #[cfg(target_os = "android")]
    return false;
    #[cfg(not(target_os = "android"))]
    {
        std::env::var_os("VERENU_LLAMA_SERVER_PATH").is_some()
            || BUNDLED_RUNTIME.get().is_some_and(|binary| binary.is_file())
    }
}

/// Where an engine shipped with the app would be. Set once at startup, because only the running app knows its folder.
#[cfg(not(target_os = "android"))]
pub static BUNDLED_RUNTIME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn is_runtime_installed(root: &Path) -> bool {
    #[cfg(target_os = "android")]
    return root.join(crate::android::local_ai::LLAMA_BINARY).is_file();
    #[cfg(not(target_os = "android"))]
    {
        root.join(runtime_binary_name()).is_file() && !unfinished_marker(root).exists()
    }
}

/// There while an install runs. The program can arrive before the libraries it needs, as with CUDA.
pub(super) fn unfinished_marker(root: &Path) -> PathBuf {
    root.join(".download-tmp").join("unfinished")
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct LocalLlmRuntimeInfo {
    pub installed: bool,
    pub is_downloading: bool,
    pub backend: LlamaBackend,
    pub approx_download_mb: u64,
}

pub fn runtime_info(is_downloading: bool) -> LocalLlmRuntimeInfo {
    let backend = detect_backend();
    LocalLlmRuntimeInfo {
        installed: is_runtime_available(),
        is_downloading,
        backend,
        approx_download_mb: if cfg!(target_os = "android") {
            0
        } else {
            backend.approx_download_mb()
        },
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct LocalLlmRuntimeDownloadProgressPayload {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub progress: f32,
    pub stage: &'static str,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct LocalLlmRuntimeEventPayload {
    pub error: Option<String>,
}

fn emit_progress(app: &AppHandle, downloaded: u64, total: Option<u64>, stage: &'static str) {
    let progress = total
        .map(|total| {
            if total == 0 {
                0.0
            } else {
                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
            }
        })
        .unwrap_or(0.0);
    let _ = app.emit(
        "local-llm-runtime-download-progress",
        LocalLlmRuntimeDownloadProgressPayload {
            downloaded_bytes: downloaded,
            total_bytes: total,
            progress,
            stage,
        },
    );
}

fn ensure_not_cancelled(cancel: &AtomicBool) -> anyhow::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("download cancelled")
    }
    Ok(())
}

async fn download_to_file(
    app: &AppHandle,
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    aggregate_downloaded: &mut u64,
    aggregate_total: Option<u64>,
) -> anyhow::Result<()> {
    let _consent = crate::legal_consent::network_permit().await?;
    ensure_not_cancelled(cancel)?;
    let mut download = while_wanted(cancel, Download::start(url, 0)).await?;
    let aggregate_total = if *aggregate_downloaded == 0 {
        aggregate_total.or(download.total())
    } else {
        aggregate_total
    };

    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::File::create(dest).await?;
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    while let Some(chunk) = while_wanted(cancel, download.chunk()).await? {
        file.write_all(&chunk).await?;
        *aggregate_downloaded += chunk.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(150) {
            emit_progress(app, *aggregate_downloaded, aggregate_total, "downloading");
            last_emit = Instant::now();
        }
    }
    file.flush().await?;
    Ok(())
}

#[cfg(windows)]
fn extract_archive(archive_path: &Path, dest: &Path) -> anyhow::Result<()> {
    extract_zip_archive(archive_path, dest)
}

#[cfg(any(windows, test))]
fn extract_zip_archive(archive_path: &Path, dest: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let Some(file_name) = name.file_name() else {
            continue;
        };
        let out_path = dest.join(file_name);
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn extract_archive(archive_path: &Path, dest: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(archive_path)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let entry_type = entry.header().entry_type();

        if entry_type.is_symlink() {
            let path = entry.path()?.into_owned();
            let Some(file_name) = path.file_name() else {
                continue;
            };
            let out_path = dest.join(file_name);
            if let Some(target) = entry.link_name()? {
                let Some(target_file_name) = target.file_name() else {
                    continue;
                };
                if out_path.symlink_metadata().is_ok() {
                    let _ = std::fs::remove_file(&out_path);
                }
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(target_file_name, &out_path)?;
                }
            }
            continue;
        }

        if !entry_type.is_file() {
            continue;
        }
        let path = entry.path()?.into_owned();
        let Some(file_name) = path.file_name() else {
            continue;
        };
        let out_path = dest.join(file_name);
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(mode) = entry.header().mode() {
                let _ = std::fs::set_permissions(&out_path, std::fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn extract_archive(_archive_path: &Path, _dest: &Path) -> anyhow::Result<()> {
    anyhow::bail!("local LLM runtime is only supported on Windows and macOS")
}

pub async fn ensure_llama_server_binary(
    app: &AppHandle,
    cancel: &AtomicBool,
) -> anyhow::Result<PathBuf> {
    #[cfg(target_os = "android")]
    {
        let _ = (app, cancel);
        return crate::android::local_ai::llama_binary();
    }
    #[cfg(not(target_os = "android"))]
    {
        let result = ensure_llama_server_binary_inner(app, cancel).await;
        if result.is_err() {
            let root = runtime_root();
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(root)).await;
        }
        result
    }
}

async fn ensure_llama_server_binary_inner(
    app: &AppHandle,
    cancel: &AtomicBool,
) -> anyhow::Result<PathBuf> {
    let root = runtime_root();
    let binary_path = root.join(runtime_binary_name());

    #[cfg(target_os = "macos")]
    if binary_path.is_file() && !root.join("libllama-common.0.dylib").exists() {
        log::warn!("local-llm: local runtime dynamic library libllama-common.0.dylib not found, forcing repair re-download");
        tokio::fs::remove_dir_all(&root).await?;
    }

    if is_runtime_installed(&root) {
        return Ok(binary_path);
    }

    tokio::fs::create_dir_all(&root).await?;
    let backend = detect_backend();
    let assets = backend.assets();

    let tmp_dir = root.join(".download-tmp");
    tokio::fs::create_dir_all(&tmp_dir).await?;
    tokio::fs::write(unfinished_marker(&root), b"").await?;

    let mut downloaded = 0u64;
    for (idx, asset) in assets.iter().enumerate() {
        ensure_not_cancelled(cancel)?;
        let archive_path = tmp_dir.join(format!("asset-{idx}.tmp"));
        download_to_file(
            app,
            &asset.url,
            &archive_path,
            cancel,
            &mut downloaded,
            None,
        )
        .await?;

        let hash_path = archive_path.clone();
        let actual =
            tokio::task::spawn_blocking(move || super::download::sha256_hex(&hash_path)).await??;
        if actual != asset.sha256 {
            log::error!(
                "local-llm: runtime asset checksum mismatch url={} expected={} actual={}",
                asset.url,
                asset.sha256,
                actual
            );
            let _ = tokio::fs::remove_dir_all(&tmp_dir).await;
            let _ = tokio::fs::remove_dir_all(&root).await;
            anyhow::bail!(
                "downloaded runtime asset failed checksum verification: {}",
                asset.url
            );
        }

        emit_progress(app, downloaded, None, "extracting");
        let extract_archive_path = archive_path.clone();
        let extract_root = root.clone();
        tokio::task::spawn_blocking(move || extract_archive(&extract_archive_path, &extract_root))
            .await??;
        let _ = tokio::fs::remove_file(&archive_path).await;
    }
    tokio::fs::remove_file(unfinished_marker(&root)).await?;
    let _ = tokio::fs::remove_dir_all(&tmp_dir).await;

    if !binary_path.is_file() {
        anyhow::bail!(
            "downloaded {} runtime archive(s) but {} was not present afterward",
            assets.len(),
            runtime_binary_name()
        );
    }

    Ok(binary_path)
}

pub fn cleanup_failed_runtime_download(root: &Path) {
    let _ = std::fs::remove_dir_all(root.join(".download-tmp"));
}

pub fn delete_runtime(root: &Path) -> anyhow::Result<()> {
    if cfg!(target_os = "android") {
        anyhow::bail!("The Android cleanup runtime is included with the app. Delete model downloads to reclaim storage.")
    }
    if root.is_dir() {
        std::fs::remove_dir_all(root)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::LlamaBackend;

    #[cfg(not(target_os = "android"))]
    #[test]
    fn an_engine_without_its_libraries_is_not_installed() {
        let root = std::env::temp_dir().join(format!("verenu-engine-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join(".download-tmp")).unwrap();
        std::fs::write(root.join(super::runtime_binary_name()), b"").unwrap();
        std::fs::write(super::unfinished_marker(&root), b"").unwrap();
        assert!(!super::is_runtime_installed(&root));
        std::fs::remove_file(super::unfinished_marker(&root)).unwrap();
        assert!(super::is_runtime_installed(&root));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn cuda_ships_main_build_plus_separate_cudart_bundle() {
        let assets = LlamaBackend::Cuda.assets();
        assert_eq!(
            assets.len(),
            2,
            "CUDA needs the main build and the cudart DLL bundle"
        );
        assert!(assets[0].url.contains("bin-win-cuda"));
        assert!(assets[1].url.contains("cudart-llama-bin-win-cuda"));
    }

    #[test]
    fn vulkan_metal_cpu_ship_a_single_asset() {
        for backend in [LlamaBackend::Vulkan, LlamaBackend::Metal, LlamaBackend::Cpu] {
            let assets = backend.assets();
            assert_eq!(
                assets.len(),
                1,
                "{backend:?} should ship exactly one archive"
            );
        }
    }

    #[test]
    fn every_backend_targets_the_right_platform_asset() {
        assert!(LlamaBackend::Cuda.assets()[0].url.contains("win-cuda"));
        #[cfg(target_os = "linux")]
        assert!(LlamaBackend::Vulkan.assets()[0].url.contains("ubuntu-vulkan"));
        #[cfg(not(target_os = "linux"))]
        assert!(LlamaBackend::Vulkan.assets()[0].url.contains("win-vulkan"));
        assert!(LlamaBackend::Metal.assets()[0].url.contains("macos-arm64"));
        #[cfg(target_os = "linux")]
        assert!(LlamaBackend::Cpu.assets()[0].url.contains("ubuntu-"));
        #[cfg(not(target_os = "linux"))]
        assert!(LlamaBackend::Cpu.assets()[0].url.contains("macos-x64"));
    }

    #[test]
    fn all_asset_urls_use_the_same_pinned_release_tag() {
        for backend in [
            LlamaBackend::Cuda,
            LlamaBackend::Vulkan,
            LlamaBackend::Metal,
            LlamaBackend::Cpu,
        ] {
            for asset in backend.assets() {
                assert!(
                    asset.url.contains(super::LLAMA_CPP_TAG),
                    "url {} missing pinned tag {}",
                    asset.url,
                    super::LLAMA_CPP_TAG
                );
            }
        }
    }

    #[test]
    fn every_runtime_asset_has_a_well_formed_sha256() {
        for backend in [
            LlamaBackend::Cuda,
            LlamaBackend::Vulkan,
            LlamaBackend::Metal,
            LlamaBackend::Cpu,
        ] {
            for asset in backend.assets() {
                assert_eq!(
                    asset.sha256.len(),
                    64,
                    "{} sha256 is {} chars, expected 64",
                    asset.url,
                    asset.sha256.len()
                );
                assert!(
                    asset
                        .sha256
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                    "{} sha256 is not lowercase hex: {}",
                    asset.url,
                    asset.sha256
                );
            }
        }
    }

    #[test]
    fn zip_runtime_extraction_preserves_files_and_skips_parent_paths() {
        use std::io::Write;

        let root = std::env::temp_dir().join(format!("verenu-zip-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("runtime")).unwrap();
        let archive_path = root.join("runtime.zip");
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&archive_path).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        archive.add_directory("nested/", options).unwrap();
        archive
            .start_file("nested/llama-server.exe", options)
            .unwrap();
        archive.write_all(b"synthetic runtime").unwrap();
        archive.start_file("../outside.dll", options).unwrap();
        archive.write_all(b"must not extract").unwrap();
        archive.finish().unwrap();

        super::extract_zip_archive(&archive_path, &root.join("runtime")).unwrap();

        assert_eq!(
            std::fs::read(root.join("runtime/llama-server.exe")).unwrap(),
            b"synthetic runtime"
        );
        assert_eq!(std::fs::read_dir(root.join("runtime")).unwrap().count(), 1);
        assert!(!root.join("outside.dll").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cuda_is_the_heaviest_download_estimate() {
        assert!(
            LlamaBackend::Cuda.approx_download_mb() > LlamaBackend::Vulkan.approx_download_mb()
        );
        assert!(
            LlamaBackend::Vulkan.approx_download_mb() > LlamaBackend::Metal.approx_download_mb()
        );
    }
}
