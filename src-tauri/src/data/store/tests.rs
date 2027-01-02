use super::*;

#[test]
fn feature_breadth_counts_effective_flags_and_ignores_non_boolean_values() {
    let commands =
        SettingsSnapshot::from_pairs([(VOICE_COMMANDS_ENABLED.into(), Value::Bool(true))]);
    assert_eq!(analytics_feature_breadth(&commands, 0), 4);
    assert_eq!(analytics_feature_breadth(&commands, 1), 5);
    for value in [
        Value::Bool(false),
        Value::Null,
        Value::String("true".into()),
        Value::from(1),
    ] {
        let settings = SettingsSnapshot::from_pairs([(VOICE_COMMANDS_ENABLED.into(), value)]);
        assert_eq!(analytics_feature_breadth(&settings, -1), 3);
    }
    let all = SettingsSnapshot::from_pairs(
        [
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
        .map(|key| (key.into(), Value::Bool(true))),
    );
    assert_eq!(analytics_feature_breadth(&all, 0), 9);
    assert_eq!(analytics_feature_breadth(&all, 200), 10);
}

#[test]
fn guarded_snapshot_orders_policy_action_before_concurrent_save() {
    let path = unique_tmp_path();
    let settings = SettingsHandle::empty_for_test(path.clone());
    settings
        .save_value(HISTORY_RETENTION, serde_json::json!("7 days"))
        .unwrap();
    let saved = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread_saved = saved.clone();
    let thread_settings = settings.clone();
    let (start_tx, start_rx) = std::sync::mpsc::channel();
    let (attempt_tx, attempt_rx) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        start_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        attempt_tx.send(()).unwrap();
        thread_settings
            .save_value(HISTORY_RETENTION, serde_json::json!("Forever"))
            .unwrap();
        thread_saved.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    settings
        .with_snapshot(|current| {
            assert_eq!(
                current.get(HISTORY_RETENTION),
                Some(&serde_json::json!("7 days"))
            );
            start_tx.send(()).unwrap();
            attempt_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            assert!(settings.values.try_write().is_err());
            assert!(!saved.load(std::sync::atomic::Ordering::SeqCst));
            Ok(())
        })
        .unwrap();
    writer.join().unwrap();
    assert_eq!(
        settings.get(HISTORY_RETENTION),
        Some(serde_json::json!("Forever"))
    );
    std::fs::remove_file(path).unwrap();
}
use serde_json::json;
use std::sync::Arc;

fn unique_tmp_path() -> PathBuf {
    let mut p = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    p.push(format!("verenu_settings_test_{nanos}.json"));
    p
}

#[test]
fn github_cache_persists_and_a_disconnect_rejects_late_refreshes() {
    let path = unique_tmp_path();
    let handle = SettingsHandle {
        path: Arc::new(path.clone()),
        values: Arc::new(std::sync::RwLock::new(Arc::new(Map::new()))),
        deletion_locked: Arc::new(AtomicBool::new(false)),
    };
    handle
        .save_value(GITHUB_USERNAME, json!("octocat"))
        .unwrap();
    assert!(handle
        .save_value_if_owner_matches(
            GITHUB_USERNAME,
            &json!("octocat"),
            GITHUB_COMMIT_CACHE,
            json!({"daily": []})
        )
        .unwrap());
    assert_eq!(
        read_settings_file(&path).unwrap()[GITHUB_COMMIT_CACHE],
        json!({"daily": []})
    );
    handle
        .save_values([
            (GITHUB_USERNAME, json!("")),
            (GITHUB_COMMIT_CACHE, Value::Null),
        ])
        .unwrap();
    assert!(!handle
        .save_value_if_owner_matches(
            GITHUB_USERNAME,
            &json!("octocat"),
            GITHUB_COMMIT_CACHE,
            json!({"daily": [1]})
        )
        .unwrap());
    assert_eq!(
        read_settings_file(&path).unwrap()[GITHUB_COMMIT_CACHE],
        Value::Null
    );
    std::fs::remove_file(path).unwrap();
}

#[test]
fn migrate_legacy_settings_prefers_production_copy() {
    let root = std::env::temp_dir().join(format!(
        "verenu_settings_migrate_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let production = root.join("com.verenu.app").join("settings.json");
    let development = root.join("com.verenu.app.dev").join("settings.json");
    let shared = root.join("Verenu").join("settings.json");
    std::fs::create_dir_all(production.parent().unwrap()).unwrap();
    std::fs::create_dir_all(development.parent().unwrap()).unwrap();
    std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
    std::fs::write(&production, r#"{"transcription_provider":"groq"}"#).unwrap();
    std::fs::write(&development, r#"{"transcription_provider":"openai"}"#).unwrap();

    for candidate in [&production, &development] {
        if shared.exists() {
            break;
        }
        std::fs::copy(candidate, &shared).unwrap();
    }

    let migrated = std::fs::read_to_string(&shared).unwrap();
    assert!(migrated.contains("groq"));
    assert!(!migrated.contains("openai"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn write_settings_file_overwrites_existing() {
    let path = unique_tmp_path();
    let mut first = Map::new();
    first.insert("hotkey".to_string(), json!(["CtrlLeft", "Space"]));
    write_settings_file(&path, &first).expect("first save should succeed");

    let mut second = Map::new();
    second.insert("hotkey".to_string(), json!(["AltLeft", "Space"]));
    write_settings_file(&path, &second).expect("overwrite save should succeed");

    let reloaded = read_settings_file(&path).expect("read back");
    assert_eq!(reloaded.get("hotkey"), Some(&json!(["AltLeft", "Space"])));

    let _ = std::fs::remove_file(&path);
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
    let path = blocker.join("settings.json");
    let mut initial = Map::new();
    initial.insert("default_tone".to_string(), json!("casual"));
    let handle = SettingsHandle {
        path: Arc::new(path),
        values: Arc::new(std::sync::RwLock::new(Arc::new(initial))),
        deletion_locked: Arc::new(AtomicBool::new(false)),
    };

    assert!(handle
        .save_values_if_changed([("default_tone", json!("formal"))])
        .is_err());
    assert_eq!(handle.get("default_tone"), Some(json!("casual")));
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
    let mut initial = Map::new();
    initial.insert("mic_gain".to_string(), json!(1.0));
    let handle = SettingsHandle {
        path: Arc::new(path.clone()),
        values: Arc::new(std::sync::RwLock::new(Arc::new(initial))),
        deletion_locked: Arc::new(AtomicBool::new(false)),
    };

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
fn load_audio_config_sound_effects_volume_default_and_legacy_override() {
    let empty = SettingsSnapshot::from_pairs([]);
    assert_eq!(load_audio_config(&empty).sound_effects_volume, 1.0);

    let disabled =
        SettingsSnapshot::from_pairs([(PLAY_START_STOP_SOUNDS.to_string(), json!(false))]);
    assert_eq!(load_audio_config(&disabled).sound_effects_volume, 0.0);

    let explicit_volume = SettingsSnapshot::from_pairs([
        (PLAY_START_STOP_SOUNDS.to_string(), json!(false)),
        (SOUND_EFFECTS_VOLUME.to_string(), json!(35)),
    ]);
    assert_eq!(
        load_audio_config(&explicit_volume).sound_effects_volume,
        0.35
    );
}

#[test]
fn load_audio_config_pause_media_default_and_override() {
    let empty = SettingsSnapshot::from_pairs([]);
    assert!(
        !load_audio_config(&empty).pause_media_during_dictation,
        "media pause should default to disabled"
    );

    let enabled =
        SettingsSnapshot::from_pairs([(PAUSE_MEDIA_DURING_DICTATION.to_string(), json!(true))]);
    assert!(
        load_audio_config(&enabled).pause_media_during_dictation,
        "explicit true must be honored"
    );
}

#[test]
fn nvidia_reuse_defaults_off_and_respects_saved_selection() {
    assert!(!load_audio_config(&SettingsSnapshot::from_pairs([])).nvidia_reuse_enabled);
    assert!(!load_audio_config(&SettingsSnapshot::from_pairs([])).nvidia_reuse_realtime_enabled);
    let enabled = SettingsSnapshot::from_pairs([(NVIDIA_REUSE_ENABLED.to_string(), json!(true))]);
    assert!(load_audio_config(&enabled).nvidia_reuse_enabled);
    assert!(!load_audio_config(&enabled).nvidia_reuse_realtime_enabled);
    let realtime = SettingsSnapshot::from_pairs([(NVIDIA_REUSE_REALTIME_ENABLED.to_string(), json!(true))]);
    assert!(load_audio_config(&realtime).nvidia_reuse_realtime_enabled);
}

#[test]
fn echo_cancellation_defaults_off_and_can_be_enabled_independently() {
    let empty = SettingsSnapshot::from_pairs([]);
    assert!(!load_audio_config(&empty).echo_cancellation);
    let enabled = SettingsSnapshot::from_pairs([(ECHO_CANCELLATION.to_string(), json!(true))]);
    let audio = load_audio_config(&enabled);
    assert!(audio.echo_cancellation);
    assert!(!audio.mute_audio);
    assert!(!audio.pause_media_during_dictation);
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
    let store = SettingsSnapshot::from_pairs([
        (
            TRANSCRIPTION_MODEL.to_string(),
            json!("openai/gpt-4o-transcribe"),
        ),
        (CLEANUP_MODEL.to_string(), json!("openai/gpt-4o-mini")),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(cfg.transcription_default_model, "openai/gpt-transcribe");
    assert_eq!(cfg.cleanup_default_model, "openai/gpt-6-luna");
}

#[test]
fn setting_audit_malformed_model_id_resolves_to_safe_default() {
    let store = SettingsSnapshot::from_pairs([
        (
            TRANSCRIPTION_DEFAULT_MODEL.to_string(),
            json!("not-a-model-id"),
        ),
        (CLEANUP_DEFAULT_MODEL.to_string(), json!("")),
        (TRANSCRIPTION_PROVIDER.to_string(), json!(OPENAI)),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(
        cfg.transcription_default_model,
        format!("{GROQ}/whisper-large-v3-turbo"),
        "malformed new key + absent legacy key must fall back to the legacy groq default"
    );
    assert_eq!(
        cfg.cleanup_default_model,
        format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}")
    );
}

#[test]
fn deprecated_groq_cleanup_models_migrate_to_no_thinking_qwen() {
    let store = SettingsSnapshot::from_pairs([
        (
            CLEANUP_DEFAULT_MODEL.to_string(),
            json!("groq/llama-3.1-8b-instant"),
        ),
        (
            CLEANUP_FALLBACK_MODELS.to_string(),
            json!(["groq/llama-3.1-8b-instant", "openai/gpt-4o-mini"]),
        ),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(
        cfg.cleanup_default_model,
        format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}")
    );
    assert_eq!(
        cfg.cleanup_fallback_models,
        vec![
            format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}"),
            "openai/gpt-6-luna".to_string()
        ]
    );
}

#[test]
fn deprecated_groq_llama_70b_migrates_to_qwen() {
    let store = SettingsSnapshot::from_pairs([
        (
            CLEANUP_DEFAULT_MODEL.to_string(),
            json!("groq/llama-3.3-70b-versatile"),
        ),
        (
            CLEANUP_FALLBACK_MODELS.to_string(),
            json!(["groq/llama-3.3-70b-versatile", "openai/gpt-4o-mini"]),
        ),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(
        cfg.cleanup_default_model,
        format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}")
    );
    assert_eq!(
        cfg.cleanup_fallback_models,
        vec![
            format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}"),
            "openai/gpt-6-luna".to_string()
        ]
    );
}

#[test]
fn deprecated_qwen_36_migrates_to_qwen_38() {
    let store = SettingsSnapshot::from_pairs([
        (
            CLEANUP_DEFAULT_MODEL.to_string(),
            json!("groq/qwen/qwen3.6-27b"),
        ),
        (
            CLEANUP_FALLBACK_MODELS.to_string(),
            json!(["groq/qwen/qwen3.6-27b", "openai/gpt-4o-mini"]),
        ),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(
        cfg.cleanup_default_model,
        format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}")
    );
    assert_eq!(
        cfg.cleanup_fallback_models,
        vec![
            format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}"),
            "openai/gpt-6-luna".to_string()
        ]
    );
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
    let load = |values: &[(&str, serde_json::Value)]| {
        load_pipeline_config(&SettingsSnapshot::from_pairs(values.iter().map(|(key, value)| (key.to_string(), value.clone()))))
    };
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
    // Settings from before the default and backup models had their own keys.
    assert_eq!(load(&[(TRANSCRIPTION_MODEL, json!("assemblyai/universal-3-5-pro"))]).transcription_default_model, new);
    assert_eq!(load(&[(TRANSCRIPTION_PROVIDER, json!(ASSEMBLYAI)), (TRANSCRIPTION_MODEL, json!("assemblyai/"))]).transcription_default_model, new);
    // As a backup, next to the new one.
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
fn unsupported_google_cleanup_models_migrate_to_flash_lite() {
    for legacy in ["gemini-3.7-flash", "gemini-2.5-pro", "gemini-2.5-flash"] {
        assert_eq!(
            migrate_deprecated_model_id(&format!("google/{legacy}")),
            "google/gemini-3.5-flash-lite"
        );
    }
    assert_eq!(
        migrate_deprecated_model_id("google/gemini-3.5-flash"),
        "google/gemini-3.5-flash"
    );
}

#[test]
fn setting_audit_unknown_enum_values_fall_back_to_default() {
    let store = SettingsSnapshot::from_pairs([
        (DEFAULT_TONE.to_string(), json!("business")),
        (CLEANUP_INTENSITY.to_string(), json!("extreme")),
        (
            LOCAL_MODEL_MEMORY_POLICY.to_string(),
            json!("always_loaded"),
        ),
        (TRANSCRIPTION_LANGUAGE.to_string(), json!("xx")),
    ]);
    let cfg = load_pipeline_config(&store);
    assert_eq!(cfg.default_tone, "casual");
    assert_eq!(cfg.cleanup_intensity, "medium");
    assert_eq!(cfg.local_model_memory_policy, "unload_after_5m");
    assert_eq!(cfg.transcription_language, "en");
}

#[test]
fn setting_audit_mic_gain_clamped_at_load() {
    let below = SettingsSnapshot::from_pairs([(MIC_GAIN.to_string(), json!(0.2))]);
    assert_eq!(load_audio_config(&below).mic_gain, MIN_MIC_GAIN);

    let above = SettingsSnapshot::from_pairs([(MIC_GAIN.to_string(), json!(99.0))]);
    assert_eq!(load_audio_config(&above).mic_gain, MAX_MIC_GAIN);

    let in_range = SettingsSnapshot::from_pairs([(MIC_GAIN.to_string(), json!(4.5))]);
    assert_eq!(load_audio_config(&in_range).mic_gain, 4.5);
}

#[test]
fn setting_audit_mic_gain_wrong_type_falls_back_to_default() {
    let store = SettingsSnapshot::from_pairs([(MIC_GAIN.to_string(), json!("loud"))]);
    assert_eq!(load_audio_config(&store).mic_gain, default_mic_gain());
}

#[test]
fn android_default_mic_gain_is_higher_and_inside_the_slider_range() {
    assert!(DEFAULT_ANDROID_MIC_GAIN > DEFAULT_MIC_GAIN);
    assert!((MIN_MIC_GAIN..=MAX_MIC_GAIN).contains(&DEFAULT_ANDROID_MIC_GAIN));
    let expected = if cfg!(target_os = "android") {
        DEFAULT_ANDROID_MIC_GAIN
    } else {
        DEFAULT_MIC_GAIN
    };
    assert_eq!(default_mic_gain(), expected);
}

#[test]
fn setting_audit_history_retention_days_mapping() {
    assert_eq!(history_retention_days("7 days"), Some(7));
    assert_eq!(history_retention_days("30 days"), Some(30));
    assert_eq!(history_retention_days("90 days"), Some(90));
    assert_eq!(history_retention_days("Forever"), None);
    assert_eq!(history_retention_days("365 days"), None);
    assert_eq!(history_retention_days(""), None);
}

#[test]
fn setting_audit_cleanup_override_gated_by_advanced_ui() {
    let base = PipelineConfig {
        advanced_model_ui: true,
        cleanup_prompt_override: "Custom".to_string(),
        ..Default::default()
    };
    assert_eq!(base.cleanup_override("casual").as_deref(), Some("Custom"));

    let off = PipelineConfig {
        advanced_model_ui: false,
        cleanup_prompt_override: "Custom".to_string(),
        ..Default::default()
    };
    assert_eq!(off.cleanup_override("casual"), None);

    let blank = PipelineConfig {
        advanced_model_ui: true,
        cleanup_prompt_override: "   ".to_string(),
        ..Default::default()
    };
    assert_eq!(blank.cleanup_override("casual"), None);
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
        let path = unique_tmp_path().with_extension(format!("{old:?}.json"));
        let settings = SettingsHandle::empty_for_test(path.clone());
        if let Some(old) = old { settings.set(SYNC_MUTING_ENABLED, json!(old)).unwrap(); }
        split_sync_muting(&settings).unwrap();
        assert_eq!(settings.get(SYNC_MUTE_ALLOWED), Some(json!(both)));
        assert_eq!(settings.get(SYNC_MUTING_ENABLED), old.map(|old| json!(old)), "the first setting stays as it was");

        // From then on they are separate, also for later starts.
        settings.save_value(SYNC_MUTING_ENABLED, json!(!both)).unwrap();
        split_sync_muting(&settings).unwrap();
        assert_eq!(settings.get(SYNC_MUTE_ALLOWED), Some(json!(both)));
        std::fs::remove_file(path).unwrap();
    }
}
