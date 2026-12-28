//! Reads the text on both sides of the caret, joined the way a person sees it.
//!
//! Rich editors (chat boxes, mail, notes) expose one accessible object per
//! paragraph, link or emoji. The parent's text then holds a single U+FFFC for
//! each of them. Reading only the innermost object makes a new paragraph look
//! like an unknown place and hides everything next to a link. This reader walks
//! from the focused editor down to the caret and puts the pieces back together.

use super::*;
use std::cell::{Cell, RefCell};
use std::time::Instant;

const OBJECT: char = '\u{fffc}';
const COMPONENT: &str = "org.a11y.atspi.Component";
const HYPERTEXT: &str = "org.a11y.atspi.Hypertext";
const MAX_DEPTH: usize = 10;
const SELECTED_CHARS: i32 = 200;
/// The caller gives the whole probe 400 ms. Stop joining well before that and
/// report what is known.
const JOIN_DEADLINE: Duration = Duration::from_millis(150);
/// Code editors keep the caret in a textarea of a few pixels, canvas editors in
/// one far off screen. Its text is not the document's text. Such proxies measured
/// up to 12 px wide with page styles, real fields 187 px and more, and one-digit
/// code boxes are about 40.
const MIN_FIELD_WIDTH: i32 = 20;

/// One side of the caret. `complete` is false when the text was cut by the
/// limit or could not be followed to the end of the field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub text: String,
    pub complete: bool,
}

#[derive(Clone, Debug)]
pub struct CaretText {
    pub left: Side,
    pub right: Side,
    /// `Some` when a selection will be replaced by the paste.
    pub selected: Option<String>,
    pub control_type: String,
    pub identity: String,
}

#[derive(Debug)]
pub enum CaretProbe {
    Text(CaretText),
    /// Must be pasted untouched.
    Password,
    /// Focus is on something that does not tell us about its text.
    Hidden(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Block,
    Inline,
    /// CSS `::before` and `::marker` text. Never written by the user.
    Generated,
}

struct Reader<'a> {
    conn: &'a Connection,
    limit: usize,
    started: Instant,
    cut: Cell<bool>,
    joined: Cell<bool>,
    selected: RefCell<Option<String>>,
}

/// Wake the app's accessibility tree without keeping any of its text. Chromium
/// and Electron build the tree on the first request, which takes from 80 ms to
/// over a second on large pages, so this runs when recording starts.
pub fn prewarm(pid: u32) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if pid == 0 || BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("verenu-caret-prewarm".into())
        .spawn(move || {
            with_connection(|conn| {
                for _ in 0..12 {
                    if app_roots_for_pid(conn, pid).is_empty()
                        || focused_object(conn, pid).is_some_and(|obj| {
                            states(conn, &obj).is_some_and(|s| has(s, STATE_EDITABLE))
                        })
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
                Some(())
            });
            BUSY.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        BUSY.store(false, Ordering::Release);
    }
}

pub fn read_caret(pid: u32, limit: usize) -> CaretProbe {
    if pid == 0 {
        return CaretProbe::Hidden("no_process");
    }
    with_connection(|conn| {
        // Terminals such as foot are not on the accessibility bus at all, so
        // there is nothing to wait for.
        if app_roots_for_pid(conn, pid).is_empty() {
            return Some(CaretProbe::Hidden("not_on_bus"));
        }
        let read = || match focused_object(conn, pid) {
            Some(obj) => read_object(conn, &obj, limit),
            None => CaretProbe::Hidden("no_focus"),
        };
        let probe = read();
        if !matches!(
            probe,
            CaretProbe::Hidden("no_focus" | "not_editable" | "no_caret")
        ) {
            return Some(probe);
        }
        std::thread::sleep(Duration::from_millis(35));
        Some(read())
    })
    .unwrap_or(CaretProbe::Hidden("no_bus"))
}

fn read_object(conn: &Connection, obj: &ObjRef, limit: usize) -> CaretProbe {
    let Some(s) = states(conn, obj) else {
        return CaretProbe::Hidden("no_focus");
    };
    let role: u32 = call(conn, obj, ACCESSIBLE, "GetRole", &()).unwrap_or(0);
    if role == ROLE_PASSWORD_TEXT {
        return CaretProbe::Password;
    }
    if !has(s, STATE_EDITABLE) {
        return CaretProbe::Hidden("not_editable");
    }
    let Some(count) = get_property::<i32>(conn, obj, TEXT, "CharacterCount") else {
        return CaretProbe::Hidden("no_text");
    };
    if let Some((x, _, width, height)) =
        call::<_, (i32, i32, i32, i32)>(conn, obj, COMPONENT, "GetExtents", &(1u32,))
    {
        // (0, 0) and negative sizes mean the toolkit does not know.
        let tiny = width > 0 && height > 0 && width < MIN_FIELD_WIDTH;
        if tiny || (width > 0 && x.saturating_add(width) < -1000) {
            return CaretProbe::Hidden("proxy_field");
        }
    }
    let control_type: String =
        call(conn, obj, ACCESSIBLE, "GetRoleName", &()).unwrap_or_else(|| "text".to_string());
    let identity = crate::core::context_probe::stable_metadata_hash(&[
        &obj.bus,
        obj.path.as_str(),
        &control_type,
    ]);
    let reader = Reader {
        conn,
        limit,
        started: Instant::now(),
        cut: Cell::new(false),
        joined: Cell::new(false),
        selected: RefCell::new(None),
    };
    let text = |left: Side, right: Side, selected| {
        CaretProbe::Text(CaretText {
            left,
            right,
            selected,
            control_type: control_type.clone(),
            identity: identity.clone(),
        })
    };
    if reader.inside(obj).is_none() {
        // Chromium reports no caret for a focused editor without any text node.
        // That is an empty editor, unless something in it can be edited.
        let body = reader.expand(obj, 0, count, limit, false, 0);
        if body
            .chars()
            .any(|c| !c.is_whitespace() && !matches!(c, '\u{feff}' | '\u{200b}'))
        {
            return CaretProbe::Hidden("no_caret");
        }
        let empty = || Side {
            text: String::new(),
            complete: true,
        };
        return text(empty(), empty(), None);
    }
    let left = reader.side(obj, true);
    let right = reader.side(obj, false);
    let selected = reader.selected.borrow_mut().take();
    text(left, right, selected)
}

fn normalize_breaks(text: String) -> String {
    if text.contains(['\u{2028}', '\u{2029}']) {
        text.replace(['\u{2028}', '\u{2029}'], "\n")
    } else {
        text
    }
}

fn push_break_front(out: &mut String) {
    if !out.starts_with('\n') {
        out.insert(0, '\n');
    }
}

fn push_break_back(out: &mut String) {
    if !out.ends_with('\n') {
        out.push('\n');
    }
}

fn len(text: &str) -> usize {
    text.chars().count()
}

impl Reader<'_> {
    fn side(&self, obj: &ObjRef, left: bool) -> Side {
        self.cut.set(false);
        self.joined.set(false);
        let mut text = self.edge(obj, left, self.limit, 0);
        if self.joined.get() {
            // The break before the first paragraph and after the last one is ours.
            text = if left {
                text.trim_start_matches('\n').to_owned()
            } else {
                text
            };
        }
        Side {
            complete: !self.cut.get() && len(&text) < self.limit,
            text: normalize_breaks(text),
        }
    }

    fn expired(&self) -> bool {
        let expired = self.started.elapsed() > JOIN_DEADLINE;
        if expired {
            self.cut.set(true);
        }
        expired
    }

    fn text(&self, obj: &ObjRef, start: i32, end: i32) -> String {
        if end <= start {
            return String::new();
        }
        call(self.conn, obj, TEXT, "GetText", &(start, end)).unwrap_or_else(|| {
            self.cut.set(true);
            String::new()
        })
    }

    fn count(&self, obj: &ObjRef) -> i32 {
        get_property::<i32>(self.conn, obj, TEXT, "CharacterCount")
            .unwrap_or(0)
            .max(0)
    }

    /// The caret or selection inside this object. Chromium answers -1 for
    /// objects the caret is not in, which is how links next to it are told apart.
    fn inside(&self, obj: &ObjRef) -> Option<(i32, i32)> {
        if call::<_, i32>(self.conn, obj, TEXT, "GetNSelections", &()).unwrap_or(0) > 0 {
            if let Some((a, b)) =
                call::<_, (i32, i32)>(self.conn, obj, TEXT, "GetSelection", &(0i32,))
            {
                if a != b && a >= 0 && b >= 0 {
                    return Some((a.min(b), a.max(b)));
                }
            }
        }
        get_property::<i32>(self.conn, obj, TEXT, "CaretOffset")
            .filter(|c| *c >= 0)
            .map(|c| (c, c))
    }

    fn child_at(&self, obj: &ObjRef, offset: i32) -> Option<ObjRef> {
        let index: i32 = call(self.conn, obj, HYPERTEXT, "GetLinkIndex", &(offset,))?;
        if index < 0 {
            return None;
        }
        let (bus, path): (String, OwnedObjectPath) =
            call(self.conn, obj, HYPERTEXT, "GetLink", &(index,))?;
        let link = ObjRef { bus, path };
        let (bus, path): (String, OwnedObjectPath) = call(
            self.conn,
            &link,
            "org.a11y.atspi.Hyperlink",
            "GetObject",
            &(0i32,),
        )?;
        Some(ObjRef { bus, path })
    }

    fn attributes(&self, obj: &ObjRef) -> HashMap<String, String> {
        call(self.conn, obj, ACCESSIBLE, "GetAttributes", &()).unwrap_or_default()
    }

    fn role_name(&self, obj: &ObjRef) -> String {
        call(self.conn, obj, ACCESSIBLE, "GetRoleName", &()).unwrap_or_default()
    }

    fn kind(&self, obj: &ObjRef) -> Kind {
        let attributes = self.attributes(obj);
        if attributes
            .get("tag")
            .is_some_and(|tag| tag.starts_with("::"))
        {
            return Kind::Generated;
        }
        if let Some(display) = attributes.get("display") {
            return if display.starts_with("inline") || display == "contents" {
                Kind::Inline
            } else {
                Kind::Block
            };
        }
        match self.role_name(obj).as_str() {
            "paragraph" | "section" | "heading" | "list item" | "list" | "block quote"
            | "table" | "table row" | "table cell" | "form" | "article" | "landmark" => Kind::Block,
            _ => Kind::Inline,
        }
    }

    /// Characters at the start of a block that the app wrote, not the user:
    /// CSS generated text, or a placeholder that sits in an otherwise empty block.
    fn app_written_prefix(&self, obj: &ObjRef, upto: i32) -> i32 {
        let kids = children(self.conn, obj);
        if kids.len() > 12 {
            return 0;
        }
        let (mut position, mut cut, mut generated, mut rest) = (0, 0, false, String::new());
        for kid in kids {
            if !matches!(self.role_name(&kid).as_str(), "static" | "text") {
                return cut.min(upto);
            }
            let count = self.count(&kid);
            if count == 0 {
                continue;
            }
            let editable = states(self.conn, &kid).is_some_and(|s| has(s, STATE_EDITABLE));
            let is_generated = self
                .attributes(&kid)
                .get("tag")
                .is_some_and(|tag| tag.starts_with("::"));
            if position == cut && !editable && (is_generated || cut == 0) {
                cut = position + count;
                generated = is_generated;
            } else {
                rest.push_str(&self.text(&kid, 0, count.min(SELECTED_CHARS)));
            }
            position += count;
        }
        let only_app_text = rest
            .chars()
            .all(|c| c.is_whitespace() || matches!(c, '\u{feff}' | '\u{200b}'));
        if cut > 0 && !generated && !only_app_text {
            return 0; // Real text follows it: a chip, not a placeholder.
        }
        cut.min(upto)
    }

    /// The text of `obj[start..end]` with embedded objects written out, limited
    /// to the part next to the caret.
    fn expand(
        &self,
        obj: &ObjRef,
        start: i32,
        end: i32,
        limit: usize,
        from_end: bool,
        depth: usize,
    ) -> String {
        if end <= start {
            return String::new();
        }
        if limit == 0 || depth > MAX_DEPTH || self.expired() {
            self.cut.set(true);
            return String::new();
        }
        let window = limit.min(i32::MAX as usize) as i32;
        let (from, to) = if from_end {
            (start.max(end.saturating_sub(window)), end)
        } else {
            (start, end.min(start.saturating_add(window)))
        };
        if (from, to) != (start, end) {
            self.cut.set(true);
        }
        let text = self.text(obj, from, to);
        if !text.contains(OBJECT) {
            return text;
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        let mut size = 0;
        let mut order: Vec<usize> = (0..chars.len()).collect();
        if from_end {
            order.reverse();
        }
        for i in order {
            if size >= limit {
                self.cut.set(true);
                break;
            }
            let ch = chars[i];
            let child = (ch == OBJECT)
                .then(|| self.child_at(obj, from + i as i32))
                .flatten();
            let Some(child) = child else {
                if from_end {
                    out.insert(0, ch)
                } else {
                    out.push(ch)
                }
                size += 1;
                continue;
            };
            let kind = self.kind(&child);
            if kind == Kind::Generated {
                continue;
            }
            let count = self.count(&child);
            let skip = if kind == Kind::Block {
                self.app_written_prefix(&child, count)
            } else {
                0
            };
            let mut inner = self.expand(&child, skip, count, limit - size, from_end, depth + 1);
            if kind == Kind::Block {
                self.joined.set(true);
                let inner = inner.trim_end_matches('\n');
                if from_end {
                    push_break_front(&mut out);
                    out.insert_str(0, inner);
                    push_break_front(&mut out);
                } else {
                    push_break_back(&mut out);
                    out.push_str(inner);
                    push_break_back(&mut out);
                }
            } else {
                // An image or custom emoji has no text of its own. Keep the mark
                // so the caller knows something stands there.
                if inner.is_empty() {
                    inner.push(OBJECT);
                }
                if from_end {
                    out.insert_str(0, &inner)
                } else {
                    out.push_str(&inner)
                }
            }
            size = len(&out);
        }
        out
    }

    /// Text between the caret and the start (`left`) or end of `obj`.
    fn edge(&self, obj: &ObjRef, left: bool, limit: usize, depth: usize) -> String {
        if depth > MAX_DEPTH || self.expired() {
            self.cut.set(true);
            return String::new();
        }
        let Some((start, end)) = self.inside(obj) else {
            self.cut.set(true);
            return String::new();
        };
        let count = self.count(obj);
        let (start, end) = (start.min(count), end.min(count));
        let at = if left || start == end { start } else { end - 1 };
        let child = (at < count && self.text(obj, at, at + 1).starts_with(OBJECT))
            .then(|| self.child_at(obj, at))
            .flatten()
            .filter(|child| self.inside(child).is_some());
        let Some(child) = child else {
            if left && start != end {
                *self.selected.borrow_mut() =
                    Some(self.text(obj, start, end.min(start + SELECTED_CHARS)));
            }
            return if left {
                self.expand(
                    obj,
                    self.app_written_prefix(obj, start),
                    start,
                    limit,
                    true,
                    depth,
                )
            } else {
                self.expand(obj, end, count, limit, false, depth)
            };
        };
        let block = self.kind(&child) == Kind::Block;
        let inner = self.edge(&child, left, limit, depth + 1);
        let room = limit.saturating_sub(len(&inner));
        if left {
            let mut outer = self.expand(obj, 0, at, room, true, depth);
            if block && !outer.is_empty() {
                self.joined.set(true);
                push_break_back(&mut outer);
            }
            outer + &inner
        } else {
            let outer = self.expand(obj, at + 1, count, room, false, depth);
            let mut text = inner;
            if block && !outer.is_empty() {
                self.joined.set(true);
                push_break_back(&mut text);
                text.push_str(outer.trim_start_matches('\n'));
            } else {
                text.push_str(&outer);
            }
            text
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_line_and_paragraph_separators_become_line_breaks() {
        assert_eq!(
            normalize_breaks("one\u{2029}two\u{2028}".into()),
            "one\ntwo\n"
        );
    }

    #[test]
    fn unknown_process_is_hidden_without_waiting() {
        let started = Instant::now();
        assert!(matches!(
            read_caret(0, 100),
            CaretProbe::Hidden("no_process")
        ));
        assert!(started.elapsed() < Duration::from_millis(20));
    }

    /// Prints one JSON line for the focused control of a disposable app. Used by
    /// the isolated app matrix, which owns the fixture and its synthetic text.
    #[test]
    #[ignore = "requires an owned app and VERENU_CARET_PID"]
    fn caret_live_dump() {
        let pid: u32 = std::env::var("VERENU_CARET_PID")
            .expect("owned app")
            .parse()
            .unwrap();
        // The first read also opens the bus connection, which the app does once.
        let _ = read_caret(pid, 1000);
        let started = Instant::now();
        let probe = read_caret(pid, 1000);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        let value = match probe {
            CaretProbe::Text(t) => {
                serde_json::json!({ "k": "text", "left": t.left.text, "right": t.right.text,
                "lc": t.left.complete, "rc": t.right.complete, "selected": t.selected, "role": t.control_type, "ms": ms })
            }
            CaretProbe::Password => serde_json::json!({ "k": "password", "ms": ms }),
            CaretProbe::Hidden(why) => serde_json::json!({ "k": "hidden", "why": why, "ms": ms }),
        };
        println!("VERENU_CARET:{value}");
    }
}
