use super::manager::LocalTranscriptionManager;
use std::sync::Arc;
use std::time::Duration;
use tauri::AppHandle;

pub const LOCAL_TRANSCRIPTION_TIMEOUT: Duration = Duration::from_secs(120);

struct CancelOnDrop(Arc<std::sync::atomic::AtomicBool>);
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// The model takes one recording at a time. The dictation before this one can still be using it,
/// except on Android, where there is never one before.
async fn next_permit(manager: &LocalTranscriptionManager) -> Option<super::manager::TranscriptionPermit> {
    let deadline = tokio::time::Instant::now() + LOCAL_TRANSCRIPTION_TIMEOUT;
    loop {
        let permit = manager.transcription_permit();
        if permit.is_some() || !cfg!(desktop) || tokio::time::Instant::now() >= deadline {
            return permit;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn transcribe(
    manager: LocalTranscriptionManager,
    app: AppHandle,
    model_id: String,
    samples: Arc<Vec<f32>>,
    sample_rate: u32,
    language: String,
    vocabulary: super::vocabulary::Vocabulary,
    // Set only for confirmed speech that already came back empty.
    force_text: bool,
    // Runs once the model is in memory, before it starts on the audio.
    on_ready: impl FnOnce() + Send + 'static,
) -> anyhow::Result<String> {
    let Some(permit) = next_permit(&manager).await else {
        anyhow::bail!("local transcription is still stopping; try again shortly");
    };
    let manager_for_task = manager.clone();
    let cancellation = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(Arc::clone(&cancellation));
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        manager_for_task.transcribe_blocking(
            &app,
            &model_id,
            &samples,
            sample_rate,
            &language,
            &vocabulary,
            force_text,
            &cancellation,
            on_ready,
        )
    });
    match tokio::time::timeout(LOCAL_TRANSCRIPTION_TIMEOUT, task).await {
        Ok(result) => result?,
        Err(_) => anyhow::bail!(
            "local transcription timed out after {} seconds; the native inference is still winding down",
            LOCAL_TRANSCRIPTION_TIMEOUT.as_secs()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_second_dictation_waits_for_the_model_instead_of_failing() {
        let manager = LocalTranscriptionManager::new();
        let first = manager.transcription_permit().expect("free");
        let second = {
            let manager = manager.clone();
            tokio::spawn(async move { next_permit(&manager).await.is_some() })
        };
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(!second.is_finished());
        drop(first);
        assert!(tokio::time::timeout(Duration::from_secs(5), second).await.expect("the model is free").unwrap());
    }
}
