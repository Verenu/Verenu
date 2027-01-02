use crate::data::db::{self, Db};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct Match {
    start: usize,
    end: usize,
    snippet_idx: usize,
}

fn lowercase_with_source_map(input: &str) -> (String, Vec<usize>) {
    let mut lowered = String::with_capacity(input.len());
    let mut source_map = Vec::with_capacity(input.len());

    for (src_idx, ch) in input.char_indices() {
        for lower_ch in ch.to_lowercase() {
            let mut buf = [0_u8; 4];
            let encoded = lower_ch.encode_utf8(&mut buf);
            lowered.push_str(encoded);
            for _ in 0..encoded.len() {
                source_map.push(src_idx);
            }
        }
    }

    (lowered, source_map)
}

fn end_of_char_at(text: &str, start: usize) -> usize {
    text[start..]
        .chars()
        .next()
        .map(|ch| start + ch.len_utf8())
        .unwrap_or(text.len())
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '\'' || ch == '\u{2019}' || ch == '-'
}

fn strip_punctuation_for_matching(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut last_was_space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            result.push(c);
            last_was_space = false;
        } else if !last_was_space {
            result.push(' ');
            last_was_space = true;
        }
    }
    if last_was_space && !result.is_empty() {
        result.pop();
    }
    result
}

fn parse_triggers(trigger: &str) -> impl Iterator<Item = &str> {
    trigger
        .split(',')
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
}

struct PreparedAlias {
    needle: String,
    normalized: String,
}

struct PreparedSnippetTriggers {
    aliases_by_snippet: Vec<Vec<PreparedAlias>>,
    targets: Vec<PreparedTarget>,
}

struct PreparedTarget {
    needle: String,
    snippet_idx: usize,
}

const PREPARED_SNIPPET_CACHE_CAPACITY: usize = 8;

fn snippets_fingerprint(snippets: &[db::Snippet]) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = FNV_OFFSET;
    for snippet in snippets {
        hash ^= snippet.trigger.len() as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        for byte in snippet.trigger.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    hash
}

fn prepare_snippets(snippets: &[db::Snippet]) -> Arc<PreparedSnippetTriggers> {
    static CACHE: Mutex<Vec<(u64, Arc<PreparedSnippetTriggers>)>> = Mutex::new(Vec::new());

    let fingerprint = snippets_fingerprint(snippets);
    let mut cache = CACHE.lock().expect("prepared snippet cache lock");
    if let Some((_, prepared)) = cache.iter().find(|(cached, _)| *cached == fingerprint) {
        return Arc::clone(prepared);
    }

    let mut aliases_by_snippet = Vec::with_capacity(snippets.len());
    let mut targets = Vec::new();
    for (snippet_idx, snippet) in snippets.iter().enumerate() {
        let aliases = parse_triggers(&snippet.trigger)
            .map(|trigger| {
                let needle = trigger.to_lowercase();
                PreparedAlias {
                    normalized: strip_punctuation_for_matching(&needle),
                    needle,
                }
            })
            .collect::<Vec<_>>();
        targets.extend(aliases.iter().map(|alias| PreparedTarget {
            needle: alias.needle.clone(),
            snippet_idx,
        }));
        aliases_by_snippet.push(aliases);
    }
    targets.sort_by_key(|target| Reverse(target.needle.len()));

    let prepared = Arc::new(PreparedSnippetTriggers {
        aliases_by_snippet,
        targets,
    });
    if cache.len() >= PREPARED_SNIPPET_CACHE_CAPACITY {
        cache.remove(0);
    }
    cache.push((fingerprint, Arc::clone(&prepared)));
    prepared
}

fn collect_trigger_matches(text: &str, prepared: &PreparedSnippetTriggers) -> Vec<Match> {
    let (haystack, source_map) = lowercase_with_source_map(text);
    let mut all_matches: Vec<Match> = Vec::new();

    for target in &prepared.targets {
        let needle = &target.needle;
        let snippet_idx = target.snippet_idx;

        let mut search_from = 0;
        while let Some(pos) = haystack[search_from..].find(needle.as_str()) {
            let abs = search_from + pos;
            let end_lower = abs + needle.len();
            let before = haystack[..abs].chars().next_back();
            let after = haystack[end_lower..].chars().next();
            if !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char) {
                let start = source_map[abs];
                let mut end = if end_lower >= haystack.len() {
                    text.len()
                } else {
                    source_map[end_lower]
                };
                if end <= start {
                    let last_src = source_map[end_lower.saturating_sub(1)];
                    end = end_of_char_at(text, last_src);
                }
                all_matches.push(Match {
                    start,
                    end,
                    snippet_idx,
                });
            }
            search_from = end_lower;
        }
    }

    all_matches.sort_by(|a, b| {
        a.start
            .cmp(&b.start)
            .then_with(|| a.snippet_idx.cmp(&b.snippet_idx))
            .then_with(|| b.end.cmp(&a.end))
    });

    let mut selected: Vec<Match> = Vec::new();
    let mut last_end = 0usize;
    for m in all_matches {
        if m.start < last_end {
            continue;
        }
        last_end = m.end;
        selected.push(m);
    }

    selected
}

pub(crate) fn has_snippet_trigger(text: &str, snippets: &[db::Snippet]) -> bool {
    !collect_trigger_matches(text, &prepare_snippets(snippets)).is_empty()
}

pub fn count_words_without_snippet_triggers(text: &str, snippets: &[db::Snippet]) -> i64 {
    let prepared = prepare_snippets(snippets);
    let matches = collect_trigger_matches(text, &prepared);
    let mut count = 0_i64;

    for (start, word) in text.split_whitespace().scan(0usize, |search_from, word| {
        let relative = text[*search_from..].find(word)?;
        let start = *search_from + relative;
        *search_from = start + word.len();
        Some((start, word))
    }) {
        let end = start + word.len();
        let overlaps_snippet = matches.iter().any(|m| start < m.end && end > m.start);
        if !overlaps_snippet && word.chars().any(char::is_alphanumeric) {
            count += 1;
        }
    }

    count
}

pub fn try_pure_snippet_expand_from(
    text: &str,
    snippets: &[db::Snippet],
    db: &Db,
) -> Option<String> {
    let normalized = strip_punctuation_for_matching(&text.to_lowercase());
    let prepared = prepare_snippets(snippets);
    let matched = &snippets[prepared
        .aliases_by_snippet
        .iter()
        .position(|aliases| aliases.iter().any(|alias| alias.normalized == normalized))?];
    let _ = db::increment_snippet_use_counts(db, &[(matched.id, 1)]);
    Some(matched.expansion.clone())
}

pub fn collect_snippet_instructions_from(text: &str, snippets: &[db::Snippet]) -> String {
    let text_lower = text.to_lowercase();
    let text_stripped = strip_punctuation_for_matching(&text_lower);
    let prepared = prepare_snippets(snippets);
    let mut active_instructions: Vec<&str> = Vec::new();

    for (snippet_idx, snippet) in snippets.iter().enumerate() {
        let found = prepared.aliases_by_snippet[snippet_idx]
            .iter()
            .any(|alias| {
                text_lower.contains(&alias.needle)
                    || (!alias.normalized.is_empty() && text_stripped.contains(&alias.normalized))
            });
        if found && !snippet.instructions.is_empty() {
            active_instructions.push(&snippet.instructions);
        }
    }

    active_instructions.join("\n")
}

pub fn expand_snippets_from(text: &str, snippets: &mut [db::Snippet], db: &Db) -> String {
    expand_snippets_with_spoken_transform(text, snippets, db, true, |spoken, _| spoken.to_string())
}

pub(crate) fn expand_snippets_with_spoken_transform(
    text: &str,
    snippets: &mut [db::Snippet],
    db: &Db,
    count_usage: bool,
    transform: impl Fn(&str, &str) -> String,
) -> String {
    let prepared = prepare_snippets(snippets);
    let selected = collect_trigger_matches(text, &prepared);
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    let mut counts: HashMap<i64, i64> = HashMap::new();
    for m in selected {
        let spoken = transform(&text[cursor..m.start], &out);
        out.push_str(&spoken);
        let snippet = &mut snippets[m.snippet_idx];
        out.push_str(&snippet.expansion);
        if count_usage {
            snippet.use_count += 1;
            *counts.entry(snippet.id).or_default() += 1;
        }
        cursor = m.end;
    }
    let spoken = transform(&text[cursor..], &out);
    out.push_str(&spoken);
    if !counts.is_empty() {
        let mut counts = counts.into_iter().collect::<Vec<_>>();
        counts.sort_by_key(|(id, _)| *id);
        let _ = db::increment_snippet_use_counts(db, &counts);
    }
    out
}

pub(crate) fn transform_alternate_with_primary_snippets(
    primary: &str,
    alternate: &str,
    snippets: &[db::Snippet],
    transform: impl Fn(&str, &str) -> String,
) -> String {
    let prepared = prepare_snippets(snippets);
    let admitted = collect_trigger_matches(primary, &prepared);
    let selected = collect_trigger_matches(alternate, &prepared);
    let mut out = String::with_capacity(alternate.len());
    let mut cursor = 0;
    for m in selected {
        out.push_str(&transform(&alternate[cursor..m.start], &out));
        if admitted.iter().any(|primary| primary.snippet_idx == m.snippet_idx) {
            out.push_str(&snippets[m.snippet_idx].expansion);
        } else {
            out.push_str(&alternate[m.start..m.end]);
        }
        cursor = m.end;
    }
    out.push_str(&transform(&alternate[cursor..], &out));
    out
}

pub fn apply_cleanup_instruction_overrides(text: &str, instructions: &str) -> String {
    if instructions.trim().is_empty() {
        return text.to_string();
    }

    let normalized = instructions.to_lowercase();
    let no_final_period = wants_no_final_period(&normalized);
    let final_exclamation = wants_final_exclamation(&normalized);
    let mut result = text.to_string();

    if wants_all_caps(&normalized) {
        result = result.to_uppercase();
    }
    if no_final_period {
        result = replace_ending(&result, &['.'], "");
    }
    if final_exclamation {
        result = replace_ending(&result, &['.', '!', '?'], "!");
    }
    if !no_final_period && !final_exclamation && result.trim_end().ends_with('.') {
        result = replace_ending(&result, &['.'], ".");
    }
    result
}

fn replace_ending(text: &str, marks: &[char], ending: &str) -> String {
    let body = text.trim_end();
    format!("{}{ending}{}", body.trim_end_matches(marks), &text[body.len()..])
}

fn wants_all_caps(instructions: &str) -> bool {
    (instructions.contains("all capital") || instructions.contains("all caps"))
        && !instructions.contains("do not use all capital")
        && !instructions.contains("don't use all capital")
        && !instructions.contains("never use all capital")
}

fn wants_no_final_period(instructions: &str) -> bool {
    [
        "no period",
        "never add a period",
        "do not add a period",
        "don't add a period",
        "don't end with a period",
        "do not end with a period",
        "never end with a period",
        "don't use periods",
        "do not use periods",
        "never use periods",
        "don't add periods",
        "do not add periods",
        "without a period",
        "without periods",
        "no trailing period",
        "no final period",
        "omit the period",
        "remove the period",
        "no punctuation at the end",
    ]
    .iter()
    .any(|phrase| instructions.contains(phrase))
        && !instructions.contains("always add a period")
}

fn wants_final_exclamation(instructions: &str) -> bool {
    (instructions.contains("end with an exclamation")
        || instructions.contains("end with !")
        || instructions.contains("ends with !"))
        && !instructions.contains("do not end with an exclamation")
        && !instructions.contains("don't end with an exclamation")
        && !instructions.contains("never end with an exclamation")
}

#[cfg(test)]
mod tests {
    use super::{
        apply_cleanup_instruction_overrides, count_words_without_snippet_triggers,
        expand_snippets_from, prepare_snippets,
    };
    use crate::data::db;

    fn snippet(trigger: &str, expansion: &str) -> db::Snippet {
        db::Snippet {
            id: 1,
            trigger: trigger.into(),
            expansion: expansion.into(),
            instructions: String::new(),
            use_count: 0,
            created_at: String::new(),
            inherited_from_everywhere: false,
            assigned_to_context: false,
        }
    }

    #[test]
    fn alternate_expands_only_primary_snippets_and_keeps_other_triggers_as_barriers() {
        let snippets = [db::Snippet {
            instructions: "all capitals, no final period".into(),
            use_count: 7,
            ..snippet("signoff, new paragraph", "Thanks! scratch that")
        }];
        let transform = |spoken: &str, _prefix: &str| spoken.to_uppercase();
        assert_eq!(
            super::transform_alternate_with_primary_snippets(
                "Please write a reply", "Please write signoff comma tomorrow", &snippets, transform,
            ),
            "PLEASE WRITE signoff COMMA TOMORROW",
        );
        assert_eq!(
            super::transform_alternate_with_primary_snippets(
                "Please write a reply", "new paragraph discard scratch that tomorrow", &snippets, transform,
            ),
            "new paragraph DISCARD SCRATCH THAT TOMORROW",
        );
        assert_eq!(
            super::transform_alternate_with_primary_snippets(
                "signoff", "new paragraph discard scratch that tomorrow", &snippets, transform,
            ),
            "Thanks! scratch that DISCARD SCRATCH THAT TOMORROW",
        );
        assert_eq!(snippets[0].use_count, 7);
    }

    #[test]
    fn cleanup_instruction_overrides_apply_in_order() {
        for (text, instructions, expected) in [
            ("Hello from Verenu.", "use all capital letters", "HELLO FROM VERENU."),
            ("Please ship this.", "never add a period", "Please ship this"),
            ("Please ship this.", "always end with an exclamation mark", "Please ship this!"),
            (
                "Please ship this.",
                "use all capital letters\nnever add a period\nalways end with an exclamation mark",
                "PLEASE SHIP THIS!",
            ),
        ] {
            assert_eq!(apply_cleanup_instruction_overrides(text, instructions), expected, "{instructions}");
        }
    }

    #[test]
    fn prepared_trigger_cache_reuses_alias_search_structures() {
        let snippets = [snippet("email sig, signature", "Best regards")];
        assert!(std::sync::Arc::ptr_eq(&prepare_snippets(&snippets), &prepare_snippets(&snippets)));
    }

    #[test]
    fn snippet_does_not_match_inside_a_longer_word() {
        let db = db::open(":memory:").expect("test db");
        for (trigger, text) in [("cant", "I can't do that"), ("test", "pre-test run")] {
            let mut snippets = [snippet(trigger, "expanded")];
            assert_eq!(expand_snippets_from(text, &mut snippets, &db), text, "{trigger}");
        }
    }

    #[test]
    fn word_count_ignores_only_standalone_snippet_triggers() {
        for (trigger, text, expected) in [
            ("email sig, signature", "please add email sig thanks", 3),
            ("sig", "sig.", 0),
            ("test", "pre-test run", 2),
        ] {
            let snippets = [snippet(trigger, "expanded")];
            assert_eq!(count_words_without_snippet_triggers(text, &snippets), expected, "{text}");
        }
    }

    #[test]
    fn expand_snippets_increments_use_count_for_each_match() {
        let db = db::open(":memory:").expect("test db");
        db::insert_snippet(&db, "sig", "Best regards", "").expect("insert snippet");
        let mut snippets = db::query_snippets(&db).expect("query snippets");

        let out = expand_snippets_from("sig and sig", &mut snippets, &db);
        assert_eq!(out, "Best regards and Best regards");
        assert_eq!(snippets[0].use_count, 2);

        let persisted = db::query_snippets(&db).expect("query persisted");
        assert_eq!(persisted[0].use_count, 2);
        let usage = db::query_library_usage(&db).expect("query usage");
        assert!(usage["items"].as_array().unwrap().iter().any(|item| item["kind"] == "snippet" && item["id"] == persisted[0].id && item["matches"] == 2));
    }
}
