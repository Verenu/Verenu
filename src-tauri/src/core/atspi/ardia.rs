//! The site of the tab in front in Ardia.
//!
//! Ardia draws its own window and keeps every tab in a hidden Chromium window behind it. Both are on the accessibility
//! bus. The drawn window has the title of the tab in front, but no readable address. The hidden windows have the address
//! bar of their tab. The one with the title of the window is the tab in front, if it also has the keyboard focus. The title
//! alone does not do, because a tab can be renamed to the title of another one.
//! Anything that leaves a doubt gives no site.
use super::*;
use std::time::Instant;

/// "Close Peek", in the languages Ardia has. A Peek is a page over the tab, while the window keeps the title of the tab.
const CLOSE_PEEK: [&str; 2] = ["Close Peek", "\u{5173}\u{95ed}\u{9884}\u{89c8}"];
const MAX_ADDRESS_START: i32 = 300;
const AT_ONCE: usize = 8;

fn name(conn: &Connection, obj: &ObjRef) -> Option<String> {
    get_property(conn, obj, ACCESSIBLE, "Name")
}

/// Asks several objects at the same time. One after another, the questions would take most of the time there is.
/// Asks nothing after the deadline. If Ardia hangs, the questions would go on and block the read in the next browser.
fn ask_all<T: Send>(objects: &[&ObjRef], deadline: Instant, ask: impl Fn(&ObjRef) -> Option<T> + Sync) -> Vec<Option<T>> {
    let ask = |obj: &ObjRef| if Instant::now() < deadline { ask(obj) } else { None };
    let ask = &ask;
    std::thread::scope(|scope| {
        let parts: Vec<_> = objects.chunks(objects.len().div_ceil(AT_ONCE).max(1))
            .map(|part| (part.len(), scope.spawn(move || part.iter().map(|obj| ask(obj)).collect::<Vec<_>>())))
            .collect();
        parts.into_iter().flat_map(|(len, part)| part.join().unwrap_or_else(|_| (0..len).map(|_| None).collect())).collect()
    })
}

/// Chromium ends the name with "Ardia", then a dash and the profile if there are several. A private window has a word in
/// brackets there instead, in every language.
fn may_be_private(window: &str) -> bool {
    window.rsplit_once("Ardia").is_none_or(|(_, end)| {
        let end = end.trim_start_matches(|c: char| c.is_whitespace() || "\u{200e}\u{200f}\u{201c}".contains(c));
        !end.is_empty() && !end.starts_with(['-', '\u{2013}', '\u{2014}'])
    })
}

/// The name of the page itself, empty if there is no page, or `None` if Ardia did not answer. The name of the window
/// does not do, because Chromium adds notes to it, such as "Audio playing".
fn page_title(conn: &Connection, window: &ObjRef) -> Option<String> {
    let rule = (
        vec![0i32, 0i32], 1i32, HashMap::<String, String>::new(), 1i32,
        vec![0i32, 0i32, 1i32 << (ROLE_DOCUMENT_WEB - 64), 0i32], 1i32,
        Vec::<String>::new(), 1i32, false,
    );
    match call::<_, Vec<(String, OwnedObjectPath)>>(conn, window, COLLECTION, "GetMatches", &(rule, 1u32, 1i32, true))?.pop() {
        Some((bus, path)) => name(conn, &ObjRef { bus, path }),
        None => Some(String::new()),
    }
}

/// Reads one character at a time and stops after the host, so the rest of the address never gets here.
fn address_start(conn: &Connection, field: &ObjRef, in_time: impl Fn() -> bool) -> Option<String> {
    let mut address = String::new();
    for at in 0..MAX_ADDRESS_START {
        if !in_time() {
            return None;
        }
        let next: String = call(conn, field, TEXT, "GetText", &(at, at + 1))?;
        if next.contains(char::is_whitespace) {
            return None;
        }
        address.push_str(&next);
        let in_scheme = ["http://", "https://"].iter().any(|scheme| scheme.starts_with(&address));
        if next.is_empty() || (next.contains(['/', '?', '#', ':']) && !in_scheme) {
            return Some(address);
        }
    }
    None
}

/// The same start twice. A page that changes during a read could leave a mix of two hosts.
fn settled_address(conn: &Connection, field: &ObjRef, in_time: impl Fn() -> bool) -> Option<String> {
    let address = address_start(conn, field, &in_time)?;
    (address_start(conn, field, &in_time)? == address).then_some(address)
}

/// The window in front, if exactly one of these is and no Peek covers its tab.
fn clear_shell<'a>(conn: &Connection, windows: &[&'a ObjRef], deadline: Instant) -> Option<&'a ObjRef> {
    let active: Vec<_> = windows.iter().filter(|window| states(conn, window).is_some_and(|s| has(s, STATE_ACTIVE))).collect();
    let [shell] = active[..] else {
        return None;
    };
    let controls = children(conn, shell);
    let controls = ask_all(&controls.iter().collect::<Vec<_>>(), deadline, |control| name(conn, control));
    let clear = !controls.is_empty() && controls.iter().all(|control| control.as_deref().is_some_and(|name| !CLOSE_PEEK.contains(&name)));
    clear.then_some(*shell)
}

/// Whether the page in this window surely has another title, such as "Video - Site" for "Site". Chromium adds notes such
/// as "Audio playing" to the name, in some languages in front of the title, but never with a dash or a bar before it.
fn has_other_title(window: &str, title: &str) -> bool {
    window.match_indices(title).all(|(at, _)| window[..at].trim_end().ends_with(['-', '\u{2013}', '\u{2014}', '|', '\u{b7}']))
}

/// The drawn window in front and the hidden window of its tab. `None` if the names leave a doubt about the tab. Nothing
/// but the name is asked of any other tab, or of a private window.
fn front_tab(conn: &Connection, pid: u32, title: &str, deadline: Instant) -> Option<(ObjRef, ObjRef)> {
    let mut windows = Vec::new();
    for app in app_roots_for_pid(conn, pid) {
        let _: Option<HashMap<String, String>> = call(conn, &app, ACCESSIBLE, "GetAttributes", &());
        windows.extend(children(conn, &app));
    }
    let names = ask_all(&windows.iter().collect::<Vec<_>>(), deadline, |window| name(conn, window)).into_iter().collect::<Option<Vec<_>>>()?;
    // Only the windows that Ardia draws are called exactly like the tab.
    let (shells, pages): (Vec<_>, Vec<_>) = windows.iter().zip(&names).filter(|(_, name)| name.contains(title)).partition(|(_, name)| *name == title);
    if pages.iter().any(|(_, name)| may_be_private(name)) {
        return None;
    }
    let pages: Vec<_> = pages.into_iter().filter(|(_, name)| !has_other_title(name, title)).collect();
    let [(page, _)] = pages[..] else {
        return None;
    };
    let shells: Vec<_> = shells.into_iter().map(|(window, _)| window).collect();
    // First the window in front, so that a page that went to the background is not asked.
    let shell = clear_shell(conn, &shells, deadline)?;
    let has_focus = states(conn, page).is_some_and(|s| has(s, STATE_ACTIVE));
    (has_focus && page_title(conn, page).as_deref() == Some(title)).then(|| (shell.clone(), page.clone()))
}

/// Reads no address before it is clear which tab is in front.
pub(super) fn read_site(conn: &Connection, pid: u32, title: &str, deadline: Instant) -> Option<String> {
    let in_time = || Instant::now() < deadline;
    if title.is_empty() || !in_time() {
        return None;
    }
    let front = front_tab(conn, pid, title, deadline)?;
    let (shell, page) = &front;
    let field = address_bar_object(conn, page)?;
    // The tab may have changed since the names were read.
    if name(conn, shell).as_deref() != Some(title) {
        return None;
    }
    let address = settled_address(conn, &field, in_time)?;
    // Another tab with this title, or a Peek, may have come to the front during the read.
    (front_tab(conn, pid, title, deadline).as_ref() == Some(&front) && in_time()).then_some(address)
}

#[cfg(test)]
mod tests {
    use super::super::fake::{node, App, Node, PATIENCE};
    use super::*;
    use crate::core::browser_probe::extract_domain;

    fn shell(title: &str) -> Node {
        node("frame").name(title).child(node("button").name("Edit Address"))
    }

    fn tab(window: &str, title: &str, address: &str) -> Node {
        let bar = node("entry").role(ROLE_ENTRY).class("OmniboxViewViews").text(address);
        node("frame").name(window)
            .child(node("tool bar").role(ROLE_TOOL_BAR).child(bar))
            .child(node("document web").role(ROLE_DOCUMENT_WEB).name(title))
    }

    /// A tab with the keyboard focus in its page.
    fn front(window: &str, title: &str, address: &str) -> Node {
        tab(window, title, address).active()
    }

    fn open(shells: Vec<Node>, tabs: Vec<Node>) -> App {
        let group = |windows: Vec<Node>| windows.into_iter().fold(node("application"), Node::child);
        App::start(&[group(shells), group(tabs)])
    }

    fn site(app: &App, title: &str) -> Option<String> {
        let address = read_site(&app.conn, app.pid(), title, Instant::now() + PATIENCE)?;
        extract_domain(&address)
    }

    #[test]
    fn reads_only_the_host_of_the_tab_in_front() {
        let app = open(vec![shell("Notes"), shell("Inbox").active()], vec![
            tab("Notes - Ardia", "Notes", "docs.example.com/d/1"),
            front("Inbox - Ardia", "Inbox", "https://mail.example.com/u/0?secret=1#inbox"),
        ]);
        assert_eq!(site(&app, "Inbox").as_deref(), Some("mail.example.com"));
        assert_eq!(app.longest_text_read(), 1, "the path must not leave the browser");
        assert!(app.furthest_text_read() <= "https://mail.example.com/".len() as i32);
        assert_eq!(site(&app, "Notes"), None, "a window in the background");
        assert_eq!(site(&app, "Gone"), None, "the tab changed");
        assert_eq!(site(&app, ""), None);
    }

    #[test]
    fn knows_the_page_by_its_own_title_in_any_language_and_profile() {
        for window in ["Inbox \u{2013} Ardia", "Inbox - Audio playing - Ardia", "Inbox - Ardia - Work (old)", "\u{201e}Inbox\u{201c} \u{2013} \u{201e}Ardia\u{201c}"] {
            let app = open(vec![shell("Inbox").active()], vec![
                front(window, "Inbox", "mail.example.com/u/0"),
                tab("Help - Inbox - Ardia", "Help - Inbox", "help.example.com"),
            ]);
            assert_eq!(site(&app, "Inbox").as_deref(), Some("mail.example.com"), "{window}");
        }
    }

    #[test]
    fn a_private_window_gives_no_site_even_if_a_normal_tab_has_the_same_title() {
        for private in ["Inbox - Ardia (Incognito)", "Inbox - Ardia\u{ff08}\u{65e0}\u{75d5}\u{ff09}", "Inbox - Ardia(x)", "\u{201e}Inbox \u{2013} \u{201e}Ardia\u{201c}\u{201c} (Inkognito)"] {
            let app = open(vec![shell("Inbox").active()], vec![
                front("Inbox - Ardia", "Inbox", "mail.example.com/"),
                tab(private, "Inbox", "mail.example.com/"),
            ]);
            assert_eq!(site(&app, "Inbox"), None, "{private}");
            assert_eq!(app.furthest_text_read(), 0, "{private}");
        }
    }

    #[test]
    fn a_private_window_without_a_page_yet_gives_no_site() {
        let app = open(vec![shell("Inbox").active()], vec![
            front("Inbox - Ardia", "Inbox", "mail.example.com/"),
            node("frame").name("Inbox - Ardia (Incognito)"),
        ]);
        assert_eq!(site(&app, "Inbox"), None);
    }

    #[test]
    fn nothing_in_a_private_window_is_asked_for() {
        let app = open(vec![shell("Inbox").active()], vec![front("Inbox - Ardia (Incognito)", "Inbox", "mail.example.com/")]);
        assert_eq!(site(&app, "Inbox"), None);
        assert_eq!(app.looks(), 0);
    }

    #[test]
    fn no_address_is_read_when_two_tabs_have_the_title() {
        let app = open(vec![shell("Inbox").active()], vec![
            front("Inbox - Ardia", "Inbox", "mail.example.com/u/0"),
            tab("Inbox - Ardia", "Inbox", "mail.example.org/"),
        ]);
        assert_eq!(site(&app, "Inbox"), None);
        assert_eq!(app.furthest_text_read(), 0);
    }

    #[test]
    fn a_tab_that_may_have_the_title_is_asked_for_nothing() {
        // The note could be a part of the title, or the title could be "Inbox" with a note.
        for other in ["Inbox - Help - Ardia", "Uso de memoria de Inbox: 2 MB - Ardia"] {
            let app = open(vec![shell("Inbox").active()], vec![
                front("Inbox - Ardia", "Inbox", "mail.example.com/"),
                tab(other, "Inbox - Help", "help.example.com"),
            ]);
            assert_eq!(site(&app, "Inbox"), None, "{other}");
            assert_eq!(app.looks(), 0, "{other}");
        }
    }

    #[test]
    fn a_tab_that_is_still_loading_is_not_mistaken_for_another_one() {
        let app = open(vec![shell("Inbox").active()], vec![
            node("frame").name("Inbox - Ardia"),
            front("Inbox - Ardia", "Inbox", "mail.example.com/"),
        ]);
        assert_eq!(site(&app, "Inbox"), None);
    }

    #[test]
    fn a_tab_renamed_to_the_title_of_another_one_does_not_give_the_site_of_that_one() {
        let app = open(vec![shell("Inbox").active()], vec![
            front("Draft - Ardia", "Draft", "docs.example.com/"),
            tab("Inbox - Ardia", "Inbox", "mail.example.com/"),
        ]);
        assert_eq!(site(&app, "Inbox"), None);
        assert_eq!(app.furthest_text_read(), 0);
    }

    #[test]
    fn no_address_is_read_when_the_window_is_not_in_front() {
        let app = open(vec![shell("Inbox")], vec![front("Inbox - Ardia", "Inbox", "mail.example.com/")]);
        assert_eq!(site(&app, "Inbox"), None);
        assert_eq!(app.furthest_text_read(), 0);
        assert_eq!(app.looks(), 1, "the state of the window, and nothing about the page");
    }

    #[test]
    fn stops_before_a_port_and_before_anything_that_is_not_a_website() {
        for (address, end, host) in [
            ("https://example.com:8443/a", "https://example.com:", Some("example.com")),
            ("localhost:3000/a", "localhost:", Some("localhost")),
            ("http://example.com", "http://example.com ", Some("example.com")),
            ("data:,private-note", "data:", None),
            ("chrome://extensions", "chrome:", None),
            ("ardia://extensions", "ardia:", None),
            ("about:blank", "about:", None),
            ("file:///home/a.b/c", "file:", None),
            ("view-source:https://example.com/a", "view-source:", None),
            ("", " ", None),
            ("how to bake bread", "how ", None),
            ("example.com is down", "example.com ", None),
        ] {
            let app = open(vec![shell("Page").active()], vec![front("Page - Ardia", "Page", address)]);
            assert_eq!(site(&app, "Page").as_deref(), host, "{address}");
            assert!(app.furthest_text_read() <= end.len() as i32, "{address}");
        }
    }

    #[test]
    fn a_peek_over_the_tab_gives_no_site() {
        for label in CLOSE_PEEK {
            let app = open(vec![shell("Inbox").active().child(node("button").name(label))], vec![
                front("Inbox - Ardia", "Inbox", "mail.example.com/"),
            ]);
            assert_eq!(site(&app, "Inbox"), None);
        }
    }

    #[test]
    fn an_answer_that_takes_too_long_gives_no_site() {
        let app = open(vec![shell("Inbox").active()], vec![front("Inbox - Ardia", "Inbox", "mail.example.com/")]);
        assert_eq!(read_site(&app.conn, app.pid(), "Inbox", Instant::now()), None);
        assert_eq!(app.furthest_text_read(), 0);
    }

    #[test]
    fn a_hung_browser_is_asked_nothing_more_after_the_deadline() {
        let window = root("org.example").unwrap();
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let answers = ask_all(&[&window; 40], Instant::now() + Duration::from_millis(50), |_| {
            asked.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(150));
            Some(())
        });
        assert_eq!((answers.len(), asked.into_inner()), (40, AT_ONCE));
    }
}
