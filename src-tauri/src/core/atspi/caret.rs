//! Reads the text on both sides of the caret, joined the way a person sees it.
//!
//! Rich editors (chat boxes, mail, notes) expose one accessible object per
//! paragraph, link or emoji. The parent's text then holds a single U+FFFC for
//! each of them. Reading only the innermost object makes a new paragraph look
//! like an unknown place and hides everything next to a link. This reader walks
//! from the focused editor down to the caret and puts the pieces back together.

use super::*;
use crate::core::search_field::{inside_search_area, look, Evidence, Signals};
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
    pub search: Evidence,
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
    deadline: Duration,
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
                        || match focused_object(conn, pid) {
                            Focus::On(obj) => {
                                states(conn, &obj).is_some_and(|s| has(s, STATE_EDITABLE))
                            }
                            Focus::Unclear => true,
                            Focus::Nowhere => false,
                        }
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
    with_connection(|conn| Some(read_caret_from(conn, pid, limit, JOIN_DEADLINE)))
        .unwrap_or(CaretProbe::Hidden("no_bus"))
}

fn read_caret_from(conn: &Connection, pid: u32, limit: usize, deadline: Duration) -> CaretProbe {
    // Terminals such as foot are not on the accessibility bus at all, so
    // there is nothing to wait for.
    if app_roots_for_pid(conn, pid).is_empty() {
        return CaretProbe::Hidden("not_on_bus");
    }
    let read = || match focused_object(conn, pid) {
        Focus::On(obj) => read_object(conn, &obj, limit, deadline),
        Focus::Unclear => CaretProbe::Hidden("unclear_focus"),
        Focus::Nowhere => CaretProbe::Hidden("no_focus"),
    };
    let probe = read();
    if !matches!(
        probe,
        CaretProbe::Hidden("no_focus" | "not_editable" | "no_caret")
    ) {
        return probe;
    }
    std::thread::sleep(Duration::from_millis(35));
    read()
}

fn read_object(conn: &Connection, obj: &ObjRef, limit: usize, deadline: Duration) -> CaretProbe {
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
        deadline,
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
            // Last, so that it never delays what is read above.
            search: search_evidence(conn, obj, s, &control_type),
        })
    };
    if reader.inside(obj).is_none() {
        // Chromium reports no caret for a focused editor without any text node.
        // That is an empty editor, unless something in it can be edited.
        let body = reader.expand(obj, 0, count, limit, false, 0);
        if !blank(&body) || reader.cut.get() {
            return CaretProbe::Hidden("no_caret");
        }
        if reader.has_text_below(obj) {
            return CaretProbe::Hidden("not_empty");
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
    if selected.is_none() && blank(&left.text) && blank(&right.text) && reader.has_text_below(obj) {
        return CaretProbe::Hidden("not_empty");
    }
    text(left, right, selected)
}

/// Whether the app calls this field a search box. Only reads what the field is called, not what is in it.
fn search_evidence(conn: &Connection, obj: &ObjRef, states: u64, role: &str) -> Evidence {
    const MOST_PARENTS: usize = 8;
    const BUDGET: Duration = Duration::from_millis(40);
    let attributes = |obj: &ObjRef| -> HashMap<String, String> {
        call(conn, obj, ACCESSIBLE, "GetAttributes", &()).unwrap_or_default()
    };
    let own = attributes(obj);
    let of = |key: &str| own.get(key).map(String::as_str).unwrap_or_default();
    let name = get_property::<String>(conn, obj, ACCESSIBLE, "Name").unwrap_or_default();
    let input_type = format!("input-type:{}", of("text-input-type"));
    let kinds: Vec<&str> = of("xml-roles")
        .split_whitespace()
        .chain([of("class"), of("id"), of("html-id"), &input_type])
        .collect();
    let combobox = role == "combo box" || kinds.contains(&"combobox");
    let signals = Signals {
        kinds: &kinds,
        labels: &[&name, of("placeholder-text"), of("placeholder")],
        multiline: has(states, STATE_MULTI_LINE),
        combobox,
    };
    if let Some(evidence) = look(&signals) {
        return evidence;
    }
    // Only web pages mark their search area, and they say which element a field is.
    if of("tag").is_empty() {
        return inside_search_area(false);
    }
    let started = Instant::now();
    let mut current = obj.clone();
    for _ in 0..MOST_PARENTS {
        if started.elapsed() > BUDGET {
            break;
        }
        let Some((bus, path)) = get_property::<(String, OwnedObjectPath)>(conn, &current, ACCESSIBLE, "Parent") else {
            break;
        };
        current = ObjRef { bus, path };
        if attributes(&current).get("xml-roles").is_some_and(|roles| roles.split_whitespace().any(|r| r == "search")) {
            return inside_search_area(true);
        }
    }
    inside_search_area(false)
}

fn blank(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || matches!(c, '\u{feff}' | '\u{200b}'))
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
        let expired = self.started.elapsed() > self.deadline;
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
        let asked = Instant::now();
        let count = get_property::<i32>(self.conn, obj, TEXT, "CharacterCount");
        if count.is_none() && asked.elapsed() >= METHOD_TIMEOUT {
            // An image has no text and says so at once. No answer is not proof that nothing is there.
            self.cut.set(true);
        }
        count.unwrap_or(0).max(0)
    }

    /// Does an editor that looks empty contain text after all? What the app wrote itself, such as a placeholder, is
    /// not editable. An editor that is really empty has at most a few objects in it, so this is quick.
    fn has_text_below(&self, obj: &ObjRef) -> bool {
        const MOST: usize = 12;
        let mut queue = children(self.conn, obj);
        let mut seen = 0;
        while let Some(child) = queue.pop() {
            seen += 1;
            if seen > MOST || self.expired() {
                return false;
            }
            if !states(self.conn, &child).is_some_and(|s| has(s, STATE_EDITABLE)) {
                continue;
            }
            let count = get_property::<i32>(self.conn, &child, TEXT, "CharacterCount").unwrap_or(0);
            let text = self.text(&child, 0, count.min(SELECTED_CHARS));
            if !blank(&text.replace(OBJECT, "")) {
                return true;
            }
            queue.extend(children(self.conn, &child));
        }
        false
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
        if cut > 0 && !generated && !blank(&rest) {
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

    fn ends_in_written_block(&self, obj: &ObjRef, count: i32) -> bool {
        count > 0
            && self.text(obj, count - 1, count).starts_with(OBJECT)
            && self.child_at(obj, count - 1).is_some_and(|child| {
                let end = self.count(&child);
                self.kind(&child) == Kind::Block && !blank(&self.text(&child, end - 1, end))
            })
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
                let mut text = self.expand(
                    obj,
                    self.app_written_prefix(obj, start),
                    start,
                    limit,
                    true,
                    depth,
                );
                if start == end && start == count && self.ends_in_written_block(obj, count) {
                    // Behind the last paragraph is still its end: typed text goes on in it.
                    text.truncate(text.trim_end_matches('\n').len());
                }
                text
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
    use super::fake::Node;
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

    /// What the paste code is told, for an app with these windows.
    fn probe(apps: &[Node]) -> CaretProbe {
        let app = fake::App::start(apps);
        read_caret_from(&app.conn, app.pid(), 1000, fake::PATIENCE)
    }

    fn sides(apps: &[Node]) -> (String, String) {
        match probe(apps) {
            CaretProbe::Text(t) => (t.left.text, t.right.text),
            other => panic!("expected text, got {other:?}"),
        }
    }

    fn hidden(apps: &[Node]) -> &'static str {
        match probe(apps) {
            CaretProbe::Hidden(why) => why,
            other => panic!("expected nothing, got {other:?}"),
        }
    }

    fn paragraph(text: &str) -> Node {
        fake::node("paragraph").editable().text(text).display("block")
    }

    /// A chat box as Chromium shows it: one embedded object per paragraph, and the text only inside them.
    fn chat_box(paragraphs: &[&str]) -> Node {
        let last = paragraphs.len() - 1;
        let blocks = paragraphs.iter().enumerate().map(|(i, text)| {
            if i < last {
                paragraph(text)
            } else if text.is_empty() {
                paragraph("\n").caret(0)
            } else {
                paragraph(text).caret(text.chars().count() as i32)
            }
        });
        fake::node("entry")
            .editable()
            .focused()
            .caret(last as i32)
            .objects(blocks)
    }

    fn window(field: Node) -> Node {
        fake::node("frame").child(fake::node("document web").child(field))
    }

    fn app(windows: impl IntoIterator<Item = Node>) -> Node {
        windows
            .into_iter()
            .fold(fake::node("application"), Node::child)
    }

    const LAMP: &str = "The lamp in the hallway is green.";

    #[test]
    fn text_in_paragraphs_is_read_from_the_field_around_them() {
        assert_eq!(
            sides(&[app([window(chat_box(&[LAMP])).active()])]),
            (LAMP.into(), "".into())
        );
        assert_eq!(
            sides(&[app([window(chat_box(&["One.", "Two."])).active()])]).0,
            "One.\nTwo."
        );
        assert_eq!(
            sides(&[app([window(chat_box(&["One.", ""])).active()])]).0,
            "One.\n"
        );
    }

    #[test]
    fn an_empty_box_in_another_window_or_tab_is_not_the_box_with_the_caret() {
        // Every window and background tab keeps its own focused field.
        let empty = || window(chat_box(&[""]));
        let written = || window(chat_box(&[LAMP])).active();
        for windows in [
            vec![empty(), written()],
            vec![written(), empty()],
            vec![empty(), empty(), written()],
        ] {
            assert_eq!(sides(&[app(windows)]).0, LAMP);
        }
    }

    #[test]
    fn an_empty_box_in_the_active_window_is_empty_whatever_other_windows_hold() {
        let windows = [
            window(chat_box(&[LAMP])),
            window(chat_box(&[""])).active(),
        ];
        let (left, right) = sides(&[app(windows)]);
        assert_eq!((left.as_str(), right.trim()), ("", ""));
    }

    #[test]
    fn a_native_shell_around_the_web_engine_does_not_hide_the_page() {
        // One process, two apps on the bus. The shell marks its own window as focused while the page has the caret.
        let shell = || {
            app([fake::node("frame")
                .active()
                .focused()
                .child(fake::node("entry").editable())])
        };
        let engine = || {
            app([
                window(chat_box(&[""])),
                window(chat_box(&[LAMP])).active(),
            ])
        };
        assert_eq!(sides(&[shell(), engine()]).0, LAMP);
        assert_eq!(sides(&[engine(), shell()]).0, LAMP);
    }

    #[test]
    fn several_focused_fields_without_an_active_window_are_unclear() {
        let two = [window(chat_box(&[""])), window(chat_box(&[LAMP]))];
        assert_eq!(hidden(&[app(two)]), "unclear_focus");
        // One is enough to be sure, also when the app never says which window is active.
        assert_eq!(sides(&[app([window(chat_box(&[LAMP]))])]).0, LAMP);
    }

    #[test]
    fn a_field_of_another_window_is_not_used_when_the_active_one_has_none() {
        let page = fake::node("frame")
            .active()
            .child(fake::node("document web").focused());
        assert_eq!(
            hidden(&[app([window(chat_box(&[""])), page])]),
            "not_editable"
        );
    }

    #[test]
    fn a_field_that_reports_nothing_but_has_text_below_is_not_empty() {
        let field = |child: Node| {
            let field = fake::node("entry").editable().focused().text("");
            app([window(field.child(child)).active()])
        };
        let lost = fake::node("section")
            .editable()
            .child(fake::node("static").editable().text(LAMP));
        assert_eq!(hidden(&[field(lost)]), "not_empty");
        let placeholder = fake::node("static").text("Write a message");
        assert_eq!(sides(&[field(placeholder)]), ("".into(), "".into()));
        // The same with a caret that is reported.
        let caret = fake::node("entry").editable().focused().text("").caret(0);
        let caret = caret.child(fake::node("static").editable().text(LAMP));
        assert_eq!(hidden(&[app([window(caret).active()])]), "not_empty");
    }

    #[test]
    fn a_caret_behind_the_last_paragraph_is_at_the_end_of_it() {
        let field = |last: &str| {
            let blocks = [paragraph("One."), paragraph(last)];
            let field = fake::node("entry").editable().focused().caret(2);
            sides(&[app([window(field.objects(blocks)).active()])]).0
        };
        assert_eq!(field("Two."), "One.\nTwo.");
        assert_eq!(field("\n"), "One.\n");
    }

    #[test]
    fn a_search_box_is_told_apart_from_other_fields() {
        let field = || fake::node("entry").editable().focused().text("").caret(0);
        let evidence = |field: Node, around: &'static str| {
            let form = fake::node("landmark").attribute("xml-roles", around).child(fake::node("section").child(field));
            match probe(&[app([window(form).active()])]) {
                CaretProbe::Text(text) => text.search,
                other => panic!("expected text, got {other:?}"),
            }
        };
        // <input type="search">, as Chromium and Firefox report it.
        let input = field().attribute("tag", "input").attribute("text-input-type", "search");
        assert_eq!(evidence(input, ""), Evidence::Kind);
        assert_eq!(evidence(field().attribute("xml-roles", "searchbox"), ""), Evidence::Kind);
        // Google's box: a text area with suggestions, inside the search part of the page.
        let area = || field().several_lines().attribute("tag", "textarea").attribute("xml-roles", "combobox").name("Suche");
        assert_eq!(evidence(area(), "search"), Evidence::Kind);
        assert_eq!(evidence(area(), "main"), Evidence::None);
        // The address bars of Chromium and Firefox.
        assert_eq!(evidence(field().attribute("class", "OmniboxViewViews"), ""), Evidence::Kind);
        assert_eq!(evidence(field().attribute("id", "urlbar-input"), ""), Evidence::Kind);
        assert_eq!(evidence(field().name("Search files"), ""), Evidence::Label);
        for normal in [
            field(),
            field().name("Subject"),
            field().several_lines().name("Message"),
            field().attribute("tag", "input").attribute("text-input-type", "text").name("Full name"),
            area().name("Ask anything"),
        ] {
            assert_eq!(evidence(normal, "main"), Evidence::None);
        }
    }

    #[test]
    fn password_fields_stay_closed() {
        let field = fake::node("password text")
            .role(ROLE_PASSWORD_TEXT)
            .editable()
            .focused()
            .text("****")
            .caret(4);
        assert!(matches!(
            probe(&[app([window(field).active()])]),
            CaretProbe::Password
        ));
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
