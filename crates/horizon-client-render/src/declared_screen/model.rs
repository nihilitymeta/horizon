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

/// Replaces the keys of `model` that `patch` names with its values.
pub fn patch(model: &mut Compound, patch: Compound) {
    model.extend(patch);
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
            .filter(|child| visible(child, model))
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
    fn a_patch_replaces_only_the_keys_it_names() {
        let mut m = model(2);
        patch(&mut m, [("title".into(), Tag::String("new".into()))].into());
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
