//! What is this word, and may its first letter change? Pure functions over the lexicon and the closed lists.
use super::lang::{dangles, has, words, Lang, EN};

static LEXICON: &[u8] = include_bytes!("lexicon.bin");
const BLOCK: usize = 256;
/// An ordinary English word.
const WORD: u8 = 0x20;
/// Also seen as a capitalised name.
const NAME: u8 = 0x40;
/// An everyday word that people also use as a bare name (Will, Apple, May).
const PICK: u8 = 0x80;

/// Flags of a lowercase ASCII word, 0 when unknown. Layout: scripts/build-insertion-lexicon.py.
fn lookup(w: &str) -> u8 {
    let w = w.as_bytes();
    if w.is_empty() || w.len() > 31 || !w.iter().all(u8::is_ascii_lowercase) {
        return 0;
    }
    let starts_after = |b: usize| {
        let s = &LEXICON[b * BLOCK + 1..(b + 1) * BLOCK];
        let e = s.iter().position(|c| c & 128 != 0).unwrap_or(0);
        s[..=e]
            .iter()
            .map(|c| c & 127)
            .cmp(w.iter().copied())
            .is_gt()
    };
    let (mut lo, mut hi) = (0, LEXICON.len() / BLOCK);
    while hi - lo > 1 {
        let m = (lo + hi) / 2;
        if starts_after(m) {
            hi = m
        } else {
            lo = m
        }
    }
    let block = &LEXICON[lo * BLOCK..(lo + 1) * BLOCK];
    let (mut at, mut cur) = (0, [0u8; 64]);
    while at < BLOCK && block[at] != 0 {
        let (flags, mut n) = (block[at] & 0xE0, (block[at] & 31) as usize);
        loop {
            at += 1;
            cur[n] = block[at] & 127;
            n += 1;
            if block[at] & 128 != 0 {
                break;
            }
        }
        at += 1;
        if &cur[..n] == w {
            return flags;
        }
    }
    0
}
/// The lexicon plus regular word building: "reindexing" is ordinary because "index" is. Names never derive.
fn flags(w: &str) -> u8 {
    let f = lookup(w);
    if f != 0 || w.len() < 5 {
        return f;
    }
    let word = |s: &str| s.len() >= 3 && lookup(s) & WORD != 0;
    let stem = |w: &str| {
        [
            "s", "es", "ed", "d", "ing", "er", "ers", "ly", "ness", "able",
        ]
        .iter()
        .filter_map(|x| w.strip_suffix(x))
        .any(|s| {
            let b = s.as_bytes();
            word(s)
                || word(&format!("{s}e"))
                || (b.len() > 3
                    && b[b.len() - 1].is_ascii()
                    && b[b.len() - 1] == b[b.len() - 2]
                    && word(&s[..s.len() - 1]))
        })
    };
    let pre = [
        "un", "re", "pre", "non", "over", "out", "sub", "dis", "mis", "micro", "multi", "auto",
        "co", "de", "anti", "inter", "super",
    ];
    if stem(w)
        || pre
            .iter()
            .filter_map(|x| w.strip_prefix(x))
            .any(|s| s.len() >= 4 && (word(s) || stem(s)))
    {
        WORD
    } else {
        0
    }
}
pub fn is_english(w: &str) -> bool {
    w.len() > 1 && flags(w) != 0 || w == "a" || w == "i"
}

/// A word that is no name.
pub fn is_ordinary(w: &str) -> bool {
    flags(&lower_simple(before_apostrophe(w))) & WORD != 0
}

/// Lowercase without the stray combining dot of İ. Good for comparing, not for writing Turkish.
pub fn lower_simple(w: &str) -> String {
    w.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| *c != '\u{307}')
        .collect()
}
fn upper(c: char) -> bool {
    c.is_uppercase()
}
/// Scripts whose sentences start with a capital. Georgian maps to capitals too, but never uses them that way.
fn cased(c: char) -> bool {
    (c.is_lowercase() || c.is_uppercase()) && !('\u{10A0}'..='\u{10FF}').contains(&c)
}

/// The first word of the payload.
#[derive(Clone, Copy)]
pub struct Head<'a> {
    pub at: usize,
    pub token: &'a str,
    pub word: &'a str,
    pub rest: &'a str,
    pub quoted: bool,
}
const TAIL: &[char] = &[
    '.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '”', '’', '»', '…', '*', '\'', '。', '،',
    '؟', '“', ';',
];

/// Finds the first word behind opening quotes, brackets, Spanish ¿¡ or an emoji. None when the payload starts
/// with a number, a symbol, a list marker, a path, a mention ...: then there is no case to decide.
pub fn head(core: &str) -> Option<Head<'_>> {
    let mut at = 0;
    let (mut quoted, mut marked) = (false, false);
    for (i, c) in core.char_indices() {
        at = i;
        match c {
            '"' | '“' | '‘' | '„' | '«' | '「' | '\'' | '’' => quoted = true,
            '¿' | '¡' | '(' | '[' | '*' | '_' => marked = true,
            ' ' if i > 0 && marked && is_emoji_before(core, i) => {}
            c if is_emoji(c) => marked = true,
            _ => break,
        }
    }
    let mut t = &core[at..];
    // Dutch 's and 't are never capitals themselves; the word behind them is.
    if quoted && matches!(t.as_bytes(), [b's' | b't', b' ', ..]) {
        at += 2;
        t = &core[at..];
    }
    if !t.starts_with(cased) {
        return None;
    }
    let end = t.find(char::is_whitespace).unwrap_or(t.len());
    let token = &t[..end];
    let word = token.trim_end_matches(TAIL);
    let word = word.split(['—', '…', '"', '”']).next().unwrap_or(word);
    Some(Head {
        at,
        token,
        word,
        rest: &t[end..],
        quoted,
    })
}
fn is_emoji_before(core: &str, i: usize) -> bool {
    core[..i].chars().next_back().is_some_and(is_emoji)
}
pub fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F | 0x200D | 0x20E3 | 0xE0020..=0xE007F | 0x2300..=0x23FF | 0x3030)
}
/// URLs, paths, addresses, identifiers, versions: not a word, so it has no sentence case.
pub fn token_shaped(token: &str) -> bool {
    let t = token.trim_end_matches(TAIL);
    let c: Vec<char> = t.chars().collect();
    token.contains('(')
        || c.iter()
            .any(|c| c.is_numeric() || "/\\@_=<>{}[]#$|+&`~^%:*".contains(*c))
        || (1..c.len().saturating_sub(1)).any(|i| c[i] == '.' && c[i + 1].is_alphanumeric())
            && t.len() > 4
}
fn inner_capital(w: &str) -> bool {
    w.chars().skip(1).any(upper)
}
fn before_apostrophe(w: &str) -> &str {
    w.split(['\'', '’']).next().unwrap_or(w)
}

/// Where the payload lands, as far as word case needs to know.
pub struct Around<'a> {
    pub lang: &'static Lang,
    /// The last word on the left (lowercase) and the mark between it and the caret, if any.
    pub prev: String,
    pub comma: bool,
    /// Text to look for other sightings of the same word.
    pub left: &'a str,
    /// The payload takes the place of text that began in lowercase.
    pub replaces_small: bool,
    /// The field goes on with "-based" or "'s" right behind the payload.
    pub compound_right: bool,
}

const DETERMINERS: &str = "a an the my your his her its our their this that these those some any no every each another whose";
const SUBJECTS: &str = "i you he she we they it who can could should would must might cannot not don't didn't doesn't won't can't please never always also just";
/// Verbs whose object is typically a person or a brand name standing alone.
const TAKES_NAME: &str = "ask asked asking tell told telling call called calling text texted email emailed meet met meeting see saw visit visited invite invited love loves miss thank thanks know knows named speak speaks spoke hire hired marry married learn learning read reading buy bought sell sold like likes prefer try watch watching open opening launch launching start restart run running quit tried trying ping pinged remind reminded pay promised promise surprise bring tag congratulate check flew listened not mail emailing message messaged hear heard close via with use uses used using install installed and or is was are";
/// "my friend Will", "her husband Bill".
const PEOPLE: &str = "friend friends boss husband wife son daughter boyfriend girlfriend partner colleague neighbor neighbour roommate coworker manager boss teacher neighbours cousin brother sister buddy client named called codenamed";
/// "the Apple keynote", "a Slack message": a company in front of what it owns.
const OWNED: &str = "app apps keynote channel message messages account store stock event page team user users calendar inbox notification notifications subscription invite login password profile post video file files folder doc docs board page pages browser extension website site api ceo employee employees tab window call meeting link bot workspace server servers container image compiler developer developers project group chat thread license licence licenses phone laptop office headquarters update";
/// Words of the lexicon with a surname twin that ordinarily stand right before a name: "ask Priya", "young Tomas".
const BEFORE_NAME: &str = "ask tell open teach help begin in on as down early is not young little good old modern no here there an am love miss help hire see beat bring near lovely very right just left the so of long dear";
/// First halves of names whose second half is itself a name ("Professor Lin", "New Orleans", "Mount Etna").
const OPENERS: &str = "professor doctor senator president governor mayor judge captain colonel general major sergeant officer detective inspector minister chancellor secretary king queen prince princess pope lord lady sir saint san santa father mother sister brother uncle aunt auntie cousin coach chef nurse mister miss madam new north south east west northern southern eastern western central upper lower lake mount port fort cape old great little los las el la le de van von port";
/// Forms of address: whatever follows is a name.
const ADDRESS: &str =
    "bday dear hi hey hello aunt uncle mr mrs ms dr miss saint st sir professor captain president morning evening afternoon birthday sorry congratulations congrats bye goodbye cc";
const HONORIFIC: &str = "judge chef coach officer detective nurse senator governor mayor captain colonel sergeant professor pastor father sister king queen prince princess lord lady pope";
/// Words that close a name whose first half stands on the left.
const SECOND_HALF: &str = "street avenue road boulevard drive park college university airport station hospital museum square bridge lake river island beach valley county city states kingdom wars king queen stone price green baker brown black white young gray swift potter maps pay teams word watch prime docs sheets photos calendar meet cloud music centre center theatre theater";
const PLACE_HALF: &str = "street avenue road lane boulevard drive park college university airport station hospital museum square bridge lake river island beach valley";
/// Without "my" or "the" in front, these are used as names.
const FAMILY: &str =
    "mom mum mama mommy mummy momma dad daddy papa grandma grandpa granny gran nana";
const LINKING: &str =
    "unless although though that if because when whether while and but think thinks said says hope hopes so where why how";
/// Lowercase by definition, although the lexicon knows them as words.
const TOOLS: &str = "git vim pip nano npm";

/// Should an ordinary-looking capital at the start of the payload be lowered in the middle of a sentence?
/// Weighs one way on purpose: an unknown word keeps its capital, because a lowercased name looks like damage.
pub fn lower_in_sentence(h: &Head, a: &Around) -> bool {
    // "I think that" + "Will should lead.": this "that" opens a clause, it does not point at a thing.
    let clause;
    let a = if a.prev == "that" && that_clause(a.left, h) {
        clause = Around {
            prev: "because".into(),
            ..*a
        };
        &clause
    } else {
        a
    };
    let w = h.word;
    let Some(first) = w.chars().next() else {
        return false;
    };
    if !upper(first) || h.quoted || token_shaped(h.token) {
        return false;
    }
    let l = a.lang;
    let base = before_apostrophe(w);
    let low = lower_simple(base);
    let elided = base.len() < w.len();
    if inner_capital(w) {
        return false;
    }
    let next = next_word(h);
    let next_cap = next.starts_with(upper) && !has("I I'm I'll I've I'd I’m I’ll I’ve I’d", next);
    let shouted = next.chars().count() > 1 && !next.chars().any(char::is_lowercase);
    // The English pronoun keeps its capital in any company: "Honestly," + "I'd rather stay home."
    if low == "i" && (elided && w.is_ascii() || w.contains('’')) {
        return false;
    }
    if l.code != "en" {
        return lower_foreign(&low, elided, next, next_cap && !shouted, a);
    }
    if low == "i" {
        return false;
    }
    if low.chars().count() == 1 && !elided {
        // "A linen shirt" but "A.", "K. Merrow", "T-shirt".
        return h.token == "A"
            && a.prev != "the"
            && !next.is_empty()
            && !has("an letter team type vitamin plan gen terminal formula grade class section group option appendix exhibit hepatitis row gate", &a.prev);
    }
    if let Some((p, _)) = w.split_once('-') {
        let p = lower_simple(p);
        return p == "e"
            || p.len() > 1
                && (flags(&p) & (WORD | PICK) == WORD
                    || has("semi pre co re ex anti non multi un sub pro", &p));
    }
    if !w
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c == '\'' || c == '’')
    {
        return false;
    }
    if h.rest.is_empty()
        && h.token.ends_with('.')
        && has("dr mr mrs ms prof st rev gen gov sen", &low)
        || has("mr mrs ms dr", &low)
    {
        return false;
    }
    if elided && w[base.len()..].len() < 5 && low.ends_with('n') && w.ends_with('t') {
        // "Doesn't", "Won't", "Don't": never names.
        return true;
    }
    if has("nice", &low) && has("in to from near via", &a.prev) || low == "go" && a.prev == "in" {
        return false;
    }
    // "Press" + "Enter to continue."
    if has("press pressed pressing hit", &a.prev)
        && has(
            "enter escape esc tab delete backspace return shift control command option",
            &low,
        )
        || has("hold holding", &a.prev) && has("shift control command option", &low)
    {
        return !(next.is_empty()
            || has(
                "to and or twice again once on in when while until key",
                next,
            ));
    }
    if low == "the"
        && next_cap
        && has_any(
            sentence(a.left),
            "reading read watching watched rewatched seen titled film movie book novel",
        )
    {
        // "I'm reading" + "The Great Gatsby."
        return false;
    }
    // "New York" and "Old Trafford" are names, "new Samsung monitors" and "old Google account" are not.
    if has("new old great little", &low) && next_cap && !shouted {
        return !has("york jersey orleans zealand delhi hampshire mexico england haven castle wales caledonia guinea britain barrier lakes falls wall testament trafford bailey italy rock mermaid women deal yorker yorkers year years pretender gatsby expectations dane", &lower_simple(before_apostrophe(next)));
    }
    if has("middle+east pink+floyd real+madrid big+ben big+sur big+apple big+mac black+sea red+sea dead+sea black+forest white+house green+day blue+origin salt+lake trader+joe pro+max best+buy just+eat under+armour dairy+queen great+britain times+square union+square burger+king home+depot wall+street world+cup", &format!("{low}+{}", lower_simple(before_apostrophe(next)))) && next_cap {
        return false;
    }
    if has("corp inc ltd llc gmbh co", &lower_simple(next)) && next_cap
        || low == "the" && next == "Hague"
    {
        return false;
    }
    let f = flags(&low);
    // "We drove from" + "Reading to Bath.", "Drinks at" + "Chili's."
    if f & NAME != 0 && a.prev == "from" && next == "to"
        || elided
            && h.rest.is_empty()
            && has("at from to", &a.prev)
            && low.ends_with(|c: char| c.is_alphabetic())
    {
        return false;
    }
    // "He lives in" + "Reading near the station."
    if f & NAME != 0
        && has("in to near from", &a.prev)
        && has(
            "live lives lived living moved born based stayed been flew",
            &before_last_word(a.left),
        )
    {
        return false;
    }
    let (cap, small) = sightings(base, &low, [a.left, h.rest], f & WORD == 0);
    // "Ask Sarah" + "Green about it.", "I use Google" + "Maps.", "Judge" + "Marsh ruled against us."
    let before = cased_word_before(a.left);
    if !a.comma && !before.is_empty() {
        let origin = has(PLACE_HALF, &low) && !has("university college museum", &low) && from_country(before) || (has(SECOND_HALF, &low) || has(PLACE_HALF, &low)) && has("monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december christmas easter", &lower_simple(before));
        let first_half =
            !origin && flags(&lower_simple(before)) & WORD == 0 && before.chars().count() > 1;
        let known_pair =
            has(SECOND_HALF, &low) || f & PICK != 0 && !has("will may mark hope chase ray", &low);
        let title = has(ADDRESS, &lower_simple(before)) || has(HONORIFIC, &lower_simple(before));
        // "48 Harbour" + "Street, second floor.": the capital inside a sentence shows that a place began there.
        let place =
            !origin && has(PLACE_HALF, &low) && sentence(a.left).split_whitespace().count() > 1;
        // "Can Anna" + "Drive us home?": an object behind it makes it a verb.
        let verb = has(
            "drive park watch pay pays teams price state station bridge lake",
            &low,
        ) && (has(DETERMINERS, next)
            || has("us me it them him up on off out for here there", next));
        if known_pair
            && !verb
            && (first_half
                || place
                || has(
                    "star wall sunset central burger dairy united new",
                    &lower_simple(before),
                ))
            || title && f & NAME != 0 && !has(EN.closed, &low)
        {
            return false;
        }
    }
    // "I" + "Miss Lisbon.", "She" + "Hosts Thanksgiving every year.": a verb follows the subject.
    if !a.comma
        && f & PICK == 0
        && (f & WORD != 0 || low == "miss")
        && has("i you he she we they who", &a.prev)
    {
        return true;
    }
    if joins_a_title(h) {
        return false;
    }
    if f & PICK != 0 {
        let cap = cap && !has(DETERMINERS, &a.prev);
        return !(cap || a.compound_right || bare_name(&low, elided, next, next_cap, h, a));
    }
    if has("called titled named", &a.prev)
        && is_thing_named(a.left)
        && !has("and about to for me him her us again", &low)
        && (has("is was are it's", &before_last_word(a.left))
            || sentence(a.left)
                .split_whitespace()
                .any(|w| has("a an", &lower_simple(w))))
        && h.rest.split_whitespace().any(|w| {
            w.starts_with(upper) && !w.starts_with("I'") && w.trim_end_matches(TAIL) != "I"
        })
    {
        return false;
    }
    if has(EN.closed, &low) || has("let y'all won ain", &low) {
        return true;
    }
    if a.prev == "called" && has("yesterday today tomorrow tonight twice once again back earlier later late early several three two crying loudly something", &low) {
        return true;
    }
    if has("codenamed titled dubbed", &a.prev)
        || has("called named", &a.prev) && (f & NAME != 0 || is_thing_named(a.left))
    {
        return false;
    }
    if f & WORD == 0 {
        return small && !cap;
    }
    if cap {
        return false;
    }
    if next_cap && !shouted {
        if has("good black ash palm fat cyber boxing", &low)
            && has(
                "monday tuesday wednesday thursday friday saturday sunday",
                &lower_simple(next),
            )
        {
            return false;
        }
        // "Watched Star Wars again", "Visit Times Square": a verb in front of a name of two words.
        let third = h.rest.split_whitespace().nth(1).unwrap_or("");
        if third.starts_with(upper)
            && (has(TAKES_NAME, &low)
                || has("order play played book join joined ordered", &low)
                || low.len() > 4 && low.ends_with("ed"))
        {
            return true;
        }
        // "Small Italian restaurant", "Nice Greek accent"
        if has("small nice blue red green black white cheap fresh local first second last other same own happy poor famous typical original hot cold big tall huge tiny real whole", &low) && flags(&lower_simple(before_apostrophe(next))) & WORD == 0 {
            return true;
        }
        // The model capitalises an ordinary second word only inside a name or a title: "Red Cross", "Visual Studio".
        // A second word that is a name by itself proves nothing: "Call Sarah", "On Monday".
        let n = flags(&lower_simple(before_apostrophe(next)));
        let title = has(OPENERS, &lower_simple(next));
        // "Baker Mayfield", "Marsh Rovelli": a surname that is also a word, in front of a word that is only a name.
        let verb = low.ends_with('s')
            && flags(&low[..low.len() - 1]) & WORD != 0
            && a.prev.starts_with(char::is_lowercase)
            && !has(EN.closed, &a.prev)
            && !has(EN.prep, &a.prev)
            && !has(PEOPLE, &a.prev)
            && !has(TAKES_NAME, &a.prev)
            || low == "miss";
        let pair = !verb && f & NAME != 0 && n & WORD == 0 && !has(BEFORE_NAME, &low) && !has("monday tuesday wednesday thursday friday saturday sunday january february march april may june july august september october november december", &lower_simple(next));
        if pair || n & WORD != 0 && n & PICK == 0 && !title || has(OPENERS, &low) {
            return false;
        }
    }
    // "Battle of Hastings", "University of Kent"
    !(has("fourth battle department ministry republic church university bank statue gulf bay isle duke duchess house museum city game lord call knights guardians pirates", &low) && next == "of" && h.rest[1..].split(' ').nth(1).is_some_and(|x| x.starts_with(upper)))
}
fn sentence(t: &str) -> &str {
    t.trim_end_matches(['.', '!', '?', ' '])
        .rsplit(['.', '!', '?', '\n'])
        .next()
        .unwrap_or(t)
}
/// The next word, unless punctuation separates it from the first.
fn next_word<'a>(h: &Head<'a>) -> &'a str {
    if h.token.len() != h.word.len() || !h.rest.starts_with(' ') {
        return "";
    }
    h.rest[1..]
        .split(char::is_whitespace)
        .next()
        .unwrap_or("")
        .trim_end_matches(TAIL)
}
/// Is "Will", "Rose", "Apple" or "May" a name here? The neighbours decide.
fn bare_name(w: &str, possessive: bool, next: &str, next_cap: bool, h: &Head, a: &Around) -> bool {
    let p = a.prev.as_str();
    let number = next.starts_with(|c: char| c.is_ascii_digit());
    let object_next = has(
        "a an the my your his her its our their it them him us me",
        next,
    );
    if number && has("may march", w) {
        return true;
    }
    // "Can you" + "Mark the date" is a verb, "I think" + "Will should lead" is a person doing something.
    let acts = has("can could should would might must has had does did said says wants thinks knows told asked", next)
        || has("can't won't isn't didn't doesn't couldn't wasn't hasn't went took woke broke came got gave left thought felt kept knew ran brought paid saw spoke wrote won lost called and's", next)
        || !next.ends_with("eed") && next.len() > 4 && next.ends_with("ed");
    let relation_next = next.is_empty()
        || has(EN.prep, next)
        || has("and or but is was has had will would said says who", next);
    if has(ADDRESS, p) {
        return true;
    }
    // A name in a list, or in front of what somebody says: "Grace, Ana, and Leo", "No," + "Mark, that's wrong."
    if h.token.ends_with(',') && (a.comma || h.rest.trim_start().starts_with(upper)) {
        return true;
    }
    if a.comma
        && next == "and"
        && !cased_word_before(sentence(a.left).trim_end_matches(',')).is_empty()
        && h.rest
            .split_whitespace()
            .nth(1)
            .is_some_and(|n| n.starts_with(upper))
    {
        return true;
    }
    if w == "dawn" && has("at before until till since by from", p)
        || w == "summer"
            && has(
                "next last early late mid this for in until since during by after before over",
                p,
            )
        || w == "autumn" && has("in this until since during by after before", p)
        || w == "target" && p == "on"
        || w == "rich" && next == "in"
        || w == "frank" && p == "be"
    {
        return false;
    }
    // "full of joy", "with grace": feelings and materials that have no article either.
    let and_someone = next == "and"
        && h.rest
            .split_whitespace()
            .nth(1)
            .is_some_and(|n| n.starts_with(upper) || has(DETERMINERS, n));
    if has("joy grace faith hope", w)
        && has("of with about in", p)
        && has("and under in for today", next)
        && !and_someone
        || has("joy grace faith hope rust lily candy", w)
            && has(
                "lot bit full covered plenty piece layer bowl",
                &before_last_word(a.left),
            )
    {
        return false;
    }
    if p == "up" && before_last_word(a.left) == "pick" && !object_next
        || p == "from" && next == "to"
    {
        return true;
    }
    if has(FAMILY, w) && !has(DETERMINERS, p) {
        return true;
    }
    if w == "polish" {
        return !has("nail shoe floor furniture to can will should you we they some any more with please car and", p) || possessive;
    }
    if has("ford uber", w) && has("a an my his her their our", p)
        || has("fan fans", next) && has("a an the big", p)
    {
        return true;
    }
    if has(DETERMINERS, p)
        && !(h.rest.trim().is_empty()
            && has_phrase(&sentence(a.left).to_lowercase(), &["is that", "is this"]))
    {
        return next_cap || has(OWNED, next);
    }
    if has(PEOPLE, p) {
        return relation_next
            || possessive
            || next_cap
            || acts
            || next.len() > 3 && next.ends_with('s');
    }
    if possessive || acts {
        return true;
    }
    if has("what's how's here's where's who's what’s how’s here’s where’s who’s today yesterday mostly usually", p) && !next.is_empty() && !object_next
        || has("there's there’s", p) && has("at with from on here", next) && !has("hope joy faith apple slack target rust", w)
        || p == "to" && before_last_word(a.left) == "thanks"
        || p == "job" && before_last_word(a.left) == "good"
    {
        return true;
    }
    if has("nor", next) || has("neither both", p) {
        return true;
    }
    // "Why did" + "Grace leave?", "Can" + "Dad drive me?"
    if has(
        "did does do is are was were has have had can could will would should",
        p,
    ) && has(
        "why when how what where who which",
        &first_word_of_question(a.left, p).to_string(),
    ) {
        return true;
    }
    if has(FAMILY, w) {
        return true;
    }
    let alone = h.rest.trim().is_empty();
    let left = sentence(a.left).to_lowercase();
    if alone
        && has_phrase(
            &left,
            &["thank you", "is that", "is this", "this is", "good night"],
        )
        || has("i'm i’m", p) && (alone && h.token.ends_with('!') || has("from and", next))
        || p == "let" && !next.is_empty() && !object_next
    {
        return true;
    }
    // "Thanks, Mark." but "red, blue, rose."
    if a.comma {
        return next_cap
            || h.token.ends_with(',')
            || possessive
            || h.rest.is_empty() && !sentence(a.left).trim_end_matches(',').contains(',');
    }
    if has(SUBJECTS, p) {
        return has("please", p) && next_cap;
    }
    if next_cap || number && !has("may will mark", w) || number && w == "may" {
        return true;
    }
    if w == "hope" && has("for that to", next) {
        return false;
    }
    if has(
        "give giving gave send sent show showed tell told teach taught lend owe",
        p,
    ) && !has("it them him us me", next)
    {
        return true;
    }
    if has("promised owe owed offered handed gave", p) && has("a the some his her my", next) {
        return true;
    }
    if acts && !has(LINKING, p) && has("maybe hoping wondering guess bet sure heard hear", p) {
        return true;
    }
    if p == "to" {
        // "started to" + "March." is a verb, "from January to" + "March." a month.
        if w == "turkey" && before_last_word(a.left) == "going" {
            return true;
        }
        if has("want wants wanted need needs needed going started start have has had able began begin ready try tried trying how supposed used like", &before_last_word(a.left)) {
            return false;
        }
        let talking = has("talk talked talking speak spoke speaking said listen listened listening wrote write writing sent send sending gave give giving belongs belonged everything data photos files happened explained lied apologized apologised mentioned married engaged related next back came went moved", &before_last_word(a.left));
        return relation_next || possessive || !object_next && (talking || next.ends_with("ing"));
    }
    // "Write about" + "Autumn leaves.", "A recipe with" + "Ginger and garlic."
    let noun = |n: &str| {
        !next_cap
            && flags(n) & WORD != 0
            && !has(EN.closed, n)
            && !n.ends_with("ing")
            && !n.ends_with("ly")
            && !has(
                "yesterday today tomorrow tonight again last next this soon now here there",
                n,
            )
    };
    if has("about with of", p)
        && !has("march may april june august", w)
        && (noun(next)
            || next == "and"
                && h.rest.split_whitespace().nth(1).is_some_and(|n| {
                    n.starts_with(char::is_lowercase) && noun(n.trim_end_matches(TAIL))
                }))
    {
        return false;
    }
    if has(EN.prep, p) || has("early late mid next last", p) {
        return !object_next;
    }
    // "Rose and Will said" but "it is slower and may fail".
    if has("and or", p) && has("will may", w) {
        return relation_next || possessive || next.ends_with("ed");
    }
    if has(TAKES_NAME, p) {
        return !object_next;
    }
    if has(LINKING, p) {
        return relation_next && !next.is_empty()
            || acts
            || possessive
            || next.len() > 3 && next.ends_with('s') && !next.ends_with("ss");
    }
    possessive && has("mom mum dad grandma grandpa god", w)
}
/// "why" for "Why did", and also for "Did" alone, because both ask about whoever comes next.
fn first_word_of_question(left: &str, aux: &str) -> String {
    let words: Vec<String> = sentence(left)
        .split_whitespace()
        .map(lower_simple)
        .collect();
    match words.as_slice() {
        [only] if only == aux => "why".to_string(),
        [question, last] if last == aux => question.clone(),
        _ => String::new(),
    }
}
/// An ordinary word that is nobody's name.
pub fn only_a_word(w: &str) -> bool {
    let f = flags(&lower_simple(w));
    f & WORD != 0 && f & (NAME | PICK) == 0
}
/// The capitalised word right before the caret, unless it only starts the sentence and is an ordinary word.
fn cased_word_before(left: &str) -> &str {
    let t = left.trim_end();
    let w = t.rsplit(char::is_whitespace).next().unwrap_or(t);
    if !w.starts_with(upper) || !w.chars().all(char::is_alphabetic) || w.len() < 2 {
        return "";
    }
    w
}
/// "Planet of the Apes", "Pride and Prejudice", "Marks & Spencer", "How I Met Your Mother": small words between
/// capitals, or small words that have capitals themselves, only happen in names.
fn joins_a_title(h: &Head) -> bool {
    if h.token.len() != h.word.len() {
        return false;
    }
    // "From the Home Depot in town": the small word leads to the name, it is no part of it.
    let low = lower_simple(h.word);
    if low != "the"
        && (has(EN.closed, &low) || has(EN.prep, &low) || has("across outside inside onto", &low))
    {
        return false;
    }
    let mut rest = h.rest.split_whitespace().map(|w| w.trim_end_matches(TAIL));
    let mut joined = false;
    let ordinary = |w: &str| {
        let f = flags(&lower_simple(before_apostrophe(w)));
        w.starts_with(upper) && f & WORD != 0 && f & PICK == 0
    };
    for w in h.rest.split_whitespace().take(7) {
        if has(
            "Your My The A Of And Me You We To",
            w.trim_end_matches(TAIL),
        ) {
            return true;
        }
        if !w.starts_with(upper) && !has("of and the &", w) {
            break;
        }
    }
    for w in rest.by_ref() {
        if has("of and the", w) {
            joined = true;
        } else if w.is_empty() && !joined || w == "&" {
            return h.rest.trim_start().starts_with("& ")
                && h.rest.trim_start()[2..].starts_with(upper);
        } else {
            return joined
                && w.len() > 1
                && !w.starts_with("I'")
                && ordinary(w)
                && !has(BEFORE_NAME, &lower_simple(h.word));
        }
    }
    false
}
fn is_thing_named(left: &str) -> bool {
    has(PEOPLE, &before_last_word(left)) || sentence(left).split_whitespace().rev().take(4).any(|w| has("cat dog rabbit horse band app game book movie film song show restaurant café bar company startup boat project team album podcast", &lower_simple(w)))
}
/// The word before the last one: "started" for "The soldiers started to".
fn before_last_word(t: &str) -> String {
    let mut w = sentence(t).split_whitespace().rev().skip(1);
    lower_simple(w.next().unwrap_or(""))
}
/// Is this all the sentence says so far?
fn has_phrase(sentence: &str, list: &[&str]) -> bool {
    list.contains(&sentence.trim().trim_end_matches(','))
}
fn has_any(t: &str, list: &str) -> bool {
    t.split_whitespace()
        .rev()
        .take(3)
        .any(|w| has(list, &lower_simple(w)))
}
/// Does the same word appear elsewhere, capitalised inside a sentence, or in lowercase?
/// After a comma an ordinary word often keeps the capital of its dictation ("Hi Tom, Quick question").
fn sightings(cap: &str, low: &str, texts: [&str; 2], commas: bool) -> (bool, bool) {
    let find = |needle: &str, inside: bool| {
        texts.iter().any(|t| {
            t.match_indices(needle).any(|(i, _)| {
                let (b, e) = (&t[..i], &t[i + needle.len()..]);
                let edge =
                    !b.ends_with(char::is_alphanumeric) && !e.starts_with(char::is_alphanumeric);
                edge && (!inside
                    || b.strip_suffix(' ').is_some_and(|b| {
                        b.ends_with(|c: char| c.is_lowercase() || commas && c == ',')
                    }))
            })
        })
    };
    (
        cap.len() > 1 && find(cap, true),
        low.len() > 1 && find(low, false),
    )
}
/// Other languages: no lexicon, so the closed list and grammar decide. Outside English a capital in the middle of a
/// sentence is normally a leftover, except for names (known names, or after a preposition) and German nouns.
fn lower_foreign(low: &str, elided: bool, next: &str, next_cap: bool, a: &Around) -> bool {
    let l = a.lang;
    if low.chars().count() == 1
        && !elided
        && !(has(l.closed, low)
            && has(
                "a à e è é y o ó u w z i v k s в и я с к о у а і з й η ο ό ή",
                low,
            ))
    {
        return false;
    }
    // A Latin word inside Cyrillic or Greek text is a brand or a term.
    if matches!(l.code, "ru" | "uk" | "el") && low.is_ascii() {
        return false;
    }
    if !has("morgens leid", low) && has("guten vielen besten herzlichen schönen", &a.prev) {
        return false;
    }
    if has("mr mme mlle m monsieur madame mademoiselle señor señora sr sra herr frau signor signora sig don doña pan pani", &a.prev) {
        return false;
    }
    // "São Paulo", "in" + "El Salvador", "nach" + "Den Haag": an article that belongs to a name.
    if next_cap
        && (low == "são"
            || low == "den" && next == "Haag"
            || l.code != "de"
                && has("el la las los le les de den o os", low)
                && has(l.prep, &a.prev))
    {
        return false;
    }
    if has(l.closed, low) || has(l.calendar, low.split('-').next().unwrap_or(low)) {
        return true;
    }
    if l.code == "de" {
        let verb = low.ends_with("en") && low.len() > 4;
        return german_small(low)
            || infinitive(low, next, a)
            || verb_place(low, a)
            || low == "leid" && a.prev == "mir"
            || low == "morgen" && !has("am der den dem jeden diesem diesen", &a.prev)
            || verb && (has("wir sie mir dir ihm uns euch", &a.prev) || next == "Sie")
            // "Wenn es regnet," + "Bleiben wir zu Hause."
            || low.ends_with(['t', 'n', 'e']) && has("ich du er es wir man", next);
    }
    if l.code.is_empty() || next_cap || has(FOREIGN_NAMES, low) {
        return false;
    }
    let ends = |list: &str| {
        list.split(' ')
            .any(|e| low.ends_with(e) && low.len() > e.len() + 1)
    };
    if has("de di d du del da do a para per por pour sans à", &a.prev) && ends("er ir re ar") {
        return true;
    }
    if has("casa domu huis maison école scuola escuela", low) {
        return true;
    }
    // A noun follows an article. Countries have articles too, but those are listed.
    if has(
        "au aux du del al nel nella alla allo dal dalla sul sulla do da no na ao à",
        &a.prev,
    ) && has(
        "au aux du del al nel nella alla allo dal dalla sul sulla ao",
        &a.prev,
    ) {
        return true;
    }
    if a.replaces_small && !low.is_ascii() | (low.len() < 5) {
        return true;
    }
    if has(l.prep, &a.prev) {
        return false;
    }
    lookup(low) & (NAME | WORD) != NAME
}

/// First names, cities, countries and companies that no other rule recognises outside English. Lowercase.
const FOREIGN_NAMES: &str = "anna maría maria josé jose juan pedro luis carlos javier miguel ángel sofía sofia lucía lucia martín martin raúl raul íker iker inés ines andrés andres nicolás tomás sebastián mateo valentina camila paula carmen pilar rocío begoña álvaro óscar rubén iván joaquín hugo diego pablo jorge fernando francisco antonio manuel alejandro alejandra daniela gabriela marta elena beatriz teresa rosa laura cristina patricia andrea julia julio céline celine françois francois benoît benoit clément clement chloé chloe zoé léa lea manon camille hélène helene élodie elodie amélie amelie aurélie émilie emilie stéphane stephane jérôme frédéric thierry didier olivier laurent guillaume antoine mathieu matthieu julien nicolas sébastien pierre jacques jean paul marie louise charlotte margaux inès thomas lucas théo louis gabriel raphaël arthur jules adèle agathe noémie sylvie nathalie isabelle véronique valérie sandrine giulia matteo chiara alessandro alessandra francesca francesco giovanni giovanna giuseppe lorenzo leonardo riccardo davide marco luca simone stefano stefania federico federica martina elisa silvia sara paolo paola roberto roberta antonella claudio claudia enrico fabio filippo gianluca vincenzo pietro niccolò tommaso domenico joão joao thaís thais conceição gonçalo tiago thiago rafael rafaela mariana inês catarina margarida duarte diogo rui nuno paulo fernanda ricardo rodrigo gustavo guilherme felipe filipe larissa letícia vitória luiz luís márcia marcelo marcos sjoerd marieke willemijn joost jeroen jan pieter kees daan sem bram lotte sanne femke fleur maaike anouk ingrid henk wouter thijs maarten bas koen lars niels sven björn johan erik karin annika astrid linnea oskar elsa freja mette søren jens mads rasmus kasper ida håkon øyvind ayşe çağla gökhan şebnem mehmet ahmet mustafa fatma emre elif zeynep burak merve hakan özgür ömer hüseyin ali can deniz ebru esra yusuf murat selin sibel paweł łukasz agnieszka małgorzata katarzyna kasia tomasz krzysztof piotr marek michał wojciech jakub mateusz magda magdalena joanna ewa zofia hanna maciej grzegorz andrzej barbara natalia aleksandra karolina monika bartosz kuba tomek tomáš tomas jiří ondřej lukáš petra lenka tereza kateřina václav jaroslav zdeněk eliška veronika honza pavel matěj vojtěch hana markéta наташа наталья наталия сергей ольга дмитрий маша мария саша александр александра иван анна андрей алексей лена елена таня татьяна катя екатерина миша михаил коля николай володя владимир юля юлия света светлана паша павел витя виктор женя евгений игорь олег денис антон максим артём кирилл лёша дима настя анастасия даша дарья ира ирина люда оля вова петя пётр костя ксения вика виктория марина галина борис роман никита глеб тарас олена оксана сергій андрій наталя іван марія юрій василь микола богдан ірина михайло дмитро катерина соломія москва москве москву петербург петербурге казань казани сочи новосибирск россия россии украина украине україна україні київ києві києва киев киеве львів львові одеса одесса минск москвы γιώργος νίκος μαρία ελένη κώστας δημήτρης γιάννης σοφία κατερίνα αθήνα αθήνας θεσσαλονίκη κρήτη ελλάδα πέτρος marseille lyon toulouse nantes strasbourg bordeaux lille genève bruxelles provence bretagne normandie espagne italie allemagne france suisse belgique londres málaga malaga sevilla barcelona valencia bilbao zaragoza españa méxico colombia argentina perú bogotá alemania francia italia inglaterra roma milano napoli torino firenze venezia bologna palermo germania spagna londra parigi lisboa porto coimbra braga brasil portugal rio amsterdam rotterdam utrecht antwerpen gent brussel nederland belgië duitsland istanbul ankara izmir türkiye warszawa warszawie warszawy kraków krakowie krakowa gdańsk gdańsku wrocław polska polsce praha praze brno stockholm göteborg malmö københavn oslo bergen paris berlin londen london mans havre canada japon portugal maroc brésil nederlands duits frans engels spaans italiaans δευτέρα τρίτη τετάρτη πέμπτη παρασκευή σάββατο κυριακή ιανουάριο φεβρουάριο μάρτιο απρίλιο μάιο ιούνιο ιούλιο αύγουστο σεπτέμβριο οκτώβριο νοέμβριο δεκέμβριο excel spotify google netflix instagram whatsapp telegram facebook twitter youtube amazon uber slack zoom teams photoshop figma github gmail outlook chrome firefox windows iphone android";

/// "Mein Bruder" + "Wohnt in Hamburg.": article or possessive and a noun, then a word with a verb's ending.
fn verb_place(low: &str, a: &Around) -> bool {
    let s: Vec<&str> = sentence(a.left).split_whitespace().collect();
    s.len() == 2
        && has(
            "der die das ein eine mein meine dein deine sein seine ihr ihre unser unsere",
            &lower_simple(s[0]),
        )
        && s[1].starts_with(upper)
        && low.len() > 3
        && (low.ends_with('t')
            || low.ends_with("en")
                && has("die meine deine seine ihre unsere", &lower_simple(s[0]))
                && ["en", "er", "e", "s", "n"]
                    .iter()
                    .any(|e| s[1].ends_with(e))
                && !["in", "mutter", "schwester", "tochter"]
                    .iter()
                    .any(|e| lower_simple(s[1]).ends_with(e)))
        && !["heit", "keit", "schaft", "zeit", "arbeit", "welt", "garten"]
            .iter()
            .any(|e| low.ends_with(e))
        && !has(FOREIGN_NAMES, low)
        && flags(low) & NAME == 0
}
/// German nouns keep their capital, so a word has to prove that it is none: an ending that only adjectives and
/// adverbs have, or one of the everyday small words.
fn german_small(low: &str) -> bool {
    const SMALL: &str = "meiner meines meinem deiner deines deinem seiner seines seinem unserer unseres unserem eure euer eurer eurem euren hundert tausend zwei drei vier fünf sechs sieben acht neun zehn elf zwölf bitte danke gern gerne gesagt gemacht gewesen gekommen gegangen gesehen geworden gegeben genommen gut gute guten guter gutes besser beste besten schlecht schlechte neu neue neuen neuer neues alt alte alten groß große großen großer großes klein kleine kleinen kleiner kleines schön schöne schönen lang lange langen kurz kurze kurzen hoch hohe hohen tief schnell schnelle schnellen langsam spät später früh früher müde krank gesund falsch falsche richtig richtige kaputt fertig leer voll teuer billig warm warme kalt kalte heiß nass trocken laut leise hell dunkel rot rote roten blau blaue blauen grün grüne grünen gelb gelbe schwarz schwarze weiß weiße grau lecker süß sauer frisch frische offen geschlossen allein zusammen sicher klar genau gerade sofort bald gleich gestern übermorgen vorgestern nächste nächsten nächster nächstes letzte letzten letzter letztes erste ersten erster zweite zweiten dritte dritten viele vielen wenige wenigen andere anderen anderer anderes ganze ganzen halbe halben jede jeden jeder jedes manche manchen eigentlich vielleicht leider trotzdem deshalb deswegen außerdem danach davor dabei dafür dagegen damit daran darauf daraus darin darüber davon dazu hier dort oben unten links rechts vorne hinten drinnen draußen zurück nochmal nochmals fast ungefähr etwa besonders ziemlich total echt wirklich wohl eben halt mal schon noch immer nie niemals oft manchmal selten";
    const ENDS: &[&str] = &["lich", "isch", "bar", "sam", "los", "haft", "ig"];
    if has("könig honig käfig essig pfennig teig zweig steig krieg sieg weg tag betrag fisch tisch bar sam los haft", low) {
        return false;
    }
    let stem = ["en", "er", "es", "em", "e"]
        .iter()
        .find_map(|e| low.strip_suffix(e))
        .unwrap_or(low);
    has(SMALL, low)
        || low.chars().count() > 5
            && ENDS
                .iter()
                .any(|e| low.ends_with(e) || stem.len() > 5 && stem.ends_with(e))
            && !low.ends_with("tisch")
            && !low.ends_with("fisch")
}

/// Should a lowercase first word get a capital at the start of a sentence? Not when it is something that is
/// lowercase by nature: an identifier, a command, an address, a word no dictionary knows.
pub fn raise_at_start(h: &Head, l: &Lang) -> bool {
    let w = h.word;
    if !w.starts_with(char::is_lowercase) || token_shaped(h.token) || inner_capital(w) {
        return false;
    }
    // "ß" and the ligatures have no single capital.
    if w.chars()
        .next()
        .is_none_or(|c| c.to_uppercase().count() != 1)
    {
        return false;
    }
    // The sign for a millionth looks like a Greek letter, and its capital is an M.
    if has(TOOLS, w) || w.starts_with('µ') || w.contains('-') && h.rest.trim().is_empty() {
        return false;
    }
    let base = lower_simple(before_apostrophe(w.split('-').next().unwrap_or(w)));
    match l.code {
        "en" => {
            base != "x"
                && (w == "e-mail" || is_english(&base) || has(EN.closed, &base) || base == "y")
        }
        "" => h.rest.contains(' ') && !base.is_ascii(),
        _ => true,
    }
}

/// Writes the payload with the first word's first letter changed.
pub fn recase(core: &str, h: &Head, l: &Lang, up: bool) -> String {
    let c = h.word.chars().next().unwrap_or(' ');
    // Letters such as "ſ" and a final "ς" would not come back when lowered again. Only Dutch has the articles 's and 't.
    let one_way =
        up && !matches!(c, 'i' | 'ı') && !c.to_uppercase().flat_map(char::to_lowercase).eq([c]);
    if one_way
        || l.code != "nl"
            && ["'s", "'t", "’s", "’t"]
                .iter()
                .any(|a| core[..h.at].trim_end().ends_with(a))
    {
        return core.to_string();
    }
    let turkic = l.code == "tr" || l.code == "az";
    let mut out = String::with_capacity(core.len() + 4);
    out.push_str(&core[..h.at]);
    let mut from = h.at + c.len_utf8();
    match (up, c) {
        (true, 'i') if turkic => out.push('İ'),
        (true, 'i') if l.code == "nl" && core[from..].starts_with('j') => {
            out.push_str("IJ");
            from += 1;
        }
        (true, _) => out.extend(c.to_uppercase()),
        (false, 'İ') => out.push('i'),
        (false, 'I') if turkic => out.push('ı'),
        (false, _) => out.extend(c.to_lowercase()),
    }
    out.push_str(&core[from..]);
    out
}

/// Does the payload open a clause of its own ("We should ...", "Then ...", "Nobody ...")?
pub fn opens_clause(h: &Head) -> bool {
    let w = lower_simple(before_apostrophe(h.word));
    let next = next_word(h);
    w == "hope" && has("you this that it all your", next) || has("i we he she it they you see thank this that these those there here then his her their our my your the nobody everyone someone everybody please let what who how why when where maybe now next yes no thanks okay ok sorry every all well actually do does did are is can could will would should", &w)
}
/// Does the payload carry on the phrase before it ("Of vinegar.", "And garlic bread.", "Declined to comment.")?
pub fn continues(h: &Head) -> bool {
    let w = lower_simple(before_apostrophe(h.word));
    let next = next_word(h);
    has(EN.prep, &w) || has("above below beneath beyond and or but nor because so if unless than of was were is are has had will would into onto over under between through within without", &w)
        || w.len() > 4 && w.ends_with("ed") || w.len() > 4 && w.ends_with('s') && !w.ends_with("ss") && (has(EN.prep, next) || has(DETERMINERS, next))
}
/// A payload that reads as a whole sentence, so it can stand on its own even after an unfinished one.
pub fn stands_alone(core: &str) -> bool {
    head(core).is_some_and(|h| {
        opens_clause(&h) && core.ends_with(['.', '!', '?']) && words(core).count() >= 4
    })
}
pub fn last_word(t: &str) -> &str {
    let t = t.trim_end_matches(|c: char| !c.is_alphanumeric());
    &t[t.rfind(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
        .map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8))..]
}
/// Is the left text waiting for its other half?
pub fn left_dangles(t: &str, l: &Lang) -> bool {
    let w = lower_simple(before_apostrophe(last_word(t)));
    dangles(l, &w)
}

fn that_clause(left: &str, h: &Head) -> bool {
    let b = before_last_word(left);
    if has("hope faith joy", &lower_simple(h.word)) && next_word(h) == "is" {
        return false;
    }
    let n = next_word(h);
    let verb = has("is was has had will would can could should does did says said wants needs likes loves isn't wasn't can't won't doesn't hasn't gets went came left called paid got made made", n) || n.len() > 4 && n.ends_with("ed");
    has("think thinks thought hope hopes said says heard know knows knew believe told tell sure glad afraid proves means mean shame guess read noticed wish remind so him her them me us you now happy sad worried sorry", &b) && (verb || n.len() > 3 && n.ends_with('s') && !n.ends_with("ss"))
}

fn from_country(w: &str) -> bool {
    let l = lower_simple(w);
    l.ends_with("ish")
        || l.ends_with("ese")
        || l.ends_with("ian")
        || l.ends_with("ican")
        || has("french dutch german greek thai swiss czech korean", &l)
}

/// "Kannst du" + "Kommen?", "Ich habe es" + "Vergessen."
fn infinitive(low: &str, next: &str, a: &Around) -> bool {
    next.is_empty()
        && has("kommen gehen fahren laufen machen arbeiten schlafen kochen backen helfen sehen reden sprechen warten bleiben kaufen einkaufen schwimmen aufräumen putzen anrufen telefonieren treffen lernen lesen schreiben spielen grillen feiern tanzen streiten bezahlen bestellen buchen absagen verschieben besprechen mitkommen mitnehmen mitbringen abholen vergessen gewonnen verloren gefunden gegessen geschlafen gekauft gemacht", low)
        && sentence(a.left).split_whitespace().any(|w| has("kann kannst können könnt will willst wollen wollt muss musst müssen soll sollst sollen darf darfst dürfen möchte möchtest gehe gehst geht gehen habe hast hat haben bin bist", &lower_simple(w)))
}
