use super::*;
use crate::data::db::{
    insert_context_returning, insert_dictionary_entry_returning, insert_transcription_with_website,
    open, prune_transcriptions_older_than, query_insights, record_dictionary_usage,
    save_dictation_log, upsert_auto_learn_candidate_for_context, EVERYWHERE_CONTEXT_ID,
};
use chrono::{Duration, Local};

fn test_db() -> Db {
    open(":memory:").expect("test db")
}

fn day(days_ago: i64) -> String {
    (Local::now().date_naive() - Duration::days(days_ago)).to_string()
}

struct Said<'a> {
    days_ago: i64,
    raw: &'a str,
    clean: &'a str,
    ms: i64,
    app: Option<&'a str>,
    site: Option<&'a str>,
    context: Option<i64>,
}

impl Default for Said<'_> {
    fn default() -> Self {
        Self {
            days_ago: 0,
            raw: "one two three",
            clean: "one two three",
            ms: 2_000,
            app: None,
            site: None,
            context: None,
        }
    }
}

fn say(db: &Db, said: Said<'_>) -> i64 {
    let id = insert_transcription_with_website(
        db,
        said.raw,
        said.clean,
        0,
        said.ms,
        "groq/whisper-large-v3-turbo",
        said.app,
        said.context,
        said.site,
    )
    .expect("insert")
    .id;
    lock_conn(db)
        .unwrap()
        .execute(
            "UPDATE transcriptions SET created_at = datetime(?1 || ' 12:00:00', 'utc') WHERE id = ?2",
            params![day(said.days_ago), id],
        )
        .expect("backdate");
    id
}

#[test]
fn an_empty_database_has_no_details() {
    let detail = query_insights(&test_db(), 30, None).unwrap().detail;
    assert!(detail.places.top.is_empty() && !detail.places.prev_comparable);
    assert_eq!(
        (
            detail.records.best_day,
            detail.records.longest,
            detail.records.fastest
        ),
        (None, None, None)
    );
    assert_eq!((detail.fillers.said, detail.fillers.removed), (0, 0));
    assert_eq!((detail.speed.measured, detail.speed.median_ms), (0, 0));
    assert_eq!(detail.speed.waits, vec![0; WAIT_BUCKETS]);
}

#[test]
fn places_merge_spellings_and_prefer_the_site_over_the_browser() {
    let db = test_db();
    say(
        &db,
        Said {
            app: Some("Code.exe"),
            ..Default::default()
        },
    );
    say(
        &db,
        Said {
            app: Some("code"),
            ..Default::default()
        },
    );
    say(
        &db,
        Said {
            app: Some("firefox"),
            site: Some("github.com"),
            raw: "a b c d e f g",
            ..Default::default()
        },
    );
    say(
        &db,
        Said {
            app: Some("firefox"),
            ..Default::default()
        },
    );
    say(&db, Said::default());
    let places = query_insights(&db, 7, None).unwrap().detail.places;
    let seen: Vec<_> = places
        .top
        .iter()
        .map(|p| {
            (
                p.kind.as_str(),
                p.name.to_lowercase(),
                p.words,
                p.transcriptions,
            )
        })
        .collect();
    assert_eq!(seen[0], ("site", "github.com".into(), 7, 1));
    assert_eq!((seen[1].0, seen[1].2, seen[1].3), ("app", 6, 2));
    assert_eq!(seen[2], ("app", "firefox".into(), 3, 1));
    assert_eq!((places.count, places.dictations, places.unknown), (3, 4, 1));
}

#[test]
fn change_since_the_last_period_needs_that_period_to_be_fully_saved() {
    let db = test_db();
    say(
        &db,
        Said {
            app: Some("slack"),
            ..Default::default()
        },
    );
    let places = query_insights(&db, 7, None).unwrap().detail.places;
    assert!(
        !places.prev_comparable,
        "nothing happened before, so there is nothing to compare with"
    );

    say(
        &db,
        Said {
            app: Some("slack"),
            days_ago: 8,
            ..Default::default()
        },
    );
    say(
        &db,
        Said {
            app: Some("zed"),
            days_ago: 12,
            ..Default::default()
        },
    );
    let places = query_insights(&db, 7, None).unwrap().detail.places;
    assert!(places.prev_comparable);
    assert_eq!(places.top[0].prev_words, 3);

    // Retention removes the older dictation but its day still counts.
    prune_transcriptions_older_than(&db, 10).unwrap();
    let places = query_insights(&db, 7, None).unwrap().detail.places;
    assert!(!places.prev_comparable);
    assert_eq!(places.top[0].prev_words, 0);
    assert!(
        !query_insights(&db, 0, None)
            .unwrap()
            .detail
            .places
            .prev_comparable
    );
}

#[test]
fn records_survive_pruning_and_ignore_tiny_fast_dictations() {
    let db = test_db();
    let long = "word ".repeat(60);
    let quick = "word ".repeat(25);
    say(
        &db,
        Said {
            days_ago: 20,
            raw: &long,
            clean: &long,
            ms: 30_000,
            ..Default::default()
        },
    );
    say(
        &db,
        Said {
            days_ago: 3,
            raw: &quick,
            clean: &quick,
            ms: 6_000,
            ..Default::default()
        },
    );
    say(
        &db,
        Said {
            days_ago: 1,
            raw: "too fast to be a record",
            clean: "",
            ms: 300,
            ..Default::default()
        },
    );
    let before = query_insights(&db, 7, None).unwrap().detail.records;
    assert_eq!(
        before.longest,
        Some(InsightsRecord {
            day: day(20),
            words: 60,
            duration_ms: 30_000
        })
    );
    assert_eq!(
        before.fastest,
        Some(InsightsRecord {
            day: day(3),
            words: 25,
            duration_ms: 6_000
        })
    );
    assert_eq!(
        before.best_day.as_ref().map(|r| (r.day.clone(), r.words)),
        Some((day(20), 60))
    );
    prune_transcriptions_older_than(&db, 10).unwrap();
    let after = query_insights(&db, 7, None).unwrap().detail.records;
    assert_eq!(after.longest, before.longest);
    assert_eq!(after.best_day, before.best_day);
}

#[test]
fn fillers_count_drawn_out_sounds_pairs_and_only_what_cleanup_removed() {
    let db = test_db();
    say(
        &db,
        Said {
            raw: "Um, ummm I mean you know it is, uhh, like actually like that um",
            clean: "It is actually like that um",
            ..Default::default()
        },
    );
    // Cleanup adding a word must not cancel out a removal elsewhere.
    say(
        &db,
        Said {
            raw: "fine",
            clean: "um fine",
            ..Default::default()
        },
    );
    let fillers = query_insights(&db, 7, None).unwrap().detail.fillers;
    let find = |word: &str| {
        fillers
            .top
            .iter()
            .find(|f| f.word == word)
            .map(|f| (f.said, f.removed))
    };
    assert_eq!(find("um"), Some((3, 2)), "one was kept");
    assert_eq!(find("uh"), Some((1, 1)));
    assert_eq!(find("i mean"), Some((1, 1)));
    assert_eq!(find("you know"), Some((1, 1)));
    assert_eq!(find("like"), None, "an ordinary word is not a filler");
    assert_eq!((fillers.said, fillers.removed), (6, 5));
}

#[test]
fn filler_batches_cover_every_row_once() {
    let db = test_db();
    let rows = TEXT_BATCH * 2 + 3;
    {
        let conn = lock_conn(&db).unwrap();
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO transcriptions(raw_text, clean_text, words, duration_ms) SELECT 'um yes', 'Yes', 2, 1000 FROM n",
            [rows],
        )
        .unwrap();
    }
    let fillers = query_insights(&db, 7, None).unwrap().detail.fillers;
    assert_eq!((fillers.said, fillers.removed), (rows, rows));
}

#[test]
fn suggestions_skip_known_terms_and_one_off_corrections() {
    let db = test_db();
    let work = insert_context_returning(&db, "Work", None, None, None, None, false)
        .unwrap()
        .id;
    let correct = |context, wrong: &str, right: &str, times| {
        for _ in 0..times {
            upsert_auto_learn_candidate_for_context(&db, context, wrong, right, 0.5).unwrap();
        }
    };
    correct(work, "koobernetes", "Kubernetes", 3);
    correct(work, "post gress", "PostgreSQL", 2);
    correct(work, "once", "Ounce", 1);
    correct(EVERYWHERE_CONTEXT_ID, "hyper land", "Hyprland", 4);
    insert_dictionary_entry_returning(&db, "PostgreSQL", None, None).unwrap();

    let vocabulary = query_insights(&db, 30, None).unwrap().detail.vocabulary;
    let words: Vec<_> = vocabulary
        .suggestions
        .iter()
        .map(|s| (s.correct.as_str(), s.seen))
        .collect();
    assert_eq!(words, [("Hyprland", 4), ("Kubernetes", 3)]);
    assert_eq!((vocabulary.terms, vocabulary.added_in_range), (1, 1));

    // Adding one with the ordinary command is enough to clear it.
    insert_dictionary_entry_returning(&db, "Kubernetes", Some("koobernetes"), Some(work)).unwrap();
    let scoped = query_insights(&db, 30, Some(work))
        .unwrap()
        .detail
        .vocabulary;
    assert!(scoped.suggestions.is_empty());
    assert_eq!(scoped.terms, 1);
}

#[test]
fn vocabulary_use_is_ranked_and_left_out_of_one_context() {
    let db = test_db();
    let rare = insert_dictionary_entry_returning(&db, "Rare", None, None)
        .unwrap()
        .id;
    let common = insert_dictionary_entry_returning(&db, "Common", None, None)
        .unwrap()
        .id;
    record_dictionary_usage(&db, &[rare, common]).unwrap();
    record_dictionary_usage(&db, &[common]).unwrap();
    let used = query_insights(&db, 7, None).unwrap().detail.vocabulary.used;
    let hits: Vec<_> = used.iter().map(|u| (u.text.as_str(), u.hits)).collect();
    assert_eq!(hits, [("Common", 2), ("Rare", 1)]);
    assert!(query_insights(&db, 7, Some(EVERYWHERE_CONTEXT_ID))
        .unwrap()
        .detail
        .vocabulary
        .used
        .is_empty());
}

#[test]
fn speed_uses_logged_waits_and_survives_bad_logs() {
    let db = test_db();
    for (i, total) in [400u64, 900, 1_100, 1_200, 60_000].into_iter().enumerate() {
        let id = say(&db, Said::default());
        let failures = match i {
            3 => serde_json::json!([{"stage": "transcription", "message": "A fallback was used."}]),
            4 => {
                serde_json::json!([{"stage": "cleanup", "message": "Cleanup was unavailable. Your transcript was preserved."}])
            }
            _ => serde_json::json!([]),
        };
        save_dictation_log(&db, id, &serde_json::json!({
            "total_ms": total, "failures": failures,
            "stages": [
                {"stage": "transcription", "provider": "groq", "model": "whisper", "duration_ms": 100 * (i + 1)},
                {"stage": "cleanup", "provider": "groq", "model": "qwen", "duration_ms": 50},
                {"stage": "cleanup", "provider": "groq", "model": "qwen", "input_tokens": 3},
                {"stage": "injection", "duration_ms": 9}
            ]
        })).unwrap();
    }
    let broken = say(&db, Said::default());
    lock_conn(&db)
        .unwrap()
        .execute(
            "INSERT INTO dictation_logs VALUES (?1, 'not json')",
            [broken],
        )
        .unwrap();

    let speed = query_insights(&db, 7, None).unwrap().detail.speed;
    assert_eq!(
        (speed.measured, speed.median_ms, speed.p90_ms),
        (5, 1_100, 60_000)
    );
    assert_eq!(
        (
            speed.waits[0],
            speed.waits[1],
            speed.waits[2],
            speed.waits[WAIT_BUCKETS - 1]
        ),
        (1, 1, 2, 1)
    );
    assert_eq!(
        (
            speed.smooth,
            speed.fallbacks,
            speed.cleanup_failures,
            speed.insert_failures
        ),
        (3, 1, 1, 0)
    );
    let models: Vec<_> = speed
        .models
        .iter()
        .map(|m| (m.task.as_str(), m.model.as_str(), m.dictations, m.median_ms))
        .collect();
    assert_eq!(
        models,
        [
            // The two dictations with a failed attempt do not count for the model that answered.
            ("transcription", "whisper", 4, 300),
            ("cleanup", "qwen", 4, 50)
        ]
    );
}

#[test]
fn details_are_flat_beside_the_older_fields() {
    let json = serde_json::to_value(query_insights(&test_db(), 7, None).unwrap()).unwrap();
    for key in [
        "places",
        "records",
        "fillers",
        "vocabulary",
        "speed",
        "totals",
    ] {
        assert!(json.get(key).is_some(), "missing top-level key: {key}");
    }
}

/// Bounds the work rather than the clock on a shared machine: the ceiling is far above the
/// measured time and only catches a query that stops scaling with the number of rows.
#[test]
fn forty_thousand_dictations_stay_quick() {
    let db = test_db();
    {
        let mut conn = lock_conn(&db).unwrap();
        let tx = conn.transaction().unwrap();
        tx.execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40000)
             INSERT INTO transcriptions(raw_text, clean_text, words, spoken_words, duration_ms, app_name, website_domain, created_at)
             SELECT 'um so the synthetic note number ' || i || ' is like twenty words long and you know it just keeps on going until here',
                    'The synthetic note number ' || i || ' is twenty words long and it keeps on going until here.',
                    22, 22, 9000 + i % 900, 'app' || (i % 25), CASE WHEN i % 4 = 0 THEN 'site' || (i % 13) || '.example' END,
                    datetime('now', '-' || (i % 300) || ' days')
               FROM n;
             INSERT INTO dictation_logs(transcription_id, payload)
             SELECT id, '{\"total_ms\":' || (600 + id % 3000) || ',\"stages\":[{\"stage\":\"transcription\",\"provider\":\"groq\",\"model\":\"w\",\"duration_ms\":400}],\"failures\":[]}'
               FROM transcriptions;",
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let range = super::super::range_bounds(0, Some(&day(300))).unwrap();
    let started = std::time::Instant::now();
    let detail = query_detail(&db, &range, None, None, &[]).unwrap();
    let elapsed = started.elapsed();
    eprintln!("insights detail over 40,000 dictations: {elapsed:?}");
    assert_eq!(detail.places.count, 25 + 13);
    assert_eq!(detail.speed.measured, LOG_LIMIT);
    assert_eq!(
        detail
            .fillers
            .top
            .iter()
            .find(|f| f.word == "um")
            .unwrap()
            .removed,
        40_000
    );
    assert!(elapsed.as_secs() < 20, "{elapsed:?}");
}
