use super::blocking::Connection;
use super::*;
use std::collections::HashMap;
use std::sync::atomic::AtomicI32;
use std::sync::Arc;
use zbus::message::Type;
use zbus::Variant;

pub const PATIENCE: Duration = Duration::from_secs(20);
const PID: u32 = 4242;
const NULL_PATH: &str = "/org/a11y/atspi/null";

#[derive(Clone, Default)]
pub struct Node {
    role_name: &'static str,
    name: String,
    class: Option<&'static str>,
    role: u32,
    states: u64,
    text: Option<String>,
    caret: i32,
    display: Option<&'static str>,
    attributes: Vec<(&'static str, &'static str)>,
    children: Vec<Node>,
    embeds: bool,
}

pub fn node(role_name: &'static str) -> Node {
    Node {
        role_name,
        states: 1 << STATE_SHOWING,
        caret: -1,
        ..Node::default()
    }
}

impl Node {
    fn state(mut self, state: u32) -> Self {
        self.states |= 1 << state;
        self
    }
    pub fn active(self) -> Self {
        self.state(STATE_ACTIVE)
    }
    pub fn focused(self) -> Self {
        self.state(STATE_FOCUSED)
    }
    pub fn editable(self) -> Self {
        self.state(STATE_EDITABLE)
    }
    pub fn role(mut self, role: u32) -> Self {
        self.role = role;
        self
    }
    pub fn name(mut self, name: &str) -> Self {
        self.name = name.into();
        self
    }
    pub fn class(mut self, class: &'static str) -> Self {
        self.class = Some(class);
        self
    }
    pub fn text(mut self, text: &str) -> Self {
        self.text = Some(text.into());
        self
    }
    pub fn caret(mut self, at: i32) -> Self {
        self.caret = at;
        self
    }
    pub fn display(mut self, display: &'static str) -> Self {
        self.display = Some(display);
        self
    }
    pub fn several_lines(self) -> Self {
        self.state(STATE_MULTI_LINE)
    }
    pub fn attribute(mut self, key: &'static str, value: &'static str) -> Self {
        self.attributes.push((key, value));
        self
    }
    pub fn child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }
    pub fn objects(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.children = children.into_iter().collect();
        self.text = Some("\u{fffc}".repeat(self.children.len()));
        self.embeds = true;
        self
    }
}

struct Placed {
    node: Node,
    parent: String,
    children: Vec<String>,
}

type Tree = HashMap<String, Placed>;
type Reference = (String, OwnedObjectPath);

fn place(tree: &mut Tree, node: &Node, path: String, parent: &str) {
    let children: Vec<String> = (0..node.children.len())
        .map(|i| format!("{path}/{i}"))
        .collect();
    for (child, at) in node.children.iter().zip(&children) {
        place(tree, child, at.clone(), &path);
    }
    let node = node.clone();
    let parent = parent.to_string();
    tree.insert(path, Placed { node, parent, children });
}

fn reference(path: &str) -> Reference {
    (":1.7".into(), OwnedObjectPath::try_from(path).unwrap())
}

type Rule = (Vec<i32>, i32, HashMap<String, String>, i32, Vec<i32>, i32, Vec<String>, i32, bool);

/// The objects that have all the states, the class and the role that the rule names.
fn matches(tree: &Tree, path: &str, rule: &Rule, found: &mut Vec<Reference>) {
    let placed = &tree[path];
    let states = rule.0.iter().rev().fold(0u64, |all, word| all << 32 | u64::from(*word as u32));
    let role = placed.node.role as usize;
    if placed.node.states & states == states
        && rule.2.get("class").is_none_or(|class| placed.node.class == Some(class.as_str()))
        && (rule.4.iter().all(|word| *word == 0) || rule.4.get(role / 32).is_some_and(|word| word >> (role % 32) & 1 == 1))
    {
        found.push(reference(path));
    }
    for child in &placed.children {
        matches(tree, child, rule, found);
    }
}

/// The longest piece of text that was asked for, the furthest end of one, and how often someone asked for
/// the state of an object or what is in it.
#[derive(Default)]
struct Reads {
    longest: AtomicI32,
    furthest: AtomicI32,
    looks: AtomicI32,
}

pub struct App {
    pub conn: Connection,
    _app: zbus::Connection,
    reads: Arc<Reads>,
}

impl App {
    pub fn start(apps: &[Node]) -> Self {
        let mut tree = Tree::new();
        let registry = apps.iter().cloned().fold(node("desktop frame"), Node::child);
        place(&mut tree, &registry, ROOT_PATH.into(), NULL_PATH);
        let (conn, app) = Connection::pair(PATIENCE).expect("a socket pair");
        let server = app.clone();
        let reads = Arc::new(Reads::default());
        let seen = reads.clone();
        // Listen before anyone can ask: a call without a listener is dropped.
        let mut calls = zbus::MessageStream::from(&server);
        super::blocking::spawn(async move {
            use futures_util::StreamExt;
            while let Some(Ok(call)) = calls.next().await {
                if call.message_type() == Type::MethodCall {
                    answer(&server, &tree, &seen, &call).await;
                }
            }
        });
        App { conn, _app: app, reads }
    }

    pub fn pid(&self) -> u32 {
        PID
    }

    pub fn longest_text_read(&self) -> i32 {
        self.reads.longest.load(Ordering::SeqCst)
    }

    pub fn furthest_text_read(&self) -> i32 {
        self.reads.furthest.load(Ordering::SeqCst)
    }

    pub fn looks(&self) -> i32 {
        self.reads.looks.load(Ordering::SeqCst)
    }
}

async fn answer(app: &zbus::Connection, tree: &Tree, reads: &Reads, call: &zbus::Message) {
    let header = call.header();
    let member = header.member().map(|m| m.to_string()).unwrap_or_default();
    let path = header.path().map(|p| p.to_string()).unwrap_or_default();
    if member == "GetConnectionUnixProcessID" {
        let _ = app.reply(&header, &PID).await;
        return;
    }
    let body = call.body();
    let object = path.strip_suffix("/link").unwrap_or(&path);
    let placed = &tree[object];
    let node = &placed.node;
    let chars = || node.text.iter().flat_map(|t| t.chars());
    let offset = || body.deserialize::<(i32,)>().map_or(0, |(at,)| at);
    let _ = match member.as_str() {
        "GetChildren" => {
            let all: Vec<Reference> = placed.children.iter().map(|c| reference(c)).collect();
            app.reply(&header, &all).await
        }
        "GetState" => {
            reads.looks.fetch_add(1, Ordering::SeqCst);
            let words = vec![node.states as u32, (node.states >> 32) as u32];
            app.reply(&header, &words).await
        }
        "GetRole" => app.reply(&header, &node.role).await,
        "GetRoleName" => app.reply(&header, &node.role_name).await,
        "GetAttributes" => {
            let display = node.display.map(|d| ("display".to_string(), d.to_string()));
            let others = node.attributes.iter().map(|(key, value)| (key.to_string(), value.to_string()));
            let all: HashMap<String, String> = display.into_iter().chain(others).collect();
            app.reply(&header, &all).await
        }
        "GetExtents" => app.reply(&header, &(10i32, 10i32, 600i32, 60i32)).await,
        "GetMatches" => {
            let (rule, _, count, _): (Rule, u32, i32, bool) = body.deserialize().unwrap();
            reads.looks.fetch_add(1, Ordering::SeqCst);
            let mut found = Vec::new();
            matches(tree, object, &rule, &mut found);
            found.truncate(count as usize);
            app.reply(&header, &found).await
        }
        "GetNSelections" => app.reply(&header, &0i32).await,
        "GetText" => {
            let (from, to): (i32, i32) = body.deserialize().unwrap();
            reads.longest.fetch_max(to - from, Ordering::SeqCst);
            reads.furthest.fetch_max(to, Ordering::SeqCst);
            let part: String = chars().skip(from as usize).take((to - from) as usize).collect();
            app.reply(&header, &part).await
        }
        "GetLinkIndex" => {
            let at = offset();
            let index = if node.embeds && (at as usize) < placed.children.len() { at } else { -1 };
            app.reply(&header, &index).await
        }
        "GetLink" => {
            let link = format!("{}/link", placed.children[offset() as usize]);
            app.reply(&header, &reference(&link)).await
        }
        "GetObject" => app.reply(&header, &reference(object)).await,
        "Get" => {
            let (_, name): (String, String) = body.deserialize().unwrap();
            match (name.as_str(), &node.text) {
                ("CharacterCount", Some(_)) => {
                    app.reply(&header, &Variant::from(chars().count() as i32)).await
                }
                ("CaretOffset", Some(_)) => app.reply(&header, &Variant::from(node.caret)).await,
                ("Name", _) => app.reply(&header, &Variant::from(node.name.as_str())).await,
                ("Parent", _) => {
                    app.reply(&header, &Variant::from(reference(&placed.parent))).await
                }
                _ => refuse(app, &header).await,
            }
        }
        _ => refuse(app, &header).await,
    };
}

async fn refuse(app: &zbus::Connection, call: &zbus::message::Header<'_>) -> zbus::Result<()> {
    app.reply_error(call, "org.freedesktop.DBus.Error.UnknownMethod", &"no such thing").await
}
