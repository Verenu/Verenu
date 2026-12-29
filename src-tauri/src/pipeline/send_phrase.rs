//! Finds the send phrase at the very end of a transcript and takes it out.
//!
//! This runs on the raw transcript, before cleanup, so no model can reword the phrase, keep it
//! or drop it. The phrase is the user's own text in any language, so nothing here knows a
//! language, except that "OK" and "okay" are the same word.

/// The text in front of the phrase, or `None` when the dictation does not end with it.
pub(super) fn strip(text: &str, phrase: &str) -> Option<String> {
    let phrase = Phrase::new(phrase)?;
    let mut rest = text;
    // People repeat it when they are not sure they were heard.
    while let Some(start) = phrase.start_in(rest) {
        rest = &rest[..start];
    }
    (rest.len() < text.len()).then(|| tidy_end(rest).to_owned())
}

/// The transcripts of one dictation without the phrase. The first one decides, because it is
/// the text that gets inserted. A second one that misheard the phrase would bring its words back.
pub(super) fn strip_transcripts(
    raw: String,
    alternate: Option<super::TranscriptCandidate>,
    cfg: &crate::data::store::PipelineConfig,
) -> (String, Option<super::TranscriptCandidate>, bool) {
    if !cfg.send_phrase_enabled {
        return (raw, alternate, false);
    }
    let Some(stripped) = strip(&raw, &cfg.send_phrase) else {
        return (raw, alternate, false);
    };
    let alternate = alternate.and_then(|mut candidate| {
        candidate.text = strip(&candidate.text, &cfg.send_phrase)?;
        Some(candidate)
    });
    (stripped, alternate, true)
}

struct Word {
    key: String,
    start: usize,
    end: usize,
}

struct Phrase {
    words: Vec<String>,
    /// Written without spaces between words, such as Japanese, Chinese or Thai.
    unspaced: bool,
}

impl Phrase {
    fn new(phrase: &str) -> Option<Self> {
        let words: Vec<String> = words(phrase).into_iter().map(|word| word.key).collect();
        (!words.is_empty()).then(|| Self {
            unspaced: phrase.chars().any(is_unspaced),
            words,
        })
    }

    /// Where the phrase starts, when it is the last thing in `text`.
    fn start_in(&self, text: &str) -> Option<usize> {
        let found = words(text);
        let (start, end) = if self.unspaced {
            let key = self.words.concat();
            let mut left = key.as_str();
            let mut start = None;
            for word in found.iter().rev() {
                if let Some(shorter) = left.strip_suffix(word.key.as_str()) {
                    left = shorter;
                    start = Some(word.start);
                } else {
                    // The phrase begins inside this run of characters.
                    word.key.ends_with(left).then_some(())?;
                    start = Some(start_of_suffix(&text[word.start..word.end], left)? + word.start);
                    left = "";
                }
                if left.is_empty() {
                    break;
                }
            }
            left.is_empty().then_some(())?;
            (start?, found.last()?.end)
        } else {
            let first = found.len().checked_sub(self.words.len())?;
            let tail = &found[first..];
            tail.iter()
                .zip(&self.words)
                .all(|(word, wanted)| word.key == *wanted)
                .then_some((tail[0].start, tail.last()?.end))?
        };
        // "Type “okay, send it”" is about the phrase.
        let quoted = text[..start].chars().next_back().is_some_and(is_quote)
            && text[end..].chars().any(is_quote);
        (!quoted).then_some(start)
    }
}

/// The byte where the last characters of `run` that spell `key` begin.
fn start_of_suffix(run: &str, key: &str) -> Option<usize> {
    run.char_indices()
        .map(|(at, _)| at)
        .find(|at| folded(&run[*at..]) == key)
}

fn words(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut open = false;
    for (start, ch) in text.char_indices() {
        // "Let's" and "lets" are the same word to a transcriber.
        if open && matches!(ch, '\'' | '’') {
            continue;
        }
        if !is_word_char(ch) {
            open = false;
            continue;
        }
        let end = start + ch.len_utf8();
        if !open {
            words.push(Word { key: String::new(), start, end });
            open = true;
        }
        if let Some(word) = words.last_mut() {
            word.key.push_str(&folded(ch.encode_utf8(&mut [0; 4])));
            word.end = end;
        }
    }
    let mut joined: Vec<Word> = Vec::with_capacity(words.len());
    for mut word in words {
        // "O.K." arrives as two words.
        if word.key == "k" && joined.last().is_some_and(|last| last.key == "o") {
            if let Some(last) = joined.last_mut() {
                last.key = "ok".into();
                last.end = word.end;
            }
            continue;
        }
        if matches!(word.key.as_str(), "okay" | "okey") {
            word.key = "ok".into();
        }
        joined.push(word);
    }
    joined
}

fn folded(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|ch| if ch == 'ς' { 'σ' } else { ch })
        .collect()
}

fn is_word_char(ch: char) -> bool {
    // Vowel signs and accents that stand on their own belong to the letter before them.
    ch.is_alphanumeric()
        || matches!(ch, '\u{300}'..='\u{36f}' | '\u{591}'..='\u{5c7}' | '\u{64b}'..='\u{65f}'
            | '\u{900}'..='\u{963}' | '\u{966}'..='\u{dff}' | '\u{e31}'..='\u{e4e}' | '\u{eb1}'..='\u{ecd}'
            | '\u{102b}'..='\u{103e}' | '\u{17b4}'..='\u{17d3}')
}

fn is_unspaced(ch: char) -> bool {
    matches!(ch, '\u{e00}'..='\u{eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

fn is_quote(ch: char) -> bool {
    matches!(ch, '"' | '“' | '”' | '„' | '«' | '»' | '‹' | '›' | '`' | '\'' | '‘' | '’' | '‚' | '「' | '」' | '『' | '』')
}

/// Takes off what led into the phrase: a comma, a dash, the dots of a pause or an opening quote.
/// The end of a sentence and a closing quote stay.
fn tidy_end(text: &str) -> &str {
    let mut rest = text.trim_end();
    loop {
        let shorter = rest
            .strip_suffix("...")
            .map(|rest| rest.trim_end_matches('.'))
            .or_else(|| {
                rest.strip_suffix([
                    ',', ';', ':', '-', '–', '—', '…', '(', '[', '“', '„', '‘', '‚', '「', '『',
                    '、', '，', '；', '：', '،', '؛', '¿', '¡',
                ])
            })
            .or_else(|| {
                // A straight quote opens when nothing or a space stands before it.
                rest.strip_suffix(['"', '\''])
                    .filter(|before| before.is_empty() || before.ends_with(char::is_whitespace))
            });
        let Some(shorter) = shorter else { return rest };
        rest = shorter.trim_end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT: &str = crate::data::store::DEFAULT_SEND_PHRASE;

    fn ends(text: &str, phrase: &str, rest: &str) {
        assert_eq!(strip(text, phrase).as_deref(), Some(rest), "{text:?} with {phrase:?}");
    }
    fn stays(text: &str, phrase: &str) {
        assert_eq!(strip(text, phrase), None, "{text:?} with {phrase:?}");
    }

    #[test]
    fn the_phrase_is_found_however_it_was_transcribed() {
        for said in [
            "okay, send it", "Okay, send it.", "OK send it", "Ok. Send it!", "O.K., send it", "O.K. Send it.",
            "OKAY SEND IT…", "okay... send it?", "Okay,\nsend it.", "okay – send   it .", "Okay, send it. Okay, send it.",
        ] {
            ends(&format!("See you at five. {said}"), DEFAULT, "See you at five.");
        }
        ends("See you at five. Okay, send it.", "OK send it", "See you at five.");
        ends("Let’s eat. Let's go.", "lets go", "Let’s eat.");
    }

    #[test]
    fn nothing_is_left_where_the_phrase_was() {
        for lead in [",", " -", " —", "–", "...", "…", ";", ":", ", ...", "", ", \""] {
            ends(&format!("See you at five{lead} okay, send it."), DEFAULT, "See you at five");
        }
        for end in [".", "!", "?", ")", ".\"", "\"", "”", "。"] {
            ends(&format!("See you at five{end} Okay, send it."), DEFAULT, &format!("See you at five{end}"));
        }
        ends("One\n\nTwo\n\nOkay, send it.", DEFAULT, "One\n\nTwo");
    }

    #[test]
    fn only_the_phrase_leaves_nothing() {
        for said in ["Okay, send it.", " ok send it ", "Okay, send it. OK, send it!"] {
            ends(said, DEFAULT, "");
        }
    }

    #[test]
    fn near_misses_are_ordinary_text() {
        for said in [
            "Okay, send it to Luke tomorrow.", "Okay, send it to Luke. Thanks.", "Send it.", "Okay, send.", "Okay, send them.",
            "Okay, sent it.", "Okay, send its", "Okay, resend it", "Tokay, send it", "Okay, send item", "Okay, please send it.",
            "Okay, send it, please.", "Okay, send it 2", "Bookok send it", "It send okay", "", "...",
            "Type \"okay, send it\".", "The phrase is “Okay, send it.”", "Er sagt „okay, send it“.", "Say 'okay, send it'",
        ] {
            stays(said, DEFAULT);
        }
        stays("Okay, send it.", "");
        stays("Okay, send it.", " ,. ");
    }

    #[test]
    fn a_phrase_in_the_middle_stays_when_the_end_is_taken() {
        ends("Okay, send it to Luke. Okay, send it.", DEFAULT, "Okay, send it to Luke.");
    }

    #[test]
    fn the_phrase_can_be_in_any_language() {
        ends("Bis morgen, abschicken.", "Abschicken", "Bis morgen");
        stays("Bitte nicht wegabschicken.", "Abschicken");
        ends("À demain. C’est bon, envoie !", "c'est bon envoie", "À demain.");
        ends("Hasta mañana. ¡Envíalo!", "envíalo", "Hasta mañana.");
        ends("До завтра, ОТПРАВЬ.", "отправь", "До завтра");
        ends("Θα έρθω. Στείλε τώρα στους φίλους", "ΣΤΕΊΛΕ ΤΏΡΑ ΣΤΟΥΣ ΦΊΛΟΥΣ", "Θα έρθω.");
        ends("कल मिलते हैं। अब भेज दो।", "अब भेज दो", "कल मिलते हैं।");
        ends("أراك غدا، أرسلها", "أرسلها", "أراك غدا");
        // Without spaces the phrase can follow the text directly.
        ends("明日行きます。送信して。", "送信して", "明日行きます。");
        ends("明日行きます送信して", "送信して", "明日行きます");
        ends("明日行きます、送信、して", "送信して", "明日行きます");
        ends("我明天去，发送吧", "发送吧", "我明天去");
        ends("เจอกันพรุ่งนี้ส่งเลย", "ส่งเลย", "เจอกันพรุ่งนี้");
        stays("送信してください", "送信して");
    }

    #[test]
    fn the_first_transcript_decides_and_a_misheard_second_one_is_dropped() {
        let mut cfg = crate::data::store::PipelineConfig {
            send_phrase_enabled: true,
            send_phrase: DEFAULT.into(),
            ..Default::default()
        };
        let second = |text: &str| Some(super::super::TranscriptCandidate {
            provider: "openai".into(), model: "synthetic".into(), text: text.into(),
        });
        let run = |raw: &str, other: &str, cfg: &_| {
            let (raw, other, send) = strip_transcripts(raw.into(), second(other), cfg);
            (raw, other.map(|other| other.text), send)
        };
        assert_eq!(run("At five, okay send it.", "At nine. OK, send it", &cfg), ("At five".into(), Some("At nine.".into()), true));
        assert_eq!(run("At five, okay send it.", "At five, okay sand it", &cfg), ("At five".into(), None, true));
        let kept = ("At five, okay sand it.".to_owned(), Some("At five, okay send it".to_owned()), false);
        assert_eq!(run("At five, okay sand it.", "At five, okay send it", &cfg), kept);
        cfg.send_phrase_enabled = false;
        assert!(!run("Okay, send it.", "Okay, send it.", &cfg).2);
    }
}
