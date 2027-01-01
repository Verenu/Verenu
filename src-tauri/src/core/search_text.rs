//! Turns a finished dictation into what a person would type into a search box.
//!
//! Speech models and cleanup write sentences: a capital at the start, commas, a period or question mark at the end. A
//! search wants the words alone. This runs after cleanup, in plain code, so that the result is the same with every
//! model and with cleanup off. It takes away marks and sentence capitals and never adds or reorders words.
use crate::core::insertion;

/// What the decision needs besides the text.
#[derive(Clone, Copy, Debug)]
pub struct Spoken<'a> {
    /// The transcript before cleanup. A mark that was asked for by name ("question mark") stays.
    pub transcript: &'a str,
    /// Vocabulary, snippet texts, and the pasted clipboard. They stay exactly as they are.
    pub verbatim: &'a [String],
    /// The dictation language from the settings, or "auto".
    pub language: &'a str,
    /// False when everything is in capitals on purpose.
    pub lower_sentence_starts: bool,
}

/// Marks that only structure a sentence. Colons, dashes, quotes and brackets stay, because they can be part of a
/// query ("kind:music", "C:", an exact phrase).
const MARKS: &str = ".,!?…;。、，．！？；؟،؛।॥";
/// Scripts without spaces, whose marks also do the work of one.
const WIDE_MARKS: &str = "。、，．！？；";
const SENTENCE_ENDS: &str = ".!?…。．！？؟।॥";
const CLOSERS: &str = "\"'”’»)]}」』）】›“‘";

/// What the marks are called when somebody says them.
const NAMES: &[(char, &[&str])] = &[
    ('.', &["period", "full stop", "dot", "punkt", "point", "punto", "ponto", "ponto final", "punt", "kropka", "точка", "крапка"]),
    (',', &["comma", "komma", "virgule", "coma", "virgola", "vírgula", "przecinek", "запятая", "кома"]),
    ('?', &[
        "question mark", "fragezeichen", "point d interrogation", "signo de interrogación", "interrogación",
        "punto interrogativo", "punto di domanda", "ponto de interrogação", "interrogação", "vraagteken", "znak zapytania",
        "pytajnik", "вопросительный знак", "знак вопроса", "знак питання", "frågetecken", "spørgsmålstegn",
    ]),
    ('!', &[
        "exclamation mark", "exclamation point", "ausrufezeichen", "point d exclamation", "signo de exclamación",
        "exclamación", "punto esclamativo", "ponto de exclamação", "exclamação", "uitroepteken", "wykrzyknik",
        "восклицательный знак", "знак оклику", "utropstecken", "udråbstegn",
    ]),
    (';', &["semicolon", "semikolon", "strichpunkt", "point virgule", "punto y coma", "punto e virgola", "ponto e vírgula", "puntkomma", "średnik", "точка с запятой"]),
    ('…', &["ellipsis", "dot dot dot", "points de suspension", "puntos suspensivos", "auslassungspunkte"]),
];

/// Abbreviations that keep their period in front of another word: "Dr. House", "St. Louis".
const ABBREVIATIONS: &str = "dr mr mrs ms prof sr jr st vs mt ft approx dept fig inc ltd co corp nr bzw ca str hr fr mme mlle sra dra ud av rep sen gov gen lt col sgt";

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Byte ranges of the verbatim texts, where they stand as whole words.
fn kept_ranges(text: &str, verbatim: &[String]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    for term in verbatim.iter().map(|term| term.trim()).filter(|term| !term.is_empty()) {
        for (start, found) in text.match_indices(term) {
            let end = start + found.len();
            let inside = |outer: Option<char>, inner: Option<char>| {
                outer.is_some_and(char::is_alphanumeric) && inner.is_some_and(char::is_alphanumeric)
            };
            if !inside(text[..start].chars().next_back(), found.chars().next())
                && !inside(text[end..].chars().next(), found.chars().next_back())
            {
                ranges.push((start, end));
            }
        }
    }
    ranges
}

struct Request {
    transcript: Vec<String>,
}

impl Request {
    /// Did the user say the name of `mark` between these two pieces of the text?
    fn is_for(&self, mark: char, before: &str, after: &str) -> bool {
        let Some((_, names)) = NAMES.iter().find(|(known, _)| *known == mark) else { return false };
        // The closest words are enough, and a long text stays quick.
        let near = |text: &str, end: bool| {
            let window: String = if end {
                let skip = text.chars().count().saturating_sub(80);
                text.chars().skip(skip).collect()
            } else {
                text.chars().take(80).collect()
            };
            tokens(&window)
        };
        let (before, after) = (near(before, true), near(after, false));
        names.iter().any(|name| {
            let name: Vec<String> = name.split(' ').map(str::to_string).collect();
            // "What is a question mark?" is about the mark.
            if before.ends_with(&name) {
                return false;
            }
            self.transcript.windows(name.len()).enumerate().any(|(at, said)| {
                said == name
                    && (at > 0 && before.last() == Some(&self.transcript[at - 1])
                        || match (self.transcript.get(at + name.len()), after.first()) {
                            (None, None) => true,
                            (Some(said), Some(written)) => said == written,
                            _ => false,
                        })
            })
        })
    }
}

/// "U.S", "a.m", "e.g", "Ph.D": the last period belongs to the word.
fn is_dotted_acronym(word: &str) -> bool {
    word.eq_ignore_ascii_case("ph.d")
        || word.contains('.')
            && word.split('.').all(|part| part.chars().count() == 1 && part.chars().all(char::is_alphabetic))
}

fn period_belongs_to_word(before: &str, after: &str, numbers_order: bool) -> bool {
    let word = before
        .rsplit(|c: char| c.is_whitespace() || "\"'“‘«([{¿¡".contains(c))
        .next()
        .unwrap_or("");
    if is_dotted_acronym(word) {
        return true;
    }
    let Some(next) = after.trim_start().chars().next() else { return false };
    if after.contains('\n') && after.trim_start_matches([' ', '\t']).starts_with('\n') {
        return false;
    }
    let low = word.to_lowercase();
    let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase) && word != "I";
    ABBREVIATIONS.split(' ').any(|known| known == low)
        || low == "no" && next.is_ascii_digit()
        || initial && next.is_uppercase()
        // "3. Oktober", "1. FC Köln"
        || numbers_order && !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()) && next.is_alphabetic()
}

/// Languages that write "3rd" as "3.".
const ORDINAL_PERIOD: &[&str] = &["de", "da", "cs", "pl", "tr", "no", "fi", "hu"];

pub fn for_search(text: &str, spoken: &Spoken) -> String {
    // A snippet on its own, or a vocabulary term.
    if spoken.verbatim.iter().any(|term| !term.trim().is_empty() && term.trim() == text.trim()) {
        return text.trim().to_string();
    }
    let text = text.trim();
    let kept = kept_ranges(text, spoken.verbatim);
    let is_kept = |at: usize| kept.iter().any(|(start, end)| (*start..*end).contains(&at));
    let request = Request { transcript: tokens(spoken.transcript) };
    let language = insertion::language_of(text, spoken.language);
    let numbers_order = ORDINAL_PERIOD.contains(&language);

    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |i: usize| chars.get(i).map_or(text.len(), |(at, _)| *at);
    let mut out = String::with_capacity(text.len());
    // Where a sentence started, in `out`.
    let mut starts = Vec::new();
    let mut sentence_starts = true;
    // A search has one line, so a list loses its bullets.
    let bullet = |i: usize| {
        chars.get(i).is_some_and(|(at, c)| matches!(c, '-' | '•' | '*') && !is_kept(*at))
            && chars.get(i + 1).is_some_and(|(_, c)| *c == ' ')
    };
    let mut i = if text.contains('\n') && bullet(0) { 2 } else { 0 };
    while i < chars.len() {
        let (offset, c) = chars[i];
        if is_kept(offset) {
            out.push(c);
            sentence_starts = false;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            let from = i;
            while i < chars.len() && chars[i].1.is_whitespace() && !is_kept(chars[i].0) {
                i += 1;
            }
            // French puts a space in front of its marks.
            let narrow = chars[from..i].iter().any(|(_, c)| matches!(c, '\u{a0}' | '\u{202f}'));
            if (language == "fr" || narrow) && chars.get(i).is_some_and(|(at, c)| "?!;".contains(*c) && !is_kept(*at)) {
                let mut end = i;
                while chars.get(end).is_some_and(|(_, c)| MARKS.contains(*c)) {
                    end += 1;
                }
                let stands_apart = chars.get(end).is_none_or(|(_, c)| c.is_whitespace() || CLOSERS.contains(*c));
                let (before, after) = (&text[..chars[from].0], &text[at(end)..]);
                if stands_apart && !chars[i..end].iter().any(|(_, mark)| request.is_for(*mark, before, after)) {
                    continue;
                }
            }
            let broke = chars[from..i].iter().any(|(_, c)| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'));
            if broke {
                sentence_starts = true;
            }
            if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            if broke && bullet(i) {
                i += 2;
            }
            continue;
        }
        if matches!(c, '¿' | '¡') && chars.get(i + 1).is_some_and(|(_, next)| next.is_alphanumeric()) {
            sentence_starts = true;
            i += 1;
            continue;
        }
        if MARKS.contains(c) {
            let from = i;
            while i < chars.len() && MARKS.contains(chars[i].1) && !is_kept(chars[i].0) {
                i += 1;
            }
            let (before, after) = (&text[..offset], &text[at(i)..]);
            let next = after.chars().next();
            let run: Vec<char> = chars[from..i].iter().map(|(_, c)| *c).collect();
            let wide = run.iter().any(|c| WIDE_MARKS.contains(*c));
            let french = (language == "fr" || before.ends_with(['\u{a0}', '\u{202f}'])) && "?!;".contains(c);
            let behind_a_word = before.chars().next_back().is_some_and(|c| !c.is_whitespace()) || french;
            let before_a_gap = next.is_none_or(|c| c.is_whitespace() || CLOSERS.contains(c) || is_kept(at(i)));
            let structures = behind_a_word && (before_a_gap || wide);
            if !structures || run == ['.'] && period_belongs_to_word(before, after, numbers_order) {
                out.extend(&run);
                sentence_starts = false;
                continue;
            }
            let asked: String = run.iter().filter(|mark| request.is_for(**mark, before, after)).collect();
            out.push_str(&asked);
            if run.iter().any(|c| SENTENCE_ENDS.contains(*c)) {
                sentence_starts = true;
            }
            if wide && next.is_some_and(|c| !c.is_whitespace() && !CLOSERS.contains(c)) {
                out.push(' ');
            }
            continue;
        }
        if sentence_starts && c.is_alphanumeric() {
            starts.push(out.len());
            sentence_starts = false;
        }
        out.push(c);
        i += 1;
    }
    out.truncate(out.trim_end().len());
    if spoken.lower_sentence_starts {
        for start in starts.into_iter().rev() {
            // A word in quotes, or with a symbol in front of it, is not there because a sentence starts.
            if out[..start].ends_with(|c: char| !c.is_whitespace()) {
                continue;
            }
            let rest = insertion::without_sentence_capital(&out[start..], language);
            out.replace_range(start.., &rest);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(text: &str, transcript: &str, verbatim: &[&str], language: &str) -> String {
        let verbatim: Vec<String> = verbatim.iter().map(|term| term.to_string()).collect();
        let spoken = Spoken { transcript, verbatim: &verbatim, language, lower_sentence_starts: true };
        for_search(text, &spoken)
    }

    fn check(language: &str, cases: &[(&str, &str)]) {
        for (text, wanted) in cases {
            assert_eq!(with(text, text, &[], language), *wanted, "{language}: {text}");
            assert_eq!(with(wanted, text, &[], language), *wanted, "stays the same: {wanted}");
        }
    }

    #[test]
    fn a_sentence_becomes_a_query() {
        check("en", &[
            ("Weather in Paris tomorrow.", "weather in Paris tomorrow"),
            ("What is the weather in Paris?", "what is the weather in Paris"),
            ("How tall is the Eiffel Tower?", "how tall is the Eiffel Tower"),
            ("Open settings.", "open settings"),
            ("Map of Berlin.", "map of Berlin"),
            ("Cheap, quiet, and light laptops.", "cheap quiet and light laptops"),
            ("Wait, what? No way!", "wait what no way"),
            ("Show me flights to Rome. The cheapest ones...", "show me flights to Rome the cheapest ones"),
            ("Is it open now?!", "is it open now"),
            ("Recipes for two; quick ones.", "recipes for two quick ones"),
            ("Milk and eggs.\n", "milk and eggs"),
            ("First line.\nSecond line.", "first line second line"),
            ("- Milk\n- Eggs", "milk eggs"),
            ("", ""),
            ("?", "?"),
        ]);
    }

    #[test]
    fn marks_inside_words_and_names_stay() {
        check("en", &[
            ("How do I update node.js?", "how do I update node.js"),
            ("Node.js.", "Node.js"),
            ("C++ vector examples.", "C++ vector examples"),
            ("What's new in C++?", "what's new in C++"),
            ("C# tutorials.", "C# tutorials"),
            (".NET 8 download.", ".NET 8 download"),
            ("Python 3.5 release notes.", "Python 3.5 release notes"),
            ("AT&T store near me.", "AT&T store near me"),
            ("The mail from jane.doe@example.com.", "the mail from jane.doe@example.com"),
            ("Open report_final.v2.pdf.", "open report_final.v2.pdf"),
            ("https://example.com/watch?v=a,b!c.", "https://example.com/watch?v=a,b!c"),
            ("example.com", "example.com"),
            ("1,000.50 dollars in euros.", "1,000.50 dollars in euros"),
            ("Files in C:\\Users, please.", "files in C:\\Users please"),
            ("Don't Look Up cast.", "don't Look Up cast"),
            ("Rock 'n' roll.", "rock 'n' roll"),
            ("It's 12:30.", "it's 12:30"),
            ("kind:music.", "kind:music"),
            ("*.pdf", "*.pdf"),
        ]);
    }

    #[test]
    fn acronyms_and_abbreviations_keep_their_periods() {
        check("en", &[
            ("The U.S. open results.", "the U.S. open results"),
            ("Population of the U.S.", "population of the U.S."),
            ("Flights at 9 a.m.", "flights at 9 a.m."),
            ("Dr. House season 2.", "Dr. House season 2"),
            ("Hotels in St. Louis.", "hotels in St. Louis"),
            ("Books by J. K. Rowling.", "books by J. K. Rowling"),
            ("Mambo No. 5.", "Mambo No. 5"),
            ("NASA launch.", "NASA launch"),
        ]);
    }

    #[test]
    fn names_keep_their_capital_at_the_start() {
        check("en", &[
            ("Paris hotels.", "Paris hotels"),
            ("Will Smith movies.", "Will Smith movies"),
            ("Apple", "Apple"),
            ("iPhone 15 case.", "iPhone 15 case"),
            ("I need a plumber.", "I need a plumber"),
            ("GitHub status.", "GitHub status"),
        ]);
    }

    #[test]
    fn quotes_and_brackets_stay() {
        check("en", &[
            ("\"To be or not to be.\"", "\"To be or not to be\""),
            ("Who said \"I have a dream\"?", "who said \"I have a dream\""),
            ("Paris (the movie).", "Paris (the movie)"),
        ]);
    }

    #[test]
    fn a_mark_that_was_asked_for_by_name_stays() {
        for (transcript, text, language, wanted) in [
            ("what is love question mark", "What is love?", "en", "what is love?"),
            ("hello comma world", "Hello, world.", "en", "hello, world"),
            ("yahoo exclamation point finance", "Yahoo! Finance.", "en", "Yahoo! finance"),
            ("the end period", "The end.", "en", "the end."),
            ("was ist das fragezeichen", "Was ist das?", "de", "was ist das?"),
            ("c'est quoi point d'interrogation", "C'est quoi ?", "fr", "c'est quoi ?"),
            ("что это вопросительный знак", "Что это?", "ru", "что это?"),
            // These are about the mark.
            ("What is a question mark?", "What is a question mark?", "en", "what is a question mark"),
            ("Victorian period.", "Victorian period.", "en", "Victorian period"),
            ("Oxford comma rules.", "Oxford comma, rules.", "en", "Oxford comma rules"),
        ] {
            assert_eq!(with(text, transcript, &[], language), wanted, "{transcript}");
        }
    }

    #[test]
    fn snippets_and_vocabulary_come_out_as_written() {
        let address = "Jane Doe, 12 Main St., Springfield.";
        assert_eq!(with(address, "my address", &[address], "en"), address);
        assert_eq!(
            with(&format!("Map of {address}"), "Map of my address", &[address], "en"),
            format!("map of {address}")
        );
        assert_eq!(with("Yahoo! stock price.", "", &["Yahoo!"], "en"), "Yahoo! stock price");
        assert_eq!(with("Panic! at the Disco.", "", &["Panic! at the Disco"], "en"), "Panic! at the Disco");
        assert_eq!(with("Open settings.", "", &["Open"], "en"), "Open settings");
        // A term inside another word is not the term.
        assert_eq!(with("Opening hours.", "", &["Open"], "en"), "opening hours");
    }

    #[test]
    fn capitals_on_purpose_stay() {
        let spoken = Spoken { transcript: "", verbatim: &[], language: "en", lower_sentence_starts: false };
        assert_eq!(for_search("A WEATHER MAP.", &spoken), "A WEATHER MAP");
    }

    #[test]
    fn other_languages() {
        check("de", &[
            ("Wie wird das Wetter in Berlin?", "wie wird das Wetter in Berlin"),
            ("Rezepte für Kuchen, schnell und einfach.", "Rezepte für Kuchen schnell und einfach"),
            ("Was ist am 3. Oktober?", "was ist am 3. Oktober"),
            ("Öffnungszeiten.", "Öffnungszeiten"),
        ]);
        check("fr", &[
            ("Quel temps fait-il à Lyon ?", "quel temps fait-il à Lyon"),
            ("Où est la gare\u{a0}?", "où est la gare"),
            ("L'heure à Tokyo.", "l'heure à Tokyo"),
            ("Comment faire des crêpes, sans lait ?", "comment faire des crêpes sans lait"),
        ]);
        check("es", &[
            ("¿Dónde está la estación?", "dónde está la estación"),
            ("¡Qué bien! ¿Cuándo es?", "qué bien cuándo es"),
        ]);
        check("it", &[("Come si fa la pizza?", "come si fa la pizza")]);
        check("pt", &[("Como fazer pão, sem forno?", "como fazer pão sem forno")]);
        check("nl", &[("Wat is het weer in Utrecht?", "wat is het weer in Utrecht")]);
        check("pl", &[("Jak dojechać do Krakowa?", "jak dojechać do Krakowa")]);
        check("ru", &[("Какая погода в Москве?", "какая погода в Москве")]);
        check("ja", &[("明日の天気は？", "明日の天気は"), ("東京、大阪。", "東京 大阪")]);
        check("zh", &[("今天天气怎么样？", "今天天气怎么样")]);
        check("ar", &[("ما هو الطقس، اليوم؟", "ما هو الطقس اليوم")]);
        check("hi", &[("आज मौसम कैसा है।", "आज मौसम कैसा है")]);
    }

    /// Words are never added, lost, or reordered, and odd input does not panic.
    #[test]
    fn only_marks_spaces_and_case_can_change() {
        const PARTS: &[&str] = &[
            "word", "Word", " ", "  ", "\n", ".", "...", "?", "!", ",", "¿", "。", "؟", "\"", "(", ")", "’", "3", "3.5",
            "node.js", "é", "e\u{301}", "👍", "日本", "İ", "ß", "\u{a0}", "- ", "", "I", "U.S.", ";", "…",
        ];
        let mut random = 0x9e37_79b9_7f4a_7c15_u64;
        let mut pick = |below: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random % below as u64) as usize
        };
        let letters = |text: &str| -> String {
            text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
        };
        for _ in 0..20_000 {
            let text: String = (0..pick(12)).map(|_| PARTS[pick(PARTS.len())]).collect();
            let language = ["auto", "en", "de", "fr", "tr", "ja"][pick(6)];
            let verbatim: &[&str] = if pick(3) == 0 { &["Word.", "3"] } else { &[] };
            let out = with(&text, "word question mark", verbatim, language);
            assert_eq!(letters(&out).replace(['ı', 'i'], ""), letters(&text).replace(['ı', 'i'], ""), "{text:?}");
            assert!(!out.ends_with(char::is_whitespace) && !out.contains('\n'), "{out:?}");
        }
    }
}
