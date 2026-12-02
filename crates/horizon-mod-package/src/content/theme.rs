//! A theme: the looks of the six elements, as data in `data/<namespace>/horizon/theme/<name>.json`
//! or `<name>.xml` (docs/event-horizon/design-ui-screens.md, "Looks"). JSON and XML both parse into
//! one raw form, and one checker turns it into a [`ThemeDef`], so the two formats cannot disagree.

use super::screen::check_ref;
use super::style::{self, Props};
use quick_xml::{Reader, events::Event};
use serde_json::Value;
use std::collections::BTreeMap;

/// One theme: the properties it sets, and the theme it builds on.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeDef {
    /// `<namespace>:<path>`, from the file's name (the loader sets it).
    pub id: String,
    /// The theme this one builds on, `<namespace>:<path>`.
    pub parent: Option<String>,
    /// Keys are `element.prop`, e.g. `panel.fill`.
    pub props: Props,
}

/// A theme as the file wrote it, before the checks: its parent, and per element name the
/// properties as text. JSON and XML both fill this.
struct RawTheme {
    parent: Option<String>,
    elements: BTreeMap<String, BTreeMap<String, String>>,
}

/// Parses and checks one theme file. The returned theme's `id` is empty; the loader sets it.
pub(super) fn parse_theme(name: &str, bytes: &[u8]) -> Result<ThemeDef, String> {
    let raw = if name.ends_with(".xml") {
        parse_xml(name, bytes)?
    } else {
        parse_json(name, bytes)?
    };
    check(name, raw)
}

/// `{"parent": ..., "<element>": {"<prop>": value}}`: a top-level key is `parent` or an element name.
fn parse_json(name: &str, bytes: &[u8]) -> Result<RawTheme, String> {
    let map: serde_json::Map<String, Value> =
        serde_json::from_slice(bytes).map_err(|e| format!("{name}: {e}"))?;
    let mut raw = RawTheme {
        parent: None,
        elements: BTreeMap::new(),
    };
    for (key, value) in map {
        if key == "parent" {
            let Value::String(parent) = value else {
                return Err(format!("{name}: parent must be a string"));
            };
            raw.parent = Some(parent);
            continue;
        }
        let Value::Object(fields) = value else {
            return Err(format!(
                "{name}: {key:?} must be an object of style properties"
            ));
        };
        let mut props = BTreeMap::new();
        for (prop, value) in fields {
            let text = style::json_text(&value).ok_or_else(|| {
                format!("{name}: {key}.{prop} must be a string, number or boolean")
            })?;
            props.insert(prop, text);
        }
        raw.elements.insert(key, props);
    }
    Ok(raw)
}

/// `<theme parent="...">` holds at most one child per element name; each child's attributes are its
/// properties and the child has no children. No text, DOCTYPE, CDATA, entity references or processing
/// instructions; comments and the XML declaration are allowed. The element count is bounded by the
/// unique names: an unknown or repeated element is refused when it is read.
fn parse_xml(name: &str, bytes: &[u8]) -> Result<RawTheme, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))?;
    let mut reader = Reader::from_str(text);
    let mut raw: Option<RawTheme> = None;
    let mut depth = 0usize;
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
                match depth {
                    0 => {
                        if raw.is_some() {
                            return Err(format!("{name}: a theme file holds one <theme>"));
                        }
                        if kind != "theme" {
                            return Err(format!(
                                "{name}: the root element is <theme>, not <{kind}>"
                            ));
                        }
                        let mut parent = None;
                        for (key, value) in attrs {
                            if key != "parent" {
                                return Err(format!("{name}: <theme> has no attribute {key:?}"));
                            }
                            parent = Some(value);
                        }
                        raw = Some(RawTheme {
                            parent,
                            elements: BTreeMap::new(),
                        });
                    }
                    1 => {
                        let theme = raw
                            .as_mut()
                            .ok_or_else(|| format!("{name}: the root element is <theme>"))?;
                        if theme.elements.contains_key(&kind) {
                            return Err(format!("{name}: <{kind}> is set twice"));
                        }
                        let mut props = BTreeMap::new();
                        for (key, value) in attrs {
                            if props.insert(key.clone(), value).is_some() {
                                return Err(format!("{name}: <{kind} {key}> is set twice"));
                            }
                        }
                        theme.elements.insert(kind, props);
                    }
                    _ => return Err(format!("{name}: a theme element has no children")),
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => depth = depth.saturating_sub(1),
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
    if depth != 0 {
        return Err(format!("{name}: <theme> is not closed"));
    }
    raw.ok_or_else(|| format!("{name}: the root element is <theme>"))
}

/// The one checker: raw form to [`ThemeDef`]. Every element must be one of `style::ELEMENTS`, every
/// property one that element has, every value one `style::parse_value` accepts.
fn check(name: &str, raw: RawTheme) -> Result<ThemeDef, String> {
    if let Some(parent) = &raw.parent {
        check_ref(name, "parent", parent)?;
    }
    let mut props = Props::new();
    for (element, fields) in &raw.elements {
        if !style::ELEMENTS.contains(&element.as_str()) {
            return Err(format!(
                "{name}: unknown element {element:?} (panel, row, column, label, button, bar, text_field or item_slot)"
            ));
        }
        for (prop, text) in fields {
            let value = style::parse_value(name, element, prop, text)?;
            props.insert(format!("{element}.{prop}"), value);
        }
    }
    Ok(ThemeDef {
        id: String::new(),
        parent: raw.parent,
        props,
    })
}
