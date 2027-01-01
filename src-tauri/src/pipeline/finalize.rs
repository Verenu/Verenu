use super::*;
use crate::core::context::ResolvedContextIdentity;

pub(super) struct PipelineCompletionContext<'a> {
    pub(super) telemetry: Option<&'a PipelineTelemetry>,
    pub(super) raw: &'a str,
    pub(super) final_text_before_dict: &'a str,
    pub(super) clipboard_plan: Option<&'a super::clipboard_phrase::ClipboardPhrasePlan>,
    pub(super) clipboard_warning: Option<&'static str>,
    pub(super) dict_entries: &'a [db::DictionaryEntry],
    pub(super) snippet_expansions: i64,
    pub(super) duration_ms: u64,
    pub(super) api_used: &'a str,
    pub(super) target_hwnd: usize,
    pub(super) target: crate::core::window_geometry::WindowTarget,
    pub(super) cfg: &'a store::PipelineConfig,
    /// The dictation ended with the send phrase.
    pub(super) press_enter: bool,
    pub(super) profile: &'a str,
    pub(super) process_name: String,
    pub(super) cleanup_cache_key: String,
    pub(super) cleanup_cache_result_hash: String,
    pub(super) captured_at: std::time::Instant,
    pub(super) event_only: bool,
    pub(super) caps_lock_on: bool,
    pub(super) context: ResolvedContextIdentity,
    /// What this recording is called on disk, for a dictation that has one.
    pub(super) recovery_id: Option<&'a str>,
}

/// Where the finished text goes.
#[derive(Debug, PartialEq)]
enum Delivery {
    App,
    Events,
    Clipboard,
    Insert,
}

fn delivery(for_app: bool, event_only: bool, self_inject: bool) -> Delivery {
    match (for_app, event_only, self_inject) {
        (true, _, _) => Delivery::App,
        (_, true, _) => Delivery::Events,
        (_, _, true) => Delivery::Clipboard,
        _ => Delivery::Insert,
    }
}

fn dictionary_protects_initial_case(text: &str, entries: &[db::DictionaryEntry]) -> bool {
    let Some(start) = text
        .char_indices()
        .find_map(|(idx, ch)| ch.is_alphanumeric().then_some(idx))
    else {
        return false;
    };
    let leading = text.trim_start();
    let alphanumeric_leading = &text[start..];
    entries.iter().any(|entry| {
        !entry.term.is_empty()
            && entry.term.chars().any(char::is_uppercase)
            && [leading, alphanumeric_leading]
                .into_iter()
                .any(|candidate| {
                    candidate.strip_prefix(&entry.term).is_some_and(|rest| {
                        // "Verenu's" is still the term, "O'Neil" is not "O".
                        let rest = rest.strip_prefix(['\'', '’']).map_or(rest, |after| after.strip_prefix('s').unwrap_or(rest));
                        rest.chars()
                            .next()
                            .is_none_or(|ch| !ch.is_alphanumeric() && !matches!(ch, '\'' | '’'))
                    })
                })
    })
}

/// Usage counts for one saved dictation. They are best effort, and each one is its own
/// disk commit, so they are written after delivery instead of holding up the paste.
struct UsageCounts {
    vocabulary_used: Vec<i64>,
    applied_term_ids: Vec<i64>,
    dictionary_fixes: i64,
}

impl UsageCounts {
    /// Takes the delivery outcome so the counts cannot be written before delivery ends.
    /// Every outcome counts, including a failed paste. All writes share one database
    /// lock, so this must not start early in the background either.
    async fn record_after_delivery(self, db: &DbHandle, _delivered: &injection::InjectionOutcome) {
        let db = db.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || self.record(&db)).await {
            log::warn!("pipeline: usage count task panicked: {e}");
        }
    }

    fn record(&self, db: &DbHandle) {
        if db::record_vocabulary_activity(db, &self.vocabulary_used).is_err() {
            log::warn!("pipeline: failed to record vocabulary activity");
        }
        if self.dictionary_fixes > 0 {
            if let Err(e) = db::increment_lifetime_dictionary_fixes(db, self.dictionary_fixes) {
                log::warn!("pipeline: failed to record dictionary fixes: {e}");
            }
            if db::record_dictionary_usage(db, &self.applied_term_ids).is_err() {
                log::warn!("pipeline: failed to record library usage");
            }
        }
    }
}

/// What comes out exactly as it was written, also in a search box: vocabulary, the snippets that were spoken, and the
/// clipboard.
fn verbatim_texts(
    raw: &str,
    dict_entries: &[db::DictionaryEntry],
    snippets: &[db::Snippet],
    clipboard: Option<&str>,
) -> Vec<String> {
    let snippets = snippets
        .iter()
        .filter(|snippet| crate::data::snippets::has_snippet_trigger(raw, std::slice::from_ref(snippet)))
        .map(|snippet| snippet.expansion.clone());
    let terms = dictionary::protected_spellings(dict_entries).into_iter().map(str::to_string);
    snippets.chain(terms).chain(clipboard.map(str::to_string)).collect()
}

/// The text for a search box.
#[allow(clippy::too_many_arguments)]
pub(super) fn text_for_search(
    text: &str,
    raw: &str,
    db: &DbHandle,
    context_id: i64,
    dict_entries: &[db::DictionaryEntry],
    clipboard: Option<&str>,
    language: &str,
    all_capitals: bool,
) -> String {
    let snippets = db::query_effective_snippets_for_context(db, context_id).unwrap_or_default();
    crate::core::search_text::for_search(
        text,
        &crate::core::search_text::Spoken {
            transcript: raw,
            verbatim: &verbatim_texts(raw, dict_entries, &snippets, clipboard),
            language,
            lower_sentence_starts: !all_capitals,
        },
    )
}

pub(super) async fn finalize_pipeline_completion(
    app: &AppHandle,
    state: &SharedState,
    ctx: PipelineCompletionContext<'_>,
) -> anyhow::Result<db::RecentEntry> {
    let app_session = ctx.telemetry.and_then(PipelineTelemetry::app);
    let event_only = ctx.event_only || app_session.is_some();
    let dict_stage = std::time::Instant::now();
    let (mut final_text_substituted, mut applied_dict_ids, mut applied_term_ids, mut vocabulary_replacements) =
        dictionary::apply_substitutions_details(ctx.final_text_before_dict, ctx.dict_entries);
    let mut snippet_expansions = ctx.snippet_expansions;
    let mut dict_changed = !applied_dict_ids.is_empty();
    let apply_caps_lock_upper = ctx.cfg.caps_lock_uppercase_enabled && ctx.caps_lock_on;
    log::debug!(
        "pipeline: caps lock uppercase setting_enabled={} detected_caps_lock_on={} applied={}",
        ctx.cfg.caps_lock_uppercase_enabled,
        ctx.caps_lock_on,
        apply_caps_lock_upper
    );
    if apply_caps_lock_upper {
        final_text_substituted = final_text_substituted.to_uppercase();
    }
    if let Some(catalog) = &ctx.cfg.t3_skill_catalog {
        final_text_substituted = catalog.normalize_mentions(&final_text_substituted);
    }
    let (final_text_substituted, delivered_text, private_text, clipboard_warning) =
        if let Some(plan) = ctx.clipboard_plan {
            let marker_survived = plan
                .markers
                .iter()
                .all(|marker| final_text_substituted.matches(marker).count() == 1);
            let marker_text = if marker_survived {
                final_text_substituted
            } else {
                log::warn!("pipeline: cleanup did not preserve clipboard marker");
                let (mut fallback, fallback_dict_ids, fallback_term_ids, fallback_replacements) =
                    dictionary::apply_substitutions_details(&plan.pre_cleanup, ctx.dict_entries);
                applied_dict_ids = fallback_dict_ids;
                applied_term_ids = fallback_term_ids;
                vocabulary_replacements = fallback_replacements;
                snippet_expansions = 0;
                dict_changed = !applied_dict_ids.is_empty();
                if apply_caps_lock_upper {
                    fallback = fallback.to_uppercase();
                }
                fallback
            };
            let delivered =
                super::clipboard_phrase::restore(&marker_text, plan).unwrap_or_else(|| {
                    log::error!("pipeline: generated clipboard markers were not restorable");
                    plan.markers
                        .iter()
                        .fold(plan.pre_cleanup.clone(), |text, marker| {
                            text.replace(marker, &plan.clipboard_text)
                        })
                });
            let private = super::clipboard_phrase::private_text(&marker_text, plan);
            (
                marker_text,
                delivered,
                private,
                if !marker_survived {
                    Some("Clipboard inserted without cleanup")
                } else {
                    ctx.clipboard_warning
                },
            )
        } else {
            let text = final_text_substituted;
            (text.clone(), text.clone(), text, ctx.clipboard_warning)
        };
    log::debug!(
        "pipeline: dictionary apply changed={} before_chars={} after_chars={} stage_ms={}",
        dict_changed,
        ctx.final_text_before_dict.chars().count(),
        final_text_substituted.chars().count(),
        dict_stage.elapsed().as_millis()
    );

    let db_handle = app.state::<DbHandle>();
    let db_for_insert = db_handle.inner().clone();
    let raw_for_insert = ctx.raw.to_string();
    let app_name_for_insert = (!ctx.process_name.is_empty() && ctx.process_name != "unknown")
        .then(|| ctx.process_name.clone());
    let clean_for_insert = private_text.clone();
    let api_used_for_insert = ctx.api_used.to_string();
    let duration_for_insert = ctx.duration_ms as i64;
    let context_for_insert = Some(ctx.context.id);
    let website_for_insert = ctx.context.website_domain.clone();
    let usage_counts = UsageCounts {
        vocabulary_used: dictionary::vocabulary_used_ids(ctx.dict_entries, &[ctx.raw, &private_text]),
        applied_term_ids,
        dictionary_fixes: applied_dict_ids.len() as i64,
    };
    let entry = match tokio::task::spawn_blocking(move || -> anyhow::Result<db::RecentEntry> {
        db::insert_transcription_with_metrics(
            &db_for_insert,
            &raw_for_insert,
            &clean_for_insert,
            0,
            duration_for_insert,
            &api_used_for_insert,
            app_name_for_insert.as_deref(),
            context_for_insert,
            website_for_insert.as_deref(),
            Some((vocabulary_replacements, snippet_expansions)),
        )
    })
    .await
    {
        Ok(Ok(entry)) => {
            // An app dictation has no durable copy. What is on disk belongs to the user.
            if let Some(id) = ctx.recovery_id.filter(|_| app_session.is_none()) {
                super::failover::discard_recording_with(id);
            }
            // Under the lock, so that no other dictation can start and store something meanwhile.
            if let Some(mut st) = lock_state(state).ok().filter(|st| st.is_alone(super::queue::current_run())) {
                if app_session.is_none() {
                    super::failover::discard_durable();
                }
                st.failover_session_id = None;
                st.failover_reuse_id = false;
                st.failover_started_at_unix = 0;
            }
            entry
        }
        Ok(Err(e)) => {
            show_error_pill(
                app,
                &format!("Failed to save transcription: {}", trim_err(&e.to_string())),
            )
            .await;
            return Err(e);
        }
        Err(e) => {
            show_error_pill(app, "Failed to save transcription: background task crashed").await;
            return Err(anyhow::anyhow!("insert_transcription task panicked: {e}"));
        }
    };

    if let Some(telemetry) = ctx.telemetry {
        telemetry.record(|record| record.history_id = Some(entry.id));
        telemetry.archive(|draft| {
            // The clipboard text stays out, as it does in history.
            draft.set("output", serde_json::json!(private_text));
            draft.set("history_uuid", serde_json::json!(db::transcription_uuid(db_handle.inner(), entry.id).ok().flatten()));
        });
    }
    let calls = db::build_api_calls(
        entry.id,
        &entry.created_at,
        ctx.api_used,
        ctx.duration_ms as i64,
        ctx.raw,
        &private_text,
    );
    let api_calls_task = if !calls.is_empty() {
        let db_for_calls = db_handle.inner().clone();
        let calls_for_insert = calls.clone();
        Some(tokio::task::spawn_blocking(move || db::insert_api_calls(&db_for_calls, &calls_for_insert)))
    } else {
        None
    };

    if let Ok(mut st) = lock_state(state) {
        if st.retry_capture.as_ref().map(|v| v.captured_at) == Some(ctx.captured_at) {
            st.retry_capture = None;
        }
    }

    let inject_stage = std::time::Instant::now();
    if let Some(telemetry) = ctx.telemetry {
        telemetry.insertion_attempted();
        if ctx.cfg.contextual_formatting_enabled && !event_only {
            telemetry.feature("contextual_formatting");
        }
        if ctx.cfg.auto_learn_enabled && !event_only {
            telemetry.feature("auto_learn");
        }
    }
    let protected_initial_case =
        dictionary_protects_initial_case(&delivered_text, ctx.dict_entries)
            || ctx
                .cfg
                .t3_skill_catalog
                .as_ref()
                .is_some_and(|catalog| catalog.starts_with_skill_mention(&delivered_text));

    let self_inject = self_injection_requires_clipboard(app, ctx.target_hwnd);
    log::debug!(
        "pipeline: injection decision target_hwnd={} event_only={} self_inject={}",
        ctx.target_hwnd,
        event_only,
        self_inject
    );

    let clipboard_is_leading = ctx.clipboard_plan.is_some_and(|plan| {
        plan.markers
            .first()
            .is_some_and(|marker| final_text_substituted.trim_start().starts_with(marker))
    });
    let delivery = delivery(app_session.is_some(), event_only, self_inject);
    if let Some(app_session) = app_session {
        app_session.done(delivered_text.clone());
    }
    let search_text = || {
        text_for_search(
            &delivered_text,
            ctx.raw,
            db_handle.inner(),
            ctx.context.id,
            ctx.dict_entries,
            ctx.clipboard_plan.map(|plan| plan.clipboard_text.as_str()),
            &ctx.cfg.transcription_language,
            apply_caps_lock_upper,
        )
    };
    let injected = if matches!(delivery, Delivery::App | Delivery::Events) {
        injection::InjectionOutcome {
            text: delivered_text.clone(),
            context_state: "event_only",
            case_decision: "setup_try_event",
            probe_source: "unavailable",
            selection_state: "unknown",
            enter: injection::Enter::NotAsked,
        }
    } else if delivery == Delivery::Clipboard {
        log::info!("pipeline: self-inject detected — clipboard fallback");
        if let Err(e) = injection::copy_to_clipboard(&delivered_text).await {
            log::warn!("pipeline: clipboard fallback write failed: {e}");
            if let Some(telemetry) = ctx.telemetry {
                telemetry.failed(FailureCategory::InsertionFailed);
            }
        }
        show_copied_pill(app, "Text copied — press Ctrl+V to paste");
        injection::InjectionOutcome {
            text: delivered_text.clone(),
            context_state: "self_inject",
            case_decision: "clipboard_fallback",
            probe_source: "unavailable",
            selection_state: "unknown",
            enter: injection::Enter::NotAsked,
        }
    } else {
        match injection::inject_text(
            &delivered_text,
            &search_text,
            &ctx.target,
            ctx.cfg.contextual_formatting_enabled
                && !apply_caps_lock_upper
                && !clipboard_is_leading,
            ctx.cfg.contextual_formatting_enabled,
            ctx.profile,
            &ctx.cfg.transcription_language,
            protected_initial_case,
            ctx.cfg.paste_in_chunks,
            ctx.press_enter,
            &|| lock_state(state).is_ok_and(|st| st.is_capturing()),
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(e) => {
                log::error!("inject: {e}");
                // Start is always a search, so the user gets to paste one.
                let in_start = ctx.target.process_name().is_some_and(|process| injection::start_menu::is_start(&process));
                let offered = if in_start { search_text() } else { delivered_text.clone() };
                if let Ok(mut st) = lock_state(state) {
                    // The pill can offer one text, so it offers both in the order they were spoken.
                    let earlier = st.paste_failure.take().filter(|_| st.holds_paste_failure());
                    st.paste_failure = Some(PasteFailure {
                        text: match earlier {
                            None => offered,
                            Some(earlier) => format!("{} {offered}", earlier.text.trim_end()),
                        },
                        captured_at: std::time::Instant::now(),
                    });
                }
                #[cfg(desktop)]
                let partial = e
                    .downcast_ref::<injection::ChunkedPasteError>()
                    .is_some_and(|error| error.attempted_chunks > 0);
                #[cfg(not(desktop))]
                let partial = false;
                if partial {
                    show_partial_paste_pill(app);
                } else {
                    show_paste_failed_pill(app);
                }
                injection::InjectionOutcome {
                    text: delivered_text.clone(),
                    context_state: "unknown",
                    case_decision: "inject_failed",
                    probe_source: "unavailable",
                    selection_state: "unknown",
                    enter: injection::Enter::NotAsked,
                }
            }
        }
    };
    let injection_elapsed = inject_stage.elapsed();
    // One line per dictation, with the outcome and timings but no text, so triage can
    // see how each dictation ended without opening the database.
    log::info!(
        "pipeline: dictation outcome id={} result={} enter={} event_only={} words={} duration_ms={} inject_ms={}",
        entry.id,
        injected.case_decision,
        injected.enter.as_str(),
        event_only,
        entry.words,
        ctx.duration_ms,
        injection_elapsed.as_millis()
    );
    if let Some(telemetry) = ctx.telemetry {
        // Contextual formatting can change the first letter and spacing on the way in.
        telemetry.archive(|draft| {
            let inserted = injected.case_decision != "inject_failed" && ctx.clipboard_plan.is_none();
            draft.set("inserted_text", serde_json::json!(inserted.then_some(&injected.text)));
        });
    }
    let history_log = if let Some(telemetry) = ctx.telemetry {
        match injected.case_decision {
            "inject_failed" => telemetry.failed(FailureCategory::InsertionFailed),
            #[cfg(target_os = "android")]
            "android_accessibility_handoff" => {
                telemetry.handed_off(entry.words);
            }
            "clipboard_fallback" => telemetry.delivered("clipboard_fallback", entry.words),
            _ => telemetry.delivered(
                if event_only {
                    "event_only"
                } else {
                    "direct_insertion"
                },
                entry.words,
            ),
        }
        Some(telemetry.history_log(entry.id, ctx.duration_ms, &calls))
    } else {
        None
    };
    // Before "verenu:transcribed", which makes Home and Insights reload their counts.
    usage_counts.record_after_delivery(db_handle.inner(), &injected).await;
    if let Some(task) = api_calls_task {
        match task.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log::warn!("pipeline: failed to record api usage rows: {}", trim_err(&e.to_string())),
            Err(e) => log::warn!("pipeline: api usage recording task panicked: {e}"),
        }
    }
    if let Some(log) = history_log {
        let db_for_log = db_handle.inner().clone();
        let entry_id = entry.id;
        if let Err(error) = tokio::task::spawn_blocking(move || db::save_dictation_log(&db_for_log, entry_id, &log)).await.unwrap_or_else(|e| Err(e.into())) {
            log::warn!("pipeline: could not save dictation log: {error}");
        }
    }
    let injected_text = injected.text;
    log::debug!(
        "pipeline: delivery done contextual_formatting={} context_state={} case_decision={} probe_source={} selection_state={} output_chars={} stage_ms={}",
        ctx.cfg.contextual_formatting_enabled,
        injected.context_state,
        injected.case_decision,
        injected.probe_source,
        injected.selection_state,
        injected_text.chars().count(),
        injection_elapsed.as_millis()
    );
    // Verenu's own pages only learn that history changed. The text is the app's.
    app.emit("verenu:transcribed", if app_session.is_some() { "" } else { &injected_text }).ok();

    if event_only {
        hide_pill(app);
        return Ok(entry);
    }

    if injected.case_decision == "inject_failed"
        || injected.case_decision == "clipboard_fallback"
        || injected.case_decision == "android_accessibility_handoff"
    {
        log::debug!(
            "pipeline: preserving terminal pill state case_decision={}",
            injected.case_decision
        );
    } else if let injection::Enter::Withheld(_) = injected.enter {
        super::pill::show_hint_pill(app, "Pasted, but Enter was not pressed");
    } else if let Some(message) = clipboard_warning {
        super::show_clipboard_warning_pill(app, message);
    } else {
        super::show_done_pill(app);
    }

    // Enter empties the field, which would look like the user had deleted the text. So does a search.
    if ctx.clipboard_plan.is_none()
        && injected.case_decision != crate::core::insertion::SEARCH_BOX
        && injected.enter != injection::Enter::Pressed
        && !matches!(
            injected.case_decision,
            "inject_failed" | "clipboard_fallback" | "android_accessibility_handoff"
        )
    {
        if !ctx.cleanup_cache_key.is_empty() && !ctx.cleanup_cache_result_hash.is_empty() {
            auto_learn::start_cache_rejection_monitor(
                injected_text.clone(),
                ctx.cleanup_cache_key,
                ctx.cleanup_cache_result_hash,
                ctx.target_hwnd,
                db_handle.inner().clone(),
                app.clone(),
            );
        }
        if ctx.cfg.auto_learn_enabled {
            if !applied_dict_ids.is_empty() {
                auto_learn::start_rejection_monitor(
                    injected_text.clone(),
                    applied_dict_ids,
                    ctx.target_hwnd,
                    ctx.context.clone(),
                    db_handle.inner().clone(),
                    app.clone(),
                );
            }
            auto_learn::start_monitor(
                injected_text,
                ctx.target_hwnd,
                ctx.context.clone(),
                db_handle.inner().clone(),
                app.clone(),
            );
        }
    }

    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_dictation_is_never_inserted_or_copied() {
        for event_only in [false, true] {
            for self_inject in [false, true] {
                assert_eq!(delivery(true, event_only, self_inject), Delivery::App);
            }
        }
        assert_eq!(delivery(false, true, true), Delivery::Events);
        assert_eq!(delivery(false, false, true), Delivery::Clipboard);
        assert_eq!(delivery(false, false, false), Delivery::Insert);
    }

    fn entry(term: &str) -> db::DictionaryEntry {
        db::DictionaryEntry {
            id: 1,
            replacement_confidence: "default".into(),
            term: term.to_string(),
            mistake: None,
            auto_learned: false,
            correction_count: 0,
            confidence_tier: "confirmed".to_string(),
            last_seen_at: None,
            created_at: String::new(),
            corrections: Vec::new(),
            context_corrections: Vec::new(),
            inherited_from_everywhere: false,
            assigned_to_context: false,
        }
    }

    #[test]
    fn a_search_keeps_vocabulary_and_spoken_snippets_as_written() {
        let db = db::open(":memory:").unwrap();
        let address = "Jane Doe, Main St. 5, Springfield.";
        db::insert_snippet_returning(&db, "my address", address, "", None).unwrap();
        let search = |text: &str, raw: &str, terms: &[db::DictionaryEntry], capitals: bool| {
            text_for_search(text, raw, &db, 1, terms, None, "en", capitals)
        };
        assert_eq!(search(&format!("Map of {address}"), "map of my address", &[], false), format!("map of {address}"));
        // The same words without the trigger are an ordinary dictation.
        assert_eq!(search(&format!("Map of {address}"), "map of main street", &[], false), "map of Jane Doe Main St. 5 Springfield");
        assert_eq!(search("Yahoo! finance.", "yahoo finance", &[entry("Yahoo!")], false), "Yahoo! finance");
        assert_eq!(search("A MAP.", "a map", &[], true), "A MAP");
    }

    fn count(db: &DbHandle, sql: &str) -> i64 {
        db.lock().unwrap().query_row(sql, [], |row| row.get(0)).unwrap()
    }

    const FIXES: &str = "SELECT COALESCE(SUM(dictionary_fixes), 0) FROM lifetime_stats";
    const TERM_HITS: &str = "SELECT COALESCE(SUM(hits), 0) FROM library_usage_daily";
    const VOCABULARY: &str = "SELECT COUNT(*) FROM vocabulary_expiration_usage";

    fn usage_fixture() -> (DbHandle, UsageCounts) {
        let db = db::open(":memory:").unwrap();
        let term =
            db::insert_dictionary_entry_returning(&db, "Synthetic", Some("sinthetic"), None).unwrap();
        db::set_vocabulary_expiration(&db, Some(7)).unwrap();
        db.lock().unwrap().execute("DELETE FROM vocabulary_expiration_usage", []).unwrap();
        let counts = UsageCounts {
            vocabulary_used: vec![term.id],
            applied_term_ids: vec![term.id],
            dictionary_fixes: 2,
        };
        (db, counts)
    }

    #[tokio::test]
    async fn usage_counts_are_all_written_for_every_delivery_outcome() {
        for case_decision in [
            "inject_failed",
            "clipboard_fallback",
            "setup_try_event",
            "android_accessibility_handoff",
            "unchanged",
        ] {
            let (db, counts) = usage_fixture();
            let delivered = injection::InjectionOutcome {
                text: "synthetic".into(),
                context_state: "unknown",
                case_decision,
                probe_source: "unavailable",
                selection_state: "unknown",
                enter: injection::Enter::NotAsked,
            };
            counts.record_after_delivery(&db, &delivered).await;
            // Awaited, so a reload triggered straight afterwards sees all three.
            assert_eq!(count(&db, FIXES), 2, "{case_decision}");
            assert_eq!(count(&db, TERM_HITS), 1, "{case_decision}");
            assert_eq!(count(&db, VOCABULARY), 1, "{case_decision}");
        }
    }

    #[test]
    fn one_failed_usage_count_does_not_stop_the_others() {
        let (db, counts) = usage_fixture();
        db.lock().unwrap().execute_batch("DROP TABLE vocabulary_expiration_settings; DROP TABLE lifetime_stats;").unwrap();
        counts.record(&db);
        assert_eq!(count(&db, TERM_HITS), 1);
    }

    #[test]
    fn dictionary_case_protection_only_matches_an_exact_leading_term() {
        let entries = [entry("Verenu")];
        assert!(dictionary_protects_initial_case(
            "\"Verenu works\"",
            &entries
        ));
        assert!(dictionary_protects_initial_case(
            ".NET is a useful platform",
            &[entry(".NET")]
        ));
        assert!(dictionary_protects_initial_case("Verenu's settings", &entries));
        assert!(!dictionary_protects_initial_case("O'Neil called", &[entry("O")]));
        assert!(!dictionary_protects_initial_case("Very useful", &entries));
        assert!(!dictionary_protects_initial_case("Use Verenu", &entries));
    }
}
