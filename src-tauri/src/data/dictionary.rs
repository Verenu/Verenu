use crate::data::db;
use crate::system::text::{has_distinctive_features, tokenize_lower_alnum};
use std::collections::HashSet;

const MAX_PROMPT_ENTRIES: usize = 24;
const MAX_PROMPT_CHARS: usize = 3_000;
const MAX_FALLBACK_ENTRIES: usize = 8;
const SHORT_TRANSCRIPT_TOKENS: usize = 4;

#[cfg(test)]
pub fn build_relevant_dictionary_prompt_from(
    entries: &[db::DictionaryEntry],
    raw_text: &str,
) -> String {
    build_relevant_dictionary_prompt_from_sources(entries, raw_text, None)
}

pub fn build_relevant_dictionary_prompt_from_sources(
    entries: &[db::DictionaryEntry],
    primary_text: &str,
    alternate_text: Option<&str>,
) -> String {
    let sources: Vec<(u16, String, Vec<String>)> = std::iter::once((100, primary_text))
        .chain(alternate_text.map(|text| (82, text)))
        .map(|(weight, text)| (weight, text.to_lowercase(), tokenize_lower_alnum(text)))
        .collect();

    let mut ranked: Vec<(u16, usize, &db::DictionaryEntry)> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let scores: Vec<u16> = sources
                .iter()
                .filter_map(|(weight, lower, tokens)| {
                    Some(weight.saturating_mul(entry_match_score(entry, lower, tokens)?) / 100)
                })
                .collect();
            let in_both = if scores.len() == 2 { 18 } else { 0 };
            let score = scores.into_iter().max()?.saturating_add(in_both);
            Some((score, index, entry))
        })
        .collect();
    ranked.sort_by(|(score_a, index_a, _), (score_b, index_b, _)| {
        score_b.cmp(score_a).then_with(|| index_a.cmp(index_b))
    });

    let mut selected: Vec<&db::DictionaryEntry> = ranked
        .iter()
        .take(MAX_PROMPT_ENTRIES)
        .map(|(_, _, entry)| *entry)
        .collect();

    if selected.is_empty() && sources[0].2.len() <= SHORT_TRANSCRIPT_TOKENS {
        selected = entries
            .iter()
            .filter(|entry| entry_has_fallback_signal(entry))
            .take(MAX_FALLBACK_ENTRIES)
            .collect();
    }

    build_dictionary_prompt_limited(selected.into_iter())
}

fn effective_correction_variants(entry: &db::DictionaryEntry) -> Vec<(i64, &str)> {
    if entry.corrections.is_empty() {
        return entry
            .mistake
            .as_deref()
            .into_iter()
            .flat_map(db::dictionary_mistake_variants)
            .map(|variant| (entry.id, variant))
            .collect();
    }

    let manual_variants: HashSet<String> = entry
        .corrections
        .iter()
        .filter(|correction| !correction.auto_learned)
        .flat_map(|correction| db::dictionary_mistake_variants(&correction.mistake))
        .map(|variant| variant.to_lowercase())
        .collect();

    entry
        .corrections
        .iter()
        .flat_map(|correction| {
            db::dictionary_mistake_variants(&correction.mistake)
                .map(move |variant| (correction, variant))
        })
        .filter(|(correction, variant)| {
            !correction.auto_learned || !manual_variants.contains(&variant.to_lowercase())
        })
        .map(|(correction, variant)| (correction.id, variant))
        .collect()
}

fn spellings(entry: &db::DictionaryEntry) -> impl Iterator<Item = &str> {
    std::iter::once(entry.term.as_str())
        .chain(effective_correction_variants(entry).into_iter().map(|(_, mistake)| mistake))
}

pub(crate) fn protected_spellings(entries: &[db::DictionaryEntry]) -> Vec<&str> {
    entries.iter().flat_map(spellings).collect()
}

fn entry_match_score(
    entry: &db::DictionaryEntry,
    source_lower: &str,
    source_tokens: &[String],
) -> Option<u16> {
    spellings(entry)
        .filter_map(|candidate| {
            if contains_term(source_lower, source_tokens, candidate) {
                Some(100)
            } else {
                matches_source_tokens(candidate, source_tokens).then_some(70)
            }
        })
        .max()
}

fn contains_term(haystack: &str, haystack_tokens: &[String], needle: &str) -> bool {
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return false;
    }
    if needle.chars().all(char::is_alphanumeric) {
        return haystack_tokens.iter().any(|token| token == &needle);
    }
    haystack.contains(&needle)
}

/// Count a canonical spelling or one of its corrections as activity. This is
/// deliberately broader than mechanical replacement: correctly recognized
/// words and corrections resolved by the cleanup model still count.
pub fn vocabulary_used_ids(entries: &[db::DictionaryEntry], texts: &[&str]) -> Vec<i64> {
    let sources: Vec<_> = texts.iter().map(|text| (text.to_lowercase(), tokenize_lower_alnum(text))).collect();
    entries.iter().filter(|entry| sources.iter().any(|(lower, tokens)| {
        spellings(entry).any(|candidate| contains_term(lower, tokens, candidate))
    })).map(|entry| entry.id).collect()
}

fn entry_has_fallback_signal(entry: &db::DictionaryEntry) -> bool {
    spellings(entry)
        .any(|spelling| has_distinctive_features(spelling) || looks_like_proper_or_brand_name(spelling))
}

fn looks_like_proper_or_brand_name(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|first| first.is_uppercase())
        && chars.any(|character| character.is_lowercase())
}

fn matches_source_tokens(source: &str, raw_tokens: &[String]) -> bool {
    source
        .split(|ch: char| !ch.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|candidate| candidate.chars().count() >= 4)
        .any(|candidate| {
            raw_tokens.iter().filter(|raw| raw.chars().count() >= 4).any(|raw| {
                candidate.starts_with(raw.as_str())
                    || raw.starts_with(&candidate)
                    || edit_distance_leq_one(&candidate, raw)
            })
        })
}

fn edit_distance_leq_one(a: &str, b: &str) -> bool {
    fn without_first(rest: &str) -> &str {
        let mut chars = rest.chars();
        chars.next();
        chars.as_str()
    }
    let same: usize =
        a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    let (a, b) = (&a[same..], &b[same..]);
    without_first(a) == without_first(b) || without_first(a) == b || a == without_first(b)
}

fn build_dictionary_prompt_limited<'a>(
    entries: impl Iterator<Item = &'a db::DictionaryEntry>,
) -> String {
    let header = "Vocabulary evidence (not a replacement list):";
    let mut rendered = header.to_string();
    let mut seen_mistakes = HashSet::new();

    for entry in entries.take(MAX_PROMPT_ENTRIES) {
        let line = format_dictionary_entry(entry, &mut seen_mistakes);
        let candidate = format!("{rendered}\n{line}");
        if candidate.chars().count() > MAX_PROMPT_CHARS {
            break;
        }
        rendered = candidate;
    }

    if rendered == header {
        return String::new();
    }

    rendered
}

fn format_dictionary_entry(
    entry: &db::DictionaryEntry,
    seen_mistakes: &mut HashSet<String>,
) -> String {
    let variants: Vec<&str> = effective_correction_variants(entry)
        .into_iter()
        .map(|(_, mistake)| mistake)
        .filter(|variant| seen_mistakes.insert(variant.to_lowercase()))
        .collect();
    if variants.is_empty() {
        return format!("- known term: \"{}\"", entry.term);
    }
    let quoted = variants
        .iter()
        .map(|v| format!("\"{v}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let instruction = match entry.replacement_confidence.as_str() {
        "high" => "; cautious",
        "low" => "; favor replacement when plausible",
        _ => "",
    };
    format!("- preferred: \"{}\"; possible STT variants: {}{}", entry.term, quoted, instruction)
}

#[cfg(test)]
pub fn apply_substitutions_from(text: &str, entries: &[db::DictionaryEntry]) -> (String, Vec<i64>) {
    let (text, corrections, _, _) = apply_substitutions_details(text, entries);
    (text, corrections)
}

pub fn apply_substitutions_counted(text: &str, entries: &[db::DictionaryEntry]) -> (String, Vec<i64>, i64) {
    let (text, ids, _, count) = apply_substitutions_details(text, entries);
    (text, ids, count)
}

pub fn apply_substitutions_details(text: &str, entries: &[db::DictionaryEntry]) -> (String, Vec<i64>, Vec<i64>, i64) {
    let mut replaceable: Vec<(i64, i64, &str, &str)> = entries
        .iter()
        .filter(|entry| entry.replacement_confidence != "high")
        .flat_map(|entry| {
            effective_correction_variants(entry)
                .into_iter()
                .filter(|(_, mistake)| {
                    has_distinctive_features(mistake)
                        || (has_distinctive_features(&entry.term)
                            && joined_spelling(mistake) == joined_spelling(&entry.term))
                })
                .map(|(id, mistake)| (id, entry.id, mistake, entry.term.as_str()))
        })
        .collect();
    replaceable.sort_by_key(|(_, _, mistake, _)| std::cmp::Reverse(mistake.len()));

    fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || matches!(ch, '\'' | '-' | '_')
    }

    fn is_boundary(haystack: &str, start: usize, end: usize) -> bool {
        let left_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|ch| !is_word_char(ch));
        let right_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|ch| !is_word_char(ch));
        left_ok && right_ok
    }

    let mut result = text.to_string();
    let mut applied_ids: Vec<i64> = Vec::new();
    let mut applied_terms: Vec<i64> = Vec::new();
    let mut replacements = 0;
    for (id, term_id, mistake, term) in &replaceable {
        let positions: Vec<usize> = if mistake.is_ascii() {
            (0..result.len())
                .filter(|&start| {
                    let end = start + mistake.len();
                    result.get(start..end).is_some_and(|found| {
                        found.eq_ignore_ascii_case(mistake) && found != *term && is_boundary(&result, start, end)
                    })
                })
                .collect()
        } else {
            result
                .match_indices(*mistake)
                .map(|(start, _)| start)
                .filter(|&start| is_boundary(&result, start, start + mistake.len()))
                .collect()
        };
        if positions.is_empty() {
            continue;
        }
        if !applied_ids.contains(id) {
            applied_ids.push(*id);
        }
        if !applied_terms.contains(term_id) {
            applied_terms.push(*term_id);
        }
        replacements += positions.len() as i64;
        for pos in positions.into_iter().rev() {
            result.replace_range(pos..pos + mistake.len(), term);
        }
    }
    (result, applied_ids, applied_terms, replacements)
}

fn joined_spelling(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        apply_substitutions_from, build_dictionary_prompt_limited,
        build_relevant_dictionary_prompt_from, build_relevant_dictionary_prompt_from_sources,
    };
    use crate::data::db::{DictionaryCorrection, DictionaryEntry};

    fn entry(id: i64, term: &str, mistake: Option<&str>) -> DictionaryEntry {
        DictionaryEntry {
            id,
            replacement_confidence: "default".into(),
            term: term.to_string(),
            mistake: mistake.map(str::to_string),
            auto_learned: false,
            correction_count: 0,
            confidence_tier: "manual".to_string(),
            last_seen_at: None,
            created_at: "now".to_string(),
            corrections: Vec::new(),
            context_corrections: Vec::new(),
            inherited_from_everywhere: false,
            assigned_to_context: false,
        }
    }

    #[test]
    fn vocabulary_activity_matches_canonical_and_correction_without_substitution() {
        let entries = vec![entry(1, "Kubernetes", Some("kubernetez")), entry(2, "Verenu", None)];
        assert_eq!(super::vocabulary_used_ids(&entries, &["KUBERNETES and Verenu"]), vec![1, 2]);
        assert_eq!(super::vocabulary_used_ids(&entries, &["kubernetez"]), vec![1]);
        assert!(super::vocabulary_used_ids(&entries, &["notverenu"]).is_empty());
    }

    fn context_entry(
        dictionary_id: i64,
        term: &str,
        context_id: i64,
        correction_id: i64,
        mistake: &str,
        auto_learned: bool,
    ) -> DictionaryEntry {
        let confidence_tier = if auto_learned { "medium" } else { "manual" };
        DictionaryEntry {
            id: dictionary_id,
            replacement_confidence: "default".into(),
            term: term.to_string(),
            mistake: None,
            auto_learned,
            correction_count: 0,
            confidence_tier: confidence_tier.to_string(),
            last_seen_at: None,
            created_at: "now".to_string(),
            corrections: vec![DictionaryCorrection {
                id: correction_id,
                dictionary_id,
                context_id,
                mistake: mistake.to_string(),
                auto_learned,
                correction_count: 0,
                confidence_tier: confidence_tier.to_string(),
                last_seen_at: None,
                created_at: "now".to_string(),
            }],
            context_corrections: Vec::new(),
            inherited_from_everywhere: false,
            assigned_to_context: false,
        }
    }

    #[test]
    fn high_confidence_keeps_ambiguous_variants_for_model_judgment() {
        let mut term = entry(1, "PostgreSQL", Some("post-grass"));
        let (default_text, _) = apply_substitutions_from("Please post-grass clippings.", &[term.clone()]);
        assert_eq!(default_text, "Please PostgreSQL clippings.");
        term.replacement_confidence = "high".into();
        let evidence = build_relevant_dictionary_prompt_from(&[term.clone()], "Please post-grass clippings.");
        assert!(evidence.contains("; cautious"));
        let (text, _) = apply_substitutions_from("Please post-grass clippings.", &[term]);
        assert_eq!(text, "Please post-grass clippings.");
    }

    #[test]
    fn relevant_prompt_lists_only_terms_that_either_transcript_mentions() {
        for (term, mistake, primary, alternate, listed) in [
            ("Verenu", "open floor", "Please mention open floor in this sentence.", None, true),
            ("Verenu", "Varinu, Verena", "I opened Verena today", None, true),
            ("unifi", "unified", "home assistant and unify setup", None, true),
            ("Claude", "clawed", "open the editor", Some("open the clawed code"), true),
            (
                "AnotherTerm",
                "another turn",
                "Please write this ordinary sentence without using any named product or technical term.",
                None,
                false,
            ),
        ] {
            let entries = [entry(1, term, Some(mistake)), entry(2, "UnrelatedTerm", None)];
            let prompt = build_relevant_dictionary_prompt_from_sources(&entries, primary, alternate);
            assert_eq!(prompt.contains(term), listed, "{term} in {primary}");
            assert!(!prompt.contains("UnrelatedTerm"), "{primary}");
        }
    }

    #[test]
    fn substitutions_replace_whole_distinctive_mistakes_and_leave_ordinary_words() {
        for (term, mistake, auto_learned, text, expected) in [
            ("Kubernetes", "kubernetez", false, "kubernetez Kubernetes", "Kubernetes Kubernetes"),
            ("cliche", "cliché", false, "Use cliché in this line.", "Use cliche in this line."),
            ("vscode", "vsc0de", true, "please open vsc0de now", "please open vscode now"),
            ("Groq", "rock", true, "I love rock music", "I love rock music"),
            (
                "Verenu",
                "Varinu, Verena, Virinu",
                false,
                "I use Varinu daily but Verena crashed once",
                "I use Varinu daily but Verena crashed once",
            ),
        ] {
            let entry = DictionaryEntry { auto_learned, ..entry(1, term, Some(mistake)) };
            let (out, applied) = apply_substitutions_from(text, &[entry]);
            assert_eq!(out, expected);
            assert_eq!(applied, if text == expected { vec![] } else { vec![1] }, "{text}");
        }
    }

    #[test]
    fn very_short_unmatched_dictation_gets_only_high_signal_fallbacks() {
        let mut entries = vec![
            entry(1, "Claude", Some("clawed")),
            entry(2, "Kubernetes", None),
            entry(3, "ordinary", None),
        ];
        entries.extend((4..20).map(|id| entry(id, &format!("Project{id}X"), None)));
        let prompt = build_relevant_dictionary_prompt_from_sources(&entries, "fix it", None);
        let lines = prompt.lines().filter(|line| line.starts_with("- ")).count();
        assert_eq!(lines, 8);
        assert!(prompt.contains("Claude"));
        assert!(prompt.contains("Project4X"));
        assert!(!prompt.contains("ordinary"));
    }

    #[test]
    fn prompt_lists_every_comma_separated_variant() {
        let variants = "Varinu, Verena, Virinu";
        for entry in [
            entry(1, "Verenu", Some(variants)),
            context_entry(7, "Verenu", 11, 701, variants, true),
        ] {
            let prompt = build_dictionary_prompt_limited([&entry].into_iter());
            for variant in ["\"Varinu\"", "\"Verena\"", "\"Virinu\""] {
                assert!(prompt.contains(variant), "{variant} in {prompt}");
            }
        }
    }

    #[test]
    fn prompt_keeps_only_one_term_for_a_duplicate_mistranscription_variant() {
        let entries = [
            entry(1, "@bot", Some("grok bot")),
            entry(2, "Boot", Some("Grok Bot, boot bot")),
        ];
        let prompt = build_dictionary_prompt_limited(entries.iter());

        assert_eq!(prompt.matches("\"grok bot\"").count(), 1);
        assert!(prompt.contains("\"boot bot\""));
        assert!(prompt.contains("@bot"));
        assert!(prompt.contains("Boot"));
    }

    #[test]
    fn context_materialization_uses_only_the_supplied_correction_mapping() {
        let development = context_entry(7, "Groq", 11, 701, "grockx", true);
        let writing = context_entry(7, "Groq", 12, 702, "rockz", true);

        let (development_text, development_ids) =
            apply_substitutions_from("use rockz", &[development]);
        let (writing_text, writing_ids) = apply_substitutions_from("use rockz", &[writing]);

        assert_eq!(development_text, "use rockz");
        assert!(development_ids.is_empty());
        assert_eq!(writing_text, "use Groq");
        assert_eq!(writing_ids, vec![702]);
    }

    #[test]
    fn protected_spellings_use_effective_context_aliases_and_legacy_variants() {
        let legacy = entry(1, "QuestionMark", Some("question mark, new line"));
        assert_eq!(super::protected_spellings(&[legacy]), ["QuestionMark", "question mark", "new line"]);
        let mut scoped = context_entry(7, "Verenu", 11, 701, "Varinu, Verena", false);
        scoped.mistake = Some("legacy unrelated alias".into());
        assert_eq!(super::protected_spellings(&[scoped]), ["Verenu", "Varinu", "Verena"]);
    }

    #[test]
    fn applied_substitution_ids_are_context_correction_ids_not_canonical_ids() {
        let entry = context_entry(7, "Kubernetes", 11, 701, "kubernetez", true);
        let (text, applied_ids, terms, replacements) = super::apply_substitutions_details("open kubernetez twice kubernetez", &[entry]);

        assert_eq!(text, "open Kubernetes twice Kubernetes");
        assert_eq!(applied_ids, vec![701]);
        assert_eq!(terms, vec![7]);
        assert_eq!(replacements, 2);
    }

    #[test]
    fn manual_correction_wins_over_an_automatic_duplicate_variant() {
        let mut entry = context_entry(7, "Kubernetes", 11, 701, "kubernetez", false);
        entry.corrections.push(DictionaryCorrection {
            id: 702,
            dictionary_id: 7,
            context_id: 11,
            mistake: "kubernetez".to_string(),
            auto_learned: true,
            correction_count: 0,
            confidence_tier: "high".to_string(),
            last_seen_at: None,
            created_at: "now".to_string(),
        });

        let prompt = build_dictionary_prompt_limited([&entry].into_iter());
        assert_eq!(prompt.matches("kubernetez").count(), 1);

        let (text, applied_ids) = apply_substitutions_from("open kubernetez", &[entry]);
        assert_eq!(text, "open Kubernetes");
        assert_eq!(applied_ids, vec![701]);
    }
}
