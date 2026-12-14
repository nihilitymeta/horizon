//! A screen: the UI a mod declares as data, in `data/<namespace>/horizon/screen/<name>.json`
//! or `<name>.xml` (docs/event-horizon/design-ui-screens.md). JSON and XML both parse into
//! the same raw tree, and one function checks that tree into a [`Screen`], so the two
//! formats cannot disagree about what a screen says.

use super::style::{self, Props};
use quick_xml::{Reader, events::Event};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// Nodes in one screen, the root included.
pub const MAX_SCREEN_NODES: usize = 256;
/// Levels of nodes in one screen; the root is level 1.
pub const MAX_SCREEN_DEPTH: usize = 16;
/// The most translation arguments a label binds.
pub const MAX_ARGS: usize = 8;
/// The languages a code_editor colours. `plain` colours nothing.
pub const LANGUAGES: &[&str] = &["lua", "plain"];
/// The values a code_editor gives the screen's other nodes, read as `@editor.<value>` binds: the
/// caret's line and column (from 1), 1 when the text differs from what was loaded or last saved,
/// and the number of lines. The open screen's focused editor gives them, else its first one.
pub const EDITOR_VALUES: &[&str] = &["line", "col", "dirty", "lines"];
/// Entries a `list` shows at most; the model's entries past this are not drawn.
pub const MAX_LIST_ENTRIES: usize = 256;
/// Keys in a `model.` or `item.` bind's path at most.
pub const MAX_BIND_KEYS: usize = 8;
/// The keys a screen-level shortcut may name. A shortcut is `ctrl`, `alt` and/or `shift` with
/// one of these, joined by `+` (`ctrl+x`, `up`).
pub const SHORTCUT_KEYS: &[&str] = &[
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "up",
    "down",
    "left",
    "right",
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "home",
    "end",
    "pageup",
    "pagedown",
    "insert",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];
/// Nodes a template of a list may hold: none that keeps state of its own (a text field, an
/// editor), takes part in a menu (a slot), or repeats again (a list).
fn allowed_in_template(kind: NodeKind) -> bool {
    !matches!(
        kind,
        NodeKind::List
            | NodeKind::TextField
            | NodeKind::CodeEditor
            | NodeKind::ItemSlot
            | NodeKind::PlayerInventory
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Panel,
    Row,
    Column,
    Label,
    Button,
    Bar,
    TextField,
    ItemSlot,
    PlayerInventory,
    /// A GUI sprite at a size, optionally tinted: an icon.
    Image,
    /// A multi-line text editor with line numbers and syntax colours, edited on the client.
    CodeEditor,
    /// A container that repeats its one child, the template, for each entry of the list its
    /// `bind` names in the screen's model; `item.<key>` binds inside the template read the entry.
    List,
}

impl NodeKind {
    /// The element name this node's style properties belong to (`style::ELEMENTS`).
    pub fn name(self) -> &'static str {
        match self {
            NodeKind::Panel => "panel",
            NodeKind::Row => "row",
            NodeKind::Column => "column",
            NodeKind::Label => "label",
            NodeKind::Button => "button",
            NodeKind::Bar => "bar",
            NodeKind::TextField => "text_field",
            NodeKind::ItemSlot => "item_slot",
            NodeKind::PlayerInventory => "player_inventory",
            NodeKind::Image => "image",
            NodeKind::CodeEditor => "code_editor",
            NodeKind::List => "list",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    /// `[a-z0-9_]` of 1 to 32 characters, unique within the screen.
    pub id: Option<String>,
    /// A translation key, never a sentence.
    pub text: Option<String>,
    /// What the node shows: `<namespace>:<name>.<field>` (a synced attachment field),
    /// `model.<key>...` (the open screen's model, from the server), `item.<key>...` (the entry of
    /// the list the node repeats in) or `@editor.<value>`; read only.
    pub bind: Option<String>,
    /// A label's translation arguments: `{name}` in its text is the value bound by `args[name]`
    /// (a `<namespace>:<name>.<field>` bind, as `bind`).
    pub args: BTreeMap<String, String>,
    /// The most characters a text field takes, 1 to 256; only a text field has it.
    pub max_length: Option<u16>,
    /// What a code_editor's text is written in ([`LANGUAGES`]); only a code_editor has it.
    pub language: Option<String>,
    /// A bind (as `bind`, but not `@editor.`): its value when the player saves a code_editor is the
    /// save's document id, which the server's `ui_screen_save` gives the mod. Only a code_editor has it.
    pub document: Option<String>,
    /// The index of an item slot in the menu's slots; only an item slot has it, and it has one.
    pub slot: Option<u16>,
    /// A press on the node is sent to the server (`ui_screen_action`), as a button's is, with the
    /// index of the list entry it repeats in. Needs an `id`; a clickable list's entries send the
    /// list's id.
    pub clickable: bool,
    /// A bind (as `bind`): while it is true (a number other than 0), the node draws its selected
    /// looks (`fill_selected`, `border_selected`, `color_selected`).
    pub selected: Option<String>,
    /// A numeric bind controlling inclusion: in a list template, an `item.` or `model.` bind; on
    /// any other node, a `model.`, `@editor.` or attachment bind. A missing, zero or nonnumeric
    /// value leaves the node out of layout and drawing.
    pub visible: Option<String>,
    /// Extra left padding per level of item.depth on a list entry.
    pub indent: Option<u16>,
    /// On a code_editor or text_field: the screen opens with this node focused. At most one node
    /// of a screen has it.
    pub autofocus: bool,
    /// A built-in editor action this node triggers when pressed: `save` or `cut_line`. Only a
    /// button or a clickable node has it.
    pub action: Option<String>,
    /// Overrides of the theme for this node; keys are property names without the element.
    pub style: Props,
    pub children: Vec<Node>,
}

/// A screen-level shortcut: optional modifiers and one [`SHORTCUT_KEYS`] key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl Chord {
    /// Parses `ctrl+x`, `up`, `ctrl+shift+f`, ...; `name` leads the error.
    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "{name}: shortcut {text:?} is ctrl/alt/shift and one of {}",
                SHORTCUT_KEYS.join(", ")
            )
        };
        let mut chord = Chord {
            ctrl: false,
            alt: false,
            shift: false,
            key: String::new(),
        };
        let mut key = None;
        for part in text.split('+') {
            match part {
                "ctrl" => chord.ctrl = true,
                "alt" => chord.alt = true,
                "shift" => chord.shift = true,
                _ => {
                    if key.is_some() || !SHORTCUT_KEYS.contains(&part) {
                        return Err(bad());
                    }
                    key = Some(part);
                }
            }
        }
        let Some(key) = key else {
            return Err(bad());
        };
        chord.key = key.to_owned();
        Ok(chord)
    }
}

/// What a screen's numbers measure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    /// GUI pixels: the screen grows and shrinks with the GUI scale, as vanilla's do.
    #[default]
    Gui,
    /// Logical pixels at the window's scale factor, as the launcher and Horizon's own overlays
    /// lay out: a design keeps its size whatever the GUI scale.
    Dp,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// `<namespace>:<path>`, from the file's name (the loader sets it).
    pub id: String,
    pub theme: Option<String>,
    pub menu: Option<String>,
    /// `"gui"` (the default) or `"dp"`.
    pub units: Units,
    /// Key chord to action ID; a declared chord takes precedence over the editor's own bindings.
    pub shortcuts: BTreeMap<Chord, String>,
    pub root: Node,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScreen {
    theme: Option<String>,
    menu: Option<String>,
    units: Option<String>,
    #[serde(default)]
    shortcuts: BTreeMap<String, String>,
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
    args: BTreeMap<String, String>,
    max_length: Option<u16>,
    language: Option<String>,
    document: Option<String>,
    slot: Option<u16>,
    #[serde(default)]
    clickable: bool,
    selected: Option<String>,
    visible: Option<String>,
    indent: Option<u16>,
    #[serde(default)]
    autofocus: bool,
    action: Option<String>,
    #[serde(default, deserialize_with = "deserialize_style")]
    style: BTreeMap<String, String>,
    #[serde(default)]
    children: Vec<RawNode>,
}

/// The JSON `style` object as text per property; a value that is not a string, number or
/// boolean is refused.
fn deserialize_style<'de, D>(d: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let fields = serde_json::Map::<String, serde_json::Value>::deserialize(d)?;
    fields
        .into_iter()
        .map(|(prop, value)| -> Result<(String, String), D::Error> {
            let text = style::json_text(&value).ok_or_else(|| {
                <D::Error as serde::de::Error>::custom(format!(
                    "style {prop:?} is a string, number or boolean"
                ))
            })?;
            Ok((prop, text))
        })
        .collect()
}

/// The XML `style` attribute: `name:value` pairs split on ';', each at its first ':', both
/// trimmed; empty pairs skipped. A pair without ':' or a repeated name is refused.
fn style_pairs(name: &str, text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for pair in text.split(';') {
        if pair.trim().is_empty() {
            continue;
        }
        let (prop, value) = pair
            .split_once(':')
            .ok_or_else(|| format!("{name}: style {pair:?} is name:value"))?;
        let (prop, value) = (prop.trim(), value.trim());
        if out.insert(prop.to_owned(), value.to_owned()).is_some() {
            return Err(format!("{name}: style {prop:?} is set twice"));
        }
    }
    Ok(out)
}

/// The XML `shortcuts` attribute: `chord:action` pairs split on ';', each at its first ':'. The
/// chord and action are checked with the rest of the screen.
fn shortcut_pairs(name: &str, text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for pair in text.split(';') {
        if pair.trim().is_empty() {
            continue;
        }
        let (chord, action) = pair
            .split_once(':')
            .ok_or_else(|| format!("{name}: shortcut {pair:?} is chord:action"))?;
        let (chord, action) = (chord.trim(), action.trim());
        if out.insert(chord.to_owned(), action.to_owned()).is_some() {
            return Err(format!("{name}: shortcut {chord:?} is set twice"));
        }
    }
    Ok(out)
}

/// The XML `max_length` or `slot` attribute: decimal digits only, read as a u16 (the range is
/// checked with the rest of the node).
fn whole_xml(name: &str, attr: &str, text: &str) -> Result<u16, String> {
    let bad = || format!("{name}: {attr} {text:?} is a whole number");
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    text.parse::<u16>().map_err(|_| bad())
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

/// Reads the XML form into the raw tree. `<screen>` holds exactly one node; only `theme`, `units`,
/// `menu` and `shortcuts` on `<screen>`, only `id`, `text`, `bind`, `args`, `max_length`,
/// `language`, `document`, `slot`, `clickable`, `selected`, `visible`, `autofocus`, `action` and
/// `style` on a node; no text, DOCTYPE, CDATA or processing instructions. Depth and count are
/// bounded here too, so a hostile file cannot build a tree that is too deep to drop.
fn parse_xml(name: &str, bytes: &[u8]) -> Result<RawScreen, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
    let mut reader = Reader::from_str(text);
    let mut screen_attrs: Option<(
        Option<String>,
        Option<String>,
        Option<String>,
        BTreeMap<String, String>,
    )> = None;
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
                    let (mut theme, mut menu, mut units, mut shortcuts) =
                        (None, None, None, BTreeMap::new());
                    for (key, value) in attrs {
                        match key.as_str() {
                            "theme" => theme = Some(value),
                            "menu" => menu = Some(value),
                            "units" => units = Some(value),
                            "shortcuts" => shortcuts = shortcut_pairs(name, &value)?,
                            _ => return Err(format!("{name}: <screen> has no attribute {key:?}")),
                        }
                    }
                    screen_attrs = Some((theme, menu, units, shortcuts));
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
                    args: BTreeMap::new(),
                    max_length: None,
                    language: None,
                    document: None,
                    slot: None,
                    clickable: false,
                    selected: None,
                    visible: None,
                    indent: None,
                    autofocus: false,
                    action: None,
                    style: BTreeMap::new(),
                    children: Vec::new(),
                };
                for (key, value) in attrs {
                    if key == "style" {
                        node.style = style_pairs(name, &value)?;
                        continue;
                    }
                    if key == "args" {
                        node.args = style_pairs(name, &value)?;
                        continue;
                    }
                    if key == "max_length" {
                        node.max_length = Some(whole_xml(name, "max_length", &value)?);
                        continue;
                    }
                    if key == "indent" {
                        node.indent = Some(whole_xml(name, "indent", &value)?);
                        continue;
                    }
                    if key == "slot" {
                        node.slot = Some(whole_xml(name, "slot", &value)?);
                        continue;
                    }
                    if key == "clickable" {
                        node.clickable = match value.as_str() {
                            "true" => true,
                            "false" => false,
                            _ => {
                                return Err(format!(
                                    "{name}: clickable {value:?} is true or false"
                                ));
                            }
                        };
                        continue;
                    }
                    if key == "autofocus" {
                        node.autofocus = match value.as_str() {
                            "true" => true,
                            "false" => false,
                            _ => {
                                return Err(format!(
                                    "{name}: autofocus {value:?} is true or false"
                                ));
                            }
                        };
                        continue;
                    }
                    let slot = match key.as_str() {
                        "id" => &mut node.id,
                        "text" => &mut node.text,
                        "bind" => &mut node.bind,
                        "language" => &mut node.language,
                        "document" => &mut node.document,
                        "selected" => &mut node.selected,
                        "visible" => &mut node.visible,
                        "action" => &mut node.action,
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
    let (theme, menu, units, shortcuts) =
        screen_attrs.ok_or_else(|| format!("{name}: the root element is <screen>"))?;
    let root = root.ok_or_else(|| format!("{name}: <screen> holds one node"))?;
    Ok(RawScreen {
        theme,
        menu,
        units,
        shortcuts,
        root,
    })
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
    let units = match raw.units.as_deref() {
        None | Some("gui") => Units::Gui,
        Some("dp") => Units::Dp,
        Some(other) => return Err(format!("{name}: units {other:?} is \"gui\" or \"dp\"")),
    };
    let mut shortcuts = BTreeMap::new();
    for (chord, action) in &raw.shortcuts {
        let chord = Chord::parse(name, chord)?;
        check_action(name, "shortcut action", action)?;
        if shortcuts.insert(chord, action.clone()).is_some() {
            return Err(format!("{name}: shortcut is set twice"));
        }
    }
    let mut count = 0;
    let mut ids = BTreeSet::new();
    let root = check_node(name, raw.root, 1, namespaces, &mut count, &mut ids, false)?;
    if autofocus_count(&root) > 1 {
        return Err(format!(
            "{name}: a screen has at most one code_editor or text_field with autofocus"
        ));
    }
    Ok(Screen {
        id: String::new(),
        theme: raw.theme,
        menu: raw.menu,
        units,
        shortcuts,
        root,
    })
}

/// How many nodes of `node` ask for the focus when the screen opens.
fn autofocus_count(node: &Node) -> usize {
    usize::from(node.autofocus) + node.children.iter().map(autofocus_count).sum::<usize>()
}

/// An action id (`[a-z0-9_]`, 1 to 32 characters): a button's action or a shortcut's.
fn check_action(name: &str, what: &str, action: &str) -> Result<(), String> {
    if (1..=32).contains(&action.len()) && only(action, b"_") {
        Ok(())
    } else {
        Err(format!(
            "{name}: {what} {action:?} is [a-z0-9_] of 1 to 32 characters"
        ))
    }
}

/// `s` is non-empty and every byte is `[a-z0-9]` or one of `extra`.
fn only(s: &str, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(&b))
}

/// `<namespace>:<path>`, syntax only: a theme or a menu type the game resolves later.
pub(super) fn check_ref(name: &str, field: &str, value: &str) -> Result<(), String> {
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

/// A bind: `model.<key>...` or, inside a list's template, `item` or `item.<key>...`, with 1 to
/// [`MAX_BIND_KEYS`] keys of `[a-z0-9_]` (1 to 32 each; a key of digits indexes a list, from 0);
/// `@editor.<value>`; or `<namespace>:<name>.<field>`, split at the last '.': the namespace is
/// one the mod owns, the name `[a-z0-9_./-]` of 1 to 64, the field `[a-z0-9_]` of 1 to 32.
fn check_bind(
    name: &str,
    bind: &str,
    namespaces: &[String],
    in_template: bool,
) -> Result<(), String> {
    let model_path = bind.strip_prefix("model.");
    let item_path = (bind == "item")
        .then_some("")
        .or(bind.strip_prefix("item."));
    if model_path.is_some() || item_path.is_some() {
        if item_path.is_some() && !in_template {
            return Err(format!(
                "{name}: bind {bind:?}: `item` is read only inside a list's template"
            ));
        }
        let path = model_path.or(item_path).unwrap_or_default();
        let keys: Vec<&str> = if path.is_empty() {
            Vec::new()
        } else {
            path.split('.').collect()
        };
        let bad_key = |key: &&str| !(1..=32).contains(&key.len()) || !only(key, b"_");
        if keys.len() > MAX_BIND_KEYS
            || keys.iter().any(bad_key)
            || (model_path.is_some() && keys.is_empty())
        {
            return Err(format!(
                "{name}: bind {bind:?} is model.<key>... or item.<key>..., at most {MAX_BIND_KEYS} keys of [a-z0-9_] (1 to 32 characters)"
            ));
        }
        return Ok(());
    }
    if let Some(value) = bind.strip_prefix("@editor.") {
        if !EDITOR_VALUES.contains(&value) {
            return Err(format!(
                "{name}: bind {bind:?}: an editor gives {}",
                EDITOR_VALUES.join(", ")
            ));
        }
        return Ok(());
    }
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
    in_template: bool,
) -> Result<Node, String> {
    if raw.indent.is_some_and(|n| i32::from(n) > style::MAX_LENGTH) {
        return Err(format!("{name}: indent exceeds {}", style::MAX_LENGTH));
    }
    if depth == 1 && raw.indent.is_some() {
        return Err(format!(
            "{name}: indent belongs on the direct child of a list"
        ));
    }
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
        "text_field" => NodeKind::TextField,
        "item_slot" => NodeKind::ItemSlot,
        "player_inventory" => NodeKind::PlayerInventory,
        "image" => NodeKind::Image,
        "code_editor" => NodeKind::CodeEditor,
        "list" => NodeKind::List,
        other => {
            return Err(format!(
                "{name}: unknown node type {other:?} (panel, row, column, label, button, bar, text_field, item_slot, player_inventory, image, code_editor or list)"
            ));
        }
    };
    if in_template && !allowed_in_template(kind) {
        return Err(format!(
            "{name}: a list's template holds no {}: it repeats, and that node keeps state of its own",
            kind.name()
        ));
    }
    // Indent adds left padding per item.depth; only containers take padding.
    if raw.indent.is_some() && !matches!(kind, NodeKind::Panel | NodeKind::Row | NodeKind::Column) {
        return Err(format!(
            "{name}: indent belongs on a panel, row or column (the list template)"
        ));
    }
    let mut props = Props::new();
    for (prop, text) in &raw.style {
        props.insert(
            prop.clone(),
            style::parse_node_value(name, kind.name(), prop, text)?,
        );
    }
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
        if !matches!(
            kind,
            NodeKind::Label | NodeKind::Button | NodeKind::TextField
        ) {
            return Err(format!(
                "{name}: only a label, button or text_field has text"
            ));
        }
        if !(1..=128).contains(&text.len()) || !only(text, b"_.-") {
            return Err(format!(
                "{name}: text {text:?} is a translation key of [a-z0-9_.-] (1 to 128 characters), not a sentence"
            ));
        }
    }
    if let Some(bind) = &raw.bind {
        if !matches!(
            kind,
            NodeKind::Label | NodeKind::Bar | NodeKind::CodeEditor | NodeKind::List
        ) {
            return Err(format!(
                "{name}: only a label, bar, code_editor or list has bind"
            ));
        }
        if kind == NodeKind::CodeEditor && bind.starts_with('@') {
            return Err(format!(
                "{name}: a code_editor's bind is the synced text it starts with, not {bind:?}"
            ));
        }
        if kind == NodeKind::List && !bind.starts_with("model.") {
            return Err(format!(
                "{name}: a list's bind is a list in the screen's model (model.<key>...), not {bind:?}"
            ));
        }
        check_bind(name, bind, namespaces, in_template)?;
    }
    if let Some(visible) = &raw.visible {
        // In a list template only its entry's `item.` binds and the model are read; anywhere
        // else a node may follow a `model.`, `@editor.` or attachment bind.
        let item = visible == "item" || visible.starts_with("item.");
        if (in_template && !(item || visible.starts_with("model."))) || (!in_template && item) {
            return Err(format!(
                "{name}: visible needs an item or model bind inside a list template"
            ));
        }
        check_bind(name, visible, namespaces, in_template)?;
    }
    if let Some(selected) = &raw.selected {
        check_bind(name, selected, namespaces, in_template)?;
    }
    if raw.autofocus && !matches!(kind, NodeKind::CodeEditor | NodeKind::TextField) {
        return Err(format!(
            "{name}: only a code_editor or text_field has autofocus"
        ));
    }
    if raw.clickable {
        if raw.id.is_none() {
            return Err(format!("{name}: a clickable node needs an id"));
        }
        if matches!(
            kind,
            NodeKind::Button
                | NodeKind::TextField
                | NodeKind::CodeEditor
                | NodeKind::ItemSlot
                | NodeKind::PlayerInventory
        ) {
            return Err(format!(
                "{name}: a {} takes its own clicks: it is not clickable",
                kind.name()
            ));
        }
    }
    if let Some(action) = &raw.action {
        if !matches!(action.as_str(), "save" | "cut_line") {
            return Err(format!("{name}: action {action:?} is save or cut_line"));
        }
        if kind != NodeKind::Button && !raw.clickable {
            return Err(format!(
                "{name}: action belongs on a button or a clickable node"
            ));
        }
    }
    match kind {
        NodeKind::Label if raw.text.is_none() && raw.bind.is_none() => {
            return Err(format!("{name}: a label needs text or bind"));
        }
        NodeKind::Button if raw.id.is_none() || raw.text.is_none() => {
            return Err(format!("{name}: a button needs an id and text"));
        }
        NodeKind::Bar if raw.bind.is_none() => return Err(format!("{name}: a bar needs bind")),
        NodeKind::TextField if raw.id.is_none() => {
            return Err(format!("{name}: a text_field needs an id"));
        }
        NodeKind::CodeEditor if raw.id.is_none() => {
            return Err(format!("{name}: a code_editor needs an id"));
        }
        NodeKind::Image if !props.contains_key("sprite") => {
            return Err(format!("{name}: an image needs a sprite in its style"));
        }
        NodeKind::List if raw.bind.is_none() || raw.children.len() != 1 => {
            return Err(format!(
                "{name}: a list needs bind and exactly one child, its template"
            ));
        }
        NodeKind::List if raw.clickable && raw.children.first().is_some_and(|t| t.id.is_some()) => {
            return Err(format!(
                "{name}: a clickable list's template has no id: its entries send the list's"
            ));
        }
        _ => {}
    }
    if !raw.args.is_empty() {
        if kind != NodeKind::Label || raw.text.is_none() {
            return Err(format!("{name}: only a label with text has args"));
        }
        if raw.args.len() > MAX_ARGS {
            return Err(format!("{name}: a label has at most {MAX_ARGS} args"));
        }
        for (arg, bind) in &raw.args {
            if !(1..=32).contains(&arg.len()) || !only(arg, b"_") {
                return Err(format!(
                    "{name}: arg {arg:?} is [a-z0-9_] of 1 to 32 characters"
                ));
            }
            check_bind(name, bind, namespaces, in_template)?;
        }
    }
    if let Some(max) = raw.max_length {
        if kind != NodeKind::TextField {
            return Err(format!("{name}: only a text_field has max_length"));
        }
        if !(1..=256).contains(&max) {
            return Err(format!("{name}: max_length {max} is 1 to 256"));
        }
    }
    if let Some(language) = &raw.language {
        if kind != NodeKind::CodeEditor {
            return Err(format!("{name}: only a code_editor has language"));
        }
        if !LANGUAGES.contains(&language.as_str()) {
            return Err(format!(
                "{name}: language {language:?} is one of {}",
                LANGUAGES.join(", ")
            ));
        }
    }
    if let Some(document) = &raw.document {
        if kind != NodeKind::CodeEditor {
            return Err(format!("{name}: only a code_editor has document"));
        }
        if document.starts_with("@editor.") {
            return Err(format!(
                "{name}: document {document:?} reads an attachment or the model, not the editor"
            ));
        }
        check_bind(name, document, namespaces, in_template)?;
    }
    match (kind, raw.slot) {
        (NodeKind::ItemSlot, None) => return Err(format!("{name}: an item_slot needs a slot")),
        (NodeKind::ItemSlot, Some(_)) => {}
        (_, Some(_)) => return Err(format!("{name}: only an item_slot has slot")),
        _ => {}
    }
    if !raw.children.is_empty()
        && !matches!(
            kind,
            NodeKind::Panel | NodeKind::Row | NodeKind::Column | NodeKind::List
        )
    {
        return Err(format!(
            "{name}: only a panel, row, column or list has children"
        ));
    }
    if kind != NodeKind::List && raw.children.iter().any(|child| child.indent.is_some()) {
        return Err(format!(
            "{name}: indent belongs on the direct child of a list"
        ));
    }
    let template = in_template || kind == NodeKind::List;
    let children = raw
        .children
        .into_iter()
        .map(|child| check_node(name, child, depth + 1, namespaces, count, ids, template))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Node {
        kind,
        id: raw.id,
        text: raw.text,
        bind: raw.bind,
        args: raw.args,
        max_length: raw.max_length,
        language: raw.language,
        document: raw.document,
        slot: raw.slot,
        clickable: raw.clickable,
        selected: raw.selected,
        visible: raw.visible,
        indent: raw.indent,
        autofocus: raw.autofocus,
        action: raw.action,
        style: props,
        children,
    })
}

fn collect_nodes<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    out.push(node);
    for child in &node.children {
        collect_nodes(child, out);
    }
}

/// The menu rules for a checked screen, run by the package once the menu types are known:
/// an item_slot or player_inventory needs a `menu`; slot indexes are unique in the screen; a
/// screen has at most one player_inventory; and when the menu type is declared in this package
/// (`slots_of_menu` is its slot count) every slot is below that count. Pass `None` when the
/// menu is not declared in the package: the bound is then not checked.
pub(super) fn check_slots(
    name: &str,
    screen: &Screen,
    slots_of_menu: Option<u16>,
) -> Result<(), String> {
    let mut nodes = Vec::new();
    collect_nodes(&screen.root, &mut nodes);
    let mut seen = BTreeSet::new();
    let mut inventories = 0usize;
    for node in nodes {
        match node.kind {
            NodeKind::ItemSlot | NodeKind::PlayerInventory if screen.menu.is_none() => {
                return Err(format!("{name}: {} needs a menu", node.kind.name()));
            }
            NodeKind::PlayerInventory => {
                inventories += 1;
                if inventories > 1 {
                    return Err(format!("{name}: a screen has one player_inventory"));
                }
            }
            NodeKind::ItemSlot => {
                let Some(slot) = node.slot else { continue };
                if let Some(count) = slots_of_menu
                    && slot >= count
                {
                    return Err(format!(
                        "{name}: slot {slot} is not below the {count} slots of its menu"
                    ));
                }
                if !seen.insert(slot) {
                    return Err(format!("{name}: slot {slot} is used twice"));
                }
            }
            _ => {}
        }
    }
    Ok(())
}
