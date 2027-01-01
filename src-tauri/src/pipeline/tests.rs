use super::cache::{cleanup_cache_plan, cleanup_cache_plan_for_context, cleanup_context_fingerprint};

#[test]
fn cleanup_cache_key_uses_shared_context_identity() {
    let key = |context| cleanup_cache_plan_for_context(
        "Synthetic input", "casual", "medium", "", None, None, Some(context),
    ).key;
    assert_eq!(key("shared-context"), key("shared-context"));
    assert_ne!(key("shared-context"), key("another-context"));
    assert_ne!(key("everywhere"), key("shared-context"));
}
#[path = "apple_cleanup_tests.rs"]
mod apple_cleanup_tests;
#[path = "fusion_cleanup_tests.rs"]
mod fusion_cleanup_tests;
use super::gates::{strip_provider_artifacts, MIN_RECORDING_MS};
use super::stages_transcription::{capture_is_usable, gate_rejection, speech_gate_accepts, stop_failure};
use super::{
    append_cleanup_api_used, apply_app_style_overrides, effective_recording_rms,
    ensure_terminal_punctuation, has_spoken_content, is_transcription_hallucination,
    normalize_transcription_math_artifacts, recording_gate_rms,
    recording_gate_rms_for_sensitivity, resolve_app_mapping, run_pipeline_fixture,
    should_hide_orphaned_pill, should_run_cleanup_llm, should_use_cleanup_cache,
    strip_hallucinated_suffix, PipelineTestDictionaryEntry, PipelineTestRequest,
    PipelineTestSnippet,
};
use crate::core::window_geometry::WindowTarget;
use crate::db;
use crate::system::apps::AppMapping;

#[test]
fn cleanup_api_metadata_is_kept_for_normal_transcriptions() {
    assert_eq!(
        append_cleanup_api_used(
            "groq/whisper-large-v3-turbo/transcription".to_string(),
            "openai/gpt-4o-mini",
        ),
        "groq/whisper-large-v3-turbo/transcription;cleanup=openai/gpt-4o-mini"
    );
    assert_eq!(
        append_cleanup_api_used("groq/whisper-large-v3-turbo/transcription".to_string(), ""),
        "groq/whisper-large-v3-turbo/transcription"
    );
}

#[test]
fn provider_artifact_filter_is_conservative() {
    assert_eq!(
        strip_provider_artifacts("Hello there. Transcribed by AssemblyAI."),
        "Hello there."
    );
    assert_eq!(
        strip_provider_artifacts("Please subscribe to the newsletter."),
        "Please subscribe to the newsletter."
    );
    assert_eq!(
        strip_provider_artifacts("AssemblyAI documentation is useful."),
        "AssemblyAI documentation is useful."
    );
    assert_eq!(
        strip_provider_artifacts("这是测试。Transcribed by AssemblyAI。"),
        "这是测试。"
    );
}

#[test]
fn dual_cleanup_cache_key_changes_with_cleanup_context() {
    let mut config = base_config();
    let context = cleanup_context_fingerprint(&config, "dictionary rules", Some("editor"));
    let first = cleanup_cache_plan(
        "hello world",
        "casual",
        "medium",
        "",
        Some("alternate world"),
        Some(context),
    );

    config.cleanup_default_model = "google/gemini-2.5-flash".into();
    let changed_context = cleanup_context_fingerprint(&config, "dictionary rules", Some("editor"));
    let second = cleanup_cache_plan(
        "hello world",
        "casual",
        "medium",
        "",
        Some("alternate world"),
        Some(changed_context.clone()),
    );

    assert_ne!(first.key, second.key);
    config
        .style_prompt_instructions
        .insert("formal".into(), "Use legal wording.".into());
    let tone_changed = cleanup_context_fingerprint(&config, "dictionary rules", Some("editor"));
    assert_ne!(
        changed_context, tone_changed,
        "Context tone edits invalidate cached cleanup"
    );
}
use crate::api::prompts::looks_like_refusal;
use crate::data::store;
use crate::testing::{
    fixture_hit_count, register_fixture, reset, set_enabled, take_injections, FixtureSpec,
};
use bytes::Bytes;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn hallucination_gate_catches_prompt_echo() {
    assert!(is_transcription_hallucination("Return only spoken words."));
    assert!(is_transcription_hallucination("Return only spoken words"));
    assert!(is_transcription_hallucination(
        "Return only the words spoken."
    ));
    assert!(is_transcription_hallucination(
        "Verenu dictation in English."
    ));
    assert!(is_transcription_hallucination(
        "Transcribe the audio in English."
    ));
}

#[test]
fn hallucination_gate_catches_common_whisper_artifacts() {
    assert!(is_transcription_hallucination("Thank you for watching!"));
    assert!(is_transcription_hallucination("[silence]"));
    assert!(is_transcription_hallucination("[Music playing]"));
}

#[test]
fn hallucination_gate_catches_pure_glossary_echo_on_silence() {
    assert!(is_transcription_hallucination(
        "Verenu. Tauri. Svelte. Groq. Gemini. OpenAI."
    ));
    assert!(is_transcription_hallucination("Verenu."));
    assert!(is_transcription_hallucination("groq, gemini, openai"));
}

#[test]
fn hallucination_gate_catches_a_near_miss_of_a_prompt_glossary_term() {
    assert!(is_transcription_hallucination("svelt"));
    assert!(!is_transcription_hallucination("svelte"));
    assert!(!is_transcription_hallucination("open"));
    assert!(!is_transcription_hallucination("please select the file"));
}

#[test]
fn spoken_content_gate_rejects_punctuation_only_transcripts_but_keeps_letters() {
    assert!(!has_spoken_content("."));
    assert!(!has_spoken_content("?!..."));
    assert!(!has_spoken_content("   "));
    assert!(has_spoken_content("I"));
    assert!(has_spoken_content("42"));
}

#[test]
fn hallucination_gate_passes_real_speech() {
    assert!(!is_transcription_hallucination(
        "Return the package to me by Thursday."
    ));
    assert!(!is_transcription_hallucination(
        "Why does YouTube's algorithm feel like doo-doo?"
    ));
    assert!(!is_transcription_hallucination("Thank you for your help."));
}

#[test]
fn strip_hallucinated_suffix_removes_trailing_amara_credit() {
    let raw =
        "What do you mean by gated it? Like, it won't work? Subtitles by the Amara.org community.";
    assert_eq!(
        strip_hallucinated_suffix(raw),
        "What do you mean by gated it? Like, it won't work?"
    );
}

#[test]
fn strip_hallucinated_suffix_leaves_real_speech_untouched() {
    let raw = "Return the package to me by Thursday.";
    assert_eq!(strip_hallucinated_suffix(raw), raw);
}

#[test]
fn strip_hallucinated_suffix_handles_whole_output_hallucination() {
    assert_eq!(strip_hallucinated_suffix("Thanks for watching!"), "");
}

#[test]
fn strip_hallucinated_suffix_does_not_break_on_internal_periods() {
    let raw = "Check out amara.org for subtitle tools.";
    assert_eq!(strip_hallucinated_suffix(raw), raw);
}

#[test]
fn strip_hallucinated_suffix_preserves_legitimate_trailing_sentences() {
    let raw_subscribe = "We have a new blog post. Please subscribe to our newsletter.";
    assert_eq!(strip_hallucinated_suffix(raw_subscribe), raw_subscribe);

    let raw_watching = "I am so grateful for your help. Thank you for watching over my dog.";
    assert_eq!(strip_hallucinated_suffix(raw_watching), raw_watching);
}

#[test]
fn strip_hallucinated_suffix_still_strips_bare_hallucination_sentence() {
    let raw = "I finished the report. Thank you for watching!";
    assert_eq!(strip_hallucinated_suffix(raw), "I finished the report.");
}

#[test]
fn strip_hallucinated_suffix_finds_boundary_after_cjk_fullwidth_period() {
    let raw = "今晩予定がある。Thank you for watching!";
    assert_eq!(strip_hallucinated_suffix(raw), "今晩予定がある。");
}

#[test]
fn strip_hallucinated_suffix_trims_trailing_fullwidth_punctuation_before_exact_match() {
    let raw = "会議の議事録です。Thank you for watching！";
    assert_eq!(strip_hallucinated_suffix(raw), "会議の議事録です。");
}

#[test]
fn strip_hallucinated_suffix_handles_closing_quotes_after_sentence_boundary() {
    let raw = "He said, \"No!\" Thank you for watching!";
    assert_eq!(strip_hallucinated_suffix(raw), "He said, \"No!\"");

    let raw2 = "This is a test (with parentheses). Please subscribe!";
    assert_eq!(
        strip_hallucinated_suffix(raw2),
        "This is a test (with parentheses)."
    );
}

#[test]
fn strip_hallucinated_suffix_handles_cjk_closing_quotes_after_sentence_boundary() {
    let raw = "他说：“不行！”Thank you for watching!";
    assert_eq!(strip_hallucinated_suffix(raw), "他说：“不行！”");
}

#[test]
fn cleanup_cache_bypasses_math_like_queries() {
    assert!(!should_use_cleanup_cache("What's 67 plus 67?"));
    assert!(!should_use_cleanup_cache("what is six times seven"));
}

#[test]
fn cleanup_cache_keeps_non_math_numeric_queries() {
    assert!(should_use_cleanup_cache("version 2.5 release notes"));
    assert!(should_use_cleanup_cache("meeting on 2026-05-17 at 10:30"));
}

#[test]
fn transcription_preserves_digit_x_digit_in_plus_queries() {
    let out = normalize_transcription_math_artifacts("What's 6x7 plus 6x7?");
    assert_eq!(out, "What's 6x7 plus 6x7?");
}

#[test]
fn transcription_does_not_touch_non_plus_digit_x_digit() {
    let out = normalize_transcription_math_artifacts("Calculate 6x7");
    assert_eq!(out, "Calculate 6x7");
}

#[test]
fn transcription_compacts_spaced_digit_x_digit_chunks() {
    let out = normalize_transcription_math_artifacts("What is 6 x 7 plus 6 x 7?");
    assert_eq!(out, "What is 6x7 plus 6x7?");
}

#[test]
fn transcription_does_not_fold_mixed_multiplication_chunks() {
    let out = normalize_transcription_math_artifacts("6x7 plus 3x4");
    assert_eq!(out, "6x7 plus 3x4");
}

#[test]
fn cleanup_llm_skips_when_cleanup_is_off_even_for_formal() {
    assert!(!should_run_cleanup_llm(
        true, true, true, "none", "formal", false
    ));
}

#[test]
fn cleanup_llm_skips_for_non_formal_when_none_intensity() {
    assert!(!should_run_cleanup_llm(
        true, true, true, "none", "casual", false
    ));
}

#[test]
fn cleanup_llm_runs_off_only_for_required_dual_fusion() {
    assert!(should_run_cleanup_llm(
        true, true, true, "none", "casual", true
    ));
    assert!(!should_run_cleanup_llm(
        false, true, true, "none", "casual", true
    ));
}

#[test]
fn style_scoped_cache_key_changes_with_profile_and_intensity() {
    let key =
        |profile, intensity| cleanup_cache_plan("hello", profile, intensity, "", None, None).key;
    assert_ne!(key("casual", "medium"), key("formal", "medium"));
    assert_ne!(key("casual", "medium"), key("casual", "high"));
}

#[test]
fn cleanup_cache_keys_preserve_exact_input_and_field_boundaries() {
    let key = |input, instructions| {
        cleanup_cache_plan(input, "casual", "medium", instructions, None, None).key
    };
    for (a, b) in [
        ("a nice", "an ice"),
        ("Hello", "hello"),
        ("Let's eat, Grandma", "Let's eat Grandma"),
        ("12", "twelve"),
        ("10:30", "1030"),
    ] {
        assert_ne!(key(a, ""), key(b, ""));
    }
    assert_ne!(key("hello", "first\nsecond"), key("hello", "firstsecond"));
    let opaque = key("private synthetic phrase", "");
    assert!(opaque.starts_with("cleanup-v3:"));
    assert_eq!(opaque.len(), "cleanup-v3:".len() + 64);
    assert!(!opaque.contains("private"));
}

#[test]
fn cleanup_cache_lifetime_never_extends_past_maximum_age() {
    let now = super::cache::parse_sqlite_utc("2026-10-07 00:00:00").unwrap();
    assert_eq!(
        super::cache::next_cache_expiry("2026-10-01 00:00:00", now),
        "2026-10-08 00:00:00"
    );
}

#[test]
fn recording_gate_gets_more_permissive_at_high_gain() {
    let default_gate = recording_gate_rms(store::DEFAULT_MIC_GAIN);
    let high_gain_gate = recording_gate_rms(store::MAX_MIC_GAIN);

    assert!((default_gate - 0.005).abs() < f32::EPSILON);
    assert!(high_gain_gate < default_gate);
    assert!((high_gain_gate - 0.0021875).abs() < 0.0001);
}

#[test]
fn adaptive_sensitivity_lowers_recording_gate_without_changing_gain() {
    let normal = recording_gate_rms_for_sensitivity(store::DEFAULT_MIC_GAIN, 0);
    let more_sensitive = recording_gate_rms_for_sensitivity(store::DEFAULT_MIC_GAIN, 3);
    let max_sensitive = recording_gate_rms_for_sensitivity(store::DEFAULT_MIC_GAIN, 99);

    assert_eq!(normal, 0.005);
    assert!(more_sensitive < normal);
    assert!(max_sensitive < more_sensitive);
}

#[test]
fn speech_gate_does_not_let_loud_rms_bypass_a_vad_rejection() {
    let vad_rejected = crate::media::vad::SpeechDetectionResult {
        contains_speech: false,
    };

    assert!(!speech_gate_accepts(Some(&vad_rejected), 1.0, 0.001));
    assert!(speech_gate_accepts(None, 1.0, 0.001));
    assert!(!speech_gate_accepts(None, 0.0001, 0.001));
}

#[test]
fn effective_recording_rms_keeps_quiet_gain_boosted_speech_from_failing() {
    let effective = effective_recording_rms(0.002, 0.001, store::MAX_MIC_GAIN);

    assert!((effective - 0.008).abs() < 0.0001);
}

#[test]
fn merged_audio_does_not_double_apply_microphone_gain() {
    let audio = |sample| super::CapturedAudio {
        wav_cache: Arc::new(Mutex::new(Some(Bytes::from_static(b"fixture-wav")))),
        samples_16k: Arc::new(vec![sample; 16_000]),
        sample_rate: 16_000,
        duration_ms: 1_000,
    };

    let (_, processed_rms, raw_rms) =
        super::merge_prepend_audio(audio(0.2), audio(0.2), 2.0).expect("merge should encode");

    assert!((processed_rms - 0.2).abs() < 0.0001);
    assert!((raw_rms - 0.1).abs() < 0.0001);
    assert!((effective_recording_rms(processed_rms, raw_rms, 2.0) - 0.2).abs() < 0.0001);
}

#[test]
fn captured_audio_materializes_wav_only_when_a_cloud_provider_requests_it() {
    let audio = super::CapturedAudio::from_samples(vec![0.25; 16_000], 16_000, 1_000);
    assert_eq!(audio.wav_len(), 0);
    let wav = audio.wav_bytes().expect("WAV should encode on demand");
    assert_eq!(wav.len(), 44 + 16_000 * 2);
    assert_eq!(audio.wav_len(), wav.len());
}

#[test]
fn captured_audio_releases_spare_capacity_without_changing_samples() {
    let mut samples = Vec::with_capacity(16_000 * 120);
    samples.extend(std::iter::repeat_n(0.25, 16_000 * 60));
    let before_bytes = samples.capacity() * std::mem::size_of::<f32>();
    let audio = super::CapturedAudio::from_samples(samples, 16_000, 60_000);
    assert_eq!(audio.samples_16k.len(), 16_000 * 60);
    assert_eq!(audio.samples_16k.capacity(), audio.samples_16k.len());
    assert!(audio.samples_16k.iter().all(|&sample| sample == 0.25));
    println!(
        "60s retained PCM capacity bytes: before={before_bytes} after={}",
        audio.samples_16k.capacity() * std::mem::size_of::<f32>()
    );
}

#[test]
fn cleared_wav_cache_preserves_uploads_and_can_regenerate_for_retry() {
    let audio = super::CapturedAudio::from_samples(vec![0.25; 16_000], 16_000, 1_000);
    let retry = audio.clone();
    let upload = audio.wav_bytes().unwrap();
    assert_eq!(retry.wav_bytes().unwrap().as_ptr(), upload.as_ptr());
    audio.clear_wav_cache();
    assert_eq!(audio.wav_len(), 0);
    assert_eq!(retry.wav_len(), 0);
    assert_eq!(upload.len(), 44 + 16_000 * 2);
    let regenerated = retry.wav_bytes().unwrap();
    assert_eq!(upload, regenerated);
    assert_ne!(upload.as_ptr(), regenerated.as_ptr());
    assert_eq!(audio.samples_16k.as_ptr(), retry.samples_16k.as_ptr());
}

#[test]
fn terminal_punctuation_added_for_casual_bare_word() {
    assert_eq!(
        ensure_terminal_punctuation("smart decision", "casual", "medium"),
        "smart decision."
    );
    assert_eq!(
        ensure_terminal_punctuation("the report is done", "formal", "high"),
        "the report is done."
    );
}

#[test]
fn terminal_punctuation_left_alone_when_already_terminated() {
    assert_eq!(
        ensure_terminal_punctuation("all good.", "casual", "medium"),
        "all good."
    );
    assert_eq!(
        ensure_terminal_punctuation("really?", "casual", "medium"),
        "really?"
    );
    assert_eq!(
        ensure_terminal_punctuation("wait,", "casual", "medium"),
        "wait,"
    );
    assert_eq!(
        ensure_terminal_punctuation("as follows:", "casual", "medium"),
        "as follows:"
    );
}

#[test]
fn terminal_punctuation_skipped_for_very_casual_and_verbatim() {
    assert_eq!(
        ensure_terminal_punctuation("smart decision", "very_casual", "medium"),
        "smart decision"
    );
    assert_eq!(
        ensure_terminal_punctuation("smart decision", "casual", "none"),
        "smart decision"
    );
}

#[test]
fn terminal_punctuation_preserves_trailing_whitespace_and_empty() {
    assert_eq!(
        ensure_terminal_punctuation("hello ", "casual", "medium"),
        "hello. "
    );
    assert_eq!(ensure_terminal_punctuation("", "casual", "medium"), "");
    assert_eq!(
        ensure_terminal_punctuation("   ", "casual", "medium"),
        "   "
    );
}

#[test]
fn terminal_punctuation_uses_fullwidth_period_for_cjk() {
    assert_eq!(
        ensure_terminal_punctuation("今晩予定がある", "casual", "medium"),
        "今晩予定がある。"
    );
    assert_eq!(
        ensure_terminal_punctuation("这是一个决定", "formal", "high"),
        "这是一个决定。"
    );
    assert_eq!(
        ensure_terminal_punctuation("コーヒーを飲む", "casual", "medium"),
        "コーヒーを飲む。"
    );
    assert_eq!(
        ensure_terminal_punctuation("今晩予定がある。", "casual", "medium"),
        "今晩予定がある。"
    );
}

fn mapping(exe: &str, profile: &str, cleanup_intensity: Option<&str>) -> AppMapping {
    AppMapping {
        exe: exe.into(),
        profile: profile.into(),
        name: String::new(),
        cleanup_intensity: cleanup_intensity.map(Into::into),
    }
}

#[test]
fn app_mapping_override_applies_for_matching_app() {
    let mut cfg = base_config();
    let m = mapping("appa.exe", "very_casual", Some("high"));
    let profile = apply_app_style_overrides(&mut cfg, Some(&m), None, None);
    assert_eq!(profile, "very_casual");
    assert_eq!(cfg.cleanup_intensity, "high");
}

#[test]
fn app_mapping_no_match_leaves_global_defaults_untouched() {
    let mut cfg = base_config();
    let profile = apply_app_style_overrides(&mut cfg, None, None, None);
    assert_eq!(profile, "casual");
    assert_eq!(cfg.cleanup_intensity, "medium");
}

#[test]
fn app_mapping_empty_override_fields_fall_back_to_globals() {
    let mut cfg = base_config();
    let m = mapping("appa.exe", "   ", Some("   "));
    let profile = apply_app_style_overrides(&mut cfg, Some(&m), None, None);
    assert_eq!(profile, "casual");
    assert_eq!(cfg.cleanup_intensity, "medium");
}

#[test]
fn everywhere_style_applies_to_unmatched_dictations() {
    let mut cfg = base_config();
    let everywhere = style_context(1, true, Some("formal"), Some("high"), Some(true));
    let profile = apply_app_style_overrides(&mut cfg, None, None, Some(&everywhere));
    assert_eq!(profile, "formal");
    assert_eq!(cfg.cleanup_intensity, "high");
    assert!(!cfg.contextual_formatting_enabled);
}

#[test]
fn matched_context_overrides_everywhere_and_clearing_restores_inheritance_order() {
    let mapping = mapping("editor.exe", "very_casual", Some("medium"));
    let everywhere = style_context(1, true, Some("formal"), Some("high"), Some(true));
    let matched = style_context(2, false, Some("casual"), Some("low"), Some(false));

    let mut cfg = base_config();
    let profile =
        apply_app_style_overrides(&mut cfg, Some(&mapping), Some(&matched), Some(&everywhere));
    assert_eq!(profile, "casual");
    assert_eq!(cfg.cleanup_intensity, "low");
    assert!(cfg.contextual_formatting_enabled);

    let inherited = style_context(2, false, None, None, None);
    let mut cfg = base_config();
    let profile = apply_app_style_overrides(
        &mut cfg,
        Some(&mapping),
        Some(&inherited),
        Some(&everywhere),
    );
    assert_eq!(
        profile, "very_casual",
        "legacy per-app tone mapping remains more specific than Everywhere"
    );
    assert_eq!(
        cfg.cleanup_intensity, "medium",
        "legacy per-app cleanup mapping remains more specific than Everywhere"
    );
    assert!(
        !cfg.contextual_formatting_enabled,
        "clearing the local formatting override restores the Everywhere value"
    );

    let mut cfg = base_config();
    let profile = apply_app_style_overrides(&mut cfg, None, Some(&inherited), Some(&everywhere));
    assert_eq!(profile, "formal");
    assert_eq!(cfg.cleanup_intensity, "high");
    assert!(!cfg.contextual_formatting_enabled);
}

#[test]
fn context_can_disable_contextual_formatting_without_changing_global_setting() {
    let mut cfg = base_config();
    let context = db::Context {
        id: 2,
        name: "Terminal".into(),
        is_everywhere: false,
        icon: None,
        tone: None,
        cleanup_intensity: None,
        color: None,
        custom_instructions: None,
        contextual_formatting_disabled: true,
        paste_in_chunks: true,
        t3_skill_mentions_disabled: false,
        contextual_formatting_override: Some(true),
        send_phrase_override: None,
        pinned_at: None,
        created_at: String::new(),
        updated_at: String::new(),
    };

    apply_app_style_overrides(&mut cfg, None, Some(&context), None);
    assert!(!cfg.contextual_formatting_enabled);
    assert_eq!(cfg.paste_in_chunks, cfg!(desktop));
}

fn style_context(
    id: i64,
    is_everywhere: bool,
    tone: Option<&str>,
    cleanup_intensity: Option<&str>,
    contextual_formatting_override: Option<bool>,
) -> db::Context {
    db::Context {
        id,
        name: if is_everywhere {
            "Everywhere"
        } else {
            "Targeted"
        }
        .into(),
        is_everywhere,
        icon: None,
        tone: tone.map(str::to_owned),
        cleanup_intensity: cleanup_intensity.map(str::to_owned),
        color: None,
        custom_instructions: None,
        contextual_formatting_disabled: contextual_formatting_override == Some(true),
        contextual_formatting_override,
        send_phrase_override: None,
        paste_in_chunks: false,
        t3_skill_mentions_disabled: false,
        pinned_at: None,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn resolve_app_mapping_is_scoped_to_matching_exe() {
    let mappings = serde_json::json!([
        { "exe": "appa.exe", "profile": "very_casual", "cleanup_intensity": "high" }
    ]);
    let snap = store::SettingsSnapshot::from_pairs([(store::APP_MAPPINGS.to_string(), mappings)]);

    let matched = resolve_app_mapping(Some(&snap), "appa.exe").expect("App A should match");
    assert_eq!(matched.profile, "very_casual");
    assert_eq!(matched.cleanup_intensity.as_deref(), Some("high"));

    assert!(resolve_app_mapping(Some(&snap), "appb.exe").is_none());
}

fn base_config() -> store::PipelineConfig {
    store::PipelineConfig {
        speech_vocabulary: Default::default(),
        transcription_provider: "groq".into(),
        transcription_language: "en".into(),
        cleanup_provider: "groq".into(),
        transcription_default_model: "groq/whisper-large-v3-turbo".into(),
        cleanup_default_model: "groq/llama-3.3-70b-versatile".into(),
        transcription_fallback_models: Vec::new(),
        dual_transcription_enabled: false,
        cleanup_fallback_models: Vec::new(),
        cleanup_enabled: true,
        voice_commands_enabled: false,
        cleanup_cache_enabled: true,
        key_groq: "fixture-groq-key".into(),
        key_openai: "fixture-openai-key".into(),
        key_google: "fixture-google-key".into(),
        key_assemblyai: "fixture-assemblyai-key".into(),
        key_openrouter: "fixture-openrouter-key".into(),
        key_xai: "fixture-xai-key".into(),
        custom_providers: Vec::new(),
        custom_keys: Default::default(),
        allow_native_credential_lookup: false,
        default_tone: "casual".into(),
        cleanup_intensity: "medium".into(),
        clipboard_phrase_enabled: false,
        clipboard_phrase: "paste clipboard here".into(),
        send_phrase_enabled: false,
        send_phrase: store::DEFAULT_SEND_PHRASE.into(),
        auto_learn_enabled: false,
        contextual_formatting_enabled: true,
        paste_in_chunks: false,
        t3_skill_catalog: None,
        caps_lock_uppercase_enabled: false,
        advanced_model_ui: false,
        local_model_memory_policy: "unload_after_5m".into(),
        cleanup_prompt_override: String::new(),
        style_prompt_instructions: Default::default(),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_never_calls_cleanup_and_preserves_raw_history() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset(); set_enabled(true);
    let mut config = base_config();
    config.cleanup_intensity = "rules".into();
    config.voice_commands_enabled = true;
    config.cleanup_prompt_override = "Rewrite everything".into();
    config.style_prompt_instructions.insert("casual".into(), "Rewrite everything".into());
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um send send it new line tomorrow"), None, None);
    fixture("cleanup", "groq", "llama-3.3-70b-versatile", Some("Wrong output"), None, None);
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config); request.db = Some(db.clone());
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.raw_text, "um send send it new line tomorrow");
    assert_eq!(result.final_text_before_dictionary, "Send it\nTomorrow");
    assert_eq!(result.history_entry.clean_text, result.injected_text);
    let saved_raw: String = db.lock().unwrap().query_row("SELECT raw_text FROM transcriptions WHERE id = ?1", [result.history_entry.id], |row| row.get(0)).unwrap();
    assert_eq!(saved_raw, result.raw_text);
    assert!(result.cleanup_cache_key.is_empty());
    assert_eq!(fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"), 0);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 0);
    reset();
}

#[cfg(not(target_os = "android"))]
#[tokio::test(flavor = "current_thread")]
async fn pipeline_uses_basic_rules_while_the_local_cleanup_model_is_missing() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for (intensity, language, model, expected) in [
        ("medium", "en", "local/not-downloaded", "Send it tomorrow"),
        ("light", "en", "openai/gpt-4o-mini", "send send it tomorrow"),
        ("none", "en", "local/not-downloaded", "um send send it tomorrow"),
        ("medium", "fr", "local/not-downloaded", "send send it tomorrow"),
        // The model is here, but its engine is not.
        ("medium", "en", "local/gemma-4-e2b", "Send it tomorrow"),
    ] {
        reset(); set_enabled(true);
        let _models = install_local_cleanup_models(&["gemma-4-e2b"]);
        std::fs::remove_dir_all(crate::local_llm::binary::runtime_root()).unwrap();
        let mut config = base_config();
        config.cleanup_intensity = intensity.into();
        config.transcription_language = language.into();
        config.cleanup_default_model = model.into();
        config.key_openai = String::new();
        fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um send send it tomorrow"), None, None);
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        assert_eq!(result.final_text_before_dictionary, expected, "{intensity} {language} {model}");
    }
    // A snippet says exactly what was saved, its "um" included.
    reset(); set_enabled(true);
    let mut config = base_config();
    config.cleanup_intensity = "medium".into();
    config.cleanup_default_model = "local/not-downloaded".into();
    config.key_openai = String::new();
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um hello greeting"), None, None);
    let mut request = base_request(config);
    request.snippets.push(PipelineTestSnippet { trigger: "greeting".into(), expansion: "from um and co".into(), instructions: String::new() });
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "Hello from um and co");
    reset();
}

#[cfg(not(target_os = "android"))]
#[test]
fn local_cleanup_runs_with_an_engine_from_somewhere_else() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _models = install_local_cleanup_models(&["gemma-4-e2b"]);
    std::fs::remove_dir_all(crate::local_llm::binary::runtime_root()).unwrap();
    let mut config = base_config();
    config.cleanup_intensity = "medium".into();
    config.cleanup_default_model = "local/gemma-4-e2b".into();
    config.key_openai = String::new();
    assert!(!super::chains::has_cleanup_key_in_chain(&config));
    std::env::set_var("VERENU_LLAMA_SERVER_PATH", "/somewhere/llama-server");
    let found = super::chains::has_cleanup_key_in_chain(&config);
    std::env::remove_var("VERENU_LLAMA_SERVER_PATH");
    assert!(found);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_language_off_and_payload_contracts() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for (intensity, enabled, language) in [("none", true, "en"), ("rules", false, "en"), ("rules", true, "auto"), ("rules", true, "fr")] {
        reset(); set_enabled(true);
        let mut config = base_config();
        config.cleanup_intensity = intensity.into(); config.cleanup_enabled = enabled;
        config.voice_commands_enabled = true; config.transcription_language = language.into();
        fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um hello new line world"), None, None);
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        assert_eq!(result.final_text_before_dictionary, "um hello new line world");
    }
    reset(); set_enabled(true);
    let mut config = base_config(); config.cleanup_intensity = "rules".into(); config.voice_commands_enabled = true;
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um greeting discarded scratch that tomorrow"), None, None);
    let mut request = base_request(config);
    request.snippets.push(PipelineTestSnippet { trigger: "greeting".into(), expansion: "um scratch that new line".into(), instructions: String::new() });
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "um scratch that new line Tomorrow");
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn a_dictation_names_the_assemblyai_model_that_did_the_work() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    const SYNC: &str = "universal-3-6-pro";
    const RECORDED: &str = "assemblyai-stt-3-7";
    const GROQ: &str = "whisper-large-v3-turbo";
    // What Sync answers, the language, and then what is used and how often each model was asked.
    for (answer, language, used, asked) in [
        (Ok("hello world"), "en", Some("assemblyai/universal-3-6-pro"), [1, 0, 0]),
        (Err("status_503"), "en", Some("assemblyai/assemblyai-stt-3-7"), [1, 1, 0]),
        (Err("timeout"), "en", Some("assemblyai/assemblyai-stt-3-7"), [1, 1, 0]),
        (Ok("unused"), "pl", Some("assemblyai/assemblyai-stt-3-7"), [0, 1, 0]),
        (Err("auth_invalid"), "en", Some("groq/whisper-large-v3-turbo"), [1, 0, 1]),
        // Without a backup from another service, the user hears about the key.
        (Err("auth_invalid"), "en", None, [1, 0, 0]),
    ] {
        reset(); set_enabled(true);
        let mut config = base_config();
        config.cleanup_intensity = "none".into();
        config.transcription_default_model = format!("assemblyai/{SYNC}");
        config.transcription_language = language.into();
        config.transcription_fallback_models = if used.is_some() { vec!["groq/whisper-large-v3-turbo".into()] } else { vec![] };
        fixture("transcription", "assemblyai", SYNC, answer.ok(), answer.err(), None);
        fixture("transcription", "assemblyai", RECORDED, Some("hello world"), None, None);
        fixture("transcription", "groq", GROQ, Some("hello world"), None, None);
        let result = run_pipeline_fixture(base_request(config)).await;
        match used {
            Some(used) => assert_eq!(result.unwrap().api_used, format!("{used}/transcription"), "{answer:?} {language}"),
            None => assert!(crate::api::user_facing_error(&result.err().unwrap()).contains("AssemblyAI API key")),
        }
        assert_eq!([("assemblyai", SYNC), ("assemblyai", RECORDED), ("groq", GROQ)].map(|(provider, model)| fixture_hit_count("transcription", provider, model)), asked, "{answer:?} {language}");
    }
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_records_each_vocabulary_and_snippet_match() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.cleanup_intensity = "rules".into();
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("kubernetez and kubernetez greeting greeting"), None, None);
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config);
    request.db = Some(db.clone());
    request.dictionary.push(PipelineTestDictionaryEntry { term: "Kubernetes".into(), mistake: Some("kubernetez".into()) });
    request.snippets.push(PipelineTestSnippet { trigger: "greeting".into(), expansion: "hello".into(), instructions: String::new() });
    let result = run_pipeline_fixture(request).await.unwrap();
    assert!(result.injected_text.contains("Kubernetes and Kubernetes"));
    let cleanup = db::query_insights(&db, 7, None).unwrap().cleanup;
    assert_eq!((cleanup.vocabulary_replacements, cleanup.snippet_expansions), (2, 2));
    assert!(!cleanup.activity_incomplete);
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_preserves_vocabulary_before_dictionary_canonicalization() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.cleanup_intensity = "rules".into();
    config.voice_commands_enabled = true;
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um please (um) use new line"), None, None);
    let mut request = base_request(config);
    request.dictionary.push(PipelineTestDictionaryEntry {
        term: "New Line".into(),
        mistake: Some("new line".into()),
    });
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.raw_text, "um please (um) use new line");
    assert_eq!(result.final_text_before_dictionary, "Please use new line");
    assert_eq!(result.injected_text, "Please use New Line");
    assert_eq!(result.history_entry.clean_text, result.injected_text);
    assert!(result.cleanup_cache_key.is_empty());
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_preserves_correction_aliases_and_snippet_sentence_case() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for intensity in ["rules", "light"] {
        reset();
        set_enabled(true);
        let mut config = base_config();
        config.cleanup_intensity = intensity.into();
        config.voice_commands_enabled = true;
        fixture("transcription", "groq", "whisper-large-v3-turbo", Some("use question mark and new line"), None, None);
        fixture("cleanup", "groq", "llama-3.3-70b-versatile", Some("use question mark and new line"), None, None);
        let mut request = base_request(config);
        request.dictionary.push(PipelineTestDictionaryEntry {
            term: "QuestionMark".into(),
            mistake: Some("question mark, new line".into()),
        });
        let result = run_pipeline_fixture(request).await.unwrap();
        let suffix = if intensity == "light" { "." } else { "" };
        assert_eq!(result.final_text_before_dictionary, format!("use question mark and new line{suffix}"));
        assert_eq!(result.injected_text, format!("use QuestionMark and new line{suffix}"));
    }
    for (expansion, expected) in [("Verenu", "I use Verenu every day"), ("Verenu.", "I use Verenu. Every day")] {
        reset();
        set_enabled(true);
        let mut config = base_config();
        config.cleanup_intensity = "rules".into();
        fixture("transcription", "groq", "whisper-large-v3-turbo", Some("I use app name um every day"), None, None);
        let mut request = base_request(config);
        request.snippets.push(PipelineTestSnippet { trigger: "app name".into(), expansion: expansion.into(), instructions: String::new() });
        let result = run_pipeline_fixture(request).await.unwrap();
        assert_eq!(result.injected_text, expected);
    }
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_exact_snippet_ignores_saved_instructions() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for instructions in ["", "all capitals"] {
        for commands in [false, true] {
            reset();
            set_enabled(true);
            let mut config = base_config();
            config.cleanup_intensity = "rules".into();
            config.voice_commands_enabled = commands;
            fixture("transcription", "groq", "whisper-large-v3-turbo", Some("signoff."), None, None);
            let db = db::open(":memory:").unwrap();
            let mut request = base_request(config);
            request.db = Some(db.clone());
            request.snippets.push(PipelineTestSnippet {
                trigger: "signoff".into(), expansion: "Thanks!".into(), instructions: instructions.into(),
            });
            let result = run_pipeline_fixture(request).await.unwrap();
            assert_eq!(result.injected_text, "Thanks!");
            assert_eq!(result.history_entry.clean_text, "Thanks!");
            assert_eq!(db::query_insights(&db, 7, None).unwrap().cleanup.snippet_expansions, 1);
            assert!(result.cleanup_cache_key.is_empty());
            assert_eq!(fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"), 0);
        }
    }
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn codex_current_standalone_line_break_delivery() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset(); set_enabled(true);
    let mut config = base_config();
    config.cleanup_intensity = "rules".into();
    config.voice_commands_enabled = true;
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("new paragraph"), None, None);
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config); request.db = Some(db.clone());
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.injected_text, "\n\n");
    assert_eq!(result.history_entry.clean_text, "\n\n");
    assert_eq!(fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"), 0);
    reset();
}

#[test]
fn command_line_break_gate_preserves_blank_response_rejection() {
    let mut cfg = base_config(); cfg.cleanup_intensity = "rules".into(); cfg.voice_commands_enabled = true;
    for text in ["\n", "\n\n", " \n\t"] {
        assert!(super::has_deliverable_cleanup(text, &cfg, ""));
        assert!(!super::has_deliverable_cleanup(text, &cfg, "groq/model"));
    }
    for text in ["", " ", "\t", "\r"] { assert!(!super::has_deliverable_cleanup(text, &cfg, "")); }
    cfg.voice_commands_enabled = false; assert!(!super::has_deliverable_cleanup("\n", &cfg, ""));
    cfg.voice_commands_enabled = true; cfg.cleanup_enabled = false; assert!(!super::has_deliverable_cleanup("\n", &cfg, ""));
    cfg.cleanup_enabled = true; cfg.cleanup_intensity = "none".into(); assert!(!super::has_deliverable_cleanup("\n", &cfg, ""));
    cfg.cleanup_intensity = "rules".into(); cfg.transcription_language = "fr".into(); assert!(!super::has_deliverable_cleanup("\n", &cfg, ""));
    assert!(super::has_deliverable_cleanup("literal text", &cfg, "groq/model"));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_filler_only_does_not_write_history() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset(); set_enabled(true);
    let mut config = base_config(); config.cleanup_intensity = "rules".into();
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("um uh hmm"), None, None);
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config); request.db = Some(db.clone());
    assert!(run_pipeline_fixture(request).await.unwrap_err().to_string().contains("No spoken content"));
    assert!(db::query_recent(&db).unwrap().is_empty());
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_commands_keep_pure_snippet_fast_path_for_light() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset(); set_enabled(true);
    let mut config = base_config(); config.cleanup_intensity = "light".into(); config.voice_commands_enabled = true;
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some("greeting."), None, None);
    fixture("cleanup", "groq", "llama-3.3-70b-versatile", Some("Wrong output"), None, None);
    let mut request = base_request(config);
    request.snippets.push(PipelineTestSnippet { trigger: "greeting".into(), expansion: "scratch that new line".into(), instructions: String::new() });
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "scratch that new line");
    assert_eq!(fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"), 0);
    reset();
}

fn test_audio(duration_ms: u64) -> super::CapturedAudio {
    super::CapturedAudio {
        wav_cache: Arc::new(Mutex::new(Some(Bytes::from_static(b"fixture-wav")))),
        samples_16k: Arc::new(vec![0.0; 16_000]),
        sample_rate: 16_000,
        duration_ms,
    }
}

fn base_request(config: store::PipelineConfig) -> PipelineTestRequest {
    PipelineTestRequest {
        db: None,
        audio: test_audio(1200),
        rms: 0.2,
        config,
        profile: "casual".into(),
        target_hwnd: 77,
        target: WindowTarget {
            id: 77,
            ..Default::default()
        },
        app_context: None,
        snippets: Vec::new(),
        dictionary: Vec::new(),
        caps_lock_on: false,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn injection_capture_keeps_provider_requests_live() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    crate::testing::set_injection_capture_enabled(true);
    assert!(crate::testing::resolve_provider_fixture("cleanup", "groq", "model").is_none());
    let result = crate::core::injection::inject_text(
        "Public synthetic delivery", &String::new, &WindowTarget::default(), false, false,
        "casual", "en", false, false, false, &|| false,
    ).await.unwrap();
    assert_eq!(result.text, "Public synthetic delivery");
    let deliveries = take_injections();
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].text, result.text);
    reset();
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "uses explicitly selected settings, synthetic WAVs and live native provider credentials"]
async fn live_t3_skill_audio_with_imported_catalog() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(false);
    crate::testing::set_injection_capture_enabled(true);
    assert!(!crate::testing::is_enabled(), "provider fixtures must remain disabled");
    let settings_path = std::env::var("VERENU_LIVE_SETTINGS_PATH").expect("explicit settings path required");
    let settings: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(
        &std::fs::read(settings_path).unwrap()).unwrap();
    let snapshot = store::SettingsSnapshot::from_pairs(settings);
    let mut config = store::load_pipeline_config(&snapshot);
    let cleanup_provider = config
        .cleanup_default_model
        .split_once('/')
        .map(|(provider, _)| provider)
        .unwrap_or("");
    assert!(
        config
            .custom_providers
            .iter()
            .any(|provider| provider.id == cleanup_provider),
        "live check must use the explicitly configured custom cleanup provider"
    );
    config.t3_skill_catalog = crate::commands::catalog_for_destination(
        &snapshot, "com.monke.t3code.grokbot", false);
    assert!(config.t3_skill_catalog.as_ref().is_some_and(|catalog| catalog.skills.len() > 2),
        "live check must use the imported catalog, not a two-skill substitute");
    config.cleanup_cache_enabled = false;
    let audio_dir = std::env::var("VERENU_LIVE_AUDIO_DIR").expect("explicit public synthetic WAV directory required");
    let spoken_skill = std::env::var("VERENU_LIVE_SKILL").expect("name of the imported skill spoken in the WAVs required");
    let cases = [
        ("exact", Some(spoken_skill.as_str())),
        ("natural", Some(spoken_skill.as_str())),
        ("shortened", Some(spoken_skill.as_str())),
        ("fuzzy", Some(spoken_skill.as_str())),
        ("ordinary", None),
        ("discussion", None),
        ("quoted", None),
        ("negation", None),
    ];
    let catalog = config.t3_skill_catalog.as_ref().unwrap();
    for (name, expected_skill) in cases {
        let mut reader = hound::WavReader::open(PathBuf::from(&audio_dir).join(format!("{name}.wav"))).unwrap();
        assert_eq!(reader.spec().sample_rate, 16000);
        assert_eq!(reader.spec().channels, 1);
        let samples: Vec<f32> = reader.samples::<i16>().map(|sample| sample.unwrap() as f32 / 32768.0).collect();
        let duration_ms = samples.len() as u64 * 1000 / 16000;
        let mut request = base_request(config.clone());
        request.audio = super::CapturedAudio::from_samples(samples, 16000, duration_ms);
        request.profile = config.default_tone.clone();
        let result = run_pipeline_fixture(request).await.expect("live synthetic pipeline failed");
        if let Some(skill) = expected_skill {
            assert!(result.injected_text.contains(&format!("${skill}")), "{name}: expected catalog skill token missing");
        } else {
            let added_skill = catalog.skills.iter().any(|skill| {
                let token = format!("${}", skill.name);
                result.injected_text.contains(&token) && !result.raw_text.contains(&token)
            });
            assert!(!added_skill, "{name}: non-invocation speech gained a catalog skill token");
        }
        assert_eq!(result.history_entry.clean_text, result.injected_text);
        assert_eq!(result.recent.len(), 1);
        assert_eq!(result.recent[0].clean_text, result.injected_text);
        let deliveries = take_injections();
        assert_eq!(deliveries.len(), 1);
        assert_eq!(deliveries[0].text, result.injected_text);
        println!("live_t3_audio case={name} catalog=imported providers=configured skill_expectation_met=true history_matches=true");
    }
    reset();
}

struct LocalModelsTestGuard {
    root: PathBuf,
    previous_override: Option<OsString>,
}

impl Drop for LocalModelsTestGuard {
    fn drop(&mut self) {
        unsafe {
            match &self.previous_override {
                Some(value) => std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", value),
                None => std::env::remove_var("VERENU_APP_DATA_DIR_OVERRIDE"),
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn install_local_models(downloaded_model_ids: &[&str]) -> LocalModelsTestGuard {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_nanos();
    let root = std::env::temp_dir().join(format!("verenu-local-stt-tests-{unique}"));
    let previous_override = std::env::var_os("VERENU_APP_DATA_DIR_OVERRIDE");
    let guard = LocalModelsTestGuard {
        root: root.clone(),
        previous_override: previous_override.clone(),
    };
    std::fs::create_dir_all(root.join("models").join("stt")).expect("create local model root");
    unsafe {
        std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", &root);
    }

    let models_root = crate::local_stt::LocalTranscriptionManager::models_root();
    for model_id in downloaded_model_ids {
        let manifest = crate::local_stt::model::manifest_by_id(model_id)
            .unwrap_or_else(|| panic!("missing local manifest for {model_id}"));
        let final_path = manifest.final_path(&models_root);
        if manifest.is_directory {
            std::fs::create_dir_all(&final_path)
                .unwrap_or_else(|err| panic!("create local model dir failed: {err}"));
        } else {
            if let Some(parent) = final_path.parent() {
                std::fs::create_dir_all(parent).expect("create local model parent");
            }
            std::fs::write(&final_path, b"fixture-model")
                .unwrap_or_else(|err| panic!("write local model file failed: {err}"));
        }
    }

    guard
}

fn install_local_cleanup_models(downloaded_model_ids: &[&str]) -> LocalModelsTestGuard {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before unix epoch")
        .as_nanos();
    let root = std::env::temp_dir().join(format!("verenu-local-cleanup-tests-{unique}"));
    let previous_override = std::env::var_os("VERENU_APP_DATA_DIR_OVERRIDE");
    let guard = LocalModelsTestGuard {
        root: root.clone(),
        previous_override: previous_override.clone(),
    };
    std::fs::create_dir_all(root.join("models").join("cleanup"))
        .expect("create local cleanup model root");
    unsafe {
        std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", &root);
    }

    // A model only counts together with the engine that runs it. Android brings its own.
    #[cfg(not(target_os = "android"))]
    {
        let engine = crate::local_llm::binary::runtime_root();
        std::fs::create_dir_all(&engine).expect("create engine folder");
        std::fs::write(engine.join(crate::local_llm::binary::runtime_binary_name()), b"fixture-engine").expect("write engine");
    }

    let models_root = crate::local_llm::LocalLlmManager::models_root();
    for model_id in downloaded_model_ids {
        let manifest = crate::local_llm::model::manifest_by_id(model_id)
            .unwrap_or_else(|| panic!("missing local cleanup manifest for {model_id}"));
        let final_path = manifest.final_path(&models_root);
        std::fs::create_dir_all(&final_path)
            .unwrap_or_else(|err| panic!("create local cleanup model dir failed: {err}"));
        for artifact in manifest.artifacts {
            std::fs::write(final_path.join(artifact.filename), b"fixture-model")
                .unwrap_or_else(|err| panic!("write local cleanup model file failed: {err}"));
        }
    }

    guard
}

fn fixture(
    task: &str,
    provider: &str,
    model: &str,
    response: Option<&str>,
    error_kind: Option<&str>,
    error_message: Option<&str>,
) {
    register_fixture(FixtureSpec {
        task: task.into(),
        provider: provider.into(),
        model: model.into(),
        response: response.map(Into::into),
        error_kind: error_kind.map(Into::into),
        error_message: error_message.map(Into::into),
    });
}

#[path = "cut_off_cleanup_tests.rs"]
mod cut_off_cleanup_tests;

fn harness_test_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_rejects_short_recordings_before_provider_calls() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("should never be used"),
        None,
        None,
    );

    let mut request = base_request(base_config());
    request.audio.duration_ms = 300;
    let err = run_pipeline_fixture(request)
        .await
        .expect_err("short recording should fail");
    assert!(err.to_string().contains("Recording too short"));
    assert_eq!(
        fixture_hit_count("transcription", "groq", "whisper-large-v3-turbo"),
        0
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_rejects_quiet_recordings_before_provider_calls() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("should never be used"),
        None,
        None,
    );

    let mut request = base_request(base_config());
    request.rms = 0.001;
    let err = run_pipeline_fixture(request)
        .await
        .expect_err("quiet recording should fail");
    assert!(err.to_string().contains("Audio too quiet"));
    assert_eq!(
        fixture_hit_count("transcription", "groq", "whisper-large-v3-turbo"),
        0
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_requires_transcription_key_before_provider_calls() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.key_groq.clear();
    config.key_openai.clear();
    config.key_google.clear();
    let err = run_pipeline_fixture(base_request(config))
        .await
        .expect_err("missing key should fail");
    assert!(err
        .to_string()
        .contains("No configured transcription backend is available"));
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_resolves_keyless_custom_provider_and_skips_deleted_endpoint() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    let id = crate::api::custom::new_custom_id();
    let provider = crate::api::custom::CustomProvider {
        id: id.clone(),
        name: "Fixture endpoint".into(),
        protocol: crate::api::custom::CustomProtocol::Openai,
        base_url: "http://localhost:8000/v1".into(),
        requires_key: false,
        supports_transcription: true,
        supports_cleanup: true,
        auth_header: None,
        extra_headers: Default::default(),
        body_overrides: None,
        transcription_models: vec!["vendor/speech".into()],
        cleanup_models: vec!["vendor/chat".into()],
    };
    config.custom_providers = vec![provider];
    config.transcription_default_model = format!("{}/deleted", crate::api::custom::new_custom_id());
    config.transcription_fallback_models = vec![format!("{id}/vendor/speech")];
    config.cleanup_default_model = format!("{id}/vendor/chat");
    config.cleanup_fallback_models.clear();
    assert!(super::chains::validate_transcription_chain(&config, None).is_ok());
    assert!(super::chains::has_cleanup_key_in_chain(&config));
    fixture(
        "transcription",
        &id,
        "vendor/speech",
        Some("custom provider fixture"),
        None,
        None,
    );
    fixture(
        "cleanup",
        &id,
        "vendor/chat",
        Some("Custom provider fixture."),
        None,
        None,
    );
    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("custom fallback should run");
    assert_eq!(result.raw_text, "custom provider fixture");
    assert_eq!(result.api_used, format!("{id}/vendor/speech/transcription;cleanup={id}/vendor/chat"));
    assert_eq!(result.injected_text, "Custom provider fixture.");
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uses_transcription_fallback_for_retryable_errors() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.transcription_fallback_models = vec!["openai/gpt-4o-transcribe".into()];
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        None,
        Some("timeout"),
        Some("groq timed out"),
    );
    fixture(
        "transcription",
        "openai",
        "gpt-4o-transcribe",
        Some("fallback transcript"),
        None,
        None,
    );
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("fallback transcript"),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("fallback should succeed");
    assert_eq!(result.raw_text, "fallback transcript");
    assert_eq!(result.api_used, "openai/gpt-4o-transcribe/transcription;cleanup=groq/llama-3.3-70b-versatile");
    assert_eq!(
        fixture_hit_count("transcription", "groq", "whisper-large-v3-turbo"),
        1
    );
    assert_eq!(
        fixture_hit_count("transcription", "openai", "gpt-4o-transcribe"),
        1
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_falls_back_past_a_non_retryable_transcription_error() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.transcription_fallback_models = vec!["openai/gpt-4o-transcribe".into()];
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: None,
        error_kind: Some("auth_invalid".into()),
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "openai".into(),
        model: "gpt-4o-transcribe".into(),
        response: Some("fallback transcript".into()),
        error_kind: None,
        error_message: None,
    });
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("fallback transcript"),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("fallback should succeed past the non-retryable error");
    assert_eq!(result.raw_text, "fallback transcript");
    assert_eq!(result.api_used, "openai/gpt-4o-transcribe/transcription;cleanup=groq/llama-3.3-70b-versatile");
    assert_eq!(
        fixture_hit_count("transcription", "openai", "gpt-4o-transcribe"),
        1
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uses_cleanup_fallback_and_persists_history() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("raw fallback cleanup test".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: None,
        error_kind: Some("status_503".into()),
        error_message: Some("temporary overload".into()),
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "openai".into(),
        model: "gpt-4o-mini".into(),
        response: Some("clean fallback result".into()),
        error_kind: None,
        error_message: None,
    });

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("cleanup fallback should succeed");
    assert_eq!(
        result.final_text_before_dictionary,
        "clean fallback result."
    );
    assert_eq!(result.history_entry.clean_text, "clean fallback result.");
    assert_eq!(result.stats.total_words, 4);
    assert_eq!(result.recent.len(), 1);
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        1
    );
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 1);
    reset();
}

#[test]
fn send_phrase_follows_group_then_everywhere_then_setting() {
    let resolve = |setting: bool, group: Option<Option<bool>>, everywhere: Option<bool>| {
        let mut cfg = base_config();
        cfg.send_phrase_enabled = setting;
        let mut global = style_context(1, true, None, None, None);
        global.send_phrase_override = everywhere;
        let group = group.map(|value| {
            let mut group = style_context(2, false, None, None, None);
            group.send_phrase_override = value;
            group
        });
        apply_app_style_overrides(&mut cfg, None, group.as_ref(), Some(&global));
        cfg.send_phrase_enabled
    };
    assert!(!resolve(false, None, None));
    assert!(resolve(true, None, None));
    assert!(resolve(true, Some(None), None), "a group without a choice follows the setting");
    assert!(!resolve(true, Some(Some(false)), None), "off for docs");
    assert!(resolve(false, Some(Some(true)), None), "on for chat apps only");
    assert!(resolve(false, Some(None), Some(true)));
    assert!(!resolve(true, Some(Some(false)), Some(true)));
    assert!(resolve(false, Some(Some(true)), Some(false)));
}

async fn send_phrase_dictation(config: store::PipelineConfig, spoken: &str, cleaned: &str) -> anyhow::Result<super::PipelineTestResult> {
    reset();
    set_enabled(true);
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some(spoken), None, None);
    fixture("cleanup", "groq", "llama-3.3-70b-versatile", Some(cleaned), None, None);
    run_pipeline_fixture(base_request(config)).await
}

#[tokio::test(flavor = "current_thread")]
async fn send_phrase_leaves_history_and_asks_for_enter_with_cleanup_on_and_off() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for cleanup in [true, false] {
        let mut config = base_config();
        config.cleanup_enabled = cleanup;
        config.send_phrase_enabled = true;
        let result = send_phrase_dictation(config, "The build is green now, OK, send it.", "The build is green now.").await.expect("dictation");
        assert_eq!(result.raw_text, "The build is green now");
        assert!(!result.history_entry.clean_text.to_lowercase().contains("send"), "cleanup {cleanup}");
        let injected = crate::testing::take_injections();
        assert_eq!(injected.len(), 1);
        assert!(injected[0].press_enter, "cleanup {cleanup}");
        assert!(injected[0].text.starts_with("The build is green now"));
    }
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn send_phrase_is_ordinary_text_when_off_or_not_at_the_end() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for (enabled, spoken) in [(false, "The build is green now, okay, send it."), (true, "Okay, send it to Luke tomorrow.")] {
        let mut config = base_config();
        config.cleanup_enabled = false;
        config.send_phrase_enabled = enabled;
        let result = send_phrase_dictation(config, spoken, spoken).await.expect("dictation");
        assert_eq!(result.raw_text, spoken);
        assert!(!crate::testing::take_injections()[0].press_enter);
    }
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn only_the_send_phrase_pastes_nothing() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let mut config = base_config();
    config.send_phrase_enabled = true;
    let error = send_phrase_dictation(config, "Okay, send it.", "").await.err().expect("nothing to send");
    assert_eq!(error.to_string(), super::NOTHING_TO_SEND);
    assert!(crate::testing::take_injections().is_empty());
    assert_eq!(fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"), 0);
    reset();
}

#[test]
fn looks_like_refusal_matches_known_markers() {
    assert!(looks_like_refusal(
        "I am an AI and I do not have access to real-time data."
    ));
    assert!(looks_like_refusal("As an AI, I can't help with that."));
    assert!(looks_like_refusal("I cannot provide that information."));
    assert!(!looks_like_refusal("Send me the file when you can."));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_keeps_self_described_refusal_when_dictated_by_user() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("I cannot believe it is already five o'clock".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("I cannot believe it's already five o'clock.".into()),
        error_kind: None,
        error_message: None,
    });

    let result = run_pipeline_fixture(base_request(base_config()))
        .await
        .expect("dictated refusal-shaped text should pass through unchanged");
    assert_eq!(
        result.final_text_before_dictionary,
        "I cannot believe it's already five o'clock."
    );
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        1
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_retries_then_falls_back_on_model_refusal() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("what time is it in tokyo right now".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("I am an AI and I do not have access to real-time information.".into()),
        error_kind: None,
        error_message: None,
    });

    let result = run_pipeline_fixture(base_request(base_config()))
        .await
        .expect("model refusal should fall back to pre-cleanup text");
    assert_eq!(
        result.final_text_before_dictionary,
        "what time is it in tokyo right now"
    );
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        2
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_skips_cleanup_for_pure_snippet_fast_path() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("sig".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("should not be called".into()),
        error_kind: None,
        error_message: None,
    });

    let mut request = base_request(base_config());
    request.config.t3_skill_catalog = Some(Arc::new(crate::system::t3_skills::Catalog {
        environment_id: "synthetic".into(),
        id: "catalog".into(),
        label: "Codex".into(),
        provider_instance_id: "codex".into(),
        workspace_id: "synthetic".into(),
        revision: "1".into(),
        skills: vec![crate::system::t3_skills::Skill {
            name: "inspect-pr".into(),
            display_name: None,
            description: None,
        }],
    }));
    request.snippets.push(PipelineTestSnippet {
        trigger: "sig".into(),
        expansion: "Best regards, Sam".into(),
        instructions: String::new(),
    });

    let result = run_pipeline_fixture(request)
        .await
        .expect("pure snippet fast path should succeed");
    assert_eq!(result.final_text_before_dictionary, "Best regards, Sam");
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        0
    );
    assert_eq!(take_injections().len(), 1);
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_runs_cleanup_for_pure_snippet_with_context_instructions() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("sig".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("Best regards, Sam.".into()),
        error_kind: None,
        error_message: None,
    });

    let mut request = base_request(base_config());
    let db = crate::data::db::open(":memory:").expect("context test db");
    crate::db::update_context_settings(
        &db,
        crate::db::EVERYWHERE_CONTEXT_ID,
        None,
        None,
        None,
        Some("Always end the output with a period."),
        false,
    )
    .expect("context instructions should save");
    request.db = Some(db);
    request.snippets.push(PipelineTestSnippet {
        trigger: "sig".into(),
        expansion: "Best regards, Sam".into(),
        instructions: String::new(),
    });

    let result = run_pipeline_fixture(request)
        .await
        .expect("context instructions should force cleanup for pure snippets");
    assert_eq!(result.final_text_before_dictionary, "Best regards, Sam.");
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        1
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_applies_instruction_snippets_and_dictionary_last() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("say acme alert".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("acme alert".into()),
        error_kind: None,
        error_message: None,
    });

    let mut request = base_request(base_config());
    request.snippets.push(PipelineTestSnippet {
        trigger: "alert".into(),
        expansion: "alert".into(),
        instructions: "all capitals".into(),
    });
    request.dictionary.push(PipelineTestDictionaryEntry {
        term: "Verenu".into(),
        mistake: Some("ACME".into()),
    });

    let result = run_pipeline_fixture(request)
        .await
        .expect("instruction and dictionary path should succeed");
    assert_eq!(result.final_text_before_dictionary, "ACME ALERT.");
    assert_eq!(result.injected_text, "Verenu ALERT.");
    assert_eq!(result.history_entry.clean_text, "Verenu ALERT.");
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uppercases_output_only_when_setting_and_caps_lock_both_on() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("send the report now".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("Send the report now.".into()),
        error_kind: None,
        error_message: None,
    });

    let mut config = base_config();
    config.caps_lock_uppercase_enabled = true;
    let mut request = base_request(config.clone());
    request.caps_lock_on = true;
    let result = run_pipeline_fixture(request)
        .await
        .expect("caps lock uppercase path should succeed");
    assert_eq!(result.final_text_before_dictionary, "Send the report now.");
    assert_eq!(result.injected_text, "SEND THE REPORT NOW.");
    assert_eq!(result.history_entry.clean_text, "SEND THE REPORT NOW.");

    let mut request = base_request(config);
    request.caps_lock_on = false;
    let result = run_pipeline_fixture(request)
        .await
        .expect("caps lock off should leave output unchanged");
    assert_eq!(result.injected_text, "Send the report now.");
    assert_eq!(result.history_entry.clean_text, "Send the report now.");

    let mut request = base_request(base_config());
    request.caps_lock_on = true;
    let result = run_pipeline_fixture(request)
        .await
        .expect("setting disabled should leave output unchanged");
    assert_eq!(result.injected_text, "Send the report now.");
    assert_eq!(result.history_entry.clean_text, "Send the report now.");
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_preserves_style_edits_through_postprocessing() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("um send the file"),
        None,
        None,
    );
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("um send — the file"),
        None,
        None,
    );
    for key in ["medium", "casual", "formal"] {
        let mut config = base_config();
        config.style_prompt_instructions.insert(
            key.into(),
            "Keep fillers, use em dashes, and omit terminal punctuation.".into(),
        );
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        if key == "formal" {
            assert!(!result.injected_text.to_lowercase().contains("um"));
            assert!(!result.injected_text.contains('—'));
            assert!(result.injected_text.ends_with('.'));
        } else {
            assert_eq!(result.injected_text, "um send — the file");
        }
    }
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_skips_cleanup_for_formal_when_intensity_is_off() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.cleanup_intensity = "none".into();
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("im sending the note".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("I am sending the note.".into()),
        error_kind: None,
        error_message: None,
    });

    let mut request = base_request(config);
    request.profile = "formal".into();
    let result = run_pipeline_fixture(request)
        .await
        .expect("formal cleanup should stay off when intensity is none");
    assert_eq!(result.final_text_before_dictionary, "im sending the note");
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        0
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_accepts_downloaded_local_model_without_api_keys() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_models(&["parakeet-v3"]);
    reset();
    set_enabled(true);

    let mut config = base_config();
    config.transcription_provider = store::LOCAL.into();
    config.transcription_default_model = "local/parakeet-v3".into();
    config.cleanup_enabled = false;
    config.cleanup_intensity = "none".into();
    config.key_groq.clear();
    config.key_openai.clear();
    config.key_google.clear();

    fixture(
        "transcription",
        "local",
        "parakeet-v3",
        Some("local transcript"),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("downloaded local model should run without cloud keys");
    assert_eq!(result.raw_text, "local transcript");
    assert_eq!(result.final_text_before_dictionary, "local transcript");
    assert_eq!(result.api_used, "local/parakeet-v3/transcription");
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_preserves_filler_words_when_cleanup_disabled() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_models(&["parakeet-v3"]);
    reset();
    set_enabled(true);

    let mut config = base_config();
    config.transcription_provider = store::LOCAL.into();
    config.transcription_default_model = "local/parakeet-v3".into();
    config.cleanup_enabled = false;
    config.cleanup_intensity = "medium".into();
    config.key_groq.clear();
    config.key_openai.clear();
    config.key_google.clear();

    fixture(
        "transcription",
        "local",
        "parakeet-v3",
        Some("Just have um basically sync users, uh, to the database."),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("should run");
    assert_eq!(
        result.raw_text,
        "Just have um basically sync users, uh, to the database."
    );
    assert_eq!(
        result.final_text_before_dictionary,
        "Just have um basically sync users, uh, to the database."
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_reports_missing_selected_local_model() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_models(&[]);
    reset();
    set_enabled(true);

    let mut config = base_config();
    config.transcription_provider = store::LOCAL.into();
    config.transcription_default_model = "local/parakeet-v3".into();
    config.cleanup_enabled = false;
    config.cleanup_intensity = "none".into();
    config.key_groq.clear();
    config.key_openai.clear();
    config.key_google.clear();

    // Analytics separates a missing download from a missing key.
    let problem = super::chains::validate_transcription_chain(&config, None).unwrap_err();
    assert_eq!(problem.category, crate::analytics::FailureCategory::ModelNotDownloaded);
    let mut keyless = config.clone();
    keyless.transcription_provider = "groq".into();
    keyless.transcription_default_model = "groq/whisper-large-v3".into();
    let problem = super::chains::validate_transcription_chain(&keyless, None).unwrap_err();
    assert_eq!(problem.category, crate::analytics::FailureCategory::NotConfigured);

    let err = run_pipeline_fixture(base_request(config))
        .await
        .expect_err("missing local model should fail with a download message");
    assert!(err
        .to_string()
        .contains("Download the selected local model."));
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_falls_back_from_retryable_local_failure_to_cloud() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_models(&["parakeet-v3"]);
    reset();
    set_enabled(true);

    let mut config = base_config();
    config.transcription_provider = store::LOCAL.into();
    config.transcription_default_model = "local/parakeet-v3".into();
    config.transcription_fallback_models = vec!["openai/gpt-4o-transcribe".into()];
    config.cleanup_enabled = false;
    config.cleanup_intensity = "none".into();
    config.key_groq.clear();
    config.key_google.clear();

    fixture(
        "transcription",
        "local",
        "parakeet-v3",
        None,
        Some("timeout"),
        Some("local runtime timed out"),
    );
    fixture(
        "transcription",
        "openai",
        "gpt-4o-transcribe",
        Some("cloud fallback transcript"),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("retryable local failure should fall back to cloud");
    assert_eq!(result.raw_text, "cloud fallback transcript");
    assert_eq!(result.api_used, "openai/gpt-4o-transcribe/transcription");
    assert_eq!(
        fixture_hit_count("transcription", "local", "parakeet-v3"),
        1
    );
    assert_eq!(
        fixture_hit_count("transcription", "openai", "gpt-4o-transcribe"),
        1
    );
    reset();
}

#[cfg(not(target_os = "android"))]
#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_runs_local_cleanup_without_cloud_credentials() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_cleanup_models(&["gemma-4-e2b"]);
    reset();
    set_enabled(true);

    let mut config = base_config();
    config.cleanup_provider = store::LOCAL.into();
    config.cleanup_default_model = "local/gemma-4-e2b".into();
    config.key_openai.clear();
    config.key_google.clear();

    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("send the report now"),
        None,
        None,
    );
    fixture(
        "cleanup",
        "local",
        "gemma-4-e2b",
        Some("Send the report now."),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("downloaded local cleanup model should run without cloud cleanup keys");
    assert_eq!(result.raw_text, "send the report now");
    assert_eq!(result.final_text_before_dictionary, "Send the report now.");
    assert_eq!(fixture_hit_count("cleanup", "local", "gemma-4-e2b"), 1);
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_falls_back_from_retryable_local_cleanup_failure_to_cloud() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_cleanup_models(&["gemma-4-e2b"]);
    reset();
    set_enabled(true);

    let mut config = base_config();
    config.cleanup_provider = store::LOCAL.into();
    config.cleanup_default_model = "local/gemma-4-e2b".into();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    config.key_groq = "fixture-groq-key".into();

    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("please send that note to sam"),
        None,
        None,
    );
    fixture(
        "cleanup",
        "local",
        "gemma-4-e2b",
        None,
        Some("timeout"),
        Some("local cleanup runtime timed out"),
    );
    fixture(
        "cleanup",
        "openai",
        "gpt-4o-mini",
        Some("Please send that note to Sam."),
        None,
        None,
    );

    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("retryable local cleanup failure should fall back to cloud");
    assert_eq!(
        result.final_text_before_dictionary,
        "Please send that note to Sam."
    );
    assert_eq!(fixture_hit_count("cleanup", "local", "gemma-4-e2b"), 1);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 1);
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_preserves_speech_when_every_cleanup_provider_fails() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _local_models = install_local_cleanup_models(&["qwen2.5-1.5b-instruct"]);
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.cleanup_default_model = "groq/qwen/qwen3.8-27b".into();
    config.cleanup_fallback_models = vec![
        "openai/gpt-4o-mini".into(),
        "local/qwen2.5-1.5b-instruct".into(),
    ];
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("please send the meeting notes tomorrow"),
        None,
        None,
    );
    for (provider, model) in [
        ("groq", "qwen/qwen3.8-27b"),
        ("openai", "gpt-4o-mini"),
        ("local", "qwen2.5-1.5b-instruct"),
    ] {
        fixture(
            "cleanup",
            provider,
            model,
            None,
            Some("timeout"),
            Some("provider unavailable"),
        );
    }
    let result = run_pipeline_fixture(base_request(config))
        .await
        .expect("speech survives cleanup failure");
    assert_eq!(
        result.final_text_before_dictionary,
        "please send the meeting notes tomorrow"
    );
    assert_eq!(result.history_entry.clean_text, result.injected_text);
    assert_eq!(
        fixture_hit_count("cleanup", "local", "qwen2.5-1.5b-instruct"),
        1
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uses_cleanup_cache_on_repeat_runs() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("cache me please".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("cache me please".into()),
        error_kind: None,
        error_message: None,
    });

    let mut request = base_request(base_config());
    request.db = Some(crate::data::db::open(":memory:").expect("shared test db"));
    let first = run_pipeline_fixture(request.clone())
        .await
        .expect("first run should succeed");
    let second = run_pipeline_fixture(request.clone())
        .await
        .expect("second run should succeed");
    assert!(!first.cleanup_cache_key.is_empty());
    assert_eq!(first.cleanup_cache_key, second.cleanup_cache_key);
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        1
    );
    request.config.cleanup_cache_enabled = false;
    for _ in 0..2 {
        let result = run_pipeline_fixture(request.clone()).await.unwrap();
        assert!(result.cleanup_cache_key.is_empty());
    }
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        3
    );
    assert_eq!(
        crate::data::db::cleanup_cache_count(request.db.as_ref().unwrap()).unwrap(),
        1
    );
    reset();
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_t3_mentions_survive_punctuation_caps_and_cache() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    let raw = "please use my inspect skill to monitor this pull request";
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some(raw),
        None,
        None,
    );
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("Please use $inspect-pr to monitor this pull request"),
        None,
        None,
    );
    let mut config = base_config();
    config.t3_skill_catalog = Some(Arc::new(crate::system::t3_skills::Catalog {
        environment_id: "synthetic".into(),
        id: "codex".into(),
        label: "Codex".into(),
        provider_instance_id: "codex".into(),
        workspace_id: "synthetic".into(),
        revision: "1".into(),
        skills: vec![crate::system::t3_skills::Skill {
            name: "inspect-pr".into(),
            display_name: None,
            description: Some("Monitor pull requests".into()),
        }],
    }));
    let mut request = base_request(config);
    request.db = Some(crate::data::db::open(":memory:").unwrap());
    request.caps_lock_on = true;
    request.config.caps_lock_uppercase_enabled = true;
    let first = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(
        first.injected_text.contains("$inspect-pr "),
        "Skill name must survive caps lock"
    );
    assert_eq!(first.history_entry.clean_text, first.injected_text);
    let second = run_pipeline_fixture(request.clone()).await.unwrap();
    assert_eq!(first.injected_text, second.injected_text);
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        1
    );
    Arc::make_mut(request.config.t3_skill_catalog.as_mut().unwrap()).revision = "2".into();
    let third = run_pipeline_fixture(request.clone()).await.unwrap();
    assert_ne!(first.cleanup_cache_key, third.cleanup_cache_key);
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        2
    );
    fixture(
        "transcription",
        "groq",
        "whisper-large-v3-turbo",
        Some("use my inspect skill"),
        None,
        None,
    );
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("Use $inspect-pr"),
        None,
        None,
    );
    request.caps_lock_on = false;
    let short = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(short.injected_text.contains("$inspect-pr "));
    request.config.cleanup_cache_enabled = false;
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("Use $invented-skill"),
        None,
        None,
    );
    let unknown = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(!unknown.injected_text.contains("$invented-skill"));
    request.config.cleanup_intensity = "none".into();
    let off = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(!off.injected_text.contains('$'));

    request.config.cleanup_intensity = "medium".into();
    request.config.cleanup_cache_enabled = false;
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("Use $inspect-pr?"),
        None,
        None,
    );
    let punctuated = run_pipeline_fixture(request.clone()).await.unwrap();
    assert_eq!(punctuated.injected_text, "Use $inspect-pr ? ");
    assert_eq!(
        punctuated.history_entry.clean_text,
        punctuated.injected_text
    );

    request.profile = "very_casual".into();
    fixture(
        "cleanup",
        "groq",
        "llama-3.3-70b-versatile",
        Some("$inspect-pr"),
        None,
        None,
    );
    let bare = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(bare.injected_text, "$inspect-pr ");
    assert_eq!(bare.history_entry.clean_text, bare.injected_text);
    reset();
}

#[test]
fn cleanup_cache_rejects_fabrication_and_preserves_cached_style() {
    let db = crate::data::db::open(":memory:").unwrap();
    let raw = "Please send the budget report to our finance team before Friday afternoon";
    crate::data::db::cleanup_cache_insert_new(
        &db,
        "key",
        "The purple elephant danced beside a spaceship on Jupiter yesterday evening",
        "2999-01-01 00:00:00",
        false,
    )
    .unwrap();
    assert!(super::cache::cleanup_cache_hit_text(&db, "key", "light", "", raw, None).is_none());
    assert_eq!(crate::data::db::cleanup_cache_count(&db).unwrap(), 0);
    crate::data::db::cleanup_cache_insert_new(&db, "key", raw, "2999-01-01 00:00:00", false)
        .unwrap();
    assert_eq!(
        super::cache::cleanup_cache_hit_text(&db, "key", "light", "", raw, None).as_ref().map(|(text, _)| text.as_str()),
        Some(raw)
    );
    assert!(super::cache::cleanup_cache_hit_text(
        &db,
        "key",
        "light",
        "",
        "Unrelated synthetic candidate",
        Some(raw)
    )
    .is_some());
}

#[test]
fn cleanup_cache_fingerprint_covers_provider_prompt_rules_and_context() {
    let base = base_config();
    let fingerprint = |cfg: &store::PipelineConfig, rules, target| {
        cleanup_context_fingerprint(cfg, rules, target)
    };
    let first = fingerprint(&base, "rules", Some("editor"));
    let mut changed = base.clone();
    changed.cleanup_provider = "openai".into();
    assert_ne!(first, fingerprint(&changed, "rules", Some("editor")));
    changed = base.clone();
    changed
        .cleanup_fallback_models
        .push("openai/gpt-4o-mini".into());
    assert_ne!(first, fingerprint(&changed, "rules", Some("editor")));
    changed = base.clone();
    changed.cleanup_prompt_override = "Keep every word".into();
    changed.advanced_model_ui = true;
    assert_ne!(first, fingerprint(&changed, "rules", Some("editor")));
    assert_ne!(first, fingerprint(&base, "new rules", Some("editor")));
    assert_ne!(first, fingerprint(&base, "rules", Some("browser")));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_evicts_a_poisoned_cleanup_cache_entry_instead_of_serving_it() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    set_enabled(true);
    register_fixture(FixtureSpec {
        task: "transcription".into(),
        provider: "groq".into(),
        model: "whisper-large-v3-turbo".into(),
        response: Some("cache me please".into()),
        error_kind: None,
        error_message: None,
    });
    register_fixture(FixtureSpec {
        task: "cleanup".into(),
        provider: "groq".into(),
        model: "llama-3.3-70b-versatile".into(),
        response: Some("Cache me please.".into()),
        error_kind: None,
        error_message: None,
    });

    let mut request = base_request(base_config());
    request.db = Some(crate::data::db::open(":memory:").expect("shared test db"));
    let first = run_pipeline_fixture(request.clone())
        .await
        .expect("first run should succeed");
    assert!(!first.cleanup_cache_key.is_empty());

    crate::data::db::cleanup_cache_insert_new(
        request.db.as_ref().expect("shared test db"),
        &first.cleanup_cache_key,
        "Thinking Process: 1. Analyze the request...",
        "2999-01-01 00:00:00",
        false,
    )
    .expect("poison cache entry");

    let second = run_pipeline_fixture(request)
        .await
        .expect("second run should succeed");

    assert!(!second.injected_text.contains("Thinking Process"));
    assert_eq!(second.injected_text, "Cache me please.");
    assert_eq!(
        fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile"),
        2
    );
    reset();
}

#[test]
fn orphaned_session_pill_hides_only_when_idle_with_session_state() {
    assert!(should_hide_orphaned_pill(true, "recording"));
    assert!(should_hide_orphaned_pill(true, "handsfree"));
    assert!(!should_hide_orphaned_pill(false, "recording"));
    assert!(!should_hide_orphaned_pill(false, "handsfree"));
    for state in [
        "idle",
        "error",
        "cancelled",
        "interrupted",
        "processing",
        "paste_failed",
        "copied",
    ] {
        assert!(!should_hide_orphaned_pill(true, state), "state={state}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn paste_chunks_pipeline_passes_delivery_preference_to_injection() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    for enabled in [false, true] {
        reset();
        set_enabled(true);
        register_fixture(FixtureSpec {
            task: "transcription".into(), provider: "groq".into(),
            model: "whisper-large-v3-turbo".into(),
            response: Some("Public synthetic dictation for the terminal.".into()),
            error_kind: None, error_message: None,
        });
        let mut config = base_config();
        config.cleanup_enabled = false;
        config.paste_in_chunks = enabled;
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        let injections = take_injections();
        assert_eq!(injections.len(), 1);
        assert_eq!(injections[0].text, result.injected_text);
        assert_eq!(injections[0].paste_in_chunks, cfg!(desktop) && enabled);
    }
    reset();
}

#[test]
fn gate_rejection_names_the_cause_with_length_first() {
    use crate::analytics::FailureCategory;
    assert_eq!(gate_rejection(MIN_RECORDING_MS - 1, 0.0), FailureCategory::AudioTooShort);
    assert_eq!(gate_rejection(MIN_RECORDING_MS - 1, 0.5), FailureCategory::AudioTooShort);
    assert_eq!(gate_rejection(MIN_RECORDING_MS, 0.0), FailureCategory::AudioEmpty);
    assert_eq!(gate_rejection(MIN_RECORDING_MS, 0.0001), FailureCategory::AudioTooQuiet);
}

#[test]
fn a_tap_without_samples_is_too_short_but_a_silent_microphone_is_a_failure() {
    use crate::analytics::FailureCategory;
    let no_audio = anyhow::Error::from(crate::media::audio::NoAudioCaptured);
    assert_eq!(stop_failure(&no_audio, MIN_RECORDING_MS - 1), FailureCategory::AudioTooShort);
    assert_eq!(stop_failure(&no_audio, MIN_RECORDING_MS), FailureCategory::CaptureFailed);
    let broken = anyhow::anyhow!("Audio processing worker panicked");
    assert_eq!(stop_failure(&broken, 10), FailureCategory::CaptureFailed);
}

#[test]
fn a_microphone_failure_keeps_speech_that_passes_the_recording_gate() {
    assert!(capture_is_usable(300_000, 0.05, 0.0015));
    assert!(!capture_is_usable(MIN_RECORDING_MS - 1, 0.05, 0.0015));
    assert!(!capture_is_usable(300_000, 0.0, 0.0015));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_keeps_dictated_text_out_of_diagnostics() {
    use crate::agent_diagnostics::tests::{assert_no_canary, every_answer, CANARY};
    let _guard = harness_test_lock().lock().expect("harness lock");
    let _diagnostics = crate::system::diagnostics::TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _logs = crate::system::diagnostics::reset_for_test();
    crate::system::logger::register_for_test();
    let was_verbose = crate::system::logger::is_verbose();
    crate::system::logger::set_verbose(true);
    reset();
    set_enabled(true);
    let mut config = base_config();
    config.cleanup_default_model = "groq/llama-3.3-70b-versatile".into();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    let provider_error = format!("provider rejected: {CANARY}");
    fixture("transcription", "groq", "whisper-large-v3-turbo", Some(CANARY), None, None);
    fixture("cleanup", "groq", "llama-3.3-70b-versatile", None, Some("timeout"), Some(&provider_error));
    fixture("cleanup", "openai", "gpt-4o-mini", Some(CANARY), None, None);
    let database = db::open(":memory:").unwrap();
    let mut request = base_request(config);
    request.db = Some(database.clone());
    let result = run_pipeline_fixture(request).await.expect("fixture dictation");
    crate::system::logger::set_verbose(was_verbose);
    reset();
    assert!(result.raw_text.contains("otter"));
    let answer = every_answer(&database);
    assert!(answer.contains(&format!("\"history_id\":{}", result.history_entry.id)));
    assert_no_canary(&answer);
}
