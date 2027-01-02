use super::*;
use serde_json::json;

fn unique_tmp_path() -> PathBuf {
    std::env::temp_dir().join(format!("verenu_settings_test_{}.json", uuid::Uuid::new_v4()))
}

fn handle(path: &Path, values: &[(&str, Value)]) -> SettingsHandle {
    let handle = SettingsHandle::empty_for_test(path.to_path_buf());
    for (key, value) in values {
        handle.set(*key, value.clone()).unwrap();
    }
    handle
}

fn snapshot(values: &[(&str, Value)]) -> SettingsSnapshot {
    SettingsSnapshot::from_pairs(values.iter().map(|(key, value)| (key.to_string(), value.clone())))
}

#[test]
fn feature_breadth_counts_effective_flags_and_ignores_non_boolean_values() {
    let breadth = |value: Value, groups| {
        analytics_feature_breadth(&snapshot(&[(VOICE_COMMANDS_ENABLED, value)]), groups)
    };
    assert_eq!(breadth(json!(true), 0), 4);
    assert_eq!(breadth(json!(true), 1), 5);
    for value in [json!(false), Value::Null, json!("true"), json!(1)] {
        assert_eq!(breadth(value, -1), 3);
    }
    let all = [
        CLEANUP_ENABLED,
        VOICE_COMMANDS_ENABLED,
        DUAL_TRANSCRIPTION_ENABLED,
        NOISE_REDUCTION,
        AUTO_LEARN_ENABLED,
        CONTEXTUAL_FORMATTING,
        PAUSE_MEDIA_DURING_DICTATION,
        MIC_MUTE_BUTTON_DICTATION,
        SYNC_ENABLED,
    ]
    .map(|key| (key, json!(true)));
    assert_eq!(analytics_feature_breadth(&snapshot(&all), 0), 9);
    assert_eq!(analytics_feature_breadth(&snapshot(&all), 200), 10);
}

#[test]
fn guarded_snapshot_orders_policy_action_before_concurrent_save() {
    let path = unique_tmp_path();
    let settings = handle(&path, &[(HISTORY_RETENTION, json!("7 days"))]);
    let timeout = std::time::Duration::from_secs(5);
    let saved = Arc::new(AtomicBool::new(false));
    let thread_saved = saved.clone();
    let thread_settings = settings.clone();
    let (start_tx, start_rx) = std::sync::mpsc::channel();
    let (attempt_tx, attempt_rx) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        start_rx.recv_timeout(timeout).unwrap();
        attempt_tx.send(()).unwrap();
        thread_settings.save_value(HISTORY_RETENTION, json!("Forever")).unwrap();
        thread_saved.store(true, Ordering::SeqCst);
    });
    settings
        .with_snapshot(|current| {
            assert_eq!(current.get(HISTORY_RETENTION), Some(&json!("7 days")));
            start_tx.send(()).unwrap();
            attempt_rx.recv_timeout(timeout).unwrap();
            assert!(settings.values.try_write().is_err());
            assert!(!saved.load(Ordering::SeqCst));
            Ok(())
        })
        .unwrap();
    writer.join().unwrap();
    assert_eq!(settings.get(HISTORY_RETENTION), Some(json!("Forever")));
    std::fs::remove_file(path).unwrap();
}
#[test]
fn github_cache_persists_and_a_disconnect_rejects_late_refreshes() {
    let path = unique_tmp_path();
    let handle = handle(&path, &[]);
    let refresh = |cache: Value| {
        handle
            .save_value_if_owner_matches_when(GITHUB_USERNAME, &json!("octocat"), GITHUB_COMMIT_CACHE, cache, || true)
            .unwrap()
    };
    let saved_cache = || read_settings_file(&path).unwrap()[GITHUB_COMMIT_CACHE].clone();
    handle.save_value(GITHUB_USERNAME, json!("octocat")).unwrap();
    assert!(refresh(json!({"daily": []})));
    assert_eq!(saved_cache(), json!({"daily": []}));
    handle
        .save_values([(GITHUB_USERNAME, json!("")), (GITHUB_COMMIT_CACHE, Value::Null)])
        .unwrap();
    assert!(!refresh(json!({"daily": [1]})));
    assert_eq!(saved_cache(), Value::Null);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn concurrent_settings_writes_keep_the_document_valid() {
    let path = Arc::new(unique_tmp_path());
    let start = Arc::new(std::sync::Barrier::new(8));
    let mut workers = Vec::new();
    for worker in 0..8 {
        let path = Arc::clone(&path);
        let start = Arc::clone(&start);
        workers.push(std::thread::spawn(move || {
            start.wait();
            for round in 0..12 {
                let mut values = Map::new();
                values.insert("writer".to_string(), json!(worker));
                values.insert("round".to_string(), json!(round));
                write_settings_file(&path, &values).expect("concurrent save");
            }
        }));
    }
    for worker in workers {
        worker.join().expect("writer thread");
    }

    let values = read_settings_file(&path).expect("final settings remain valid JSON");
    assert!(values.get("writer").is_some());
    assert!(values.get("round").is_some());
    let _ = std::fs::remove_file(path.as_ref());
}

#[test]
fn failed_settings_save_does_not_publish_in_memory_values() {
    let blocker = unique_tmp_path();
    std::fs::write(&blocker, b"not a directory").expect("create blocker");
    let handle = handle(&blocker.join("settings.json"), &[(DEFAULT_TONE, json!("casual"))]);

    assert!(handle.save_values_if_changed([(DEFAULT_TONE, json!("formal"))]).is_err());
    assert_eq!(handle.get(DEFAULT_TONE), Some(json!("casual")));
    let _ = std::fs::remove_file(blocker);
}

#[test]
fn storage_full_errors_are_recognized() {
    assert!(is_storage_full_error(
        "STORAGE_FULL: simulated settings write failure"
    ));
    assert!(is_storage_full_error("os error 112"));
    assert!(is_storage_full_error("database or disk is full"));
    assert!(!is_storage_full_error("permission denied"));
}

#[test]
fn read_settings_file_recovers_from_corrupt_json() {
    let path = unique_tmp_path();
    std::fs::write(&path, b"{ not valid json").unwrap();

    let recovered = read_settings_file(&path).expect("corrupt file recovers to defaults");
    assert!(recovered.is_empty());

    let backup = path.with_extension("json.bak");
    assert!(backup.exists(), "corrupt file should be backed up");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&backup);
}

#[test]
fn a_backup_of_corrupt_settings_has_no_github_counts() {
    let path = unique_tmp_path();
    let mut settings = Map::new();
    settings.insert("a_first".into(), json!("kept"));
    settings.insert(GITHUB_COMMIT_CACHE.into(), json!({ "source": "signed_in", "daily": [{ "day": "2026-01-01", "commits": 79193 }] }));
    settings.insert("z_last".into(), json!({ "also": "kept" }));
    write_settings_file(&path, &settings).unwrap();
    let whole = std::fs::read_to_string(&path).unwrap();
    let backup = path.with_extension("json.bak");
    // As Verenu writes it, and as somebody else may have saved it.
    for text in [whole.clone(), whole.replace("  ", "    "), whole.replace(['\n', ' '], "")] {
        std::fs::write(&path, text.trim_end().strip_suffix('}').unwrap()).unwrap();
        assert!(read_settings_file(&path).unwrap().is_empty() && !path.exists());
        let kept = std::fs::read_to_string(&backup).unwrap();
        assert!(!kept.contains("79193") && !kept.contains("2026-01-01"), "{kept}");
        assert!(kept.contains("a_first") && kept.contains("z_last") && kept.contains("also"), "{kept}");
    }
    // It ends in the middle of the counts.
    assert_eq!(without_counts(&whole[..whole.find("79193").unwrap() + 2]).trim_end(), "{\n  \"a_first\": \"kept\",");
    assert_eq!(without_counts(r#"{"github_commit_cache":null,"b":1"#), r#"{,"b":1"#);
    let _ = std::fs::remove_file(&backup);
}

#[test]
fn settings_snapshots_share_unchanged_maps_and_skip_noop_writes() {
    let path = unique_tmp_path();
    let handle = handle(&path, &[("mic_gain", json!(1.0))]);

    let first = handle.snapshot().expect("first snapshot");
    let second = handle.snapshot().expect("second snapshot");
    assert!(Arc::ptr_eq(&first.values, &second.values));
    assert!(!handle
        .save_values_if_changed([("mic_gain", json!(1.0))])
        .expect("no-op save"));
    assert!(
        !path.exists(),
        "unchanged values should not rewrite the file"
    );

    assert!(handle
        .save_values_if_changed([("mic_gain", json!(0.75))])
        .expect("changed save"));
    assert_eq!(first.get_cloned("mic_gain"), Some(json!(1.0)));
    assert_eq!(handle.get("mic_gain"), Some(json!(0.75)));
    assert!(!handle
        .save_values_if_changed([("mic_gain", json!(0.75))])
        .expect("second no-op save"));

    let _ = std::fs::remove_file(path);
}

#[test]
fn sound_effects_volume_falls_back_to_the_older_on_off_setting() {
    let volume = |values: &[(&str, Value)]| load_audio_config(&snapshot(values)).sound_effects_volume;
    assert_eq!(volume(&[(PLAY_START_STOP_SOUNDS, json!(false))]), 0.0);
    assert_eq!(volume(&[(PLAY_START_STOP_SOUNDS, json!(false)), (SOUND_EFFECTS_VOLUME, json!(35))]), 0.35);
}

#[test]
fn audio_switches_default_off_and_follow_only_their_own_setting() {
    let keys = [PAUSE_MEDIA_DURING_DICTATION, NVIDIA_REUSE_ENABLED, NVIDIA_REUSE_REALTIME_ENABLED, ECHO_CANCELLATION, MUTE_AUDIO];
    let switches = |values: &[(&str, Value)]| {
        let audio = load_audio_config(&snapshot(values));
        [
            audio.pause_media_during_dictation,
            audio.nvidia_reuse_enabled,
            audio.nvidia_reuse_realtime_enabled,
            audio.echo_cancellation,
            audio.mute_audio,
        ]
    };
    assert_eq!(switches(&[]), [false; 5]);
    for key in keys {
        assert_eq!(switches(&[(key, json!(true))]), keys.map(|other| other == key), "{key}");
    }
}

#[test]
fn setting_audit_empty_store_resolves_to_documented_defaults() {
    let empty = SettingsSnapshot::from_pairs([]);
    let cfg = load_pipeline_config(&empty);
    let audio = load_audio_config(&empty);

    assert_eq!(cfg.transcription_provider, GROQ);
    assert_eq!(cfg.cleanup_provider, GROQ);
    assert_eq!(cfg.transcription_language, "en");
    assert_eq!(
        cfg.transcription_default_model,
        format!("{GROQ}/whisper-large-v3-turbo")
    );
    assert_eq!(
        cfg.cleanup_default_model,
        format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}")
    );
    assert!(cfg.transcription_fallback_models.is_empty());
    assert!(cfg.cleanup_fallback_models.is_empty());
    assert!(!cfg.dual_transcription_enabled);
    assert!(cfg.cleanup_enabled, "cleanup should default to on");
    assert_eq!(cfg.default_tone, "casual");
    assert_eq!(cfg.cleanup_intensity, "medium");
    assert!(!cfg.auto_learn_enabled);
    assert!(
        cfg.contextual_formatting_enabled,
        "contextual formatting default on"
    );
    assert!(!cfg.caps_lock_uppercase_enabled);
    assert!(!cfg.advanced_model_ui);
    assert_eq!(cfg.local_model_memory_policy, "unload_after_5m");

    assert!(audio.noise_reduction, "noise reduction default on");
    assert_eq!(audio.mic_gain, default_mic_gain());
    assert_eq!(audio.sound_effects_volume, 1.0);
    assert!(!audio.mute_audio);
    assert!(!audio.exclusive_mic);
    assert!(!audio.pause_media_during_dictation);
    assert!(audio.device.is_none());
}

#[test]
fn setting_audit_legacy_model_keys_migrate_to_default() {
    let cfg = load_pipeline_config(&snapshot(&[
        (TRANSCRIPTION_MODEL, json!("openai/gpt-4o-transcribe")),
        (CLEANUP_MODEL, json!("openai/gpt-4o-mini")),
    ]));
    assert_eq!(cfg.transcription_default_model, "openai/gpt-transcribe");
    assert_eq!(cfg.cleanup_default_model, "openai/gpt-6-luna");
}

#[test]
fn setting_audit_malformed_model_id_resolves_to_safe_default() {
    let cfg = load_pipeline_config(&snapshot(&[
        (TRANSCRIPTION_DEFAULT_MODEL, json!("not-a-model-id")),
        (CLEANUP_DEFAULT_MODEL, json!("")),
        (TRANSCRIPTION_PROVIDER, json!(OPENAI)),
    ]));
    assert_eq!(
        cfg.transcription_default_model,
        format!("{GROQ}/whisper-large-v3-turbo"),
        "malformed new key + absent legacy key must fall back to the legacy groq default"
    );
    assert_eq!(cfg.cleanup_default_model, format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}"));
}

#[test]
fn retired_cleanup_models_migrate_to_their_provider_replacement() {
    let qwen = format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}");
    for (retired, replacement) in [
        ("groq/llama-3.1-8b-instant", qwen.as_str()),
        ("groq/llama-3.3-70b-versatile", qwen.as_str()),
        ("groq/qwen/qwen3.6-27b", qwen.as_str()),
        ("google/gemini-3.7-flash", "google/gemini-3.5-flash-lite"),
        ("google/gemini-2.5-pro", "google/gemini-3.5-flash-lite"),
        ("google/gemini-2.5-flash", "google/gemini-3.5-flash-lite"),
    ] {
        let cfg = load_pipeline_config(&snapshot(&[
            (CLEANUP_DEFAULT_MODEL, json!(retired)),
            (CLEANUP_FALLBACK_MODELS, json!([retired, "openai/gpt-4o-mini"])),
        ]));
        assert_eq!(cfg.cleanup_default_model, replacement, "{retired}");
        assert_eq!(cfg.cleanup_fallback_models, [replacement, "openai/gpt-6-luna"], "{retired}");
    }
    assert_eq!(migrate_deprecated_model_id("google/gemini-3.5-flash"), "google/gemini-3.5-flash");
}

#[test]
fn cleanup_migration_updates_only_retired_direct_provider_ids() {
    let store = SettingsSnapshot::from_pairs([
        (CLEANUP_DEFAULT_MODEL.into(), json!("openai/gpt-4o-mini-2024-07-18")),
        (CLEANUP_FALLBACK_MODELS.into(), json!([
            "xai/grok-4-1-fast-non-reasoning",
            "google/gemini-3.5-flash",
            "openrouter/openai/gpt-4o-mini",
            "google/gemini-2.5-flash-lite"
        ])),
        (TRANSCRIPTION_DEFAULT_MODEL.into(), json!("openai/gpt-transcribe")),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(cfg.cleanup_default_model, "openai/gpt-6-luna");
    assert_eq!(cfg.cleanup_fallback_models, [
        "xai/grok-4.3", "google/gemini-helium", "openrouter/openai/gpt-4o-mini",
        "google/gemini-2.5-flash-lite",
    ]);
    assert_eq!(cfg.transcription_default_model, "openai/gpt-transcribe");
}

#[test]
fn retired_openai_transcription_models_migrate_to_gpt_transcribe() {
    for model in [
        "gpt-4o-transcribe", "gpt-4o-mini-transcribe", "whisper-1",
        "gpt-4o-mini-transcribe-2025-03-20", "gpt-4o-mini-transcribe-2025-12-15",
    ] {
        assert_eq!(
            migrate_deprecated_transcription_model_id(&format!(" OpenAI/{model} ")),
            "openai/gpt-transcribe"
        );
    }
    let custom = format!("{}/whisper-1", crate::api::custom::new_custom_id());
    for kept in [
        custom.as_str(), "groq/whisper-large-v3", "openrouter/openai/whisper-1",
        "openai/gpt-transcribe", "openai/gpt-4o-transcribe-diarize",
    ] {
        assert_eq!(migrate_deprecated_transcription_model_id(kept), kept);
    }
}

#[test]
fn deprecated_assemblyai_models_migrate_without_touching_other_picks() {
    let new = "assemblyai/assemblyai-stt-3-7";
    for model in ["universal-3-5-pro", "universal-3-pro"] {
        assert_eq!(migrate_deprecated_transcription_model_id(&format!(" AssemblyAI/{model} ")), new);
    }
    for kept in [new, "assemblyai/universal-2", "openrouter/assemblyai/universal-3-5-pro"] {
        assert_eq!(migrate_deprecated_transcription_model_id(kept), kept);
    }
    let load = |values: &[(&str, Value)]| load_pipeline_config(&snapshot(values));
    let cfg = load(&[
        (TRANSCRIPTION_DEFAULT_MODEL, json!("assemblyai/universal-3-5-pro")),
        (TRANSCRIPTION_FALLBACK_MODELS, json!(["groq/whisper-large-v3", "assemblyai/universal-2"])),
        (DUAL_TRANSCRIPTION_ENABLED, json!(true)),
        (TRANSCRIPTION_LANGUAGE, json!("pl")),
        (CLEANUP_DEFAULT_MODEL, json!("google/gemini-helium")),
    ]);
    assert_eq!(cfg.transcription_default_model, new);
    assert_eq!(cfg.transcription_fallback_models, ["groq/whisper-large-v3", "assemblyai/universal-2"]);
    assert!(cfg.dual_transcription_enabled);
    assert_eq!(cfg.transcription_language, "pl");
    assert_eq!(cfg.cleanup_default_model, "google/gemini-helium");
    assert_eq!(load(&[(TRANSCRIPTION_MODEL, json!("assemblyai/universal-3-5-pro"))]).transcription_default_model, new);
    assert_eq!(load(&[(TRANSCRIPTION_PROVIDER, json!(ASSEMBLYAI)), (TRANSCRIPTION_MODEL, json!("assemblyai/"))]).transcription_default_model, new);
    let cfg = load(&[
        (TRANSCRIPTION_DEFAULT_MODEL, json!("groq/whisper-large-v3")),
        (TRANSCRIPTION_FALLBACK_MODELS, json!(["assemblyai/universal-3-5-pro", new])),
    ]);
    assert_eq!(cfg.transcription_fallback_models, [new]);
}

#[test]
fn comparison_needs_two_models_after_the_openai_migration() {
    let load = |main: &str, fallbacks: serde_json::Value| {
        let cfg = load_pipeline_config(&SettingsSnapshot::from_pairs([
            (TRANSCRIPTION_DEFAULT_MODEL.into(), json!(main)),
            (TRANSCRIPTION_FALLBACK_MODELS.into(), fallbacks),
            (DUAL_TRANSCRIPTION_ENABLED.into(), json!(true)),
        ]));
        (cfg.transcription_default_model, cfg.transcription_fallback_models, cfg.dual_transcription_enabled)
    };
    let new = "openai/gpt-transcribe".to_string();
    assert_eq!(
        load("openai/gpt-4o-transcribe", json!(["openai/gpt-4o-mini-transcribe", "openai/whisper-1"])),
        (new.clone(), vec![], false)
    );
    assert_eq!(
        load("openai/gpt-4o-transcribe", json!(["openai/whisper-1", "groq/whisper-large-v3"])),
        (new.clone(), vec!["groq/whisper-large-v3".to_string()], true)
    );
    assert_eq!(
        load("groq/whisper-large-v3", json!(["openai/whisper-1", "openai/gpt-4o-transcribe"])),
        ("groq/whisper-large-v3".to_string(), vec![new], true)
    );
}

#[test]
fn setting_audit_unknown_enum_values_fall_back_to_default() {
    let cfg = load_pipeline_config(&snapshot(&[
        (DEFAULT_TONE, json!("business")),
        (CLEANUP_INTENSITY, json!("extreme")),
        (LOCAL_MODEL_MEMORY_POLICY, json!("always_loaded")),
        (TRANSCRIPTION_LANGUAGE, json!("xx")),
    ]));
    assert_eq!(cfg.default_tone, "casual");
    assert_eq!(cfg.cleanup_intensity, "medium");
    assert_eq!(cfg.local_model_memory_policy, "unload_after_5m");
    assert_eq!(cfg.transcription_language, "en");
}

#[test]
fn setting_audit_mic_gain_clamped_at_load() {
    for (saved, loaded) in [
        (json!(0.2), MIN_MIC_GAIN),
        (json!(99.0), MAX_MIC_GAIN),
        (json!(4.5), 4.5),
        (json!("loud"), default_mic_gain()),
    ] {
        assert_eq!(load_audio_config(&snapshot(&[(MIC_GAIN, saved.clone())])).mic_gain, loaded, "{saved}");
    }
}

#[test]
fn setting_audit_history_retention_days_mapping() {
    for (saved, days) in [
        ("7 days", Some(7)),
        ("30 days", Some(30)),
        ("90 days", Some(90)),
        ("Forever", None),
        ("365 days", None),
        ("", None),
    ] {
        assert_eq!(history_retention_days(saved), days, "{saved}");
    }
}

#[test]
fn setting_audit_cleanup_override_gated_by_advanced_ui() {
    for (advanced_model_ui, text, expected) in
        [(true, "Custom", Some("Custom")), (false, "Custom", None), (true, "   ", None)]
    {
        let config = PipelineConfig {
            advanced_model_ui,
            cleanup_prompt_override: text.to_string(),
            ..Default::default()
        };
        assert_eq!(config.cleanup_override("casual").as_deref(), expected, "{advanced_model_ui} {text:?}");
    }
}

#[test]
fn style_prompt_override_follows_effective_intensity_without_advanced_ui() {
    let store = SettingsSnapshot::from_pairs([(
        STYLE_PROMPT_INSTRUCTIONS.to_string(),
        serde_json::json!({"light": "Light custom", "high": "Strong custom"}),
    )]);
    let mut cfg = load_pipeline_config(&store);
    cfg.advanced_model_ui = false;
    cfg.cleanup_intensity = "light".into();
    let composed = cfg.cleanup_override("formal").unwrap();
    assert!(composed.contains("Light custom"));
    assert!(composed.contains("You clean dictated speech"));
    cfg.cleanup_intensity = "high".into();
    assert!(cfg
        .cleanup_override("formal")
        .unwrap()
        .contains("Strong custom"));
    cfg.cleanup_intensity = "medium".into();
    assert_eq!(cfg.cleanup_override("casual"), None);
    cfg.cleanup_intensity = "none".into();
    assert_eq!(cfg.cleanup_override("casual"), None);
    cfg.advanced_model_ui = true;
    cfg.cleanup_prompt_override = "Shared custom".into();
    cfg.cleanup_intensity = "medium".into();
    assert_eq!(
        cfg.cleanup_override("casual").as_deref(),
        Some("Shared custom")
    );
    cfg.style_prompt_instructions
        .insert("medium".into(), String::new());
    assert_eq!(
        cfg.cleanup_override("casual").as_deref(),
        Some("Shared custom")
    );
    cfg.style_prompt_instructions
        .insert("formal".into(), "Use legal terminology.".into());
    assert!(!cfg
        .cleanup_override("casual")
        .unwrap()
        .contains("legal terminology"));
    assert!(cfg
        .cleanup_override("formal")
        .unwrap()
        .contains("legal terminology"));
}

#[test]
fn legacy_per_model_cleanup_override_migrates() {
    let store = SettingsSnapshot::from_pairs([(
        CLEANUP_PROMPT_OVERRIDES.to_string(),
        serde_json::json!({
            "groq/openai/gpt-oss-20b": "  ",
            "google/gemini-3.7-flash": "Custom",
        }),
    )]);
    assert_eq!(
        load_pipeline_config(&store).cleanup_prompt_override,
        "Custom"
    );
}

#[test]
fn an_existing_muting_choice_stands_for_both_directions_once() {
    for (old, both) in [(Some(true), true), (Some(false), false), (None, false)] {
        let path = unique_tmp_path();
        let settings = SettingsHandle::empty_for_test(path.clone());
        if let Some(old) = old { settings.set(SYNC_MUTING_ENABLED, json!(old)).unwrap(); }
        split_sync_muting(&settings).unwrap();
        assert_eq!(settings.get(SYNC_MUTE_ALLOWED), Some(json!(both)));
        assert_eq!(settings.get(SYNC_MUTING_ENABLED), old.map(|old| json!(old)), "the first setting stays as it was");

        settings.save_value(SYNC_MUTING_ENABLED, json!(!both)).unwrap();
        split_sync_muting(&settings).unwrap();
        assert_eq!(settings.get(SYNC_MUTE_ALLOWED), Some(json!(both)));
        std::fs::remove_file(path).unwrap();
    }
}
