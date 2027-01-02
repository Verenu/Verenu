#[cfg(target_os = "macos")]
mod apple;
pub mod download;
pub mod engine;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod fluid;
mod fluid_download;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(test, unix)))]
mod fluid_io;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), test))]
mod fluid_protocol;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), all(test, unix)))]
mod integrity_cache;
pub mod manager;
pub mod model;
mod moonshine;
pub mod transcribe;
pub mod vocabulary;

/// Shown when the selected model has no files on this device.
/// Analytics matches it exactly to name the cause.
pub(crate) const MODEL_NOT_DOWNLOADED: &str = "Download the selected local model.";

pub fn fluid_supported() -> bool {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        extern "C" {
            fn verenu_speech_os_major() -> libc::c_long;
        }
        unsafe { verenu_speech_os_major() >= 14 }
    }
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    {
        false
    }
}

pub use manager::{LocalTranscriptionManager, LocalTranscriptionState};
pub use model::LocalSttModelInfo;
