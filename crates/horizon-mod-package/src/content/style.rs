//! Style properties: what a theme file sets for each kind of element and what a screen's node may override
//! (docs/event-horizon/design-ui-screens.md, "Looks"). One table says which properties an element has and of
//! what kind; JSON and XML both reduce a value to text and one parser checks it, so the formats cannot differ.

use std::collections::BTreeMap;

/// The largest integer a style may set (a size, a padding, a gap), in GUI pixels.
pub const MAX_STYLE_INT: i32 = 512;

/// One checked style value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleValue {
    /// `#RRGGBB` (opaque) or `#AARRGGBB`, as ARGB.
    Color(u32),
    /// 0 to [`MAX_STYLE_INT`].
    Int(i32),
    Bool(bool),
    /// `<namespace>:<path>`, a GUI sprite the resources hold (`gui/sprites/<path>`).
    Sprite(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Color,
    Int,
    Bool,
    Sprite,
}

/// The elements a style can name, and each one's properties.
pub const ELEMENTS: [&str; 8] = [
    "panel",
    "row",
    "column",
    "label",
    "button",
    "bar",
    "text_field",
    "item_slot",
];

fn kind_of(element: &str, prop: &str) -> Option<Kind> {
    use Kind::*;
    Some(match (element, prop) {
        ("panel", "fill" | "border") => Color,
        ("panel", "sprite") => Sprite,
        ("panel", "padding" | "gap") => Int,
        ("row" | "column", "gap") => Int,
        ("label", "color") => Color,
        ("label", "shadow") => Bool,
        ("button", "sprite" | "sprite_hover") => Sprite,
        ("button", "color" | "fill" | "fill_hover" | "border") => Color,
        ("button", "min_width" | "height") => Int,
        ("bar", "back" | "fill") => Color,
        ("bar", "width" | "height" | "max") => Int,
        ("text_field", "fill" | "border" | "color") => Color,
        ("text_field", "width" | "height") => Int,
        ("item_slot", "fill" | "border") => Color,
        ("item_slot", "sprite") => Sprite,
        ("item_slot", "width" | "height") => Int,
        _ => return None,
    })
}

/// Whether `element` has a property `prop`.
pub fn has_property(element: &str, prop: &str) -> bool {
    kind_of(element, prop).is_some()
}

/// Checks `raw` as the value of `element`'s `prop`. `name` leads the error (the file's name).
pub fn parse_value(name: &str, element: &str, prop: &str, raw: &str) -> Result<StyleValue, String> {
    let kind = kind_of(element, prop)
        .ok_or_else(|| format!("{name}: {element} has no style property {prop:?}"))?;
    let bad = |what: &str| format!("{name}: {element} {prop} {raw:?} is {what}");
    match kind {
        Kind::Color => {
            let hex = raw
                .strip_prefix('#')
                .ok_or_else(|| bad("#RRGGBB or #AARRGGBB"))?;
            if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad("#RRGGBB or #AARRGGBB"));
            }
            let value = u32::from_str_radix(hex, 16).map_err(|_| bad("#RRGGBB or #AARRGGBB"))?;
            Ok(StyleValue::Color(if hex.len() == 6 {
                0xFF00_0000 | value
            } else {
                value
            }))
        }
        Kind::Int => {
            let n: i32 = raw.parse().map_err(|_| bad("a whole number"))?;
            if !(0..=MAX_STYLE_INT).contains(&n) {
                return Err(bad(&format!("0 to {MAX_STYLE_INT}")));
            }
            Ok(StyleValue::Int(n))
        }
        Kind::Bool => match raw {
            "true" => Ok(StyleValue::Bool(true)),
            "false" => Ok(StyleValue::Bool(false)),
            _ => Err(bad("true or false")),
        },
        Kind::Sprite => {
            let ok = raw.split_once(':').is_some_and(|(namespace, path)| {
                only(namespace, b"_.-") && only(path, b"_./-") && !path.contains("..")
            });
            if ok && raw.len() <= 128 {
                Ok(StyleValue::Sprite(raw.to_owned()))
            } else {
                Err(bad("<namespace>:<path> of [a-z0-9_.-] and [a-z0-9_./-]"))
            }
        }
    }
}

/// A JSON value as the text [`parse_value`] checks: a string as it is, a number or a boolean as written.
pub fn json_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The properties of one element as a map from property name to checked value.
pub type Props = BTreeMap<String, StyleValue>;

fn only(s: &str, extra: &[u8]) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_colors_are_rgb_or_argb() {
        assert_eq!(
            parse_value("f", "label", "color", "#FF8800").unwrap(),
            StyleValue::Color(0xFFFF_8800)
        );
        assert_eq!(
            parse_value("f", "label", "color", "#80112233").unwrap(),
            StyleValue::Color(0x8011_2233)
        );
        for bad in ["FF8800", "#FF88", "#GG8800", "#FF88000", "red"] {
            assert!(parse_value("f", "label", "color", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn style_numbers_bools_and_sprites_are_checked() {
        assert_eq!(
            parse_value("f", "panel", "padding", "6").unwrap(),
            StyleValue::Int(6)
        );
        assert!(parse_value("f", "panel", "padding", "-1").is_err());
        assert!(parse_value("f", "panel", "padding", "513").is_err());
        assert!(parse_value("f", "panel", "padding", "six").is_err());
        assert_eq!(
            parse_value("f", "label", "shadow", "false").unwrap(),
            StyleValue::Bool(false)
        );
        assert!(parse_value("f", "label", "shadow", "yes").is_err());
        assert_eq!(
            parse_value("f", "panel", "sprite", "ruby:panel/flesh").unwrap(),
            StyleValue::Sprite("ruby:panel/flesh".into())
        );
        for bad in ["panel/flesh", "ruby:", ":x", "ruby:../x", "Ruby:x"] {
            assert!(parse_value("f", "panel", "sprite", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn style_properties_belong_to_their_elements() {
        assert!(has_property("button", "fill_hover"));
        assert!(has_property("bar", "max"));
        assert!(has_property("bar", "fill"));
        assert!(!has_property("label", "fill"));
        assert!(!has_property("row", "padding"));
        assert!(has_property("text_field", "fill"));
        assert!(!has_property("text_field", "padding"));
        assert!(
            parse_value("f", "label", "fill", "#FFFFFF")
                .unwrap_err()
                .contains("no style property")
        );
    }
}
