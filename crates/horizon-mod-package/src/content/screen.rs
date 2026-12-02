//! A screen: the UI a mod declares as data, in `data/<namespace>/horizon/screen/<name>.json`
//! or `<name>.xml` (docs/event-horizon/design-ui-screens.md). JSON and XML both parse into
//! the same raw tree, and one function checks that tree into a [`Screen`], so the two
//! formats cannot disagree about what a screen says.

use quick_xml::{Reader, events::Event};
use serde::Deserialize;
use std::collections::BTreeSet;

/// Nodes in one screen, the root included.
pub const MAX_SCREEN_NODES: usize = 256;
/// Levels of nodes in one screen; the root is level 1.
pub const MAX_SCREEN_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Panel,
    Row,
    Column,
    Label,
    Button,
    Bar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    /// `[a-z0-9_]` of 1 to 32 characters, unique within the screen.
    pub id: Option<String>,
    /// A translation key, never a sentence.
    pub text: Option<String>,
    /// `<namespace>:<name>.<field>`: a synced attachment field, read only.
    pub bind: Option<String>,
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// `<namespace>:<path>`, from the file's name (the loader sets it).
    pub id: String,
    pub theme: Option<String>,
    pub menu: Option<String>,
    pub root: Node,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScreen {
    theme: Option<String>,
    menu: Option<String>,
    root: RawNode,
}

/// One node as the file wrote it, before the checks; JSON and XML both fill this.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNode {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    text: Option<String>,
    bind: Option<String>,
    #[serde(default)]
    children: Vec<RawNode>,
}

/// Parses and checks one screen file. The returned screen's `id` is empty; the loader sets it.
pub(super) fn parse_screen(
    name: &str,
    bytes: &[u8],
    namespaces: &[String],
) -> Result<Screen, String> {
    let raw = if name.ends_with(".xml") {
        parse_xml(name, bytes)?
    } else {
        serde_json::from_slice::<RawScreen>(bytes).map_err(|e| format!("{name}: {e}"))?
    };
    check(name, raw, namespaces)
}

fn depth_error(name: &str) -> String {
    format!("{name}: nodes nest at most {MAX_SCREEN_DEPTH} deep")
}

fn nodes_error(name: &str) -> String {
    format!("{name}: a screen has at most {MAX_SCREEN_NODES} nodes")
}

/// Reads the XML form into the raw tree. `<screen>` holds exactly one node; only `theme` and
/// `menu` on `<screen>`, only `id`, `text` and `bind` on a node; no text, DOCTYPE, CDATA or
/// processing instructions. Depth and count are bounded here too, so a hostile file cannot
/// build a tree that is too deep to drop.
fn parse_xml(name: &str, bytes: &[u8]) -> Result<RawScreen, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
    let mut reader = Reader::from_str(text);
    let mut screen_attrs: Option<(Option<String>, Option<String>)> = None;
    let mut open = false;
    let mut stack: Vec<RawNode> = Vec::new();
    let mut root: Option<RawNode> = None;
    let mut count = 0usize;
    loop {
        let event = reader.read_event().map_err(|e| format!("{name}: {e}"))?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Eof => break,
            Event::Start(start) | Event::Empty(start) => {
                let kind = std::str::from_utf8(start.name().as_ref())
                    .map_err(|e| format!("{name}: {e}"))?
                    .to_owned();
                let mut attrs = Vec::new();
                for attr in start.attributes() {
                    let attr = attr.map_err(|e| format!("{name}: {e}"))?;
                    let key = std::str::from_utf8(attr.key.as_ref())
                        .map_err(|e| format!("{name}: {e}"))?
                        .to_owned();
                    let value = attr
                        .decoded_and_normalized_value(
                            quick_xml::XmlVersion::Implicit1_0,
                            reader.decoder(),
                        )
                        .map_err(|e| format!("{name}: {e}"))?
                        .into_owned();
                    attrs.push((key, value));
                }
                if screen_attrs.is_none() {
                    if kind != "screen" {
                        return Err(format!(
                            "{name}: the root element is <screen>, not <{kind}>"
                        ));
                    }
                    if empty {
                        return Err(format!("{name}: <screen> holds one node"));
                    }
                    let (mut theme, mut menu) = (None, None);
                    for (key, value) in attrs {
                        match key.as_str() {
                            "theme" => theme = Some(value),
                            "menu" => menu = Some(value),
                            _ => return Err(format!("{name}: <screen> has no attribute {key:?}")),
                        }
                    }
                    screen_attrs = Some((theme, menu));
                    open = true;
                    continue;
                }
                if !open || (stack.is_empty() && root.is_some()) {
                    return Err(format!("{name}: <screen> holds one node"));
                }
                if stack.len() + 1 > MAX_SCREEN_DEPTH {
                    return Err(depth_error(name));
                }
                count += 1;
                if count > MAX_SCREEN_NODES {
                    return Err(nodes_error(name));
                }
                let mut node = RawNode {
                    kind,
                    id: None,
                    text: None,
                    bind: None,
                    children: Vec::new(),
                };
                for (key, value) in attrs {
                    let slot = match key.as_str() {
                        "id" => &mut node.id,
                        "text" => &mut node.text,
                        "bind" => &mut node.bind,
                        _ => {
                            return Err(format!(
                                "{name}: <{}> has no attribute {key:?}",
                                node.kind
                            ));
                        }
                    };
                    *slot = Some(value);
                }
                if empty {
                    attach(&mut stack, &mut root, node);
                } else {
                    stack.push(node);
                }
            }
            Event::End(_) => match stack.pop() {
                Some(node) => attach(&mut stack, &mut root, node),
                None => open = false,
            },
            Event::Text(text) => {
                let decoded = text.decode().map_err(|e| format!("{name}: {e}"))?;
                if !decoded.trim().is_empty() {
                    return Err(format!("{name}: text content is not allowed"));
                }
            }
            Event::GeneralRef(_) => return Err(format!("{name}: text content is not allowed")),
            Event::CData(_) => return Err(format!("{name}: CDATA is not allowed")),
            Event::DocType(_) => return Err(format!("{name}: a DOCTYPE is not allowed")),
            Event::PI(_) => return Err(format!("{name}: processing instructions are not allowed")),
            Event::Comment(_) | Event::Decl(_) => {}
        }
    }
    if open || !stack.is_empty() {
        return Err(format!("{name}: <screen> is not closed"));
    }
    let (theme, menu) =
        screen_attrs.ok_or_else(|| format!("{name}: the root element is <screen>"))?;
    let root = root.ok_or_else(|| format!("{name}: <screen> holds one node"))?;
    Ok(RawScreen { theme, menu, root })
}

fn attach(stack: &mut [RawNode], root: &mut Option<RawNode>, node: RawNode) {
    match stack.last_mut() {
        Some(parent) => parent.children.push(node),
        None => *root = Some(node),
    }
}

/// The one checker: raw tree to [`Screen`], with every limit and rule in the docs.
fn check(name: &str, raw: RawScreen, namespaces: &[String]) -> Result<Screen, String> {
    if let Some(theme) = &raw.theme {
        check_ref(name, "theme", theme)?;
    }
    if let Some(menu) = &raw.menu {
        check_ref(name, "menu", menu)?;
    }
    let mut count = 0;
    let mut ids = BTreeSet::new();
    let root = check_node(name, raw.root, 1, namespaces, &mut count, &mut ids)?;
    Ok(Screen {
        id: String::new(),
        theme: raw.theme,
        menu: raw.menu,
        root,
    })
}

/// `s` is non-empty and every byte is `[a-z0-9]` or one of `extra`.
fn only(s: &str, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(&b))
}

/// `<namespace>:<path>`, syntax only: a theme or a menu type the game resolves later.
fn check_ref(name: &str, field: &str, value: &str) -> Result<(), String> {
    let ok = value
        .split_once(':')
        .is_some_and(|(namespace, path)| only(namespace, b"_.-") && only(path, b"_.-/"));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{name}: {field} {value:?} is <namespace>:<path> of [a-z0-9_.-] and [a-z0-9_.-/]"
        ))
    }
}

/// `<namespace>:<name>.<field>`, split at the last '.': the namespace is one the mod owns,
/// the name `[a-z0-9_./-]` of 1 to 64, the field `[a-z0-9_]` of 1 to 32.
fn check_bind(name: &str, bind: &str, namespaces: &[String]) -> Result<(), String> {
    let bad = || format!("{name}: bind {bind:?} is <namespace>:<name>.<field>");
    let (target, field) = bind.rsplit_once('.').ok_or_else(bad)?;
    let (namespace, path) = target.split_once(':').ok_or_else(bad)?;
    if !namespaces.iter().any(|n| n == namespace) {
        return Err(format!(
            "{name}: bind {bind:?} is in a namespace the mod does not own"
        ));
    }
    if !(1..=64).contains(&path.len()) || !only(path, b"_./-") {
        return Err(bad());
    }
    if !(1..=32).contains(&field.len()) || !only(field, b"_") {
        return Err(bad());
    }
    Ok(())
}

fn check_node(
    name: &str,
    raw: RawNode,
    depth: usize,
    namespaces: &[String],
    count: &mut usize,
    ids: &mut BTreeSet<String>,
) -> Result<Node, String> {
    *count += 1;
    if *count > MAX_SCREEN_NODES {
        return Err(nodes_error(name));
    }
    if depth > MAX_SCREEN_DEPTH {
        return Err(depth_error(name));
    }
    let kind = match raw.kind.as_str() {
        "panel" => NodeKind::Panel,
        "row" => NodeKind::Row,
        "column" => NodeKind::Column,
        "label" => NodeKind::Label,
        "button" => NodeKind::Button,
        "bar" => NodeKind::Bar,
        other => {
            return Err(format!(
                "{name}: unknown node type {other:?} (panel, row, column, label, button or bar)"
            ));
        }
    };
    if let Some(id) = &raw.id {
        if !(1..=32).contains(&id.len()) || !only(id, b"_") {
            return Err(format!(
                "{name}: node id {id:?} is [a-z0-9_] of 1 to 32 characters"
            ));
        }
        if !ids.insert(id.clone()) {
            return Err(format!("{name}: node id {id:?} is used twice"));
        }
    }
    if let Some(text) = &raw.text {
        if !matches!(kind, NodeKind::Label | NodeKind::Button) {
            return Err(format!("{name}: only a label or button has text"));
        }
        if !(1..=128).contains(&text.len()) || !only(text, b"_.-") {
            return Err(format!(
                "{name}: text {text:?} is a translation key of [a-z0-9_.-] (1 to 128 characters), not a sentence"
            ));
        }
    }
    if let Some(bind) = &raw.bind {
        if !matches!(kind, NodeKind::Label | NodeKind::Bar) {
            return Err(format!("{name}: only a label or bar has bind"));
        }
        check_bind(name, bind, namespaces)?;
    }
    match kind {
        NodeKind::Label if raw.text.is_none() && raw.bind.is_none() => {
            return Err(format!("{name}: a label needs text or bind"));
        }
        NodeKind::Button if raw.id.is_none() || raw.text.is_none() => {
            return Err(format!("{name}: a button needs an id and text"));
        }
        NodeKind::Bar if raw.bind.is_none() => return Err(format!("{name}: a bar needs bind")),
        _ => {}
    }
    if !raw.children.is_empty()
        && !matches!(kind, NodeKind::Panel | NodeKind::Row | NodeKind::Column)
    {
        return Err(format!("{name}: only a panel, row or column has children"));
    }
    let children = raw
        .children
        .into_iter()
        .map(|child| check_node(name, child, depth + 1, namespaces, count, ids))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Node {
        kind,
        id: raw.id,
        text: raw.text,
        bind: raw.bind,
        children,
    })
}
