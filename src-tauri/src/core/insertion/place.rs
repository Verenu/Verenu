use super::lang::{self, has, Lang};
use super::types::Surface;
use super::words::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Trust {
    Unknown,
    Moved,
    Assumed,
    Held,
    Seen,
}
#[derive(Clone, Copy, Debug)]
pub struct Caret<'a> {
    pub left: &'a str,
    pub open: bool,
    pub trust: Trust,
    pub right: Option<&'a str>,
    pub selected: &'a str,
}
pub struct Setting<'a> {
    pub lang: &'a str,
    pub surface: Surface,
    pub very_casual: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Zone {
    Prose,
    Literal,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Flow {
    Start,
    Inside,
    Keep,
}

struct Scene<'a> {
    zone: Zone,
    soft: bool,
    open: bool,
    lang: &'static Lang,
    surface: Surface,
    core: &'a str,
    right: &'a str,
    head: Option<Head<'a>>,
}

const CLOSERS: &str = ".,;:!?…)]}%‰²³”’»›、。，；：！？）】」』》〉］｝।॥۔؟،؛։។၊။·";
const OPENERS: &str = "([{«„“‘¿¡‹《「『〈【（［｛";
const BLANK: &[char] = &[
    '\u{200B}', '\u{200D}', '\u{2060}', '\u{FEFF}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}',
    '\u{202C}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{AD}',
];

const FAR: usize = 600;

pub fn place(payload: &str, caret: &Caret, set: &Setting) -> String {
    let core = payload.trim();
    if set.surface == Surface::Password || core.is_empty() {
        return payload.to_string();
    }
    if set.surface == Surface::Terminal && asks_for_secret(line_of(caret.left)) {
        return payload.to_string();
    }
    let (lead, trail) = (
        &payload[..payload.len() - payload.trim_start().len()],
        &payload[payload.trim_end().len()..],
    );
    let left = tidy(caret.left);
    let lang = lang::detect(set.lang, [tail(left, 160), front(core, 160)], is_english);
    let head = head(core);
    let (zone, soft) = zone(left, caret.right.unwrap_or(""), core, set.surface);
    let sc = Scene {
        zone,
        soft: soft || set.very_casual,
        open: caret.open || left.len() > FAR,
        lang,
        surface: set.surface,
        core,
        right: caret.right.unwrap_or(""),
        head,
    };

    if caret.trust == Trust::Unknown {
        return payload.to_string();
    }

    let after_right = caret.right.map(|r| r.trim_start_matches(BLANK));
    let old = caret.selected;
    let one_word = !old.is_empty()
        && !old.contains(char::is_whitespace)
        && !core.contains(char::is_whitespace);
    let letter = char::is_alphanumeric;
    let word_goes_on =
        one_word && left.ends_with(letter) && old.starts_with(letter) && !cjk_first(old);
    let word_ends = one_word
        && old.ends_with(letter)
        && !cjk_first(old)
        && after_right.is_some_and(|r| r.starts_with(letter));
    let embedded = after_right.is_some_and(|r| completes_token(left, core, r, &sc));
    let glued = embedded || word_goes_on || left.is_empty() || left.ends_with(char::is_whitespace);
    let space = !glued && gap(left, core, &sc, true);
    let names_code = after_right.is_some_and(|r| {
        r.starts_with("()")
            || set.surface == Surface::Code && r.starts_with('(')
            || r.starts_with('_')
            || r.starts_with('.') && r[1..].starts_with(char::is_alphanumeric)
    });
    let mut flow = if embedded || names_code || zone == Zone::Literal {
        Flow::Keep
    } else {
        flow(tail(comment_text(left, set.surface), FAR), &sc)
    };
    if lead.contains('\n') {
        flow = Flow::Start;
    }
    if word_goes_on {
        flow = Flow::Inside;
    }
    if flow == Flow::Inside && one_word && old.starts_with(char::is_uppercase) && !word_goes_on {
        flow = Flow::Keep;
    }
    if flow == Flow::Start && sc.soft {
        flow = Flow::Keep;
    }
    if !space && !glued && literal_joint(left, core) {
        flow = Flow::Keep;
    }
    flow = temper(flow, caret.trust, left, core, set.surface, lang);

    let mut body = std::borrow::Cow::Borrowed(core);
    if let Some(h) = &sc.head {
        let up = match flow {
            Flow::Start => raise_at_start(h, lang).then_some(true),
            Flow::Inside => {
                let around = Around {
                    lang,
                    prev: lower_simple(last_word_tight(left)),
                    comma: left.trim_end().ends_with([',', '،']),
                    left,
                    replaces_small: old.trim_start().starts_with(char::is_lowercase),
                    compound_right: after_right.is_some_and(|r| r.starts_with(['-', '\'', '’'])),
                };
                if lang.code == "en"
                    && !set.very_casual
                    && has("i i'm i'll i've i'd i’m i’ll i’ve i’d", h.word)
                {
                    Some(true)
                } else if left.ends_with(|c: char| c.is_ascii_digit())
                    && has("nd rd th st", &lower_simple(h.token.trim_end_matches(',')))
                    || !title_case(core)
                        && !heading_in_capitals(line_of(left), sc.right)
                        && !(set.surface == Surface::Code && names_technology(h.word))
                        && lower_in_sentence(h, &around)
                {
                    Some(false)
                } else {
                    None
                }
            }
            Flow::Keep => None,
        };
        if let Some(up) = up {
            body = recase(core, h, lang, up).into();
        }
    }

    let pre = if lead.contains('\n') {
        lead
    } else if space {
        " "
    } else if !glued && gap_was_selected(old, true) {
        &old[..old.len() - old.trim_start().len()]
    } else if !lead.is_empty() && !glued && !left.ends_with(|c| OPENERS.contains(c)) {
        lead
    } else {
        ""
    };
    let post = if trail.contains('\n') {
        trail
    } else {
        match after_right {
            None | Some("") => trail,
            Some(r)
                if embedded
                    || word_ends
                    || r.starts_with(char::is_whitespace)
                    || suffix(r, lang) =>
            {
                ""
            }
            Some(_) if gap_was_selected(old, false) => &old[old.trim_end().len()..],
            Some(r) => {
                let before = format!("{}{pre}{core}", tail(left, 200));
                let sc = Scene {
                    head: None,
                    core: r,
                    right: "",
                    zone,
                    soft,
                    open: true,
                    lang,
                    surface: set.surface,
                };
                if gap(&before, r, &sc, false) {
                    " "
                } else {
                    ""
                }
            }
        }
    };
    format!("{pre}{body}{post}")
}

fn gap_was_selected(old: &str, front: bool) -> bool {
    !old.trim().is_empty()
        && if front {
            old.starts_with(char::is_whitespace)
        } else {
            old.ends_with(char::is_whitespace)
        }
}
fn suffix(right: &str, lang: &Lang) -> bool {
    let word = right
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("");
    if right.starts_with('_') && right[1..].starts_with(char::is_alphanumeric) {
        return true;
    }
    right.starts_with(word)
        && (lang.code == "en" || word == "s")
        && has("s es ed d ing ly er th", word)
        && right[word.len()..].starts_with(' ')
}

fn asks_for_secret(line: &str) -> bool {
    let line = line.trim_end();
    line.ends_with([':', '>', '?'])
        && lang::words(line).any(|w| {
            has(
                "password passwort passphrase passcode pin otp token secret kennwort contraseña",
                &lower_simple(w),
            )
        })
        && shell_command(line).is_none_or(|c| c.trim().is_empty())
}

fn temper(flow: Flow, trust: Trust, left: &str, core: &str, surface: Surface, lang: &Lang) -> Flow {
    match trust {
        Trust::Seen | Trust::Held => flow,
        Trust::Assumed if flow == Flow::Inside => {
            let t = left.trim_end();
            let greeting = has(
                "dear hi hello hey hallo liebe lieber bonjour hola ciao",
                &lower_simple(lang::words(line_of(t)).next().unwrap_or("")),
            );
            let comma = t.ends_with([',', ';', '—', '–', '(', ':'])
                && !greeting
                && (matches!(surface, Surface::Unknown | Surface::Code) || !stands_alone(core));
            if greeting && t.ends_with(',') {
                return Flow::Keep;
            }
            if left_dangles(left, lang)
                || has("me up out", last_word(t))
                || comma
                || head(core).is_some_and(|h| continues(&h))
            {
                flow
            } else {
                Flow::Keep
            }
        }
        Trust::Assumed => flow,
        _ => Flow::Keep,
    }
}

fn tail(t: &str, n: usize) -> &str {
    let mut i = t.len().saturating_sub(n);
    while !t.is_char_boundary(i) {
        i += 1;
    }
    &t[i..]
}
fn front(t: &str, n: usize) -> &str {
    let mut i = t.len().min(n);
    while !t.is_char_boundary(i) {
        i -= 1;
    }
    &t[..i]
}
fn tidy(t: &str) -> &str {
    let u = t.trim_end_matches(BLANK);
    let o = u.trim_end_matches('\u{FFFC}');
    if o.len() < u.len() && o.trim_end_matches([' ', '\u{FFFC}']).is_empty() {
        ""
    } else {
        u
    }
}
fn line_of(t: &str) -> &str {
    &t[t.rfind(['\n', '\r', '\u{2028}', '\u{2029}'])
        .map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8))..]
}
fn last(t: &str) -> Option<char> {
    t.chars().next_back()
}
fn strip_last(t: &str) -> &str {
    let mut c = t.chars();
    c.next_back();
    c.as_str()
}
fn left_token(t: &str) -> &str {
    &t[t.rfind(char::is_whitespace)
        .map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8))..]
}
fn first_token(t: &str) -> &str {
    t.split(char::is_whitespace).next().unwrap_or("")
}
fn last_word_tight(t: &str) -> &str {
    let t = t.trim_end();
    let t = t.strip_suffix('.').filter(|x| x.len() > 1).unwrap_or(t);
    let t = t.trim_end_matches([',', '(', '"', '“', '*']).trim_end();
    if t.ends_with(char::is_alphanumeric) {
        last_word(t)
    } else {
        ""
    }
}
fn count(line: &str, c: char) -> usize {
    line.chars().filter(|x| *x == c).count()
}

fn unspaced(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x2FFF | 0x3005..=0x3007 | 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF
        | 0x0E00..=0x0E7F | 0x0E80..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF)
}
fn fullwidth(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x3004 | 0x3008..=0x3020 | 0xFF00..=0xFF0F | 0xFF1A..=0xFF20 | 0xFF3B..=0xFF40 | 0xFF5B..=0xFFEF)
}
fn cjk_first(t: &str) -> bool {
    t.starts_with(|c| unspaced(c) || fullwidth(c))
}
fn hangul(c: char) -> bool {
    matches!(c as u32, 0xAC00..=0xD7AF)
}

fn in_string(line: &str) -> bool {
    let (mut open, mut prev) = (None, ' ');
    for c in line.chars() {
        match open {
            Some(q) if c == q && prev != '\\' => open = None,
            None if matches!(c, '"' | '`')
                || c == '\'' && !prev.is_alphanumeric() && !matches!(prev, '&' | '<') =>
            {
                open = Some(c)
            }
            _ => {}
        }
        prev = c;
    }
    open.is_some()
}
fn in_comment(line: &str) -> bool {
    if ["; ", "(* ", "% "]
        .iter()
        .any(|m| line.trim_start().starts_with(m))
    {
        return true;
    }
    let t = line.trim_start();
    let directive =
        t.strip_prefix('#').is_some_and(|r| {
            r.starts_with(['[', '!'])
            || has(
                "define if ifdef ifndef elif else endif include import pragma undef error region",
                r.split(|c: char| !c.is_ascii_lowercase()).next().unwrap_or(""),
            )
        });
    ["#", "* ", "/*", "--", "<!--", ";;"]
        .iter()
        .any(|m| t.starts_with(m))
        && !directive
        || t == "*"
        || line.contains(" # ")
        || line
            .match_indices("//")
            .any(|(i, _)| !line[..i].ends_with(':'))
        || line.rfind("/*") > line.rfind("*/")
}
fn comment_text(left: &str, surface: Surface) -> &str {
    let line = line_of(left);
    let sign = [" // ", " # ", " -- "]
        .iter()
        .filter_map(|m| line.rfind(m))
        .max();
    match sign {
        Some(at) if surface == Surface::Code && !in_string(&line[..at]) => &line[at + 1..],
        _ => left,
    }
}
fn reads_as_prose(t: &str) -> bool {
    let t = t.trim();
    let first = t.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
    let statement = first.len() > 1 && first.bytes().all(|b| b.is_ascii_uppercase()) && !has("TODO FIXME NOTE HACK WIP API", first)
        || has("Dim Public Private Function Sub import def fn let const var static struct impl pub async namespace func package using typedef enum", first)
        || first == "from" && t.contains(" import");
    !statement
        && !(t.starts_with('#') && !in_comment(t))
        && !(t.starts_with('*') && t.ends_with('='))
        && !t.contains(['{', '}', '=', '<', '>', ';', '\\', '$'])
        && !t.contains("()")
        && !t.contains("&'")
        && !t.contains(".select(")
        && !["CREATE ", "ALTER ", "DROP "]
            .iter()
            .any(|w| t.starts_with(w))
        && !(t.ends_with(['[', '(']) && !t.trim_end_matches(['[', '(']).ends_with(' '))
        && (t.starts_with(char::is_uppercase) && t.contains(' ') || lang::words(t).count() >= 5)
        || t.starts_with(['-', '*', '|', '>', '#', '☐', '•'])
}
const COMMANDS: &str = "cd ls cat rm cp mv mkdir touch sudo echo git gh npm npx pnpm yarn bun node deno python python3 pip uv cargo rustc docker kubectl ssh scp curl wget grep rg sed awk vim nvim nano code open code. pacman yay apt brew systemctl journalctl chmod chown tar unzip make cmake go java ollama pass psql man which export alias source tail head less kill ps top htop bat eza fd zoxide z tmux";
fn shell_command(line: &str) -> Option<&str> {
    let t = line.trim_start_matches([' ', '│', '┃']);
    for (i, c) in t.char_indices().take(80) {
        if !(matches!(c, '$' | '%' | '#' | '>' | '❯' | '➜' | 'λ')
            || c == ':' && t[..i].ends_with(']'))
        {
            continue;
        }
        let (name, rest) = (t[..i].trim(), &t[i + c.len_utf8()..]);
        let first = rest.split_whitespace().next().unwrap_or("");
        let windows = c == '>' && name.contains(":\\");
        if !(rest.is_empty() || rest.starts_with(' ') || windows) {
            continue;
        }
        if windows || !name.is_empty() && has(COMMANDS, first) {
            return Some(rest);
        }
        if name.is_empty() && matches!(c, '>' | '❯') {
            return (has(COMMANDS, first) || first.starts_with("./")).then_some(rest);
        }
        if name.split_whitespace().count() <= 2
            && (rest.is_empty()
                || name.is_empty()
                || !name.ends_with(char::is_numeric)
                || name.contains(':'))
        {
            return Some(rest);
        }
    }
    if t.starts_with('(') && t.contains(") ") {
        return t.split_once(") ").map(|(_, rest)| rest);
    }
    t.strip_prefix("... ").or_else(|| t.strip_prefix(">>> "))
}
fn zone(left: &str, right: &str, core: &str, surface: Surface) -> (Zone, bool) {
    let line = line_of(left);
    let fenced = left
        .lines()
        .filter(|l| l.trim_start().starts_with("```"))
        .count()
        % 2
        == 1;
    if fenced || line.matches('`').count() % 2 == 1 && surface != Surface::Code {
        return (Zone::Literal, true);
    }
    let command = |t: &str| {
        t.trim().starts_with(char::is_lowercase)
            && !t.contains(['.', ',', '?', '!'])
            && lang::words(t).count() <= 4
    };
    let sql = ["SELECT ", " FROM", " WHERE", "INSERT INTO", "UPDATE "]
        .iter()
        .filter(|w| line.contains(**w))
        .count()
        > 1;
    if sql && surface != Surface::Chat {
        return (Zone::Literal, true);
    }
    match surface {
        Surface::Terminal
            if line.starts_with("> ")
                && left[..left.len() - line.len()]
                    .trim_end_matches(['\n', '\r'])
                    .ends_with('\\') =>
        {
            (Zone::Literal, true)
        }
        Surface::Terminal => match shell_command(line) {
            Some(cmd)
                if cmd.trim_start().starts_with('#')
                    || in_string(cmd)
                        && !cmd.ends_with("*.")
                        && cmd
                            .rfind(['"', '\''])
                            .is_some_and(|i| lang::words(&cmd[i..]).count() != 1) =>
            {
                (Zone::Prose, true)
            }
            Some(_) => (Zone::Literal, true),
            None if line.contains(" =") || command(line) => (Zone::Literal, true),
            None => (
                Zone::Prose,
                strip_markers(line).trim().is_empty() || lang::words(core).count() == 1,
            ),
        },
        Surface::Code => {
            let sentence = core.ends_with(['.', '!', '?'])
                && lang::words(core).count() >= 3
                && !core.contains(['(', '{', '=', ';']);
            let tag = line.trim_start().starts_with('<')
                && line.rfind('>') > line.rfind('<')
                && !line.contains("=>");
            let signs = line.trim();
            if !signs.is_empty()
                && !signs.contains(char::is_alphanumeric)
                && !in_comment(line)
                && !has("- + # // -- * > ; \" ' `", signs)
                && !in_string(line)
                || signs == "*" && core.contains([';', '='])
            {
                (Zone::Literal, true)
            } else if in_comment(line) || in_string(line) || tag {
                (Zone::Prose, !line.contains(['.', '!', '?']))
            } else if line.trim().is_empty() {
                if sentence
                    && right
                        .trim_start_matches([' ', '\t'])
                        .chars()
                        .next()
                        .is_none_or(|c| c == '\n')
                {
                    (Zone::Prose, false)
                } else {
                    (Zone::Literal, true)
                }
            } else if reads_as_prose(line) {
                (Zone::Prose, !line.contains(['.', '!', '?']))
            } else {
                (Zone::Literal, true)
            }
        }
        Surface::Browser => (
            Zone::Prose,
            left.trim_matches(['"', ' ']).is_empty() && !core.ends_with(['.', '!', '?']),
        ),
        _ => (Zone::Prose, false),
    }
}

fn strip_markers(line: &str) -> &str {
    let mut t = line.trim_start();
    if let Some((digit, r)) = t.split_once('\u{20E3}') {
        if digit.trim_end_matches('\u{FE0F}').len() == 1 {
            t = r.trim_start();
        }
    }
    loop {
        let before = t.len();
        let end = |r: &str| r.is_empty() || r.starts_with(char::is_whitespace);
        for m in [
            "<!--", "/**", "///", "/*", "//", "[ ]", "[x]", "[X]", "[]", "❯", "›", "│", "┃", ">",
            "☐", "☑", "☒", "✓", "✔", "--",
        ] {
            if let Some(r) = t.strip_prefix(m) {
                t = r.trim_start();
                break;
            }
        }
        for m in ["-", "*", "$", "•", "–", "—", "‣", "◦", "▪", "+", "o"] {
            if let Some(r) = t
                .strip_prefix(m)
                .filter(|r| end(r) && (m != "o" || !r.is_empty()))
            {
                t = r.trim_start();
                break;
            }
        }
        let h = t.trim_start_matches('#');
        if h.len() < t.len()
            && t.len() - h.len() <= 6
            && (h.starts_with(' ') || h.is_empty() && t.len() > 1)
        {
            t = h.trim_start();
        }
        let body = t.strip_prefix('(').unwrap_or(t);
        let n = body.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(0);
        let label = &body[..n];
        let ordinal = n > 0 && n <= 3 && label.bytes().all(|b| b.is_ascii_digit())
            || n == 1 && label.bytes().all(|b| b.is_ascii_lowercase())
            || n <= 5 && n > 0 && label.bytes().all(|b| matches!(b, b'i' | b'v' | b'x'));
        if ordinal && body[n..].starts_with(['.', ')']) && end(&body[n + 1..]) {
            t = body[n + 1..].trim_start();
        }
        if t.len() == before {
            return t;
        }
    }
}
fn quote_open(t: &str, literal: bool, cut: bool) -> bool {
    let Some(q) = last(t) else { return false };
    let (b, line) = (strip_last(t), line_of(t));
    let fresh = last(b).is_none_or(|c| {
        c.is_whitespace() || OPENERS.contains(c) || matches!(c, '=' | '—' | '"' | '*' | '>')
    });
    match q {
        '“' => count(line, '„') < count(line, '“'),
        '„' | '‘' | '「' | '‹' | '『' => true,
        '«' => !line_of(b).contains('»') || line_of(b).contains('«'),
        '»' => fresh && !line_of(b).contains('«'),
        '”' | '’' => fresh,
        '"' => {
            if fresh {
                quotes(line) % 2 == 1 || cut
            } else {
                let call = line_of(b).trim_end_matches(char::is_alphabetic);
                let prefixed = call.ends_with(['(', '[', '{', '=', ','])
                    && has("f r b u rb br fr rf", &line_of(b)[call.len()..]);
                (literal || prefixed) && quotes(line) % 2 == 1
            }
        }
        '\'' => fresh,
        _ => false,
    }
}
fn quote_opens(before: &str, after: &str, l: &Lang) -> bool {
    let mut c = after.chars();
    let (q, rest) = (c.next().unwrap_or(' '), c.as_str());
    if has(
        "til cause em bout round tis twas n",
        rest.split(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or(""),
    ) && matches!(q, '\'' | '’')
        || q == '"'
            && rest.starts_with('.')
            && rest[1..].starts_with(char::is_alphanumeric)
            && quotes(line_of(before)).is_multiple_of(2)
    {
        return true;
    }
    if rest
        .chars()
        .next()
        .is_none_or(|n| n.is_whitespace() || CLOSERS.contains(n))
    {
        return false;
    }
    match q {
        '“' => count(line_of(before), '„') <= count(line_of(before), '“'),
        '"' => quotes(line_of(before)).is_multiple_of(2),
        '\'' | '’' => {
            let n = rest
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(rest.len());
            if l.code == "nl" && has("s t n", &rest[..n]) && rest[n..].starts_with(' ') {
                return true;
            }
            !(has("s t d m re ll ve n S", &rest[..n]) || q == '’' && n > 0)
        }
        _ => true,
    }
}
fn linkish(t: &str) -> bool {
    t.contains("://")
        || t.starts_with("www.")
        || t.starts_with("localhost")
        || t.starts_with(['/', '~']) && t.len() > 1
        || t.contains(":\\")
        || t.split_once('@').is_some_and(|(_, d)| d.contains('.'))
        || t.split_once('/')
            .is_some_and(|(h, _)| h.contains('.') && !h.ends_with('.'))
}
fn completes_token(left: &str, core: &str, right: &str, sc: &Scene) -> bool {
    if core.contains(char::is_whitespace)
        || right.is_empty()
        || right.starts_with(char::is_whitespace)
        || core.ends_with('.') && core.starts_with(char::is_uppercase)
    {
        return false;
    }
    let (l, r) = (left_token(left), first_token(right));
    if r.starts_with('@') && r.contains('.') && !core.contains('@') {
        return true;
    }
    if l.is_empty() {
        return false;
    }
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    linkish(l)
        && (l.ends_with(|c: char| !c.is_alphanumeric())
            || r.starts_with(|c: char| "/.?&=#-_:%@".contains(c) || c.is_ascii_lowercase()))
        || sc.zone == Zone::Literal
            && l.ends_with(ident)
            && (r.starts_with(ident) || r.starts_with('('))
            && core.chars().all(ident)
}
fn literal_joint(left: &str, core: &str) -> bool {
    left.ends_with(['#', '@', '$', '\\', '_', '=', '`', '<'])
        || linkish(left_token(left))
        || left.ends_with('.')
        || left.ends_with(['&', '+'])
        || left.ends_with('/') && left_token(left).matches('/').count() > 1
        || core.starts_with(['.', '_'])
}
fn number_goes_on(left: &str, core: &str) -> bool {
    let digits = |t: &str| t.chars().rev().take_while(char::is_ascii_digit).count();
    let (l, r) = (
        digits(strip_last(left)),
        core.chars().take_while(char::is_ascii_digit).count(),
    );
    let next = core
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .trim_end_matches(['.', ',', '!', '?']);
    if line_of(left)
        .trim_end_matches('.')
        .bytes()
        .all(|b| b.is_ascii_digit())
        && last(left) == Some('.')
    {
        return false;
    }
    let before = |t: &str| lower_simple(left_token(t[..t.len() - left_token(t).len()].trim_end()));
    let page = has("page chapter room section step question level day week unit january february march april may june july august september october november december", &before(left));
    if last(left) == Some(':') {
        let clock = next.is_empty() || has("am pm a.m p.m in at on to and against o'clock today tomorrow tonight sharp for or until till", next);
        return clock && (1..=2).contains(&l) && (r == 2 || next == "against" || next.is_empty());
    }
    if last(left) == Some(',') {
        return (1..=3).contains(&l) && r == 3 && !page && !has("would will were was is are", next);
    }
    let subject = left_token(left[..left.len() - left_token(left).len()].trim_end());
    let label = has("page chapter room section step question level day week unit bus gate line row platform table floor flat apartment number part item exercise lesson track january february march april may june july august september october november december", &lower_simple(subject));
    if label {
        return false;
    }
    let version = subject.starts_with(char::is_uppercase) && !has("I It We The", subject)
        || has("version v node release build", &lower_simple(subject));
    let next = if has("is was or and has had will can came introduces adds brings fixes improves breaks removes beta alpha on in for", next) { "" } else { next };
    let alone = next.is_empty()
        || has(
            "percent million billion trillion degrees times x am pm a.m p.m",
            next,
        );
    last(left) == Some('.')
        && (1..=3).contains(&l)
        && r > 0
        && (alone || version && !next.ends_with('s'))
}
fn dot_goes_on(left: &str, core: &str, sc: &Scene) -> bool {
    let l = left_token(left).trim_end_matches('.');
    let one = !core.contains(char::is_whitespace)
        && (core.starts_with(char::is_lowercase)
            || sc.zone == Zone::Literal && core.starts_with(char::is_alphabetic))
        && !core.ends_with('.');
    let dotted = !core.contains(char::is_whitespace) && core.trim_end_matches('.').contains('.');
    if l == "www" && (one || dotted) {
        return true;
    }
    one && l.ends_with(|c: char| c.is_alphanumeric())
        && (sc.zone == Zone::Literal
            || has(ENDINGS, core)
            || core == "env"
            || l.contains(['_', '/', '\\', '@']) && token_shaped(l))
}
const ENDINGS: &str = "com org net dev app gov edu html css js ts tsx jsx json md txt pdf docx xlsx pptx csv zip png jpg jpeg svg gif mp3 mp4 py rs go java kt sh yml yaml toml xml sql log lock";

fn gap(before: &str, after: &str, sc: &Scene, ours: bool) -> bool {
    let (Some(a), Some(b)) = (last(before.trim_end_matches(BLANK)), after.chars().next()) else {
        return false;
    };
    if a.is_whitespace() || b.is_whitespace() || a == '\u{200C}' || b == '\u{200C}' {
        return false;
    }
    if fullwidth(a) || fullwidth(b) || unspaced(a) && unspaced(b) {
        return false;
    }
    if unspaced(a) && !b.is_alphanumeric() {
        return false;
    }
    if (hangul(a) || a.is_ascii_alphanumeric()) && hangul(b) && particle(before, after) {
        return false;
    }
    if (unspaced(a) || unspaced(b)) && (a.is_alphanumeric() || is_emoji(a)) {
        return mixed_gap(before, after, a, b);
    }
    if unspaced(b) && ".,!?:;…".contains(a) {
        return last(strip_last(before)).is_some_and(|c| c.is_ascii_alphanumeric());
    }
    let literal = sc.zone == Zone::Literal;
    if ours && matches!(sc.surface, Surface::Code | Surface::Terminal) {
        if let Some(space) = code_gap(before, after, a, b, literal, sc.surface) {
            return space;
        }
    }
    if ours && glued_marker(line_of(before), sc) {
        let item = !matches!(a, '-' | '+') || counts_things(after);
        return !(b.is_ascii_digit()
            && !a.is_alphanumeric()
            && a != ')'
            && !(item && after.contains(' '))
            || a == '*' && b == '*');
    }
    if joins_left(before, after, a, b, sc, ours) || joins_right(before, after, a, b, literal, sc) {
        return false;
    }
    let saint = after.starts_with("St.") && after[3..].trim_start().starts_with(char::is_uppercase);
    !(a.is_ascii_digit()
        && !saint
        && has(
            "st nd rd th x",
            &first_token(after)
                .trim_end_matches(['.', ','])
                .to_lowercase(),
        ))
}
fn counts_things(after: &str) -> bool {
    let next = after
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .trim_end_matches(['.', ',', '!', '?']);
    !next.is_empty() && !has("degrees percent celsius fahrenheit below in on at today tomorrow tonight outside overnight this from", next)
        || after.split(' ').next().unwrap_or("").contains(':')
}
fn code_gap(
    before: &str,
    after: &str,
    a: char,
    b: char,
    literal: bool,
    surface: Surface,
) -> Option<bool> {
    let token = left_token(before);
    let line = line_of(before).trim_start();
    let first = first_token(after);
    let shell = surface == Surface::Terminal;
    let ident = b.is_alphanumeric() || matches!(b, '_' | '{' | '(');
    let hex = first.trim_end_matches([';', ',', ')']);
    if a == '#' && matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
        || ["0x", "0b", "0o"]
            .iter()
            .any(|p| token.to_ascii_lowercase().ends_with(p))
            && b.is_ascii_hexdigit()
        || a == '%' && token.ends_with("\"%")
    {
        return Some(false);
    }
    if !shell
        && (token == "--" && line == "--" && first.contains(['-', ':'])
            || a == ':' && token.starts_with("//") && token.len() > 3)
    {
        return Some(false);
    }
    if !literal {
        return None;
    }
    if a.is_alphanumeric() {
        let extension = b == '.'
            && has(
                ENDINGS,
                first[1..].trim_end_matches(|c: char| !c.is_alphanumeric()),
            );
        if shell {
            let closes = matches!(b, ')' | ']' | '}' | ',' | ';' | ':' | '=')
                || extension && first.len() > 1;
            return (!ident && !closes && !matches!(b, '"' | '\'' | '`')).then_some(true);
        }
        const KEYWORDS: &str = "return in from import assert yield await not and or if while for with as case else throw new delete typeof echo print include require use match let const var is of";
        let keyword = has(KEYWORDS, token)
            || token.len() > 1 && token.bytes().all(|b| b.is_ascii_uppercase()) && token == line;
        if keyword && !matches!(b, ')' | ']' | '}' | ',' | ';' | ':' | '"' | '\'' | '`') {
            return Some(true);
        }
        let operator = first.len() < after.trim_end().len()
            && first.len() <= 3
            && first.chars().all(|c| "<>=+-*/%&|!?".contains(c));
        return (operator || first.starts_with("==") || first.starts_with("!=")).then_some(true);
    }
    match a {
        ':' if shell => Some(false),
        ':' if token.contains('[') || before.ends_with("::") => Some(false),
        ':' if has("hover focus active before after not visited first-child last-child nth-child root disabled checked", first.trim_end_matches(['{', ',', '('])) => Some(false),
        ':' if token.len() > 1 => Some(true),
        '~' => Some(!(b.is_ascii_digit() || b == '/')),
        '+' if shell && token == "+" => Some(false),
        '-' if shell && (b == '-' || b.is_uppercase()) && token == "--" => Some(true),
        '-' if !shell && token == "--" => Some(false),
        '>' if before.ends_with("->") => Some(token == "->"),
        '<' | '>' if token == "<<" || token == ">>" => Some(true),
        '&' if token == "&&" => Some(true),
        '&' | '*' if !shell && !token[..token.len() - 1].ends_with(char::is_alphanumeric) => Some(false),
        '$' => Some(false),
        '.' if shell && token == "." => Some(b != '/'),
        '.' if b.is_uppercase() && after.contains(' ') => Some(true),
        '.' if ident => Some(false),
        '&' | '|' | ';' if shell => Some(true),
        _ => None,
    }
}
fn glued_marker(line: &str, sc: &Scene) -> bool {
    !line.is_empty()
        && !line.ends_with(char::is_whitespace)
        && (strip_markers(line).is_empty()
            || sc.surface == Surface::Code
                && ["#", "//", "--"]
                    .iter()
                    .any(|m| line.strip_suffix(m).is_some_and(|l| l.ends_with(' '))))
        && !(line.ends_with('*') && sc.right.starts_with('*'))
        && !(sc.zone == Zone::Literal && line.trim() == "--")
}
fn mixed_gap(before: &str, after: &str, a: char, b: char) -> bool {
    if is_emoji(a) || is_emoji(b) || !a.is_alphanumeric() || a.is_numeric() || b.is_numeric() {
        return false;
    }
    let near = [tail(before, 120), front(after, 120)];
    let (mut wide, mut narrow, mut spaced, mut tight) = (0, 0, false, false);
    for t in near {
        let c: Vec<char> = t.chars().collect();
        for w in c.windows(2) {
            let (x, y) = (w[0], w[1]);
            tight |=
                unspaced(x) && y.is_ascii_alphabetic() || x.is_ascii_alphabetic() && unspaced(y);
        }
        for w in c.windows(3) {
            spaced |= w[1] == ' '
                && (unspaced(w[0]) && w[2].is_ascii_alphanumeric()
                    || w[0].is_ascii_alphanumeric() && unspaced(w[2]));
        }
        wide += c.iter().filter(|c| unspaced(**c)).count();
        narrow += c
            .iter()
            .filter(|c| c.is_alphabetic() && !unspaced(**c))
            .count();
    }
    spaced || !tight && narrow > 2 * wide
}
fn particle(before: &str, after: &str) -> bool {
    const P: &str = "은 는 가 을 를 에 에서 에서만 에서도 까지만 으로만 로만 부터는 에게 한테 께 의 와 과 로 으로 도 만 까지 부터 처럼 보다 마다 조차 밖에 이나 이랑 랑 하고 이라고 라고 에는 에도 에서는 으로는 입니다 이에요 예요 이었어요 였어요 이었습니다";
    let next = after.split_whitespace().nth(1).unwrap_or("");
    if after.starts_with("만 ") && next.starts_with('원')
        || after.starts_with("하고 ") && next.starts_with('있')
    {
        return false;
    }
    has(P, first_token(after).trim_end_matches(['.', ',']))
        && !last(before).is_some_and(|c| "은는을를에의".contains(c))
}
fn joins_left(before: &str, after: &str, a: char, b: char, sc: &Scene, ours: bool) -> bool {
    let rest = &after[b.len_utf8()..];
    let n = rest.chars().next();
    let word_next = n.is_some_and(|c| c.is_alphanumeric());
    let literal = sc.zone == Zone::Literal;
    match b {
        'n' if ours
            && a.is_alphabetic()
            && (after.starts_with("n't") || after.starts_with("n’t")) =>
        {
            true
        }
        '@' if a.is_alphanumeric() => {
            let host = first_token(rest)
                .split(['/', ':', '?'])
                .next()
                .unwrap_or("")
                .trim_end_matches(['.', ',', '!']);
            host.rsplit_once('.').is_some_and(|(h, end)| {
                !h.is_empty()
                    && (has(ENDINGS, end) || end.len() == 2)
                    && end.chars().all(|c| c.is_ascii_lowercase())
            })
        }
        '#' if ours && word_next && linkish(left_token(before)) => true,
        '.' if a.is_alphanumeric()
            && has(
                ENDINGS,
                first_token(rest).trim_end_matches(|c: char| !c.is_alphanumeric()),
            ) =>
        {
            true
        }
        '.' if n.is_some_and(|c| c.is_ascii_digit()) => a.is_ascii_digit() || literal,
        '.' => {
            !(n.is_some_and(char::is_alphabetic) && !literal || word_next && !a.is_alphanumeric())
        }
        ':' if a.is_ascii_digit() && n.is_some_and(|c| c.is_ascii_digit()) => true,
        ':' | ';'
            if (n.is_some_and(|c| ")(DPp-|3/*'".contains(c)) || has("O o", rest.trim_end()))
                && !literal =>
        {
            false
        }
        ':' if word_next
            && rest.find(':').is_some_and(|i| {
                rest[..i]
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
            }) =>
        {
            false
        }
        '?' | '!' | ';' | ':'
            if ours && sc.lang.code == "fr" && !word_next && a.is_alphanumeric() =>
        {
            false
        }
        '!' if n == Some('[') => false,
        '%' | '°' | '²' | '³' | '‰' => b != '°' || a.is_numeric() && !ours,
        '·' => true,
        '"' | '\'' | '’' | '”' | '»' | '“' => {
            !quote_opens(before, after, sc.lang) || b == '”' || b == '»' && before.contains('«')
        }
        '-' => {
            !(n == Some('-')
                || n == Some('>')
                || n == Some(' ')
                || n.is_none_or(|c| c.is_ascii_digit()) && a.is_alphabetic()
                || literal && a.is_alphanumeric() && word_next && sc.surface == Surface::Terminal)
        }
        '–' | '—' => n != Some(' '),
        '/' if n == Some(' ') => false,
        '/' => {
            let word = rest
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or("");
            !(rest.contains('/')
                || matches!(n, Some('*' | '/'))
                || sc.surface == Surface::Terminal
                || ours
                    && word.len() > 1
                    && !has(
                        "or and off no her she min sec hr day week month year km kg",
                        word,
                    )
                    && !linkish(left_token(before)))
        }
        '(' | '[' | '{' => literal && b != '{' || rest.starts_with(')'),
        '~' if !rest.starts_with('~') => false,
        '`' | '*' | '_' | '~' => {
            let bare = after.trim_start_matches(b);
            if before_run(before, b).is_multiple_of(2)
                && bare.len() > 1
                && !bare.starts_with([' ', '.', ','])
                || bare.starts_with('.')
                    && bare[1..].starts_with(char::is_alphanumeric)
                    && before_run(before, b).is_multiple_of(2)
            {
                false
            } else if n == Some(' ') {
                before_run(before, b) % 2 == 1
            } else {
                (before_run(before, b) % 2 == 1) && (literal || before.contains(b))
                    || !after
                        .trim_start_matches(b)
                        .starts_with(|c: char| c.is_alphanumeric() || c == '.' || c == '/')
                        && b != '*'
                    || b == '*'
                        && !after
                            .trim_start_matches(b)
                            .starts_with(|c: char| c.is_alphanumeric())
                        && n != Some('/')
            }
        }
        '<' => rest.starts_with('/') || literal,
        '>' => literal || before.contains('<'),
        '=' if after.starts_with("==") && before_run(before, '=') % 2 == 1 => true,
        '=' | '&' | '+' | '^' => literal && n != Some(' ') && !(b == '&' && n == Some('&')),
        '$' => literal && !a.is_alphanumeric(),
        _ => CLOSERS.contains(b),
    }
}
fn quotes(line: &str) -> usize {
    let (mut open, mut prev, mut n) = (false, ' ', 0);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let inches = prev.is_ascii_digit()
            && !open
            && chars.peek().is_none_or(|n| n.is_whitespace() || *n == ',');
        if c == '"' && !inches {
            open = !open;
            n += 1;
        }
        prev = c;
    }
    n
}
fn before_run(before: &str, m: char) -> usize {
    let (mut n, mut prev) = (0, ' ');
    for c in line_of(before).chars() {
        if c == m && prev != m {
            n += 1;
        }
        prev = c;
    }
    n
}
fn joins_right(before: &str, after: &str, a: char, b: char, literal: bool, sc: &Scene) -> bool {
    let run = before.trim_end_matches(a);
    let p = last(strip_last(before));
    let sentence = b.is_uppercase()
        && after.contains(' ')
        && lang::words(after)
            .next()
            .is_some_and(|w| has(lang::EN.closed, &lower_simple(w)));
    let symbols = before.trim_end_matches(|c| "&+=×÷<>|~^:!-/*".contains(c));
    let tight = !(symbols.is_empty() || symbols.ends_with(char::is_whitespace));
    match a {
        '"' | '\'' | '“' | '”' | '’' | '»' | '«' | '„' | '‘'
            if quote_open(before, literal, sc.open) =>
        {
            true
        }
        '\'' if b.is_ascii_digit() && p.is_some_and(|c| c.is_ascii_digit()) => true,
        '\'' | '’'
            if p.is_some_and(char::is_alphabetic)
                && has(
                    "t s re ve ll d m",
                    first_token(after).trim_end_matches(['.', ',', '!', '?']),
                ) =>
        {
            true
        }
        '\'' | '’' => elision(before, sc.lang),
        '(' if sad(before) => false,
        '«' | '“' | '‘' => false,
        '_' if before.ends_with("___") && after.contains(' ') => false,
        '~' if !literal && run.ends_with(' ') && b.is_alphabetic() => false,
        '`' | '*' | '_' | '~' => {
            let opened = last(run).is_none_or(|c| {
                c.is_whitespace() || OPENERS.contains(c) || matches!(c, '*' | '_' | '~' | '"')
            });
            opened || a == '_' && literal || a == '*' && literal && tight
        }
        ')' | ']' | '}' => literal && b == '.',
        '/' if run.ends_with(' ')
            && !run.trim().is_empty()
            && !literal
            && sc.surface != Surface::Terminal =>
        {
            false
        }
        '/' if emoticon(left_token(before)) => false,
        '^' if emoticon(left_token(before)) => false,
        '/' if b.is_uppercase()
            && after.contains(' ')
            && !literal
            && (linkish(left_token(before)) || left_token(before).len() > 4)
            && lang::words(after)
                .next()
                .is_some_and(|w| is_english(&lower_simple(w))) =>
        {
            false
        }
        '/' => !(p == Some('w') && b.is_alphabetic()),
        '+' | '#'
            if b.is_alphabetic()
                && !literal
                && (suffix_sign(before.trim_end_matches(a))
                    || a == '+' && product(before, sc.core)) =>
        {
            false
        }
        '#' | '@' if sentence => false,
        '\\' | '#' | '@' | '−' | '±' | '√' | '־' => true,
        '$' | '€' | '£' | '¥' | '₹' => {
            if left_token(run).is_empty() || run.ends_with(|c| OPENERS.contains(c)) {
                let name = first_token(after).trim_end_matches(|c: char| !c.is_alphanumeric());
                b.is_numeric()
                    || !b.is_alphabetic() && !run.trim_end().ends_with(|c: char| c.is_numeric())
                    || a == '$' && (literal || name.len() > 1 && !name.contains(char::is_lowercase))
            } else {
                b.is_numeric() && run.ends_with(char::is_uppercase) || literal && a == '$'
            }
        }
        '-' if before.ends_with(" --") && !after.contains(' ') && b.is_ascii_lowercase() => true,
        '-' if before.ends_with("--") => {
            !run.ends_with(char::is_whitespace) || sc.surface == Surface::Terminal || literal
        }
        '-' if run.trim_end().ends_with(|c: char| c.is_ascii_digit())
            || run.trim_end().ends_with(" am")
            || run.trim_end().ends_with(" pm") =>
        {
            !run.ends_with(char::is_whitespace)
        }
        '-' => {
            !run.ends_with(char::is_whitespace)
                || literal
                || b.is_ascii_digit() && !counts_things(after)
        }
        '+' if b.is_ascii_digit()
            && run.ends_with(' ')
            && !run
                .trim_end()
                .ends_with(|c: char| c.is_ascii_digit() || c == ')') =>
        {
            true
        }
        '–' | '—' => !run.ends_with(char::is_whitespace) && !run.is_empty(),
        '=' if before.ends_with("==") && sc.right.starts_with("==") => true,
        '&' | '+' | '=' | '×' | '÷' | '<' | '^' => {
            tight || a == '<' || a == '^' || a == '=' && linkish(left_token(before))
        }
        '|' => false,
        '>' if before.ends_with("=>") || before.ends_with("->") => tight && p.is_none(),
        '>' => {
            let tag = before.rfind('<').map(|i| &before[i..]);
            tag.map_or(tight, |t| {
                !t.starts_with("</") && !t.contains(' ') || t.contains('=')
            })
        }
        '.' | ',' | ':' if b.is_ascii_digit() && number_goes_on(before, after) => true,
        '.' if literal && b.is_alphanumeric() && p.is_some_and(|c| "/*~'\"".contains(c)) => true,
        '.' if left_token(before) == "." && b.is_ascii_lowercase() && !after.contains(' ') => true,
        '.' => dot_goes_on(before, after, sc) || before.ends_with("...") && literal,
        ':' if run.ends_with(' ') && after.trim_end().ends_with(':') && !after.contains(' ') => {
            true
        }
        ':' => {
            before.trim() == ":"
                || linkish(left_token(before)) && in_address(after)
                || before.ends_with("::")
        }
        '?' if linkish(left_token(before)) && in_address(after) => true,
        '!' => literal && !p.is_some_and(char::is_alphanumeric),
        '°' => has("C F", first_token(after).trim_end_matches('.')),
        '·' => p.is_some_and(|c| c.is_ascii_alphabetic()),
        '%' => literal,
        'و' | 'ב' | 'ל' | 'ה' | 'ו' | 'מ' | 'כ' | 'ש' => p.is_none_or(char::is_whitespace),
        'Q' => b.is_ascii_digit() && p.is_none_or(|c| !c.is_alphanumeric()),
        c => OPENERS.contains(c),
    }
}
fn product(before: &str, core: &str) -> bool {
    let w = left_token(before).trim_end_matches('+');
    w.len() > 5
        && w.starts_with(char::is_uppercase)
        && w.chars().all(char::is_alphabetic)
        && w != "Option"
        && w != "Control"
        && w != "Command"
        && core.contains(' ')
}
fn in_address(core: &str) -> bool {
    !core.contains(char::is_whitespace)
        && !core.starts_with(char::is_uppercase)
        && !core.ends_with(['.', '!', '?'])
}
fn suffix_sign(t: &str) -> bool {
    let w = left_token(t);
    w.ends_with(|c: char| c.is_ascii_digit()) || w.len() == 1 && w.starts_with(char::is_uppercase)
}
fn elision(before: &str, l: &Lang) -> bool {
    let w = last_word(strip_last(before)).to_lowercase();
    has("l d j m t s n c qu jusqu lorsqu puisqu quoiqu", &w)
        && (l.code != "en" || has("l d j qu", &w))
        || has(
            "dell all nell sull dall un quest quell bell sant c dov anch aujourd",
            &w,
        )
        || w == "o" && l.code == "en"
}

const TITLES: &str = "mr mrs ms mx dr prof gov sen rep gen col capt sgt lt rev hon pres st mt fr sr sra srta hr m mme mlle";
const MID: &str = "a.k.a aka excl inkl aprox max m.in zzgl e.g i.e eg ie vs approx cf fig figs pp vol ch incl esp resp ca bzw z.b d.h u.a p.ej ej par ex bijv np tzn např напр т.е";
const ATTRIBUTIVE: &str = "al apt avg temp qty bldg yrs yr bros tues thur thurs u.s u.k u.n e.u jr sr ft in oz lb lbs tbsp tsp min sec hr hrs mi yd dept est no jan feb mar apr jun jul aug sep sept oct nov dec mon tue wed thu fri";
const EITHER: &str =
    "etc a.m p.m am pm inc ltd co corp llc ph.d m.d b.a m.a m.b.a d.c l.a ave rd blvd st usw";
const QUOTATIVE: &str = "said say says saying asked asks replied replies answered whispered shouted yelled wrote writes read reads added thought called titled goes went like carved sagte dit dijo disse сказал";

fn flow(t: &str, sc: &Scene) -> Flow {
    let trimmed = t.trim_end();
    let blank = &t[trimmed.len()..];
    let rest = strip_markers(line_of(t)).trim_end();
    if blank.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
        && sc.lang.code == "de"
        && trimmed.ends_with(',')
    {
        return Flow::Keep;
    }
    if blank.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return Flow::Start;
    }
    if trimmed.is_empty() {
        return if sc.open { Flow::Keep } else { Flow::Start };
    }
    if rest.is_empty() {
        return Flow::Start;
    }
    if blank.contains('\t') && !trimmed.ends_with(['.', '!', '?', '"', '”', ')', '*', '_']) {
        return Flow::Keep;
    }
    let t = tidy(trimmed);
    let Some(c) = last(t) else { return Flow::Start };
    let b = strip_last(t);
    if c == '/' && b.ends_with(' ') {
        return Flow::Keep;
    }
    let clause = sc.head.is_some_and(|h| opens_clause(&h));
    let onward = sc.head.is_some_and(|h| continues(&h));
    if t.ends_with(" ~") {
        return Flow::Keep;
    }
    if matches!(c, '/' | '^' | '_') && emoticon(left_token(t)) {
        return after_symbol(&t[..t.len() - left_token(t).len()], clause, sc);
    }
    match c {
        '\u{FFFC}' => flow(b, sc),
        '*' | '_' | '~' | '`' => {
            let r = t.trim_end_matches(c);
            if r.is_empty() {
                Flow::Start
            } else {
                flow(r, sc)
            }
        }
        '"' | '“' | '”' | '‘' | '’' | '\'' | '«' | '»' | '„' => {
            let code = matches!(sc.surface, Surface::Code | Surface::Terminal);
            let open = quote_open(t, code, false);
            if !open
                && matches!(c, '\'' | '’')
                && last(b).is_some_and(char::is_alphanumeric)
                && count(line_of(b), c) == 0
            {
                return Flow::Inside;
            }
            if open {
                opened_quote(b, c, sc)
            } else {
                closed_quote(b, sc)
            }
        }
        ')' | ']' | '}' | '）' => match opener(t, c) {
            Some(i) => {
                let out = &t[..i];
                if !strip_markers(line_of(out)).trim().is_empty() {
                    flow(out, sc)
                } else if c == ']' {
                    Flow::Start
                } else {
                    Flow::Keep
                }
            }
            None => after_symbol(
                b.trim_end_matches(|c: char| ")(:;-=".contains(c)),
                clause,
                sc,
            ),
        },
        '(' if sad(t) => after_symbol(
            strip_last(b).trim_end_matches([':', ';', '-', '\'', '=']),
            clause,
            sc,
        ),
        '(' | '[' | '{' | '（' => bracketed(flow(b, sc)),
        '¿' | '¡' => flow(b, sc),
        ',' | '،' | '、' | '，' | '；' | '؛' => Flow::Inside,
        ';' => {
            if last(b).is_some_and(greek) {
                Flow::Start
            } else {
                Flow::Inside
            }
        }
        '·' | '\u{387}' => Flow::Inside,
        ':' | '：' => colon(b, sc),
        '…' => ellipsis(b, sc),
        '.' if b.ends_with('.') => ellipsis(b.trim_end_matches('.'), sc),
        '.' => period(b, clause, onward, sc),
        '!' | '?' | '。' | '！' | '？' | '।' | '॥' | '۔' | '؟' | '։' | '។' | '။' => {
            Flow::Start
        }
        '/' if matches!(sc.surface, Surface::Code | Surface::Terminal) => Flow::Keep,
        '-' | '–' | '—' | '−' | '%' | '€' | '$' | '£' | '¥' | '°' | '+' | '&' | '/' | '×' | '=' => {
            Flow::Inside
        }
        '>' if closing_tag(t).is_some() => flow(&t[..closing_tag(t).unwrap_or(0)], sc),
        '|' | '│' | '>' | '→' | '⇒' | '➜' | '▸' => Flow::Keep,
        c if is_emoji(c) => after_symbol(
            t.trim_end_matches(|c: char| is_emoji(c) || c == ' '),
            clause,
            sc,
        ),
        _ => {
            let near = tail(t, 60);
            if unspaced(c)
                && near.chars().filter(|c| unspaced(*c)).count() * 2
                    > near.chars().filter(char::is_ascii_alphabetic).count()
            {
                return Flow::Keep;
            }
            let w = left_token(t);
            if emoticon(w) {
                return after_symbol(&t[..t.len() - w.len()], clause, sc);
            }
            if has("TODO FIXME NOTE HACK WIP", w) {
                return Flow::Keep;
            }
            if w.len() == rest.trim_end().len()
                && (w.starts_with('@') || w.starts_with('/') && !w[1..].contains('/'))
            {
                return if w.starts_with('/') && lang::words(sc.core).count() < 2
                    || w.starts_with('@')
                    || sc.surface == Surface::Terminal
                {
                    Flow::Keep
                } else {
                    Flow::Inside
                };
            }
            let greeted = lower_simple(last_word(t));
            let plain = has("hi hello hey", &greeted)
                && !matches!(sc.surface, Surface::Code | Surface::Terminal)
                && head(sc.core).is_some_and(|h| only_a_word(h.word));
            if has("dear hi hello hey dr mr mrs ms prof", &greeted) && !clause && !onward && !plain
            {
                return Flow::Keep;
            }
            Flow::Inside
        }
    }
}
fn sad(t: &str) -> bool {
    [":(", ";(", "=(", ":-(", ":'("].iter().any(|s| {
        t.strip_suffix(s)
            .is_some_and(|r| r.is_empty() || r.ends_with(char::is_whitespace))
    })
}
fn emoticon(w: &str) -> bool {
    matches!(
        w,
        "<3" | "xD" | "XD" | "xx" | "xo" | ":/" | ":-/" | "^^" | "^_^" | "-_-"
    ) || w.len() <= 3
        && w.starts_with([':', ';', '='])
        && w.ends_with(['D', 'P', 'p', 'O', 'o', '3'])
}
fn greek(c: char) -> bool {
    matches!(c as u32, 0x370..=0x3FF | 0x1F00..=0x1FFF)
}
fn bracketed(outer: Flow) -> Flow {
    if outer == Flow::Inside {
        Flow::Inside
    } else {
        Flow::Start
    }
}
fn opener(t: &str, close: char) -> Option<usize> {
    let open = match close {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => '（',
    };
    let mut depth = 0;
    for (i, c) in t.char_indices().rev().take(400) {
        if c == close {
            depth += 1;
        }
        if c == open {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}
fn closing_tag(t: &str) -> Option<usize> {
    let at = t.rfind("</")?;
    let inner = &t[at + 2..t.len() - 1];
    (!inner.is_empty()
        && inner.chars().all(|c| c.is_ascii_alphanumeric())
        && !t[..at].ends_with('>'))
    .then_some(at)
}
fn opened_quote(b: &str, q: char, sc: &Scene) -> Flow {
    let before = b.trim_end();
    if matches!(sc.surface, Surface::Code | Surface::Terminal) {
        return Flow::Keep;
    }
    if before.ends_with(',')
        && (before.contains(",\"") || before.contains(",”"))
        && has(QUOTATIVE, &lower_simple(last_word(before)))
    {
        return Flow::Inside;
    }
    if flow(b, sc) != Flow::Inside
        || before.ends_with([',', ':'])
        || !left_token(before).contains('-') && has(QUOTATIVE, &lower_simple(last_word(before)))
    {
        return Flow::Start;
    }
    let close = match q {
        '“' => '”',
        '«' => '»',
        '„' => '“',
        '‘' => '’',
        c => c,
    };
    let inner = sc
        .core
        .find(close)
        .map(|i| &sc.core[..i])
        .or(
            (sc.right.starts_with(close) && before.ends_with(char::is_alphabetic))
                .then_some(sc.core),
        );
    let term = |t: &str| {
        lang::words(t).count() <= 3
            && !lang::words(t)
                .skip(1)
                .any(|w| w.starts_with(char::is_uppercase))
    };
    if inner.is_some_and(term) {
        Flow::Inside
    } else {
        Flow::Keep
    }
}
fn closed_quote(b: &str, sc: &Scene) -> Flow {
    match last(b.trim_end()) {
        Some('.') => Flow::Start,
        Some('—' | '–' | '-') if sc.head.is_some_and(|h| opens_clause(&h)) => Flow::Keep,
        Some('!' | '?' | '…') => {
            if speech_tag(sc) {
                Flow::Inside
            } else {
                Flow::Start
            }
        }
        _ => Flow::Inside,
    }
}
fn speech_tag(sc: &Scene) -> bool {
    let w: Vec<String> = lang::words(sc.core).take(5).map(lower_simple).collect();
    let Some(h) = w.first() else { return false };
    let verb = w.iter().skip(1).any(|x| has("said asked shouted yelled whispered replied answered cried called added laughed muttered screamed demanded wondered exclaimed says asks sagte fragte rief", x)) || has("sagte fragte rief dit dijo disse said asked", h);
    if has("nobody everyone everybody no", h) {
        return false;
    }
    verb && w.len() <= 5 && (has("he she they i we it the a my his her our their sagte fragte rief dit dijo disse said asked", h) || w.len() <= 3)
}
fn after_symbol(before: &str, clause: bool, sc: &Scene) -> Flow {
    let f = flow(before, sc);
    if f != Flow::Inside || left_dangles(before, sc.lang) {
        return f;
    }
    if clause || !sc.head.is_some_and(|h| continues(&h)) {
        Flow::Keep
    } else {
        Flow::Inside
    }
}
fn ellipsis(b: &str, sc: &Scene) -> Flow {
    if b.trim_end().ends_with(',') || left_dangles(b, sc.lang) {
        Flow::Inside
    } else {
        Flow::Keep
    }
}
fn colon(b: &str, sc: &Scene) -> Flow {
    let line = strip_markers(line_of(b));
    let said = line
        .rsplit(['.', '!', '?'])
        .next()
        .unwrap_or(line)
        .trim_start_matches(['*', '_', '"', ' ']);
    let label = lang::words(said).count() <= 2;
    let list = sc.core.contains(',')
        && [" and ", " or ", " und ", " et ", " y ", " e "]
            .iter()
            .any(|w| sc.core.contains(w))
        && !sc.head.is_some_and(|h| opens_clause(&h));
    if label {
        if said.starts_with(char::is_uppercase) {
            Flow::Start
        } else {
            Flow::Keep
        }
    } else if list {
        Flow::Inside
    } else {
        Flow::Keep
    }
}
fn period(b: &str, clause: bool, onward: bool, sc: &Scene) -> Flow {
    let word = left_token(b).trim_start_matches(['(', '"', '“', '[']);
    let mut w = lower_simple(word);
    if w.chars().count() == 1 && b.len() > word.len() {
        let prev = left_token(b[..b.len() - word.len()].trim_end());
        if prev.ends_with('.') {
            w = format!("{}{w}", lower_simple(prev));
        }
    }
    let initial = word.chars().count() == 1 && word.starts_with(char::is_uppercase);
    let digits = sc.core.starts_with(|c: char| c.is_numeric());
    let earlier = b[..b.len() - left_token(b).len()].trim_end();
    let numbered = earlier.ends_with(|c: char| c.is_ascii_digit());
    if has(MID, &w)
        || w == "no" && digits
        || w == "es" && last_word(earlier) == "ad"
        || numbered && has("min sec in", &w) && onward
        || lang::words(line_of(b)).count() <= 3 && line_of(b).starts_with("The ") && (has(EITHER, &w) || has(ATTRIBUTIVE, &w))
        || sc.lang.code == "de"
            && (w.len() > 4 && w.ends_with("str")
                || w.bytes().all(|b| b.is_ascii_digit())
                    && has("am vom zum bis den dem der ab", &lower_simple(last_word(earlier))))
    {
        return Flow::Inside;
    }
    if initial || has(TITLES, &w) && word.starts_with(char::is_uppercase) && w != "st" {
        return if has("sr", &w) && !clause {
            Flow::Inside
        } else {
            Flow::Keep
        };
    }
    if has(EITHER, &w) && !has("am pm in al co", &w)
        || has(ATTRIBUTIVE, &w) && !has("in no min sec est mar sun", &w)
    {
        let verb = has(
            "is was are were has have had will would can could",
            &sc.head.map_or(String::new(), |h| lower_simple(h.word)),
        );
        let next = sc.core.split_whitespace().nth(1).unwrap_or("");
        if !clause
            && !onward
            && has("is are was were have has", next)
            && lang::words(line_of(b)).count() > 4
        {
            return Flow::Keep;
        }
        return if clause && !(verb && !sc.core.ends_with('?')) {
            Flow::Start
        } else if onward || has(ATTRIBUTIVE, &w) {
            Flow::Inside
        } else {
            Flow::Keep
        };
    }
    Flow::Start
}
fn title_case(core: &str) -> bool {
    let w: Vec<&str> = lang::words(core)
        .skip(1)
        .filter(|w| w.chars().count() >= 4)
        .collect();
    w.len() >= 2
        && !core.contains(['.', ',', '!', '?'])
        && w.iter()
            .all(|w| w.starts_with(char::is_uppercase) && is_ordinary(w))
}
fn names_technology(w: &str) -> bool {
    has("React Swift Rust Go Express Spring Flask Node Redis Next Vite Svelte Vue Angular Ember Docker Flutter Unity Postgres Python Ruby Java Dart Elm Bash Make Bun Chrome Edge Safari Slack Stripe Notion Linear Discord Windows", w)
}
fn heading_in_capitals(line: &str, right: &str) -> bool {
    let capitals = lang::words(line)
        .filter(|w| w.starts_with(char::is_uppercase))
        .count();
    let marked = line.starts_with('#') && capitals >= 2
        || capitals >= 3
            && right.trim_start().starts_with(char::is_uppercase)
            && !line.contains(['.', ',', '!', '?']);
    marked && lang::words(line).all(|w| w.starts_with(char::is_uppercase) || w.len() < 4)
}
