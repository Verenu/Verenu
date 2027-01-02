use super::*;

fn apple_config() -> store::PipelineConfig {
    let mut config = base_config();
    config.cleanup_default_model = "apple-intelligence/system".into();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    config
}

fn apple_calls() -> usize {
    fixture_hit_count("cleanup", "apple-intelligence", "system")
}

#[tokio::test(flavor = "current_thread")]
async fn apple_cleanup_refusal_retry_stays_on_apple_and_preserves_speech() {
    let _harness = start();
    let config = apple_config();
    heard("please send the note tomorrow");
    answer("cleanup", "apple-intelligence", "system", "As an AI, I cannot help with that.");
    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "please send the note tomorrow");
    assert_eq!(apple_calls(), 2);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 0);
    assert_eq!(result.history_entry.clean_text, result.injected_text);
}

#[cfg(not(target_os = "macos"))]
#[tokio::test(flavor = "current_thread")]
async fn unavailable_apple_only_chain_preserves_dictation_and_saved_selection() {
    let _harness = start();
    let mut config = apple_config();
    config.cleanup_fallback_models.clear();
    assert_eq!(store::parse_model_id(&config.cleanup_default_model).unwrap().0, store::APPLE_INTELLIGENCE);
    heard("please send the note tomorrow");
    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "please send the note tomorrow");
    assert_eq!(apple_calls(), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn apple_cleanup_cache_does_not_infer_unknown_provider() {
    let _harness = start();
    let config = apple_config();
    assert_eq!(config.key_for(store::APPLE_INTELLIGENCE), "");
    assert!(!config.provider_has_auth(store::APPLE_INTELLIGENCE));
    heard("please send the note tomorrow");
    answer("cleanup", "apple-intelligence", "system", "Please send the note tomorrow.");
    let mut request = base_request(config);
    request.db = Some(db::open(":memory:").unwrap());
    let first = run_pipeline_fixture(request.clone()).await.unwrap();
    let second = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(first.final_text_before_dictionary, "Please send the note tomorrow.");
    assert!(!first.cleanup_cache_key.is_empty());
    assert_eq!(first.cleanup_cache_key, second.cleanup_cache_key);
    assert!(first.api_used.contains("cleanup=apple-intelligence/system"));
    assert_eq!(second.api_used, "groq/whisper-large-v3-turbo/transcription");
    assert_eq!(second.history_entry.clean_text, first.history_entry.clean_text);
    assert_eq!(apple_calls(), 1);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn apple_cleanup_cache_never_labels_cloud_recovery_as_on_device() {
    let _harness = start();
    let config = apple_config();
    heard("please send the note tomorrow");
    fixture("cleanup", "apple-intelligence", "system", None, Some("provider"), Some("Synthetic model unavailable"));
    answer("cleanup", "openai", "gpt-4o-mini", "Please send the note tomorrow.");
    let mut request = base_request(config);
    request.db = Some(db::open(":memory:").unwrap());
    let first = run_pipeline_fixture(request.clone()).await.unwrap();
    let second = run_pipeline_fixture(request.clone()).await.unwrap();
    assert_eq!(first.final_text_before_dictionary, "Please send the note tomorrow.");
    assert!(first.api_used.contains("cleanup=openai/gpt-4o-mini"));
    assert!(!first.cleanup_cache_key.is_empty());
    assert_eq!(first.cleanup_cache_key, second.cleanup_cache_key);
    assert_eq!(second.injected_text, first.injected_text);
    assert_eq!(second.api_used, "groq/whisper-large-v3-turbo/transcription");
    let saved_api: String = request.db.as_ref().unwrap().lock().unwrap().query_row(
        "SELECT api_used FROM transcriptions WHERE id = ?1", [second.history_entry.id], |row| row.get(0),
    ).unwrap();
    assert_eq!(saved_api, second.api_used);
    assert_eq!(apple_calls(), 1);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 1);
}
