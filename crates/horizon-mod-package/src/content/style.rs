//! Style properties: what a theme file sets for each kind of element and what a screen's node may override
//! (docs/event-horizon/design-ui-screens.md, "Looks"). One table says which properties an element has and of
//! what kind; JSON and XML both reduce a value to text and one parser checks it, so the formats cannot differ.

use std::collections::BTreeMap;

/// The largest integer a style may set (a size, a padding, a gap), in GUI pixels.
pub const MAX_STYLE_INT: i32 = 512;
/// The largest length a node's layout may set (`width`, `padding`...), in the screen's units: a
/// screen laid out in dp (an 880 by 466 design) needs more than [`MAX_STYLE_INT`].
pub const MAX_LENGTH: i32 = 4096;
/// The largest `grow` or `shrink` factor.
pub const MAX_FLEX_FACTOR: i32 = 100;
/// The largest text `size` a label may set, in the screen's units.
pub const MAX_TEXT_SIZE: i32 = 256;

/// A node's size along one axis: whole units of the screen, or a percentage of its container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// 0 to [`MAX_LENGTH`].
    Units(i32),
    /// 0 to 100.
    Percent(i32),
}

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
    /// A layout size: `120` or `50%`.
    Length(Length),
    /// Four sides, top, right, bottom and left, each 0 to [`MAX_LENGTH`]: CSS's `padding`,
    /// written as one value for all four or as four values.
    Edges([i32; 4]),
    /// One word of a fixed set (`justify`, `align`, `direction`).
    Keyword(&'static str),
    /// `<namespace>:<path>` of a TrueType font a mod ships (`assets/<namespace>/font/<path>.ttf`).
    Font(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Color,
    Int,
    Bool,
    Sprite,
    Length,
    Edges,
    Factor,
    /// A text size in the screen's units, 1 to [`MAX_TEXT_SIZE`].
    TextSize,
    Font,
    Keyword(&'static [&'static str]),
}

/// `justify`: where a container puts its children along its direction (CSS `justify-content`).
pub const JUSTIFY: &[&str] = &[
    "start",
    "center",
    "end",
    "space_between",
    "space_around",
    "space_evenly",
];
/// `align`: where a container puts its children across its direction (CSS `align-items`).
pub const ALIGN: &[&str] = &["start", "center", "end", "stretch"];
/// `direction`: which way a panel or a list lays its children out (a row is always across, a column
/// down; a list goes down unless it says `row`).
pub const DIRECTION: &[&str] = &["column", "row"];
/// `caret_style`: a code_editor's caret, a thin bar or a block over the next character.
pub const CARET_STYLES: &[&str] = &["bar", "block"];

/// The properties any node of a screen may set in its own style, not a theme's: the layout (a
/// theme gives looks, a screen file gives the layout) and the looks the Script terminal needs
/// (corner radius, border widths, a container's fill, a label's font and size, an image's sprite).
/// A property its element also has keeps the element's meaning (`height` of a button is the
/// theme's whole number, `fill` of a panel is the theme's colour).
fn layout_kind(element: &str, prop: &str) -> Option<Kind> {
    use Kind::*;
    let container = matches!(element, "panel" | "row" | "column" | "list");
    let boxed = container || element == "button";
    Some(match prop {
        "width" | "height" | "min_width" | "min_height" | "max_width" | "max_height" => Length,
        "grow" | "shrink" => Factor,
        "clip" => Bool,
        // A code_editor's padding insets its text from its box (the gutter stays at its left edge).
        "padding" if container || element == "code_editor" => Edges,
        "gap" if container => Int,
        "justify" if container => Keyword(JUSTIFY),
        "align" if container => Keyword(ALIGN),
        "direction" if matches!(element, "panel" | "list") => Keyword(DIRECTION),
        "fill" | "fill_hover" | "border" if container => Color,
        // The looks of a node whose `selected` bind is true (screen.rs).
        "fill_selected" | "border_selected" if container => Color,
        "color_selected" if element == "label" => Color,
        // Corners: top left, top right, bottom right, bottom left, as CSS's `border-radius`.
        "radius" if boxed => Edges,
        "border_width" if boxed => Edges,
        "font" if matches!(element, "label" | "code_editor") => Font,
        "size" if matches!(element, "label" | "code_editor") => TextSize,
        // A code_editor's line pitch, in the screen's units.
        "line_height" if element == "code_editor" => TextSize,
        "sprite" if element == "image" => Sprite,
        "color" if element == "image" => Color,
        _ => return None,
    })
}

/// The elements a style can name, and each one's properties.
pub const ELEMENTS: [&str; 9] = [
    "panel",
    "row",
    "column",
    "label",
    "button",
    "bar",
    "text_field",
    "item_slot",
    "code_editor",
];

/// A code_editor's colours, as a theme or a node's style names them: its background and text, the
/// gutter (its background, its line numbers and the caret line's number), the caret line's fill,
/// the selection, the caret, and one colour per kind of token.
pub const CODE_EDITOR_COLORS: &[&str] = &[
    "fill",
    "color",
    "gutter",
    "line_number",
    "line_number_current",
    "current_line",
    "selection",
    "caret",
    "keyword",
    "builtin",
    "function",
    "string",
    "number",
    "comment",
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
        ("code_editor", prop) if CODE_EDITOR_COLORS.contains(&prop) => Color,
        // Spaces a Tab inserts and a tab stop is wide.
        ("code_editor", "tab_size") => Int,
        // The caret, a thin bar or a block over the next character.
        ("code_editor", "caret_style") => Keyword(CARET_STYLES),
        _ => return None,
    })
}

/// Whether `element` has a property `prop`.
pub fn has_property(element: &str, prop: &str) -> bool {
    kind_of(element, prop).is_some()
}

/// Checks `raw` as the value of `element`'s `prop`, as a theme sets it. `name` leads the error
/// (the file's name).
pub fn parse_value(name: &str, element: &str, prop: &str, raw: &str) -> Result<StyleValue, String> {
    let kind = kind_of(element, prop)
        .ok_or_else(|| format!("{name}: {element} has no style property {prop:?}"))?;
    parse_kind(name, element, prop, raw, kind)
}

/// Checks `raw` as the value of `prop` in the style of one of a screen's nodes of `element`: a
/// property of the element, or one of the layout properties every node has.
pub fn parse_node_value(
    name: &str,
    element: &str,
    prop: &str,
    raw: &str,
) -> Result<StyleValue, String> {
    // A node's `padding` is the layout's four sides; a theme's panel padding is one number.
    let own = || {
        if prop == "padding" {
            None
        } else {
            kind_of(element, prop)
        }
    };
    let kind = own()
        .or_else(|| layout_kind(element, prop))
        .ok_or_else(|| format!("{name}: {element} has no style property {prop:?}"))?;
    parse_kind(name, element, prop, raw, kind)
}

fn parse_kind(
    name: &str,
    element: &str,
    prop: &str,
    raw: &str,
    kind: Kind,
) -> Result<StyleValue, String> {
    let bad = |what: &str| format!("{name}: {element} {prop} {raw:?} is {what}");
    let whole = |text: &str, max: i32| -> Result<i32, String> {
        let n: i32 = text
            .parse()
            .ok()
            .filter(|_| text.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| bad("a whole number"))?;
        if (0..=max).contains(&n) {
            Ok(n)
        } else {
            Err(bad(&format!("0 to {max}")))
        }
    };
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
        Kind::Length => Ok(StyleValue::Length(match raw.strip_suffix('%') {
            Some(percent) => Length::Percent(whole(percent, 100)?),
            None => Length::Units(whole(raw, MAX_LENGTH)?),
        })),
        Kind::Edges => {
            let sides = raw
                .split_ascii_whitespace()
                .map(|side| whole(side, MAX_LENGTH))
                .collect::<Result<Vec<_>, _>>()?;
            match sides[..] {
                [all] => Ok(StyleValue::Edges([all; 4])),
                [top, right, bottom, left] => Ok(StyleValue::Edges([top, right, bottom, left])),
                _ => Err(bad("one value or four (top right bottom left)")),
            }
        }
        Kind::Factor => Ok(StyleValue::Int(whole(raw, MAX_FLEX_FACTOR)?)),
        Kind::TextSize => match whole(raw, MAX_TEXT_SIZE)? {
            0 => Err(bad(&format!("1 to {MAX_TEXT_SIZE}"))),
            n => Ok(StyleValue::Int(n)),
        },
        Kind::Keyword(words) => words
            .iter()
            .find(|w| **w == raw)
            .map(|w| StyleValue::Keyword(w))
            .ok_or_else(|| bad(&words.join(", "))),
        Kind::Bool => match raw {
            "true" => Ok(StyleValue::Bool(true)),
            "false" => Ok(StyleValue::Bool(false)),
            _ => Err(bad("true or false")),
        },
        Kind::Sprite | Kind::Font => {
            let ok = raw.split_once(':').is_some_and(|(namespace, path)| {
                only(namespace, b"_.-") && only(path, b"_./-") && !path.contains("..")
            });
            if !ok || raw.len() > 128 {
                Err(bad("<namespace>:<path> of [a-z0-9_.-] and [a-z0-9_./-]"))
            } else if kind == Kind::Font {
                Ok(StyleValue::Font(raw.to_owned()))
            } else {
                Ok(StyleValue::Sprite(raw.to_owned()))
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
    fn layout_properties_are_a_nodes_own_not_a_themes() {
        let node = |element, prop, raw| parse_node_value("f", element, prop, raw);
        assert_eq!(
            node("label", "width", "880"),
            Ok(StyleValue::Length(Length::Units(880)))
        );
        assert_eq!(
            node("panel", "height", "50%"),
            Ok(StyleValue::Length(Length::Percent(50)))
        );
        assert!(node("panel", "width", "4097").is_err());
        assert!(node("panel", "width", "101%").is_err());
        assert!(node("panel", "width", "-1").is_err());
        assert_eq!(
            node("row", "padding", "0 16 0 16"),
            Ok(StyleValue::Edges([0, 16, 0, 16]))
        );
        assert_eq!(node("panel", "padding", "6"), Ok(StyleValue::Edges([6; 4])));
        assert!(node("panel", "padding", "1 2").is_err());
        assert_eq!(
            node("column", "justify", "space_between"),
            Ok(StyleValue::Keyword("space_between"))
        );
        assert!(node("column", "justify", "left").is_err());
        assert_eq!(
            node("panel", "direction", "row"),
            Ok(StyleValue::Keyword("row"))
        );
        assert!(node("row", "direction", "row").is_err());
        assert!(node("label", "padding", "4").is_err());
        assert_eq!(node("button", "grow", "1"), Ok(StyleValue::Int(1)));
        // A button's height stays the theme's number; a theme sets no layout.
        assert_eq!(node("button", "height", "20"), Ok(StyleValue::Int(20)));
        assert!(parse_value("f", "label", "width", "10").is_err());
        assert_eq!(
            parse_value("f", "panel", "padding", "6"),
            Ok(StyleValue::Int(6))
        );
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
