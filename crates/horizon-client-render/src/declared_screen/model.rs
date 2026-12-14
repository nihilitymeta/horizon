//! A screen's model: the NBT compound the server sends an open screen (`horizon:ui_screen`'s Open
//! starts it empty, each Model patch replaces the top-level keys it names). `model.<key>...` binds
//! read it, and each `list` node is expanded into one copy of its template per entry before the
//! screen is laid out, so layout, drawing and the inspector see an ordinary tree.

use super::Bound;
use horizon_core::nbt::{Compound, JavaString, Tag};
use horizon_mod_package::content::{MAX_LIST_ENTRIES, Node, NodeKind, Screen, style::StyleValue};

/// Nodes an expanded screen holds at most; the entries that would pass it are left out.
pub const MAX_EXPANDED_NODES: usize = 4096;

/// A screen with its lists expanded against a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Expanded {
    pub screen: Screen,
    /// For each node of `screen` in preorder, the index of the list entry it repeats in.
    pub entries: Vec<Option<u32>>,
}

/// Replace top-level keys atomically. The retained model must fit in one Model message,
/// including the one-byte kind. Keep the old model available until editor binds validate.
pub fn patched(model: &Compound, patch: Compound) -> Option<Compound> {
    let mut next = model.clone();
    next.extend(patch);
    let tag = Tag::Compound(next);
    let bytes =
        horizon_core::nbt::write_network(&tag, horizon_core::nbt::Limits::network()).ok()?;
    match tag {
        Tag::Compound(next) if bytes.len() < horizon_protocol::ui_screen::MAX_MODEL_BYTES => {
            Some(next)
        }
        _ => None,
    }
}

/// Only editor text binds may join a list of UTF-8 chunks. Other binds stay scalar.
pub fn editor_text(model: &Compound, bind: &str) -> Option<String> {
    match lookup(model, bind) {
        Some(Tag::String(s)) => Some(s.to_string_lossy()),
        Some(Tag::List(parts)) => {
            let mut text = String::new();
            for part in parts {
                let Tag::String(s) = part else { return None };
                text.push_str(&s.to_string_lossy());
                if text.len() > horizon_protocol::ui_action::MAX_SAVE_BYTES {
                    return None;
                }
            }
            Some(text)
        }
        _ => Some(String::new()),
    }
}

/// The tag a `model.<key>...` bind names: each key a compound's key, or a list's index (digits,
/// from 0). `None` for any other bind or a path the model does not have.
pub fn lookup<'a>(model: &'a Compound, bind: &str) -> Option<&'a Tag> {
    let mut keys = bind.strip_prefix("model.")?.split('.');
    let mut tag = model.get(&JavaString::from(keys.next()?))?;
    for key in keys {
        tag = match tag {
            Tag::Compound(c) => c.get(&JavaString::from(key))?,
            Tag::List(list) => list.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(tag)
}

/// The value a `model.<key>...` bind reads: a number tag as its number (a boolean from Lua is a
/// byte, 1 or 0), a string as its text. A compound, a list or an array reads nothing.
pub fn value(model: &Compound, bind: &str) -> Option<Bound> {
    Some(match lookup(model, bind)? {
        Tag::Byte(n) => Bound::Number(f64::from(*n)),
        Tag::Short(n) => Bound::Number(f64::from(*n)),
        Tag::Int(n) => Bound::Number(f64::from(*n)),
        Tag::Long(n) => Bound::Number(*n as f64),
        Tag::Float(bits) => Bound::Number(f64::from(f32::from_bits(*bits))),
        Tag::Double(bits) => Bound::Number(f64::from_bits(*bits)),
        Tag::String(s) => Bound::Text(s.to_string_lossy()),
        _ => return None,
    })
}

/// `screen` with each list replaced by a row or a column (its `direction`) that holds one copy of
/// its template per entry of the list its bind names: at most [`MAX_LIST_ENTRIES`], and none past
/// [`MAX_EXPANDED_NODES`] nodes in all. In a copy, `item` binds read that entry
/// (`item.name` becomes `model.files.3.name`); a clickable list's copies are clickable with its id.
pub fn expand(screen: &Screen, model: &Compound) -> Expanded {
    let mut entries = Vec::new();
    let root = expand_node(&screen.root, model, None, &mut entries);
    Expanded {
        screen: Screen {
            root,
            ..screen.clone()
        },
        entries,
    }
}

fn visible(node: &Node, model: &Compound) -> bool {
    node.visible.as_deref().is_none_or(
        |bind| matches!(value(model, bind), Some(Bound::Number(n)) if n.is_finite() && n != 0.0),
    )
}

fn expand_node(
    node: &Node,
    model: &Compound,
    entry: Option<u32>,
    entries: &mut Vec<Option<u32>>,
) -> Node {
    entries.push(entry);
    if node.kind != NodeKind::List {
        let children = node
            .children
            .iter()
            // Inside a list entry `visible` is an item/model bind, resolved against the model
            // here; anywhere else it may be a `model.`, `@editor.` or attachment bind, which the
            // layout and drawing evaluate with the live values.
            .filter(|child| entry.is_none() || visible(child, model))
            .map(|child| expand_node(child, model, entry, entries))
            .collect();
        return Node {
            children,
            ..node.clone()
        };
    }
    let row = node.style.get("direction") == Some(&StyleValue::Keyword("row"));
    let mut out = Node {
        kind: if row { NodeKind::Row } else { NodeKind::Column },
        bind: None,
        clickable: false,
        children: Vec::new(),
        ..node.clone()
    };
    let (Some(bind), Some(template)) = (node.bind.as_deref(), node.children.first()) else {
        return out;
    };
    let count = match lookup(model, bind) {
        Some(Tag::List(list)) => list.len().min(MAX_LIST_ENTRIES),
        _ => 0,
    };
    let size = subtree_size(template);
    for i in 0..count {
        if entries.len() + size > MAX_EXPANDED_NODES {
            break;
        }
        let path = format!("{bind}.{i}");
        let mut copy = with_item(template, &path);
        if !visible(&copy, model) {
            continue;
        }
        if let Some(step) = copy.indent
            && let Some(Bound::Number(depth)) = value(model, &format!("{path}.depth"))
            && depth.is_finite()
            && depth > 0.0
        {
            let padding = copy
                .style
                .entry("padding".into())
                .or_insert(StyleValue::Edges([0; 4]));
            if let StyleValue::Edges(edges) = padding {
                edges[3] = edges[3]
                    .saturating_add(i32::from(step).saturating_mul(depth as i32))
                    .min(horizon_mod_package::content::style::MAX_LENGTH);
            }
        }
        if node.clickable {
            copy.id = node.id.clone();
            copy.clickable = true;
            copy.action = node.action.clone();
        }
        let index = u32::try_from(i).ok();
        out.children.push(expand_node(&copy, model, index, entries));
    }
    out
}

fn subtree_size(node: &Node) -> usize {
    1 + node.children.iter().map(subtree_size).sum::<usize>()
}

/// `node` and its subtree with every `item` bind (`bind`, `selected` and the args) read from
/// `entry`, a `model.` path.
fn with_item(node: &Node, entry: &str) -> Node {
    let swap = |bind: &String| match bind.strip_prefix("item") {
        Some(rest) if rest.is_empty() || rest.starts_with('.') => format!("{entry}{rest}"),
        _ => bind.clone(),
    };
    Node {
        bind: node.bind.as_ref().map(swap),
        selected: node.selected.as_ref().map(swap),
        visible: node.visible.as_ref().map(swap),
        args: node
            .args
            .iter()
            .map(|(arg, bind)| (arg.clone(), swap(bind)))
            .collect(),
        children: node
            .children
            .iter()
            .map(|child| with_item(child, entry))
            .collect(),
        ..node.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn node(kind: NodeKind, bind: Option<&str>, children: Vec<Node>) -> Node {
        Node {
            kind,
            id: None,
            text: None,
            bind: bind.map(str::to_owned),
            args: BTreeMap::new(),
            language: None,
            document: None,
            style: BTreeMap::new(),
            max_length: None,
            slot: None,
            clickable: false,
            selected: None,
            visible: None,
            indent: None,
            autofocus: false,
            action: None,
            children,
        }
    }

    fn model(rows: usize) -> Compound {
        let row = |i: usize| {
            Tag::Compound(
                [
                    (
                        "name".into(),
                        Tag::String(format!("f{i}.lua").as_str().into()),
                    ),
                    ("open".into(), Tag::Byte((i == 1) as i8)),
                    ("depth".into(), Tag::Int(i as i32)),
                ]
                .into(),
            )
        };
        [
            ("files".into(), Tag::List((0..rows).map(row).collect())),
            ("title".into(), Tag::String("circuit".into())),
        ]
        .into()
    }

    #[test]
    fn a_model_bind_reads_numbers_strings_and_list_entries() {
        let m = model(2);
        assert_eq!(
            value(&m, "model.title"),
            Some(Bound::Text("circuit".into()))
        );
        assert_eq!(value(&m, "model.files.1.depth"), Some(Bound::Number(1.0)));
        assert_eq!(
            value(&m, "model.files.1.name"),
            Some(Bound::Text("f1.lua".into()))
        );
        assert_eq!(value(&m, "model.files.2.name"), None, "past the list");
        assert_eq!(value(&m, "model.files"), None, "a list is not a value");
        assert_eq!(value(&m, "model.title.x"), None, "a string has no keys");
        assert_eq!(value(&m, "ruby:files.open"), None, "not a model bind");
    }

    #[test]
    fn retained_budget_counts_distinct_keys_but_replacements_release_space() {
        let large = || Tag::ByteArray(vec![0; 550_000]);
        let model = patched(&Compound::new(), [("a".into(), large())].into()).unwrap();
        let second = [("b".into(), large()), ("title".into(), Tag::Int(1))].into();
        assert!(patched(&model, second).is_none());
        assert_eq!(model, [("a".into(), large())].into());
        assert!(patched(&model, [("a".into(), large())].into()).is_some());
    }

    #[test]
    fn editor_reopens_a_save_at_the_byte_limit_without_changing_other_binds() {
        use horizon_protocol::{ui_action, ui_screen};
        let chunk = "abc\t界\n".repeat(4095);
        let mut chunks = vec![Tag::String(chunk.as_str().into()); 8];
        let tail = "x".repeat(ui_action::MAX_SAVE_BYTES - 8 * chunk.len());
        chunks.push(Tag::String(tail.as_str().into()));
        let expected = chunk.repeat(8) + &tail;
        let patch = [("text".into(), Tag::List(chunks.clone()))].into();
        let bytes = ui_screen::encode(&ui_screen::Message::Model { patch }).unwrap();
        let ui_screen::Message::Model { patch } = ui_screen::decode(&bytes).unwrap() else {
            panic!()
        };
        let model = patched(&Compound::new(), patch).unwrap();
        assert_eq!(value(&model, "model.text"), None);
        let text = editor_text(&model, "model.text").unwrap();
        let buffer = crate::code_editor::Buffer::new(&text, 4);
        assert_eq!(buffer.text(), expected);
        assert!(
            ui_action::save_parts("test:screen", "editor", 1, "notes.lua", &buffer.text()).is_ok()
        );
        chunks.push(Tag::String("!".into()));
        let oversized = [("text".into(), Tag::List(chunks))].into();
        assert!(editor_text(&oversized, "model.text").is_none());
    }

    #[test]
    fn a_patch_replaces_only_the_keys_it_names() {
        let m = model(2);
        let m = patched(&m, [("title".into(), Tag::String("new".into()))].into()).unwrap();
        assert_eq!(value(&m, "model.title"), Some(Bound::Text("new".into())));
        assert_eq!(value(&m, "model.files.1.depth"), Some(Bound::Number(1.0)));
    }

    #[test]
    fn a_list_repeats_its_template_per_entry_reading_its_entry() {
        let mut label = node(NodeKind::Label, Some("item.name"), Vec::new());
        label.args.insert("d".into(), "item.depth".into());
        label.selected = Some("item.selected".into());
        let template = node(NodeKind::Row, None, vec![label]);
        let mut list = node(NodeKind::List, Some("model.files"), vec![template]);
        list.id = Some("file".into());
        list.clickable = true;
        let screen = Screen {
            id: "ruby:t".into(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root: node(NodeKind::Column, None, vec![list]),
        };
        let out = expand(&screen, &model(3));
        let list = &out.screen.root.children[0];
        assert_eq!(
            list.kind,
            NodeKind::Column,
            "a list is laid out as a column"
        );
        assert_eq!(list.children.len(), 3);
        let second = &list.children[1];
        assert_eq!(second.id.as_deref(), Some("file"));
        assert!(second.clickable);
        let label = &second.children[0];
        assert_eq!(label.bind.as_deref(), Some("model.files.1.name"));
        assert_eq!(label.args["d"], "model.files.1.depth");
        assert_eq!(label.selected.as_deref(), Some("model.files.1.selected"));
        // Preorder: the root, the list, then each entry's row and label.
        assert_eq!(
            out.entries,
            vec![
                None,
                None,
                Some(0),
                Some(0),
                Some(1),
                Some(1),
                Some(2),
                Some(2)
            ]
        );
        // No such list in the model: no entries.
        let empty = expand(&screen, &Compound::new());
        assert!(empty.screen.root.children[0].children.is_empty());
        // Entries past the cap are not drawn.
        let many = expand(&screen, &model(MAX_LIST_ENTRIES + 10));
        assert_eq!(
            many.screen.root.children[0].children.len(),
            MAX_LIST_ENTRIES
        );
    }

    #[test]
    fn a_visible_bind_outside_a_list_is_left_for_layout_and_drawing() {
        let mut editor_marker = node(NodeKind::Label, None, vec![]);
        editor_marker.visible = Some("@editor.dirty".into());
        let mut model_marker = node(NodeKind::Label, None, vec![]);
        model_marker.visible = Some("model.flag".into());
        let screen = Screen {
            id: "ruby:t".into(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root: node(NodeKind::Column, None, vec![editor_marker, model_marker]),
        };
        let out = expand(&screen, &Compound::new());
        assert_eq!(
            out.screen.root.children.len(),
            2,
            "only a list's template is filtered against the model here"
        );
        assert_eq!(
            out.screen.root.children[0].visible.as_deref(),
            Some("@editor.dirty")
        );
    }

    #[test]
    fn tree_padding_and_visibility_preserve_entry_indices() {
        let mut icon = node(NodeKind::Image, None, vec![]);
        icon.visible = Some("item.open".into());
        let mut row = node(NodeKind::Row, None, vec![icon]);
        row.indent = Some(12);
        row.style
            .insert("padding".into(), StyleValue::Edges([1, 2, 3, 4]));
        let screen = Screen {
            id: "ruby:t".into(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root: node(NodeKind::List, Some("model.files"), vec![row]),
        };
        let out = expand(&screen, &model(3));
        let rows = &out.screen.root.children;
        assert!(rows[0].children.is_empty());
        assert_eq!(rows[1].children.len(), 1);
        assert_eq!(rows[0].style["padding"], StyleValue::Edges([1, 2, 3, 4]));
        assert_eq!(rows[1].style["padding"], StyleValue::Edges([1, 2, 3, 16]));
        assert_eq!(rows[2].style["padding"], StyleValue::Edges([1, 2, 3, 28]));
        assert_eq!(out.entries, [None, Some(0), Some(1), Some(1), Some(2)]);

        // Hide the middle entry via the template's own visible bind; the next row keeps
        // its model index (2), not a renumbered 1.
        let mut gated = node(NodeKind::Row, None, vec![]);
        gated.visible = Some("item.open".into());
        gated.indent = Some(12);
        gated
            .style
            .insert("padding".into(), StyleValue::Edges([0; 4]));
        let gated_screen = Screen {
            id: "ruby:t".into(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root: node(NodeKind::List, Some("model.files"), vec![gated]),
        };
        let gated_out = expand(&gated_screen, &model(3));
        assert_eq!(gated_out.screen.root.children.len(), 1);
        assert_eq!(gated_out.entries, [None, Some(1)]);

        // Missing key and a string value both hide the node (doc: missing, zero, nonnumeric).
        let mut flag = node(NodeKind::Row, None, vec![]);
        flag.visible = Some("item.flag".into());
        let flag_screen = Screen {
            id: "ruby:t".into(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root: node(NodeKind::List, Some("model.files"), vec![flag]),
        };
        let missing = expand(&flag_screen, &model(1));
        assert!(missing.screen.root.children.is_empty());
        let with_string: Compound = [(
            "files".into(),
            Tag::List(vec![Tag::Compound(
                [
                    ("name".into(), Tag::String("f0.lua".into())),
                    ("flag".into(), Tag::String("yes".into())),
                ]
                .into(),
            )]),
        )]
        .into();
        let stringy = expand(&flag_screen, &with_string);
        assert!(stringy.screen.root.children.is_empty());
    }
}
