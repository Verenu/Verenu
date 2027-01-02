pub fn has_distinctive_features(token: &str) -> bool {
    if !token.is_ascii() {
        return true;
    }
    if token.len() >= 4
        && token
            .chars()
            .any(|c| matches!(c.to_ascii_lowercase(), 'q' | 'x' | 'z'))
    {
        return true;
    }
    if token
        .chars()
        .any(|c| c.is_ascii_digit() || matches!(c, '\'' | '-' | '_'))
    {
        return true;
    }

    let uppercase_count = token.chars().filter(|c| c.is_uppercase()).count();
    uppercase_count > 1 || token.chars().skip(1).any(|c| c.is_uppercase())
}

pub fn tokenize_lower_alnum(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            if is_cjk_token_char(ch) {
                if !buf.is_empty() {
                    tokens.push(std::mem::take(&mut buf));
                }
                tokens.push(ch.to_string());
                continue;
            }
            buf.extend(ch.to_lowercase());
        } else if !buf.is_empty() {
            tokens.push(std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        tokens.push(buf);
    }
    tokens
}

fn is_cjk_token_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{3040}'..='\u{30ff}'
            | '\u{ac00}'..='\u{d7af}'
    )
}

pub fn strip_unspoken_em_dashes(raw: &str, cleaned: &str) -> String {
    const EM_DASH: char = '\u{2014}';
    if raw.contains(EM_DASH) || !cleaned.contains(EM_DASH) {
        return cleaned.to_string();
    }
    let parts: Vec<&str> = cleaned
        .split(EM_DASH)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let mut result = String::new();
    for part in parts {
        if !result.is_empty() {
            let prev_ends_with_punct = result
                .trim_end()
                .chars()
                .last()
                .is_some_and(|c| matches!(c, '.' | '!' | '?' | ',' | ';' | ':'));
            result.push_str(if prev_ends_with_punct { " " } else { ", " });
        }
        result.push_str(part);
    }
    result
}

const FILLER_HESITATION_WORDS: &[&str] = &[
    "um", "umm", "ummm", "uhm", "uh", "uhh", "uhhh", "erm", "err", "ah", "ahh",
];

fn is_filler_hesitation_word(word: &str) -> bool {
    FILLER_HESITATION_WORDS.contains(&word.to_lowercase().as_str())
}

enum FillerTok {
    Word(String),
    Other(String),
}

fn tokenize_words_and_other(text: &str) -> Vec<FillerTok> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    let mut in_word = false;
    for ch in text.chars() {
        if is_cjk_token_char(ch) {
            if !buf.is_empty() {
                let taken = std::mem::take(&mut buf);
                tokens.push(if in_word {
                    FillerTok::Word(taken)
                } else {
                    FillerTok::Other(taken)
                });
            }
            tokens.push(FillerTok::Word(ch.to_string()));
            in_word = false;
            continue;
        }
        let is_word_char = ch.is_alphabetic() || ch == '\'';
        if is_word_char != in_word && !buf.is_empty() {
            let taken = std::mem::take(&mut buf);
            tokens.push(if in_word {
                FillerTok::Word(taken)
            } else {
                FillerTok::Other(taken)
            });
        }
        in_word = is_word_char;
        buf.push(ch);
    }
    if !buf.is_empty() {
        tokens.push(if in_word {
            FillerTok::Word(buf)
        } else {
            FillerTok::Other(buf)
        });
    }
    tokens
}

const SENTENCE_END_CHARS: [char; 3] = ['.', '!', '?'];

fn merge_adjacent_separators(prev: &mut String, cur: &str) -> bool {
    let has_newline = prev.contains('\n') || cur.contains('\n');
    if let Some(end_char) = prev
        .chars()
        .chain(cur.chars())
        .find(|c| SENTENCE_END_CHARS.contains(c))
    {
        *prev = format!("{end_char}{}", if has_newline { '\n' } else { ' ' });
        return true;
    }
    let has_comma = prev.contains(',') || cur.contains(',');
    *prev = format!(
        "{}{}",
        if has_comma { "," } else { "" },
        if has_newline { '\n' } else { ' ' }
    );
    false
}

fn capitalize_first_char(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => word.to_string(),
    }
}

pub fn strip_filler_hesitations(text: &str) -> String {
    let tokens = tokenize_words_and_other(text);

    let mut drop = vec![false; tokens.len()];
    let mut removed_any = false;
    for (index, tok) in tokens.iter().enumerate() {
        if let FillerTok::Word(word) = tok {
            if is_filler_hesitation_word(word) {
                drop[index] = true;
                removed_any = true;
            }
        }
    }
    for index in 0..tokens.len().saturating_sub(2) {
        let is_you =
            matches!(&tokens[index], FillerTok::Word(word) if word.eq_ignore_ascii_case("you"));
        let is_know = matches!(&tokens[index + 2], FillerTok::Word(word) if word.eq_ignore_ascii_case("know"));
        if !is_you || !matches!(&tokens[index + 1], FillerTok::Other(_)) || !is_know {
            continue;
        }
        // Without a comma before it, "you know" can be the verb: "I'll let you know."
        let set_off = index > 0
            && matches!(&tokens[index - 1], FillerTok::Other(separator) if separator.contains(','));
        if !set_off {
            continue;
        }
        let after_know = index + 3;
        let next_word = match tokens.get(after_know) {
            None => Some(""),
            Some(FillerTok::Other(separator)) if separator.contains('?') => None,
            Some(FillerTok::Other(_)) => match tokens.get(after_know + 1) {
                Some(FillerTok::Word(word)) => Some(word.as_str()),
                _ => Some(""),
            },
            Some(FillerTok::Word(word)) => Some(word.as_str()),
        };
        let is_connector = next_word.is_some_and(|word| {
            matches!(
                word.to_ascii_lowercase().as_str(),
                "and" | "because" | "but" | "so" | "then"
            )
        });
        let end_of_sentence = next_word == Some("");
        if end_of_sentence || is_connector {
            drop[index] = true;
            drop[index + 1] = true;
            drop[index + 2] = true;
            removed_any = true;
        }
    }

    if !removed_any {
        return text.to_string();
    }

    join_kept(tokens, &drop, text.len())
}

fn join_kept(tokens: Vec<FillerTok>, drop: &[bool], capacity: usize) -> String {
    let kept: Vec<FillerTok> = tokens
        .into_iter()
        .enumerate()
        .filter_map(|(index, token)| (!drop[index]).then_some(token))
        .collect();

    let mut merged: Vec<FillerTok> = Vec::with_capacity(kept.len());
    let mut recapitalize_next_word = false;
    for tok in kept {
        if let (Some(FillerTok::Other(prev)), FillerTok::Other(cur)) = (merged.last_mut(), &tok) {
            recapitalize_next_word = merge_adjacent_separators(prev, cur);
            continue;
        }
        if recapitalize_next_word {
            if let FillerTok::Word(w) = &tok {
                merged.push(FillerTok::Word(capitalize_first_char(w)));
                recapitalize_next_word = false;
                continue;
            }
        }
        merged.push(tok);
    }

    let mut out = String::with_capacity(capacity);
    for tok in &merged {
        match tok {
            FillerTok::Word(w) => out.push_str(w),
            FillerTok::Other(s) => out.push_str(s),
        }
    }
    out.trim_matches([' ', ',']).to_string()
}

pub fn collapse_degenerate_word_runs(text: &str) -> String {
    const RUN_THRESHOLD: usize = 6;
    let tokens = tokenize_words_and_other(text);

    let word_positions: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter_map(|(i, t)| matches!(t, FillerTok::Word(_)).then_some(i))
        .collect();

    let mut drop = vec![false; tokens.len()];
    let mut any_dropped = false;
    let mut run_start = 0usize;
    while run_start < word_positions.len() {
        let first_word = match &tokens[word_positions[run_start]] {
            FillerTok::Word(w) => w.to_lowercase(),
            FillerTok::Other(_) => unreachable!("word_positions only indexes Word tokens"),
        };
        let mut run_end = run_start + 1;
        while run_end < word_positions.len() {
            let next_word = match &tokens[word_positions[run_end]] {
                FillerTok::Word(w) => w.to_lowercase(),
                FillerTok::Other(_) => unreachable!("word_positions only indexes Word tokens"),
            };
            // A number between repeats makes a list ("step 1, step 2"), not a stuck word.
            let numbered = tokens[word_positions[run_end - 1]..word_positions[run_end]]
                .iter()
                .any(|t| matches!(t, FillerTok::Other(s) if s.chars().any(char::is_numeric)));
            if next_word != first_word || numbered {
                break;
            }
            run_end += 1;
        }
        if run_end - run_start >= RUN_THRESHOLD {
            for &idx in &word_positions[run_start + 1..run_end] {
                drop[idx] = true;
            }
            any_dropped = true;
        }
        run_start = run_end;
    }

    if !any_dropped {
        return text.to_string();
    }

    join_kept(tokens, &drop, text.len())
}

pub fn is_number_word_token(token: &str) -> bool {
    matches!(
        token,
        "zero"
            | "one"
            | "two"
            | "three"
            | "four"
            | "five"
            | "six"
            | "seven"
            | "eight"
            | "nine"
            | "ten"
            | "eleven"
            | "twelve"
            | "thirteen"
            | "fourteen"
            | "fifteen"
            | "sixteen"
            | "seventeen"
            | "eighteen"
            | "nineteen"
            | "twenty"
            | "thirty"
            | "forty"
            | "fifty"
            | "sixty"
            | "seventy"
            | "eighty"
            | "ninety"
            | "hundred"
            | "thousand"
            | "million"
            | "billion"
            | "trillion"
            | "first"
            | "second"
            | "third"
            | "fourth"
            | "fifth"
            | "sixth"
            | "seventh"
            | "eighth"
            | "ninth"
            | "tenth"
            | "eleventh"
            | "twelfth"
            | "thirteenth"
            | "fourteenth"
            | "fifteenth"
            | "sixteenth"
            | "seventeenth"
            | "eighteenth"
            | "nineteenth"
            | "twentieth"
            | "thirtieth"
            | "fortieth"
            | "fiftieth"
            | "sixtieth"
            | "seventieth"
            | "eightieth"
            | "ninetieth"
            | "hundredth"
            | "thousandth"
            | "millionth"
            | "billionth"
            | "trillionth"
    )
}

#[cfg(test)]
mod tests {
    use super::{
        collapse_degenerate_word_runs, strip_filler_hesitations, strip_unspoken_em_dashes,
    };

    #[test]
    fn replaces_only_em_dashes_the_speaker_did_not_use() {
        for (raw, cleaned, expected) in [
            ("wait actually I changed my mind", "Wait\u{2014}actually, I changed my mind.", "Wait, actually, I changed my mind."),
            ("something", "Something\u{2014}", "Something"),
            ("my brother john called", "My brother\u{2014}John\u{2014}called.", "My brother, John, called."),
            (
                "the meeting\u{2014}if it happens\u{2014}is at noon",
                "The meeting\u{2014}if it happens\u{2014}is at noon.",
                "The meeting\u{2014}if it happens\u{2014}is at noon.",
            ),
            ("hello there", "Hello there.", "Hello there."),
        ] {
            assert_eq!(strip_unspoken_em_dashes(raw, cleaned), expected);
        }
    }

    #[test]
    fn strips_hesitations_and_their_orphaned_punctuation() {
        for (text, expected) in [
            ("Just have um basically sync users", "Just have basically sync users"),
            ("So uh I think, ah, we should go um now", "So I think, we should go now"),
            ("Um, I think we should leave", "I think we should leave"),
            ("There will be traffic, you know", "There will be traffic"),
            ("There will be traffic, you know, because it is raining", "There will be traffic, because it is raining"),
            ("Um, I'll let you know.", "I'll let you know."),
            ("That's it. Um, next point.\nNew line here.", "That's it. Next point.\nNew line here."),
        ] {
            assert_eq!(strip_filler_hesitations(text), expected);
        }
    }

    #[test]
    fn keeps_words_that_only_look_like_hesitations() {
        for text in [
            "The umbrella and the album are here",
            "I like pizza and things like that",
            "I'll let you know.",
            "I'll let you know. Then we can go.",
            "I'll let you know, but not today.",
            "Do you know",
            "It is later than you know because the clock stopped.",
            "You know the answer",
            "You know?",
            "Please let them know tomorrow",
            "This sentence has no hesitation words at all.",
        ] {
            assert_eq!(strip_filler_hesitations(text), text);
        }
    }

    #[test]
    fn collapses_stuck_word_runs() {
        for (text, expected) in [
            (
                "Make sure if you see any d d d d d d d d d dictation with this you tell me",
                "Make sure if you see any d dictation with this you tell me",
            ),
            ("啊啊啊啊啊啊", "啊"),
            ("the The the THE the the ok", "the ok"),
            ("no no no no no no no way that happened", "no way that happened"),
            ("that is so weird stop stop stop stop stop stop stop", "that is so weird stop"),
            ("go go go go go go left then stop stop stop stop stop stop right", "go left then stop right"),
        ] {
            assert_eq!(collapse_degenerate_word_runs(text), expected);
        }
    }

    #[test]
    fn keeps_short_runs_and_numbered_lists() {
        for text in [
            "the the the cat sat down",
            "This is a perfectly normal dictation with no repeats.",
            "step 1, step 2, step 3, step 4, step 5, step 6",
            "1 apple 2 apple 3 apple 4 apple 5 apple 6 apple",
            "Step 1\nStep 2\nStep 3\nStep 4\nStep 5\nStep 6",
        ] {
            assert_eq!(collapse_degenerate_word_runs(text), text);
        }
    }
}
