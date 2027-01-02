use super::cache::{
    cache_tokens, cleanup_cache_plan_for_context, cleanup_context_fingerprint,
    should_use_cleanup_cache_tokens,
};
#[path = "apple_cleanup_tests.rs"]
mod apple_cleanup_tests;
#[path = "fusion_cleanup_tests.rs"]
mod fusion_cleanup_tests;
use super::gates::{strip_provider_artifacts, MIN_RECORDING_MS};
use super::stages_transcription::{capture_is_usable, gate_rejection, speech_gate_accepts, stop_failure};
use super::{
    apply_app_style_overrides, effective_recording_rms,
    ensure_terminal_punctuation, has_spoken_content, is_transcription_hallucination,
    normalize_transcription_math_artifacts, recording_gate_rms_for_sensitivity, resolve_app_mapping, run_pipeline_fixture,
    should_hide_orphaned_pill, should_run_cleanup_llm,
    strip_hallucinated_suffix, PipelineTestDictionaryEntry, PipelineTestRequest,
    PipelineTestSnippet,
};
use crate::core::window_geometry::WindowTarget;
use crate::db;
use crate::system::apps::AppMapping;

#[test]
fn provider_artifact_filter_is_conservative() {
    for (raw, kept) in [
        ("Hello there. Transcribed by AssemblyAI.", "Hello there."),
        ("Please subscribe to the newsletter.", "Please subscribe to the newsletter."),
        ("AssemblyAI documentation is useful.", "AssemblyAI documentation is useful."),
        ("这是测试。Transcribed by AssemblyAI。", "这是测试。"),
    ] {
        assert_eq!(strip_provider_artifacts(raw), kept);
    }
}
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
fn hallucination_gate_catches_prompt_echoes_and_artifacts_but_passes_real_speech() {
    for (text, rejected) in [
        ("Return only spoken words.", true),
        ("Return only spoken words", true),
        ("Return only the words spoken.", true),
        ("Verenu dictation in English.", true),
        ("Transcribe the audio in English.", true),
        ("Thank you for watching!", true),
        ("[silence]", true),
        ("[Music playing]", true),
        ("Verenu. Tauri. Svelte. Groq. Gemini. OpenAI.", true),
        ("Verenu.", true),
        ("groq, gemini, openai", true),
        ("svelt", true),
        ("svelte", false),
        ("open", false),
        ("please select the file", false),
        ("Return the package to me by Thursday.", false),
        ("Why does YouTube's algorithm feel like doo-doo?", false),
        ("Thank you for your help.", false),
    ] {
        assert_eq!(is_transcription_hallucination(text), rejected, "{text}");
    }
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
fn strip_hallucinated_suffix_removes_only_a_whole_trailing_artifact_sentence() {
    for (raw, kept) in [
        ("What do you mean by gated it? Like, it won't work? Subtitles by the Amara.org community.", "What do you mean by gated it? Like, it won't work?"),
        ("I finished the report. Thank you for watching!", "I finished the report."),
        ("Thanks for watching!", ""),
        ("今晩予定がある。Thank you for watching!", "今晩予定がある。"),
        ("会議の議事録です。Thank you for watching！", "会議の議事録です。"),
        ("He said, \"No!\" Thank you for watching!", "He said, \"No!\""),
        ("This is a test (with parentheses). Please subscribe!", "This is a test (with parentheses)."),
        ("他说：“不行！”Thank you for watching!", "他说：“不行！”"),
    ] {
        assert_eq!(strip_hallucinated_suffix(raw), kept);
    }
    for raw in [
        "Return the package to me by Thursday.",
        "Check out amara.org for subtitle tools.",
        "We have a new blog post. Please subscribe to our newsletter.",
        "I am so grateful for your help. Thank you for watching over my dog.",
    ] {
        assert_eq!(strip_hallucinated_suffix(raw), raw);
    }
}

#[test]
fn cleanup_cache_bypasses_math_like_queries() {
    for (text, cached) in [
        ("What's 67 plus 67?", false),
        ("what is six times seven", false),
        ("version 2.5 release notes", true),
        ("meeting on 2026-05-17 at 10:30", true),
    ] {
        assert_eq!(should_use_cleanup_cache_tokens(&cache_tokens(text)), cached, "{text}");
    }
}

#[test]
fn transcription_compacts_only_spaced_digit_x_digit_chunks() {
    assert_eq!(normalize_transcription_math_artifacts("What is 6 x 7 plus 6 x 7?"), "What is 6x7 plus 6x7?");
    for text in ["What's 6x7 plus 6x7?", "Calculate 6x7", "6x7 plus 3x4"] {
        assert_eq!(normalize_transcription_math_artifacts(text), text);
    }
}

#[test]
fn cleanup_llm_runs_off_only_for_required_dual_fusion() {
    assert!(!should_run_cleanup_llm(true, true, true, "none", false));
    assert!(should_run_cleanup_llm(true, true, true, "none", true));
    assert!(!should_run_cleanup_llm(false, true, true, "none", true));
}

#[test]
fn cleanup_cache_keys_preserve_exact_input_and_field_boundaries() {
    let plan = |input, profile, intensity, instructions, context| {
        cleanup_cache_plan_for_context(input, profile, intensity, instructions, None, None, context).key
    };
    let key = |input, instructions| plan(input, "casual", "medium", instructions, None);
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
    let shared = plan("hello", "casual", "medium", "", Some("shared-context"));
    assert_eq!(shared, plan("hello", "casual", "medium", "", Some("shared-context")));
    for other in [
        plan("hello", "casual", "medium", "", Some("everywhere")),
        plan("hello", "formal", "medium", "", Some("shared-context")),
        plan("hello", "casual", "high", "", Some("shared-context")),
    ] {
        assert_ne!(shared, other);
    }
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
fn recording_gate_gets_more_permissive_at_high_gain_and_sensitivity() {
    let gate = |sensitivity| recording_gate_rms_for_sensitivity(store::DEFAULT_MIC_GAIN, sensitivity);
    assert_eq!(gate(0), 0.005);
    assert!(gate(3) < gate(0));
    assert!(gate(99) < gate(3));
    assert!((recording_gate_rms_for_sensitivity(store::MAX_MIC_GAIN, 0) - 0.0021875).abs() < 0.0001);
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
fn captured_audio_releases_spare_capacity_without_changing_samples() {
    let mut samples = Vec::with_capacity(16_000 * 120);
    samples.extend(std::iter::repeat_n(0.25, 16_000 * 60));
    let audio = super::CapturedAudio::from_samples(samples, 16_000, 60_000);
    assert_eq!(audio.samples_16k.len(), 16_000 * 60);
    assert_eq!(audio.samples_16k.capacity(), audio.samples_16k.len());
    assert!(audio.samples_16k.iter().all(|&sample| sample == 0.25));
}

#[test]
fn cleared_wav_cache_preserves_uploads_and_can_regenerate_for_retry() {
    let audio = super::CapturedAudio::from_samples(vec![0.25; 16_000], 16_000, 1_000);
    let retry = audio.clone();
    assert_eq!(audio.wav_len(), 0, "nothing is encoded before a cloud provider asks");
    let upload = audio.wav_bytes().unwrap();
    assert_eq!(audio.wav_len(), upload.len());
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
fn terminal_punctuation_is_added_only_where_it_is_missing_and_wanted() {
    for (text, profile, intensity, expected) in [
        ("smart decision", "casual", "medium", "smart decision."),
        ("the report is done", "formal", "high", "the report is done."),
        ("all good.", "casual", "medium", "all good."),
        ("really?", "casual", "medium", "really?"),
        ("wait,", "casual", "medium", "wait,"),
        ("as follows:", "casual", "medium", "as follows:"),
        ("smart decision", "very_casual", "medium", "smart decision"),
        ("smart decision", "casual", "none", "smart decision"),
        ("hello ", "casual", "medium", "hello. "),
        ("", "casual", "medium", ""),
        ("   ", "casual", "medium", "   "),
        ("今晩予定がある", "casual", "medium", "今晩予定がある。"),
        ("这是一个决定", "formal", "high", "这是一个决定。"),
        ("コーヒーを飲む", "casual", "medium", "コーヒーを飲む。"),
        ("今晩予定がある。", "casual", "medium", "今晩予定がある。"),
    ] {
        assert_eq!(ensure_terminal_punctuation(text, profile, intensity), expected, "{profile} {intensity}");
    }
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
fn app_mapping_overrides_the_globals_and_blank_fields_fall_back() {
    for (mapping, profile, intensity) in [
        (Some(mapping("appa.exe", "very_casual", Some("high"))), "very_casual", "high"),
        (Some(mapping("appa.exe", "   ", Some("   "))), "casual", "medium"),
        (None, "casual", "medium"),
    ] {
        let mut cfg = base_config();
        assert_eq!(apply_app_style_overrides(&mut cfg, mapping.as_ref(), None, None), profile);
        assert_eq!(cfg.cleanup_intensity, intensity);
    }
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

    let mut cfg = base_config();
    assert_eq!(apply_app_style_overrides(&mut cfg, None, None, Some(&everywhere)), "formal");
    assert_eq!(cfg.cleanup_intensity, "high");
    assert!(!cfg.contextual_formatting_enabled);
}

#[test]
fn context_can_disable_contextual_formatting_without_changing_global_setting() {
    let mut cfg = base_config();
    let context = db::Context { paste_in_chunks: true, ..style_context(2, false, None, None, Some(true)) };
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
    let _harness = start();
    let mut config = rules_config(true);
    config.cleanup_prompt_override = "Rewrite everything".into();
    config.style_prompt_instructions.insert("casual".into(), "Rewrite everything".into());
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    heard("um send send it new line tomorrow");
    cleaned("Wrong output");
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config); request.db = Some(db.clone());
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.raw_text, "um send send it new line tomorrow");
    assert_eq!(result.final_text_before_dictionary, "Send it\nTomorrow");
    assert_eq!(result.history_entry.clean_text, result.injected_text);
    let saved_raw: String = db.lock().unwrap().query_row("SELECT raw_text FROM transcriptions WHERE id = ?1", [result.history_entry.id], |row| row.get(0)).unwrap();
    assert_eq!(saved_raw, result.raw_text);
    assert!(result.cleanup_cache_key.is_empty());
    assert_eq!(cleanup_calls(), 0);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 0);
}

#[cfg(not(target_os = "android"))]
#[tokio::test(flavor = "current_thread")]
async fn pipeline_uses_basic_rules_while_the_local_cleanup_model_is_missing() {
    let _harness = start();
    for (intensity, language, model, expected) in [
        ("medium", "en", "local/not-downloaded", "Send it tomorrow"),
        ("light", "en", "openai/gpt-4o-mini", "send send it tomorrow"),
        ("none", "en", "local/not-downloaded", "um send send it tomorrow"),
        ("medium", "fr", "local/not-downloaded", "send send it tomorrow"),
        ("medium", "en", "local/gemma-4-e2b", "Send it tomorrow"),
    ] {
        fresh();
        let _models = install_local_cleanup_models(&["gemma-4-e2b"]);
        std::fs::remove_dir_all(crate::local_llm::binary::runtime_root()).unwrap();
        let mut config = base_config();
        config.cleanup_intensity = intensity.into();
        config.transcription_language = language.into();
        config.cleanup_default_model = model.into();
        config.key_openai = String::new();
        heard("um send send it tomorrow");
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        assert_eq!(result.final_text_before_dictionary, expected, "{intensity} {language} {model}");
    }
    fresh();
    let mut config = base_config();
    config.cleanup_intensity = "medium".into();
    config.cleanup_default_model = "local/not-downloaded".into();
    config.key_openai = String::new();
    heard("um hello greeting");
    let mut request = base_request(config);
    request.snippets.push(snippet("greeting", "from um and co"));
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "Hello from um and co");
}

#[cfg(not(target_os = "android"))]
#[test]
fn local_cleanup_runs_with_an_engine_from_somewhere_else() {
    let _harness = start();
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
    let _harness = start();
    for (intensity, enabled, language) in [("none", true, "en"), ("medium", false, "en"), ("rules", false, "en"), ("rules", true, "auto"), ("rules", true, "fr")] {
        fresh();
        let mut config = base_config();
        config.cleanup_intensity = intensity.into(); config.cleanup_enabled = enabled;
        config.voice_commands_enabled = true; config.transcription_language = language.into();
        heard("um hello new line world");
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        assert_eq!(result.final_text_before_dictionary, "um hello new line world");
    }
    fresh();
    let config = rules_config(true);
    heard("um greeting discarded scratch that tomorrow");
    let mut request = base_request(config);
    request.snippets.push(snippet("greeting", "um scratch that new line"));
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "um scratch that new line Tomorrow");
}

#[tokio::test(flavor = "current_thread")]
async fn a_dictation_names_the_assemblyai_model_that_did_the_work() {
    let _harness = start();
    const SYNC: &str = "universal-3-6-pro";
    const RECORDED: &str = "assemblyai-stt-3-7";
    const GROQ: &str = "whisper-large-v3-turbo";
    for (synced, language, used, asked) in [
        (Ok("hello world"), "en", Some("assemblyai/universal-3-6-pro"), [1, 0, 0]),
        (Err("status_503"), "en", Some("assemblyai/assemblyai-stt-3-7"), [1, 1, 0]),
        (Err("timeout"), "en", Some("assemblyai/assemblyai-stt-3-7"), [1, 1, 0]),
        (Ok("unused"), "pl", Some("assemblyai/assemblyai-stt-3-7"), [0, 1, 0]),
        (Err("auth_invalid"), "en", Some("groq/whisper-large-v3-turbo"), [1, 0, 1]),
        (Err("auth_invalid"), "en", None, [1, 0, 0]),
    ] {
        fresh();
        let mut config = base_config();
        config.cleanup_intensity = "none".into();
        config.transcription_default_model = format!("assemblyai/{SYNC}");
        config.transcription_language = language.into();
        config.transcription_fallback_models = if used.is_some() { vec!["groq/whisper-large-v3-turbo".into()] } else { vec![] };
        fixture("transcription", "assemblyai", SYNC, synced.ok(), synced.err(), None);
        answer("transcription", "assemblyai", RECORDED, "hello world");
        answer("transcription", "groq", GROQ, "hello world");
        let result = run_pipeline_fixture(base_request(config)).await;
        match used {
            Some(used) => assert_eq!(result.unwrap().api_used, format!("{used}/transcription"), "{synced:?} {language}"),
            None => assert!(crate::api::user_facing_error(&result.err().unwrap()).contains("AssemblyAI API key")),
        }
        assert_eq!([("assemblyai", SYNC), ("assemblyai", RECORDED), ("groq", GROQ)].map(|(provider, model)| fixture_hit_count("transcription", provider, model)), asked, "{synced:?} {language}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_records_each_vocabulary_and_snippet_match() {
    let _harness = start();
    let config = rules_config(false);
    heard("kubernetez and kubernetez greeting greeting");
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config);
    request.db = Some(db.clone());
    request.dictionary.push(PipelineTestDictionaryEntry { term: "Kubernetes".into(), mistake: Some("kubernetez".into()) });
    request.snippets.push(snippet("greeting", "hello"));
    let result = run_pipeline_fixture(request).await.unwrap();
    assert!(result.injected_text.contains("Kubernetes and Kubernetes"));
    let cleanup = db::query_insights(&db, 7, None).unwrap().cleanup;
    assert_eq!((cleanup.vocabulary_replacements, cleanup.snippet_expansions), (2, 2));
    assert!(!cleanup.activity_incomplete);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_preserves_vocabulary_before_dictionary_canonicalization() {
    let _harness = start();
    let config = rules_config(true);
    heard("um please (um) use new line");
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
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_preserves_correction_aliases_and_snippet_sentence_case() {
    let _harness = start();
    for intensity in ["rules", "light"] {
        fresh();
        let mut config = base_config();
        config.cleanup_intensity = intensity.into();
        config.voice_commands_enabled = true;
        heard("use question mark and new line");
        cleaned("use question mark and new line");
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
        fresh();
        let config = rules_config(false);
        heard("I use app name um every day");
        let mut request = base_request(config);
        request.snippets.push(snippet("app name", expansion));
        let result = run_pipeline_fixture(request).await.unwrap();
        assert_eq!(result.injected_text, expected);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_basic_exact_snippet_ignores_saved_instructions() {
    let _harness = start();
    for instructions in ["", "all capitals"] {
        for commands in [false, true] {
            fresh();
            let config = rules_config(commands);
            heard("signoff.");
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
            assert_eq!(cleanup_calls(), 0);
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn codex_current_standalone_line_break_delivery() {
    let _harness = start();
    let config = rules_config(true);
    heard("new paragraph");
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config); request.db = Some(db.clone());
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.injected_text, "\n\n");
    assert_eq!(result.history_entry.clean_text, "\n\n");
    assert_eq!(cleanup_calls(), 0);
}

#[test]
fn command_line_break_gate_preserves_blank_response_rejection() {
    let mut cfg = rules_config(true);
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
    let _harness = start();
    let config = rules_config(false);
    heard("um uh hmm");
    let db = db::open(":memory:").unwrap();
    let mut request = base_request(config); request.db = Some(db.clone());
    assert!(run_pipeline_fixture(request).await.unwrap_err().to_string().contains("No spoken content"));
    assert!(db::query_recent(&db).unwrap().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_commands_keep_pure_snippet_fast_path_for_light() {
    let _harness = start();
    let mut config = base_config(); config.cleanup_intensity = "light".into(); config.voice_commands_enabled = true;
    heard("greeting.");
    cleaned("Wrong output");
    let mut request = base_request(config);
    request.snippets.push(snippet("greeting", "scratch that new line"));
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "scratch that new line");
    assert_eq!(cleanup_calls(), 0);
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
#[ignore = "uses explicitly selected settings, synthetic WAVs and live native provider credentials"]
async fn live_t3_skill_audio_with_imported_catalog() {
    let _harness = start();
    reset();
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
        let result = run_pipeline_fixture(request).await.unwrap();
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
}

fn local_speech_config() -> store::PipelineConfig {
    let mut config = base_config();
    config.transcription_provider = store::LOCAL.into();
    config.transcription_default_model = "local/parakeet-v3".into();
    config.cleanup_enabled = false;
    config.cleanup_intensity = "none".into();
    config.key_groq.clear();
    config.key_openai.clear();
    config.key_google.clear();
    config
}

fn rules_config(commands: bool) -> store::PipelineConfig {
    let mut config = base_config();
    config.cleanup_intensity = "rules".into();
    config.voice_commands_enabled = commands;
    config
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

fn model_root(kind: &str) -> LocalModelsTestGuard {
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("verenu-local-{kind}-tests-{unique}"));
    std::fs::create_dir_all(root.join("models").join(kind)).expect("create local model root");
    let previous_override = std::env::var_os("VERENU_APP_DATA_DIR_OVERRIDE");
    unsafe {
        std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", &root);
    }
    LocalModelsTestGuard { root, previous_override }
}

fn install_local_models(downloaded_model_ids: &[&str]) -> LocalModelsTestGuard {
    let guard = model_root("stt");
    let models_root = crate::local_stt::LocalTranscriptionManager::models_root();
    for model_id in downloaded_model_ids {
        let manifest = crate::local_stt::model::manifest_by_id(model_id).unwrap();
        let final_path = manifest.final_path(&models_root);
        if manifest.is_directory {
            std::fs::create_dir_all(&final_path).unwrap();
        } else {
            std::fs::create_dir_all(final_path.parent().unwrap()).unwrap();
            std::fs::write(&final_path, b"fixture-model").unwrap();
        }
    }
    guard
}

fn install_local_cleanup_models(downloaded_model_ids: &[&str]) -> LocalModelsTestGuard {
    let guard = model_root("cleanup");

    #[cfg(not(target_os = "android"))]
    {
        let engine = crate::local_llm::binary::runtime_root();
        std::fs::create_dir_all(&engine).expect("create engine folder");
        std::fs::write(engine.join(crate::local_llm::binary::runtime_binary_name()), b"fixture-engine").expect("write engine");
    }

    let models_root = crate::local_llm::LocalLlmManager::models_root();
    for model_id in downloaded_model_ids {
        let manifest = crate::local_llm::model::manifest_by_id(model_id).unwrap();
        let final_path = manifest.final_path(&models_root);
        std::fs::create_dir_all(&final_path).unwrap();
        for artifact in manifest.artifacts {
            std::fs::write(final_path.join(artifact.filename), b"fixture-model").unwrap();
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

struct Harness {
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        reset();
    }
}

fn start() -> Harness {
    static LOCK: Mutex<()> = Mutex::new(());
    let harness = Harness { _lock: LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) };
    fresh();
    harness
}

fn fresh() {
    reset();
    set_enabled(true);
}

fn answer(task: &str, provider: &str, model: &str, response: &str) {
    fixture(task, provider, model, Some(response), None, None);
}

fn heard(text: &str) {
    answer("transcription", "groq", "whisper-large-v3-turbo", text);
}

fn cleaned(text: &str) {
    answer("cleanup", "groq", "llama-3.3-70b-versatile", text);
}

fn cleanup_calls() -> usize {
    fixture_hit_count("cleanup", "groq", "llama-3.3-70b-versatile")
}

fn inspect_catalog() -> Arc<crate::system::t3_skills::Catalog> {
    Arc::new(crate::system::t3_skills::Catalog {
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
    })
}

fn snippet(trigger: &str, expansion: &str) -> PipelineTestSnippet {
    PipelineTestSnippet { trigger: trigger.into(), expansion: expansion.into(), instructions: String::new() }
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_rejects_short_and_quiet_recordings_before_provider_calls() {
    let _harness = start();
    heard("should never be used");
    for (duration_ms, rms, message) in [(300, 0.2, "Recording too short"), (1200, 0.001, "Audio too quiet")] {
        let mut request = base_request(base_config());
        request.audio.duration_ms = duration_ms;
        request.rms = rms;
        assert!(run_pipeline_fixture(request).await.unwrap_err().to_string().contains(message));
    }
    assert_eq!(fixture_hit_count("transcription", "groq", "whisper-large-v3-turbo"), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_requires_transcription_key_before_provider_calls() {
    let _harness = start();
    let mut config = base_config();
    config.key_groq.clear();
    config.key_openai.clear();
    config.key_google.clear();
    let err = run_pipeline_fixture(base_request(config)).await.unwrap_err();
    assert!(err
        .to_string()
        .contains("No configured transcription backend is available"));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_resolves_keyless_custom_provider_and_skips_deleted_endpoint() {
    let _harness = start();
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
    answer("transcription", &id, "vendor/speech", "custom provider fixture");
    answer("cleanup", &id, "vendor/chat", "Custom provider fixture.");
    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.raw_text, "custom provider fixture");
    assert_eq!(result.api_used, format!("{id}/vendor/speech/transcription;cleanup={id}/vendor/chat"));
    assert_eq!(result.injected_text, "Custom provider fixture.");
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uses_transcription_fallback_for_retryable_and_final_errors() {
    let _harness = start();
    for error in ["timeout", "auth_invalid"] {
        fresh();
        let mut config = base_config();
        config.transcription_fallback_models = vec!["openai/gpt-4o-transcribe".into()];
        fixture("transcription", "groq", "whisper-large-v3-turbo", None, Some(error), None);
        answer("transcription", "openai", "gpt-4o-transcribe", "fallback transcript");
        cleaned("fallback transcript");
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        assert_eq!(result.raw_text, "fallback transcript", "{error}");
        assert_eq!(result.api_used, "openai/gpt-4o-transcribe/transcription;cleanup=groq/llama-3.3-70b-versatile");
        assert_eq!(fixture_hit_count("transcription", "groq", "whisper-large-v3-turbo"), 1, "{error}");
        assert_eq!(fixture_hit_count("transcription", "openai", "gpt-4o-transcribe"), 1, "{error}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uses_cleanup_fallback_and_persists_history() {
    let _harness = start();
    let mut config = base_config();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    heard("raw fallback cleanup test");
    fixture("cleanup", "groq", "llama-3.3-70b-versatile", None, Some("status_503"), None);
    answer("cleanup", "openai", "gpt-4o-mini", "clean fallback result");

    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "clean fallback result.");
    assert_eq!(result.history_entry.clean_text, "clean fallback result.");
    assert_eq!(result.stats.total_words, 4);
    assert_eq!(result.recent.len(), 1);
    assert_eq!(cleanup_calls(), 1);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 1);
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

async fn send_phrase_dictation(config: store::PipelineConfig, spoken: &str, answer: &str) -> anyhow::Result<super::PipelineTestResult> {
    fresh();
    heard(spoken);
    cleaned(answer);
    run_pipeline_fixture(base_request(config)).await
}

#[tokio::test(flavor = "current_thread")]
async fn send_phrase_leaves_history_and_asks_for_enter_with_cleanup_on_and_off() {
    let _harness = start();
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
}

#[tokio::test(flavor = "current_thread")]
async fn send_phrase_is_ordinary_text_when_off_or_not_at_the_end() {
    let _harness = start();
    for (enabled, spoken) in [(false, "The build is green now, okay, send it."), (true, "Okay, send it to Luke tomorrow.")] {
        let mut config = base_config();
        config.cleanup_enabled = false;
        config.send_phrase_enabled = enabled;
        let result = send_phrase_dictation(config, spoken, spoken).await.expect("dictation");
        assert_eq!(result.raw_text, spoken);
        assert!(!crate::testing::take_injections()[0].press_enter);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn only_the_send_phrase_pastes_nothing() {
    let _harness = start();
    let mut config = base_config();
    config.send_phrase_enabled = true;
    let error = send_phrase_dictation(config, "Okay, send it.", "").await.err().expect("nothing to send");
    assert_eq!(error.to_string(), super::NOTHING_TO_SEND);
    assert!(crate::testing::take_injections().is_empty());
    assert_eq!(cleanup_calls(), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_keeps_self_described_refusal_when_dictated_by_user() {
    let _harness = start();
    heard("I cannot believe it is already five o'clock");
    cleaned("I cannot believe it's already five o'clock.");

    let result = run_pipeline_fixture(base_request(base_config())).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "I cannot believe it's already five o'clock.");
    assert_eq!(cleanup_calls(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_retries_then_falls_back_on_model_refusal() {
    let _harness = start();
    heard("what time is it in tokyo right now");
    cleaned("I am an AI and I do not have access to real-time information.");

    let result = run_pipeline_fixture(base_request(base_config())).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "what time is it in tokyo right now");
    assert_eq!(cleanup_calls(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_skips_cleanup_for_pure_snippet_fast_path() {
    let _harness = start();
    heard("sig");
    cleaned("should not be called");

    let mut request = base_request(base_config());
    request.config.t3_skill_catalog = Some(inspect_catalog());
    request.snippets.push(snippet("sig", "Best regards, Sam"));

    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "Best regards, Sam");
    assert_eq!(cleanup_calls(), 0);
    assert_eq!(take_injections().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_runs_cleanup_for_pure_snippet_with_context_instructions() {
    let _harness = start();
    heard("sig");
    cleaned("Best regards, Sam.");

    let mut request = base_request(base_config());
    let db = db::open(":memory:").unwrap();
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
    request.snippets.push(snippet("sig", "Best regards, Sam"));

    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "Best regards, Sam.");
    assert_eq!(cleanup_calls(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_applies_instruction_snippets_and_dictionary_last() {
    let _harness = start();
    heard("say acme alert");
    cleaned("acme alert");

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

    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "ACME ALERT.");
    assert_eq!(result.injected_text, "Verenu ALERT.");
    assert_eq!(result.history_entry.clean_text, "Verenu ALERT.");
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uppercases_output_only_when_setting_and_caps_lock_both_on() {
    let _harness = start();
    heard("send the report now");
    cleaned("Send the report now.");

    let mut config = base_config();
    config.caps_lock_uppercase_enabled = true;
    let mut request = base_request(config.clone());
    request.caps_lock_on = true;
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "Send the report now.");
    assert_eq!(result.injected_text, "SEND THE REPORT NOW.");
    assert_eq!(result.history_entry.clean_text, "SEND THE REPORT NOW.");

    let mut request = base_request(config);
    request.caps_lock_on = false;
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.injected_text, "Send the report now.");
    assert_eq!(result.history_entry.clean_text, "Send the report now.");

    let mut request = base_request(base_config());
    request.caps_lock_on = true;
    let result = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(result.injected_text, "Send the report now.");
    assert_eq!(result.history_entry.clean_text, "Send the report now.");
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_preserves_style_edits_through_postprocessing() {
    let _harness = start();
    heard("um send the file");
    cleaned("um send — the file");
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
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_accepts_downloaded_local_model_without_api_keys() {
    let _harness = start();
    let _local_models = install_local_models(&["parakeet-v3"]);

    let config = local_speech_config();

    answer("transcription", "local", "parakeet-v3", "local transcript");

    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.raw_text, "local transcript");
    assert_eq!(result.final_text_before_dictionary, "local transcript");
    assert_eq!(result.api_used, "local/parakeet-v3/transcription");
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_reports_missing_selected_local_model() {
    let _harness = start();
    let _local_models = install_local_models(&[]);

    let config = local_speech_config();

    let problem = super::chains::validate_transcription_chain(&config, None).unwrap_err();
    assert_eq!(problem.category, crate::analytics::FailureCategory::ModelNotDownloaded);
    let mut keyless = config.clone();
    keyless.transcription_provider = "groq".into();
    keyless.transcription_default_model = "groq/whisper-large-v3".into();
    let problem = super::chains::validate_transcription_chain(&keyless, None).unwrap_err();
    assert_eq!(problem.category, crate::analytics::FailureCategory::NotConfigured);

    let err = run_pipeline_fixture(base_request(config)).await.unwrap_err();
    assert!(err
        .to_string()
        .contains("Download the selected local model."));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_falls_back_from_retryable_local_failure_to_cloud() {
    let _harness = start();
    let _local_models = install_local_models(&["parakeet-v3"]);

    let mut config = local_speech_config();
    config.transcription_fallback_models = vec!["openai/gpt-4o-transcribe".into()];
    config.key_openai = "fixture-openai-key".into();

    fixture("transcription", "local", "parakeet-v3", None, Some("timeout"), None);
    answer("transcription", "openai", "gpt-4o-transcribe", "cloud fallback transcript");

    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.raw_text, "cloud fallback transcript");
    assert_eq!(result.api_used, "openai/gpt-4o-transcribe/transcription");
    assert_eq!(fixture_hit_count("transcription", "local", "parakeet-v3"), 1);
    assert_eq!(fixture_hit_count("transcription", "openai", "gpt-4o-transcribe"), 1);
}

#[cfg(not(target_os = "android"))]
#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_runs_local_cleanup_without_cloud_credentials() {
    let _harness = start();
    let _local_models = install_local_cleanup_models(&["gemma-4-e2b"]);

    let mut config = base_config();
    config.cleanup_provider = store::LOCAL.into();
    config.cleanup_default_model = "local/gemma-4-e2b".into();
    config.key_openai.clear();
    config.key_google.clear();

    heard("send the report now");
    answer("cleanup", "local", "gemma-4-e2b", "Send the report now.");

    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.raw_text, "send the report now");
    assert_eq!(result.final_text_before_dictionary, "Send the report now.");
    assert_eq!(fixture_hit_count("cleanup", "local", "gemma-4-e2b"), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_falls_back_from_retryable_local_cleanup_failure_to_cloud() {
    let _harness = start();
    let _local_models = install_local_cleanup_models(&["gemma-4-e2b"]);

    let mut config = base_config();
    config.cleanup_provider = store::LOCAL.into();
    config.cleanup_default_model = "local/gemma-4-e2b".into();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];

    heard("please send that note to sam");
    fixture("cleanup", "local", "gemma-4-e2b", None, Some("timeout"), None);
    answer("cleanup", "openai", "gpt-4o-mini", "Please send that note to Sam.");

    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "Please send that note to Sam.");
    assert_eq!(fixture_hit_count("cleanup", "local", "gemma-4-e2b"), 1);
    assert_eq!(fixture_hit_count("cleanup", "openai", "gpt-4o-mini"), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_preserves_speech_when_every_cleanup_provider_fails() {
    let _harness = start();
    let _local_models = install_local_cleanup_models(&["qwen2.5-1.5b-instruct"]);
    let mut config = base_config();
    config.cleanup_default_model = "groq/qwen/qwen3.8-27b".into();
    config.cleanup_fallback_models = vec![
        "openai/gpt-4o-mini".into(),
        "local/qwen2.5-1.5b-instruct".into(),
    ];
    heard("please send the meeting notes tomorrow");
    for (provider, model) in [
        ("groq", "qwen/qwen3.8-27b"),
        ("openai", "gpt-4o-mini"),
        ("local", "qwen2.5-1.5b-instruct"),
    ] {
        fixture("cleanup", provider, model, None, Some("timeout"), None);
    }
    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    assert_eq!(result.final_text_before_dictionary, "please send the meeting notes tomorrow");
    assert_eq!(result.history_entry.clean_text, result.injected_text);
    assert_eq!(fixture_hit_count("cleanup", "local", "qwen2.5-1.5b-instruct"), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_uses_cleanup_cache_on_repeat_runs() {
    let _harness = start();
    heard("cache me please");
    cleaned("cache me please");

    let mut request = base_request(base_config());
    request.db = Some(db::open(":memory:").unwrap());
    let first = run_pipeline_fixture(request.clone()).await.unwrap();
    let second = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(!first.cleanup_cache_key.is_empty());
    assert_eq!(first.cleanup_cache_key, second.cleanup_cache_key);
    assert_eq!(cleanup_calls(), 1);
    request.config.cleanup_cache_enabled = false;
    for _ in 0..2 {
        let result = run_pipeline_fixture(request.clone()).await.unwrap();
        assert!(result.cleanup_cache_key.is_empty());
    }
    assert_eq!(cleanup_calls(), 3);
    assert_eq!(
        crate::data::db::cleanup_cache_count(request.db.as_ref().unwrap()).unwrap(),
        1
    );
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_fixture_t3_mentions_survive_punctuation_caps_and_cache() {
    let _harness = start();
    let raw = "please use my inspect skill to monitor this pull request";
    heard(raw);
    cleaned("Please use $inspect-pr to monitor this pull request");
    let mut config = base_config();
    config.t3_skill_catalog = Some(inspect_catalog());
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
    assert_eq!(cleanup_calls(), 1);
    Arc::make_mut(request.config.t3_skill_catalog.as_mut().unwrap()).revision = "2".into();
    let third = run_pipeline_fixture(request.clone()).await.unwrap();
    assert_ne!(first.cleanup_cache_key, third.cleanup_cache_key);
    assert_eq!(cleanup_calls(), 2);
    heard("use my inspect skill");
    cleaned("Use $inspect-pr");
    request.caps_lock_on = false;
    let short = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(short.injected_text.contains("$inspect-pr "));
    request.config.cleanup_cache_enabled = false;
    cleaned("Use $invented-skill");
    let unknown = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(!unknown.injected_text.contains("$invented-skill"));
    request.config.cleanup_intensity = "none".into();
    let off = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(!off.injected_text.contains('$'));

    request.config.cleanup_intensity = "medium".into();
    request.config.cleanup_cache_enabled = false;
    cleaned("Use $inspect-pr?");
    let punctuated = run_pipeline_fixture(request.clone()).await.unwrap();
    assert_eq!(punctuated.injected_text, "Use $inspect-pr ? ");
    assert_eq!(
        punctuated.history_entry.clean_text,
        punctuated.injected_text
    );

    request.profile = "very_casual".into();
    cleaned("$inspect-pr");
    let bare = run_pipeline_fixture(request).await.unwrap();
    assert_eq!(bare.injected_text, "$inspect-pr ");
    assert_eq!(bare.history_entry.clean_text, bare.injected_text);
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
    let first = cleanup_context_fingerprint(&base, "rules", Some("editor"));
    let changes: [(&str, fn(&mut store::PipelineConfig)); 5] = [
        ("provider", |cfg| cfg.cleanup_provider = "openai".into()),
        ("model", |cfg| cfg.cleanup_default_model = "google/gemini-2.5-flash".into()),
        ("fallbacks", |cfg| cfg.cleanup_fallback_models.push("openai/gpt-4o-mini".into())),
        ("prompt", |cfg| {
            cfg.cleanup_prompt_override = "Keep every word".into();
            cfg.advanced_model_ui = true;
        }),
        ("tone", |cfg| {
            cfg.style_prompt_instructions.insert("formal".into(), "Use legal wording.".into());
        }),
    ];
    for (name, change) in changes {
        let mut changed = base.clone();
        change(&mut changed);
        assert_ne!(first, cleanup_context_fingerprint(&changed, "rules", Some("editor")), "{name}");
    }
    assert_ne!(first, cleanup_context_fingerprint(&base, "new rules", Some("editor")));
    assert_ne!(first, cleanup_context_fingerprint(&base, "rules", Some("browser")));
}

#[tokio::test(flavor = "current_thread")]
async fn pipeline_evicts_a_poisoned_cleanup_cache_entry_instead_of_serving_it() {
    let _harness = start();
    heard("cache me please");
    cleaned("Cache me please.");

    let mut request = base_request(base_config());
    request.db = Some(db::open(":memory:").unwrap());
    let first = run_pipeline_fixture(request.clone()).await.unwrap();
    assert!(!first.cleanup_cache_key.is_empty());

    crate::data::db::cleanup_cache_insert_new(
        request.db.as_ref().expect("shared test db"),
        &first.cleanup_cache_key,
        "Thinking Process: 1. Analyze the request...",
        "2999-01-01 00:00:00",
        false,
    )
    .expect("poison cache entry");

    let second = run_pipeline_fixture(request).await.unwrap();

    assert!(!second.injected_text.contains("Thinking Process"));
    assert_eq!(second.injected_text, "Cache me please.");
    assert_eq!(cleanup_calls(), 2);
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
    let _harness = start();
    for enabled in [false, true] {
        fresh();
        heard("Public synthetic dictation for the terminal.");
        let mut config = base_config();
        config.cleanup_enabled = false;
        config.paste_in_chunks = enabled;
        let result = run_pipeline_fixture(base_request(config)).await.unwrap();
        let injections = take_injections();
        assert_eq!(injections.len(), 1);
        assert_eq!(injections[0].text, result.injected_text);
        assert_eq!(injections[0].paste_in_chunks, cfg!(desktop) && enabled);
    }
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
    let _harness = start();
    let _diagnostics = crate::system::diagnostics::TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _logs = crate::system::diagnostics::reset_for_test();
    crate::system::logger::register_for_test();
    let was_verbose = crate::system::logger::is_verbose();
    crate::system::logger::set_verbose(true);
    fresh();
    let mut config = base_config();
    config.cleanup_fallback_models = vec!["openai/gpt-4o-mini".into()];
    let provider_error = format!("provider rejected: {CANARY}");
    heard(CANARY);
    fixture("cleanup", "groq", "llama-3.3-70b-versatile", None, Some("timeout"), Some(&provider_error));
    answer("cleanup", "openai", "gpt-4o-mini", CANARY);
    let database = db::open(":memory:").unwrap();
    let mut request = base_request(config);
    request.db = Some(database.clone());
    let result = run_pipeline_fixture(request).await.unwrap();
    crate::system::logger::set_verbose(was_verbose);
    reset();
    assert!(result.raw_text.contains("otter"));
    let answer = every_answer(&database);
    assert!(answer.contains(&format!("\"history_id\":{}", result.history_entry.id)));
    assert_no_canary(&answer);
}

#[test]
fn a_late_site_counts_only_before_its_deadline() {
    use super::stages_style::LateSite;
    use crate::core::context::ResolvedContextIdentity;
    use std::time::Duration;
    let found = || Some(ResolvedContextIdentity::everywhere());
    assert!(LateSite::start(Duration::from_secs(20), found).answer().is_some());
    assert!(LateSite::start(Duration::from_secs(20), || None).answer().is_none(), "no site does not wait");
    let slow = move || { std::thread::sleep(Duration::from_millis(300)); found() };
    assert!(LateSite::start(Duration::from_millis(20), slow).answer().is_none());
    let collected_late = LateSite::start(Duration::from_millis(20), slow);
    std::thread::sleep(Duration::from_millis(600));
    assert!(collected_late.answer().is_none(), "an answer that came too late");
}
