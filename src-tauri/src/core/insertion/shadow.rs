//! The shadow document: per window, one best reconstruction of what stands before the caret.
//!
//! It holds only text that Verenu itself inserted (at most CAP bytes), in memory, never what the app showed. Of the
//! app's text it keeps one 64-bit fingerprint per recent paste, to recognise a view that lags behind it.
//! Any input lowers its trust. `resolve` is the only place where the app's view, the memory and the platform's
//! senses meet.
use super::lang::{has, words, EN};
use super::place::{Caret, Trust};
use super::types::*;
use super::words::{continues, head, is_english, left_dangles, opens_clause, token_shaped};

const CAP: usize = 200;
const WINDOWS: usize = 8;
/// Memory is dropped after this long without use, and counts as "maybe moved" earlier where input is invisible.
const FORGET: u64 = 2 * 3600;
const DOUBT: u64 = 1800;
/// After unread input in a place where Enter sends, a pause this long means a new message, not a next word.
const NEW_MESSAGE: u64 = 20;
/// A view with other text than our last paste is only believed to be late, or about another control, for so long.
/// After that the text in it counts. An empty view has no text to count, see `resolve`.
const LAG: u64 = 10;

struct Window {
    id: u64,
    left: String,
    /// Unknown text may stand before `left`.
    open: bool,
    trust: Trust,
    idle: u64,
    /// Our latest pastes with no input since: (fingerprint of the field before it, bytes pasted).
    pastes: Vec<(u64, usize)>,
    before: Option<u64>,
}

fn hash(t: &str) -> u64 {
    t.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}
/// Only the text near the caret: editors differ in how much of the field they hand over from one read to the next.
fn fingerprint(left: &str) -> u64 {
    hash(cut_front(left, 80)) ^ u64::from(left.is_empty())
}
fn blank(t: &str) -> bool {
    t.chars()
        .all(|c| c.is_whitespace() || matches!(c, '\u{feff}' | '\u{200b}'))
}
fn cut_front(t: &str, n: usize) -> &str {
    let mut i = t.len().saturating_sub(n);
    while !t.is_char_boundary(i) {
        i += 1;
    }
    &t[i..]
}

#[derive(Default)]
pub struct Shadow {
    windows: Vec<Window>,
}

/// What `place` needs, owned, because it may combine the app's text with ours.
pub struct Resolved {
    left: String,
    right: Option<String>,
    selected: String,
    open: bool,
    trust: Trust,
    /// The app did not show its text, or what it showed was not believed.
    pub hidden: bool,
}
impl Resolved {
    pub fn caret(&self) -> Caret<'_> {
        Caret {
            left: &self.left,
            open: self.open,
            trust: self.trust,
            right: self.right.as_deref(),
            selected: &self.selected,
        }
    }
}

impl Shadow {
    /// The window's memory, most recently used last.
    fn window(&mut self, name: &str) -> &mut Window {
        let id = hash(name);
        let at = self.windows.iter().position(|w| w.id == id);
        let w = at
            .map(|i| self.windows.remove(i))
            .unwrap_or_else(|| Window::new(id));
        if self.windows.len() >= WINDOWS {
            // Windows that were only looked at go first.
            let idle = self.windows.iter().position(|w| w.left.is_empty());
            self.windows.remove(idle.unwrap_or(0));
        }
        self.windows.push(w);
        let last = self.windows.len() - 1;
        &mut self.windows[last]
    }

    pub fn seen(&mut self, event: &Seen) {
        match event {
            Seen::Window(name) => {
                self.window(name);
            }
            Seen::Elapsed(seconds) => {
                for w in &mut self.windows {
                    w.idle = w.idle.saturating_add(*seconds);
                }
                self.windows.retain(|w| w.idle <= FORGET);
            }
            Seen::Input => {
                if let Some(w) = self.windows.last_mut() {
                    w.idle = 0;
                    w.pastes.clear();
                    w.trust = w.trust.min(Trust::Moved);
                }
            }
        }
    }

    pub fn forget(&mut self, name: &str) {
        let id = hash(name);
        self.windows.retain(|w| w.id != id);
    }

    pub fn resolve(&mut self, view: &View, ctx: &Ctx, payload: &str) -> Resolved {
        let w = self.window(ctx.window);
        let (mut shown_left, mut shown_right) = (view.left, view.right);
        let own =
            !w.left.is_empty() && shown_left.is_some_and(|v| v.trim_end().ends_with(w.left.trim()));
        let goes_on = head(payload.trim()).is_some_and(|h| continues(&h) && !opens_clause(&h));
        if !own && !goes_on && hint(shown_left, shown_right, ctx.surface) {
            shown_left = Some("");
            shown_right = Some("");
        }
        // The app's word beats memory, except when it is provably old or about another control.
        let untouched = w.trust == Trust::Held && !w.pastes.is_empty() && w.idle <= LAG;
        // Text does not leave a field by itself. If we pasted some and nobody touched anything since, an empty field
        // is another field, or an app that does not tell. Time does not change that: `Held` ends with the first input,
        // so a message that was sent or deleted never gets here.
        let doubtful = !untouched
            && w.trust == Trust::Held
            && ctx.sight == InputSight::Activity
            && !w.left.trim().is_empty()
            && shown_left.is_some_and(blank)
            && shown_right.is_none_or(blank);
        if doubtful {
            shown_left = None;
            shown_right = None;
        }
        let mut left = None;
        if let Some(v) = shown_left {
            let now = fingerprint(v);
            let stale = w
                .pastes
                .iter()
                .position(|p| p.0 == now)
                .filter(|_| untouched);
            if let Some(i) = stale {
                let ours: usize = w.pastes[i..].iter().map(|p| p.1).sum();
                left = Some((format!("{v}{}", cut_front(&w.left, ours)), Trust::Held));
            } else if untouched
                && ctx.sight != InputSight::Nothing
                && !w.left.is_empty()
                && !shows(v, &w.left)
            {
                left = Some((w.left.clone(), Trust::Held));
            } else {
                left = Some((v.to_string(), Trust::Seen));
                if !v.ends_with(w.left.as_str()) || w.left.is_empty() {
                    w.pastes.clear();
                    w.left.clear();
                }
                w.trust = Trust::Seen;
                w.open = !v.is_empty() && w.left.is_empty();
            }
        }
        let hidden = left.is_none();
        let (text, mut trust) =
            left.unwrap_or_else(|| (w.left.clone(), w.recalled(ctx, payload)));
        if doubtful {
            // The paste may have failed. A space too many is easy to overlook, a wrong letter is not.
            trust = trust.min(Trust::Moved);
        }
        w.before = (!hidden).then(|| fingerprint(&text));
        if trust < Trust::Assumed {
            w.left.clear();
            w.open = true;
        }
        Resolved {
            left: text,
            right: shown_right.map(str::to_string),
            selected: view.selected.unwrap_or("").to_string(),
            open: hidden && w.open,
            trust,
            hidden,
        }
    }

    pub fn inserted(&mut self, text: &str, ctx: &Ctx) {
        if ctx.surface == Surface::Password {
            self.forget(ctx.window);
            return;
        }
        let w = self.window(ctx.window);
        w.left.push_str(text);
        match w.before.take() {
            Some(b) => {
                w.pastes.push((b, text.len()));
                if w.pastes.len() > 3 {
                    w.pastes.remove(0);
                }
            }
            None => w.pastes.clear(),
        }
        w.trust = Trust::Held;
        w.idle = 0;
        if w.left.len() > CAP {
            w.left = cut_front(&w.left, CAP).to_string();
            w.open = true;
        }
    }
}

impl Window {
    fn new(id: u64) -> Self {
        Window {
            id,
            left: String::new(),
            open: true,
            trust: Trust::Unknown,
            idle: 0,
            pastes: Vec::new(),
            before: None,
        }
    }

    /// How far the memory can be trusted right now, when the app shows nothing.
    fn recalled(&self, ctx: &Ctx, payload: &str) -> Trust {
        if self.trust == Trust::Unknown || self.left.is_empty() && self.open {
            return Trust::Unknown;
        }
        // Browsers show ordinary fields. A hidden one with only a few words in it may be a password, a code or a
        // user name, where one extra space breaks the login. Prose shows itself by a comma or by its small words.
        let tokens = |t: &str| t.split_whitespace().count();
        let small = words(&self.left)
            .chain(words(payload))
            .any(|w| has(EN.closed, w));
        let sentences = |t: &str| t.trim_end().ends_with(['.', '!', '?']);
        let total = tokens(&self.left) + tokens(payload);
        let prose = (total >= 6 && (small || self.left.contains(','))
            || total >= 5 && sentences(&self.left) && sentences(payload))
            // The same words twice: a field that asks to confirm the first one.
            && self.left.trim() != payload.trim();
        if ctx.surface == Surface::Browser && !prose {
            return Trust::Unknown;
        }
        // Something may have happened since, such as Tab. Only a sentence is safe to join then: words on their own
        // may be a login.
        let bare =
            !sentences(payload) || !words(payload).any(|w| has(EN.closed, &w.to_lowercase()));
        let unsure = self.trust == Trust::Moved || ctx.sight == InputSight::Nothing;
        let long =
            sentences(&self.left) && sentences(payload) && total >= 8 && tokens(payload) >= 4;
        if ctx.surface == Surface::Browser
            && unsure
            && bare
            && !long
            && !payload.trim_end().ends_with(',')
        {
            return Trust::Unknown;
        }
        // "sudo ..." and Enter: the next thing a terminal asks for is a password.
        let asks = words(&self.left)
            .any(|w| has("sudo ssh su mysql psql passwd login gpg scp sftp doas", w));
        if ctx.surface == Surface::Terminal && unsure && asks && bare {
            return Trust::Unknown;
        }
        let trust = match (self.trust, ctx.sight) {
            (Trust::Held | Trust::Seen, InputSight::Nothing) => Trust::Assumed,
            (Trust::Seen, _) => Trust::Held,
            (t, _) => t,
        };
        // An address or a link on its own usually fills a field of its own.
        if ctx.surface == Surface::Browser
            && trust < Trust::Held
            && !payload.contains(' ')
            && token_shaped(payload)
        {
            return Trust::Unknown;
        }
        if trust == Trust::Moved
            && matches!(
                ctx.surface,
                Surface::Chat | Surface::Terminal | Surface::Browser
            )
            // Sooner than that a space is the better mistake: chat apps cut it off, and a missing one stays.
            && self.idle >= NEW_MESSAGE
            && !left_dangles(&self.left, &EN)
        {
            return Trust::Unknown;
        }
        if trust == Trust::Assumed && self.idle > DOUBT {
            return Trust::Moved;
        }
        trust
    }
}
/// Does the view contain the end of what we pasted? Compared by letters, because editors restyle quotes and dashes.
fn shows(view: &str, ours: &str) -> bool {
    let Some(w) = words(ours).last() else {
        return true;
    };
    let near = cut_front(view, 60 + w.len());
    near.contains(w)
}
/// Is the whole field just its own placeholder ("Type a message…", "Message #general")? Hints are imperative and
/// short; without an ellipsis only complete, well-known ones count, because a user may have typed the rest.
fn hint(left: Option<&str>, right: Option<&str>, surface: Surface) -> bool {
    if matches!(
        surface,
        Surface::Code | Surface::Terminal | Surface::Password
    ) {
        return false;
    }
    let whole = format!("{}{}", left.unwrap_or(""), right.unwrap_or(""))
        .trim()
        .to_string();
    if whole == "Aa" {
        // Messenger.
        return true;
    }
    // Hints begin with a capital; what somebody typed in a hurry often does not.
    if !whole.starts_with(char::is_uppercase) {
        return false;
    }
    let whole = whole.to_lowercase();
    if whole.len() > 60
        || whole.contains('\n')
        || !left.unwrap_or("").is_empty() && !right.unwrap_or("").is_empty()
    {
        return false;
    }
    let first = whole.split(' ').next().unwrap_or("");
    let verb = [
        "type", "write", "enter", "search", "ask", "message", "reply", "add", "send", "start",
        "say", "find", "how", "what's", "describe", "leave",
    ]
    .contains(&first.trim_end_matches(['…', '.']));
    let known = [
        "type a message",
        "write a message",
        "send a message",
        "enter a message",
        "type something",
        "type here",
        "start typing",
        "start writing",
        "write something",
        "write a comment",
        "add a comment",
        "leave a comment",
        "write a reply",
        "ask anything",
        "ask a follow-up",
        "search the web",
        "reply to thread",
        "type your message",
        "how can i help you today?",
        "what's on your mind?",
        "message claude",
        "message chatgpt",
        "reply to claude",
        "ask copilot",
        "search or enter address",
        "search google or type a url",
        "nachricht schreiben",
        "nachricht",
        "écrire un message",
        "escribe un mensaje",
        "scrivi un messaggio",
        "typ een bericht",
        "describe a task or ask a question",
    ];
    // Whoever typed one of these stands behind it. In front of it stands the caret of an empty field.
    if !left.unwrap_or("").is_empty() {
        return false;
    }
    verb && (whole.ends_with('…') || whole.ends_with("..."))
        && words(&whole).all(|w| is_english(w) || w.len() > 1)
        || known.contains(&whole.as_str())
        || surface == Surface::Chat
            && whole
                .strip_prefix("message ")
                .is_some_and(|r| r.starts_with(['#', '@']) && !r.contains(' '))
}
