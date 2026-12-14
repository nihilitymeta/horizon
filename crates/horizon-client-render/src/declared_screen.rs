//! A mod-declared UI screen ([`horizon_mod_package::content::Screen`]) turned into data: [`layout`]
//! places every node, [`draw`] gives the GUI calls that paint it and [`click`] finds the button
//! under the mouse. Nothing here reaches the game or the renderer. Rects are in the screen's own
//! pixels, and the root is centred in the area it is laid out in. Every colour, spacing and
//! control size comes from [`Theme`], with a node's own `style` laid over it; only the text
//! metrics are fixed here.

pub mod model;

use crate::{
    screen_draw::{self as d, Draw, Measure},
    screen_fonts::{self, Look},
    text::Text,
};
use horizon_mod_package::content::{
    Node, NodeKind, Screen, ThemeDef, Units,
    style::{Length, StyleValue},
};

/// The height of a line of text, as the font draws it.
const LINE_H: i32 = 9;
const BUTTON_TEXT_PAD: i32 = 16;
/// A label that shows a bound value has this width, whatever the value is.
const BOUND_LABEL_W: i32 = 40;
/// An image without a `width` or `height`: a GUI icon's size.
const IMAGE_SIZE: (i32, i32) = (16, 16);
/// A label's text size, in the screen's units, when it names a font without a `size`.
const DEFAULT_TEXT_SIZE: f32 = 8.0;
/// The least size of a code editor whose style gives none.
const EDITOR_SIZE: (i32, i32) = (160, 90);
/// How many themes a theme may build on, counting itself.
const MAX_THEME_DEPTH: usize = 8;
const BUILTIN_VANILLA: &str = "minecraft:vanilla";
const BUILTIN_HORIZON: &str = "horizon:default";
const WHITE: i32 = 0xFFFF_FFFFu32 as i32;
/// The pitch of a slot frame in a player inventory: 18 px, the frame plus the gap.
const SLOT_PITCH: i32 = 18;
/// A player inventory is vanilla's block: 9 columns of 3 rows, then the hotbar row 4 px below.
const INVENTORY_COLS: i32 = 9;
const INVENTORY_ROWS: i32 = 3;
const HOTBAR_OFFSET: i32 = INVENTORY_ROWS * SLOT_PITCH + 4;
const PLAYER_INVENTORY_SIZE: (i32, i32) = (INVENTORY_COLS * SLOT_PITCH, HOTBAR_OFFSET + SLOT_PITCH);
/// Vanilla's player inventory: its first row's position on a container screen.
const VANILLA_INVENTORY_X: f32 = 8.0;
const VANILLA_INVENTORY_Y: f32 = 84.0;

/// The look of a panel.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelStyle {
    pub fill: i32,
    pub border: i32,
    pub sprite: Option<String>,
    pub padding: i32,
    pub gap: i32,
}

/// The look of a label.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelStyle {
    pub color: i32,
    pub shadow: bool,
}

/// The look of a button. Without a `sprite` or a `fill` it is drawn as vanilla's button.
#[derive(Clone, Debug, PartialEq)]
pub struct ButtonStyle {
    pub sprite: Option<String>,
    pub sprite_hover: Option<String>,
    pub fill: Option<i32>,
    pub fill_hover: Option<i32>,
    pub border: Option<i32>,
    pub color: Option<i32>,
    pub min_width: i32,
    pub height: i32,
}

/// The look of a bar.
#[derive(Clone, Debug, PartialEq)]
pub struct BarStyle {
    pub back: i32,
    pub fill: i32,
    pub width: i32,
    pub height: i32,
    /// The bound value that fills the bar: a value from 0 to `max` fills it from empty to full. At least 1.
    pub max: i32,
}

/// The look of a text field's box. The game draws the text and the caret over it.
#[derive(Clone, Debug, PartialEq)]
pub struct TextFieldStyle {
    pub fill: i32,
    pub border: i32,
    pub border_focused: i32,
    pub color: i32,
    pub width: i32,
    pub height: i32,
}

/// The look of an item slot's frame. The game draws the item over it.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotStyle {
    pub fill: i32,
    pub border: i32,
    pub sprite: Option<String>,
    pub width: i32,
    pub height: i32,
}

/// The look of a code editor: its background and text, its gutter, the caret line, the selection,
/// the caret, one colour per kind of token, how many spaces Tab inserts, and whether the caret is a
/// bar or a block.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeEditorStyle {
    pub fill: i32,
    pub color: i32,
    pub gutter: i32,
    pub line_number: i32,
    pub line_number_current: i32,
    pub current_line: i32,
    pub selection: i32,
    pub caret: i32,
    pub keyword: i32,
    pub builtin: i32,
    pub function: i32,
    pub string: i32,
    pub number: i32,
    pub comment: i32,
    pub tab_size: i32,
    /// `bar` (the default) or `block`.
    pub caret_style: &'static str,
}

impl CodeEditorStyle {
    /// A dark terminal: green keywords and caret, grey comments and numbers in the gutter.
    pub fn terminal() -> Self {
        let c = |argb: u32| argb as i32;
        Self {
            fill: c(0xFF00_0000),
            color: c(0xFFE6_E6E6),
            gutter: 0,
            line_number: c(0xFF90_9090),
            line_number_current: c(0xFF64_F58F),
            current_line: c(0xFF14_1414),
            selection: c(0xFF1F_4A2C),
            caret: c(0xFF64_F58F),
            keyword: c(0xFF64_F58F),
            builtin: c(0xFF8F_D6E8),
            function: c(0xFFA5_D9B4),
            string: c(0xFFC9_EDB8),
            number: c(0xFFE8_C88F),
            comment: c(0xFF90_9090),
            tab_size: 2,
            caret_style: "bar",
        }
    }
}

/// The look of a screen: each element's style, and the gap between the children of a row and of
/// a column (a panel's gap is in its panel style).
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub panel: PanelStyle,
    pub row_gap: i32,
    pub column_gap: i32,
    pub label: LabelStyle,
    pub button: ButtonStyle,
    pub bar: BarStyle,
    pub text_field: TextFieldStyle,
    pub item_slot: SlotStyle,
    pub code_editor: CodeEditorStyle,
}

impl Theme {
    /// The vanilla look: a dark translucent panel, white shadowed text and green bars.
    pub fn vanilla() -> Self {
        Self {
            panel: PanelStyle {
                fill: 0xC010_1010u32 as i32,
                border: 0xFF00_0000u32 as i32,
                sprite: None,
                padding: 6,
                gap: 4,
            },
            row_gap: 4,
            column_gap: 4,
            label: LabelStyle {
                color: WHITE,
                shadow: true,
            },
            button: ButtonStyle {
                sprite: None,
                sprite_hover: None,
                fill: None,
                fill_hover: None,
                border: None,
                color: None,
                min_width: 60,
                height: 20,
            },
            bar: BarStyle {
                back: 0xFF40_4040u32 as i32,
                fill: 0xFF55_FF55u32 as i32,
                width: 100,
                height: 8,
                max: 1,
            },
            text_field: TextFieldStyle {
                fill: 0xFF00_0000u32 as i32,
                border: 0xFFA0_A0A0u32 as i32,
                border_focused: WHITE,
                color: 0xFFE0_E0E0u32 as i32,
                width: 120,
                height: 20,
            },
            item_slot: SlotStyle {
                fill: 0xFF8B_8B8Bu32 as i32,
                border: 0xFF37_3737u32 as i32,
                sprite: None,
                width: 18,
                height: 18,
            },
            code_editor: CodeEditorStyle::terminal(),
        }
    }

    /// Horizon's design system, the light look: lavender panels, violet buttons.
    pub fn horizon() -> Self {
        Self {
            panel: PanelStyle {
                fill: 0xFFF8_F6FDu32 as i32,
                border: 0xFF2B_2244u32 as i32,
                sprite: None,
                padding: 8,
                gap: 6,
            },
            row_gap: 6,
            column_gap: 6,
            label: LabelStyle {
                color: 0xFF1B_1530u32 as i32,
                shadow: false,
            },
            button: ButtonStyle {
                sprite: None,
                sprite_hover: None,
                fill: Some(0xFF5B_3FD6u32 as i32),
                fill_hover: Some(0xFF80_69EFu32 as i32),
                border: Some(0xFF3A_2694u32 as i32),
                color: Some(WHITE),
                min_width: 60,
                height: 20,
            },
            bar: BarStyle {
                back: 0xFFE4_DDF4u32 as i32,
                fill: 0xFF53_33C9u32 as i32,
                width: 100,
                height: 8,
                max: 1,
            },
            text_field: TextFieldStyle {
                fill: WHITE,
                border: 0xFF2B_2244u32 as i32,
                border_focused: 0xFF5B_3FD6u32 as i32,
                color: 0xFF1B_1530u32 as i32,
                width: 140,
                height: 20,
            },
            item_slot: SlotStyle {
                fill: 0xFFE4_DDF4u32 as i32,
                border: 0xFF2B_2244u32 as i32,
                sprite: None,
                width: 18,
                height: 18,
            },
            code_editor: CodeEditorStyle {
                fill: WHITE,
                color: 0xFF1B_1530u32 as i32,
                gutter: 0xFFF8_F6FDu32 as i32,
                line_number: 0xFF8A_83A3u32 as i32,
                line_number_current: 0xFF5B_3FD6u32 as i32,
                current_line: 0xFFF1_EDFCu32 as i32,
                selection: 0xFFD9_D0FAu32 as i32,
                caret: 0xFF5B_3FD6u32 as i32,
                keyword: 0xFF5B_3FD6u32 as i32,
                builtin: 0xFF1F_6FB2u32 as i32,
                function: 0xFF8A_3FB0u32 as i32,
                string: 0xFF2E_7D4Fu32 as i32,
                number: 0xFFB0_5A1Fu32 as i32,
                comment: 0xFF8A_83A3u32 as i32,
                tab_size: 2,
                caret_style: "bar",
            },
        }
    }

    /// Sets one property, `element` and `prop` as the style file names them. A value of the wrong
    /// type, or an unknown property, is ignored.
    pub fn apply(&mut self, element: &str, prop: &str, value: &StyleValue) {
        match (element, prop, value) {
            ("panel", "fill", StyleValue::Color(c)) => self.panel.fill = *c as i32,
            ("panel", "border", StyleValue::Color(c)) => self.panel.border = *c as i32,
            ("panel", "sprite", StyleValue::Sprite(s)) => self.panel.sprite = Some(s.clone()),
            ("panel", "padding", StyleValue::Int(v)) => self.panel.padding = *v,
            ("panel", "gap", StyleValue::Int(v)) => self.panel.gap = *v,
            ("row", "gap", StyleValue::Int(v)) => self.row_gap = *v,
            ("column", "gap", StyleValue::Int(v)) => self.column_gap = *v,
            ("label", "color", StyleValue::Color(c)) => self.label.color = *c as i32,
            ("label", "shadow", StyleValue::Bool(b)) => self.label.shadow = *b,
            ("button", "sprite", StyleValue::Sprite(s)) => self.button.sprite = Some(s.clone()),
            ("button", "sprite_hover", StyleValue::Sprite(s)) => {
                self.button.sprite_hover = Some(s.clone());
            }
            ("button", "fill", StyleValue::Color(c)) => self.button.fill = Some(*c as i32),
            ("button", "fill_hover", StyleValue::Color(c)) => {
                self.button.fill_hover = Some(*c as i32);
            }
            ("button", "border", StyleValue::Color(c)) => self.button.border = Some(*c as i32),
            ("button", "color", StyleValue::Color(c)) => self.button.color = Some(*c as i32),
            ("button", "min_width", StyleValue::Int(v)) => self.button.min_width = *v,
            ("button", "height", StyleValue::Int(v)) => self.button.height = *v,
            ("bar", "back", StyleValue::Color(c)) => self.bar.back = *c as i32,
            ("bar", "fill", StyleValue::Color(c)) => self.bar.fill = *c as i32,
            ("bar", "width", StyleValue::Int(v)) => self.bar.width = *v,
            ("bar", "height", StyleValue::Int(v)) => self.bar.height = *v,
            ("bar", "max", StyleValue::Int(v)) => self.bar.max = *v,
            ("text_field", "fill", StyleValue::Color(c)) => self.text_field.fill = *c as i32,
            ("text_field", "border", StyleValue::Color(c)) => self.text_field.border = *c as i32,
            ("text_field", "color", StyleValue::Color(c)) => self.text_field.color = *c as i32,
            ("text_field", "width", StyleValue::Int(v)) => self.text_field.width = *v,
            ("text_field", "height", StyleValue::Int(v)) => self.text_field.height = *v,
            ("item_slot", "fill", StyleValue::Color(c)) => self.item_slot.fill = *c as i32,
            ("item_slot", "border", StyleValue::Color(c)) => self.item_slot.border = *c as i32,
            ("item_slot", "sprite", StyleValue::Sprite(s)) => {
                self.item_slot.sprite = Some(s.clone());
            }
            ("item_slot", "width", StyleValue::Int(v)) => self.item_slot.width = *v,
            ("item_slot", "height", StyleValue::Int(v)) => self.item_slot.height = *v,
            ("code_editor", "tab_size", StyleValue::Int(v)) => self.code_editor.tab_size = *v,
            ("code_editor", "caret_style", StyleValue::Keyword(v)) => {
                self.code_editor.caret_style = *v;
            }
            ("code_editor", prop, StyleValue::Color(c)) => {
                let e = &mut self.code_editor;
                let slot = match prop {
                    "fill" => &mut e.fill,
                    "color" => &mut e.color,
                    "gutter" => &mut e.gutter,
                    "line_number" => &mut e.line_number,
                    "line_number_current" => &mut e.line_number_current,
                    "current_line" => &mut e.current_line,
                    "selection" => &mut e.selection,
                    "caret" => &mut e.caret,
                    "keyword" => &mut e.keyword,
                    "builtin" => &mut e.builtin,
                    "function" => &mut e.function,
                    "string" => &mut e.string,
                    "number" => &mut e.number,
                    "comment" => &mut e.comment,
                    _ => return,
                };
                *slot = *c as i32;
            }
            _ => {}
        }
    }
}

/// The theme `node` is drawn and laid out with: the screen's theme with the node's own style on top.
fn styled(theme: &Theme, node: &Node) -> Theme {
    let mut t = theme.clone();
    for (key, value) in &node.style {
        t.apply(node.kind.name(), key, value);
    }
    t
}

/// A rectangle in the screen's pixels: its top left corner and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Where each node of a screen is: one rect per node in preorder, the root first.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    rects: Vec<Rect>,
    /// The same rects in GUI pixels before rounding, `[x, y, w, h]`: a dp screen's looks are
    /// painted at the window's own pixels, finer than GUI pixels.
    exact: Vec<[f32; 4]>,
    /// GUI pixels per unit of the screen (1, or the dp's size for a dp screen).
    unit: f32,
}

impl Laid {
    /// The rects in preorder, the root first.
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }
}

/// Lays out `screen` in `area` (width, height) with flexbox ([Taffy](taffy)), as Figma's auto
/// layout does, rounded to whole units of the screen: GUI pixels, or dp for a screen that says
/// `"units": "dp"` (then `area` is in dp too). The root is centred in the area.
///
/// A node is sized by its content unless its style gives `width` or `height` (whole units or a
/// percentage of its container), bounded by `min_*` and `max_*`. A label with a key is as wide as
/// its translation, a label with only a bound value is 40 wide, a button is as wide as its label
/// plus room around it, and bars, text fields and slots take their theme's size. Columns and
/// panels lay their children out top to bottom (a panel with `direction: row` across), rows left
/// to right, `gap` apart inside `padding`. `justify` places the children along that direction
/// (`start` by default) and `align` across it (`center` by default, as before flexbox:
/// `stretch` fills it). A child grows into room left over by its `grow` and gives room back by
/// its `shrink` (both 0 by default). A leaf's children sit at its top left.
pub fn layout(
    screen: &Screen,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    theme: &Theme,
    area: (i32, i32),
) -> Laid {
    layout_with(screen, m, translate, &|_| None, theme, area)
}

/// [`layout`] with the values binds read: a label with `args` is as wide as the text it shows
/// with them filled in (`?` for a value not known), as [`draw`] fills them.
pub fn layout_with(
    screen: &Screen,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<Bound>,
    theme: &Theme,
    area: (i32, i32),
) -> Laid {
    use taffy::prelude::*;
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let root = build(&mut tree, &screen.root, m, translate, values, theme, false);
    let (w, h) = (area.0.max(0) as f32, area.1.max(0) as f32);
    let frame = tree.new_with_children(
        Style {
            display: Display::Flex,
            size: Size {
                width: Dimension::length(w),
                height: Dimension::length(h),
            },
            justify_content: JustifyContent::CENTER,
            align_items: AlignItems::CENTER,
            ..Style::default()
        },
        &[root],
    );
    let mut rects = Vec::new();
    if let Ok(frame) = frame {
        let available = Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        };
        if tree.compute_layout(frame, available).is_ok() {
            collect(&tree, root, (0.0, 0.0), &mut rects);
        }
    }
    let exact = rects
        .iter()
        .map(|r| [r.x as f32, r.y as f32, r.w as f32, r.h as f32])
        .collect();
    Laid {
        rects,
        exact,
        unit: 1.0,
    }
}

/// [`layout`] in GUI pixels whatever the screen's units. `area` is in GUI pixels and
/// `gui_per_dp` is how many of them a dp covers (the window's scale factor over the GUI scale).
/// A `"units": "dp"` screen is laid out in the area's size in dp, then each rect's edges are
/// scaled back to GUI pixels and rounded, so neighbours stay flush.
pub fn layout_gui(
    screen: &Screen,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    theme: &Theme,
    area: (i32, i32),
    gui_per_dp: f32,
) -> Laid {
    layout_gui_with(screen, m, translate, &|_| None, theme, area, gui_per_dp)
}

/// [`layout_gui`] with the values binds read, as [`layout_with`].
pub fn layout_gui_with(
    screen: &Screen,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<Bound>,
    theme: &Theme,
    area: (i32, i32),
    gui_per_dp: f32,
) -> Laid {
    if screen.units != Units::Dp || !(gui_per_dp.is_finite() && gui_per_dp > 0.0) {
        return layout_with(screen, m, translate, values, theme, area);
    }
    let dp = |gui: i32| (gui as f32 / gui_per_dp).round() as i32;
    let laid = layout_with(
        screen,
        m,
        translate,
        values,
        theme,
        (dp(area.0), dp(area.1)),
    );
    let gui = |v: i32| (v as f32 * gui_per_dp).round() as i32;
    let rects = laid
        .rects
        .iter()
        .map(|r| {
            let (x, y) = (gui(r.x), gui(r.y));
            Rect {
                x,
                y,
                w: gui(r.x.saturating_add(r.w)) - x,
                h: gui(r.y.saturating_add(r.h)) - y,
            }
        })
        .collect();
    let exact = laid
        .rects
        .iter()
        .map(|r| [r.x, r.y, r.w, r.h].map(|v| v as f32 * gui_per_dp))
        .collect();
    Laid {
        rects,
        exact,
        unit: gui_per_dp,
    }
}

/// The Taffy node of `node` and its subtree. `absolute`: the node is a leaf's child, placed at
/// its parent's top left out of the flow.
fn build(
    tree: &mut taffy::TaffyTree<()>,
    node: &Node,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<Bound>,
    theme: &Theme,
    absolute: bool,
) -> taffy::NodeId {
    use taffy::prelude::*;
    let t = styled(theme, node);
    let leaf = !matches!(
        node.kind,
        NodeKind::Panel | NodeKind::Row | NodeKind::Column | NodeKind::List
    );
    let children: Vec<NodeId> = node
        .children
        .iter()
        .map(|c| build(tree, c, m, translate, values, theme, leaf))
        .collect();
    let mut style = Style {
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::CENTER,
        flex_grow: 0.0,
        flex_shrink: 0.0,
        ..Style::default()
    };
    let intrinsic = match node.kind {
        NodeKind::Panel => {
            style.padding = edges([t.panel.padding; 4]);
            if node.style.get("direction") == Some(&StyleValue::Keyword("row")) {
                style.flex_direction = FlexDirection::Row;
            }
            style.gap = gap(t.panel.gap);
            None
        }
        NodeKind::Column => {
            style.gap = gap(t.column_gap);
            None
        }
        NodeKind::Row => {
            style.flex_direction = FlexDirection::Row;
            style.gap = gap(t.row_gap);
            None
        }
        // A list not yet expanded against a model ([`model::expand`]) shows its template once.
        NodeKind::List => {
            if node.style.get("direction") == Some(&StyleValue::Keyword("row")) {
                style.flex_direction = FlexDirection::Row;
                style.gap = gap(t.row_gap);
            } else {
                style.gap = gap(t.column_gap);
            }
            None
        }
        NodeKind::Label => Some(match label_font(node) {
            // A TrueType label is as big as the text it shows, a bound value included.
            Some((font, size)) => {
                let text = label_string(node, translate, values);
                let (w, h) = screen_fonts::measure(font, size, &text).unwrap_or_default();
                (w.ceil() as i32, h.ceil() as i32)
            }
            None => (label_width(node, m, translate, values), LINE_H),
        }),
        NodeKind::Image => Some(IMAGE_SIZE),
        // An editor has no content size: it fills what its container gives it (stretched across,
        // `grow` along), never less than its least size.
        NodeKind::CodeEditor => {
            style.min_size = Size {
                width: LengthPercentageAuto::length(EDITOR_SIZE.0 as f32),
                height: LengthPercentageAuto::length(EDITOR_SIZE.1 as f32),
            };
            None
        }
        NodeKind::Button => Some((button_width(node, &t.button, m, translate), t.button.height)),
        NodeKind::Bar => Some((t.bar.width, t.bar.height)),
        NodeKind::TextField => Some((t.text_field.width, t.text_field.height)),
        NodeKind::ItemSlot => Some((t.item_slot.width, t.item_slot.height)),
        NodeKind::PlayerInventory => Some(PLAYER_INVENTORY_SIZE),
    };
    if let Some((w, h)) = intrinsic {
        style.size = Size {
            width: Dimension::length(w as f32),
            height: Dimension::length(h as f32),
        };
    }
    for (key, value) in &node.style {
        match (key.as_str(), value) {
            ("width", StyleValue::Length(l)) => style.size.width = dimension(*l),
            ("height", StyleValue::Length(l)) => style.size.height = dimension(*l),
            ("min_width", StyleValue::Length(l)) => style.min_size.width = bound(*l),
            ("min_height", StyleValue::Length(l)) => style.min_size.height = bound(*l),
            ("max_width", StyleValue::Length(l)) => style.max_size.width = bound(*l),
            ("max_height", StyleValue::Length(l)) => style.max_size.height = bound(*l),
            ("grow", StyleValue::Int(n)) => style.flex_grow = *n as f32,
            ("shrink", StyleValue::Int(n)) => style.flex_shrink = *n as f32,
            ("padding", StyleValue::Edges(sides)) => style.padding = edges(*sides),
            // A border takes room inside the node, as CSS's and Figma's "included in layout" do.
            ("border_width", StyleValue::Edges(sides)) => style.border = edges(*sides),
            ("justify", StyleValue::Keyword(word)) => style.justify_content = justify(word),
            ("align", StyleValue::Keyword(word)) => style.align_items = align(word),
            ("clip", StyleValue::Bool(true)) => {
                style.overflow = taffy::Point {
                    x: taffy::Overflow::Hidden,
                    y: taffy::Overflow::Hidden,
                };
            }
            _ => {}
        }
    }
    if absolute {
        style.position = Position::Absolute;
        style.inset.left = LengthPercentageAuto::length(0.0);
        style.inset.top = LengthPercentageAuto::length(0.0);
    }
    // A node whose `visible` bind reads zero, missing or nonnumeric keeps its place in the
    // preorder (so rects stay aligned with the tree) but takes no room.
    if !is_visible(node, values) {
        style.display = Display::None;
    }
    // Taffy's own tree never refuses a node: the error is only for a missing parent or child.
    tree.new_with_children(style, &children)
        .expect("a declared screen's node")
}

/// Every node's rect in preorder, from the laid-out tree; `origin` is the parent's top left.
fn collect(
    tree: &taffy::TaffyTree<()>,
    id: taffy::NodeId,
    origin: (f32, f32),
    out: &mut Vec<Rect>,
) {
    let Ok(l) = tree.layout(id) else {
        return;
    };
    let at = (origin.0 + l.location.x, origin.1 + l.location.y);
    out.push(Rect {
        x: at.0.round() as i32,
        y: at.1.round() as i32,
        w: l.size.width.round() as i32,
        h: l.size.height.round() as i32,
    });
    for child in tree.children(id).unwrap_or_default() {
        collect(tree, child, at, out);
    }
}

/// Padding of four sides, top, right, bottom and left.
fn edges([top, right, bottom, left]: [i32; 4]) -> taffy::Rect<taffy::LengthPercentage> {
    let side = |v: i32| taffy::LengthPercentage::length(v as f32);
    taffy::Rect {
        left: side(left),
        right: side(right),
        top: side(top),
        bottom: side(bottom),
    }
}

fn gap(gap: i32) -> taffy::Size<taffy::LengthPercentage> {
    let g = taffy::LengthPercentage::length(gap as f32);
    taffy::Size {
        width: g,
        height: g,
    }
}

fn dimension(l: Length) -> taffy::Dimension {
    match l {
        Length::Units(n) => taffy::Dimension::length(n as f32),
        Length::Percent(p) => taffy::Dimension::percent(p as f32 / 100.0),
    }
}

fn bound(l: Length) -> taffy::LengthPercentageAuto {
    match l {
        Length::Units(n) => taffy::LengthPercentageAuto::length(n as f32),
        Length::Percent(p) => taffy::LengthPercentageAuto::percent(p as f32 / 100.0),
    }
}

fn justify(word: &str) -> taffy::JustifyContent {
    use taffy::JustifyContent as J;
    match word {
        "center" => J::CENTER,
        "end" => J::FLEX_END,
        "space_between" => J::SPACE_BETWEEN,
        "space_around" => J::SPACE_AROUND,
        "space_evenly" => J::SPACE_EVENLY,
        _ => J::FLEX_START,
    }
}

fn align(word: &str) -> taffy::AlignItems {
    use taffy::AlignItems as A;
    match word {
        "start" => A::FLEX_START,
        "end" => A::FLEX_END,
        "stretch" => A::STRETCH,
        _ => A::CENTER,
    }
}

fn label_width(
    node: &Node,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<Bound>,
) -> i32 {
    match (&node.text, &node.bind) {
        // The translation with its `args` filled in, as it draws. A vanilla-font label with only a
        // bind keeps the width it always had.
        (Some(_), _) => m.width(&Text::literal(label_string(node, translate, values))),
        (None, Some(_)) => BOUND_LABEL_W,
        (None, None) => 0,
    }
}

fn button_label(node: &Node, translate: &dyn Fn(&str) -> String) -> String {
    node.text.as_deref().map(translate).unwrap_or_default()
}

fn button_width(
    node: &Node,
    b: &ButtonStyle,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
) -> i32 {
    let text = m.width(&Text::literal(button_label(node, translate)));
    b.min_width.max(text.saturating_add(BUTTON_TEXT_PAD))
}

/// Where a code editor of the laid-out screen is, and how it is drawn: the game keeps its text
/// ([`crate::code_editor::Buffer`]) and draws it here over the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorSpot {
    pub id: String,
    /// `lua` or `plain`.
    pub language: String,
    /// The synced text it starts with (`<namespace>:<name>.<field>`).
    pub bind: Option<String>,
    pub style: CodeEditorStyle,
    face: crate::code_editor::Face,
    rect: [f32; 4],
    unit: f32,
    line_height: Option<f32>,
    padding: [f32; 4],
}

impl EditorSpot {
    /// The editor's geometry for a text of `lines` lines.
    pub fn view(&self, m: &Measure, lines: usize) -> crate::code_editor::View {
        crate::code_editor::View::new(
            self.rect,
            self.unit,
            self.face.clone(),
            self.line_height,
            self.padding,
            m,
            lines,
        )
    }

    pub fn tab_size(&self) -> usize {
        self.style.tab_size.clamp(1, 8) as usize
    }
}

/// The screen's code editors, in preorder, where `laid` put them. An editor hidden by its
/// `visible` bind (or inside a hidden subtree) is left out.
pub fn editors(
    screen: &Screen,
    laid: &Laid,
    theme: &Theme,
    values: &dyn Fn(&str) -> Option<Bound>,
) -> Vec<EditorSpot> {
    let visible = visibility(screen, values);
    preorder(&screen.root)
        .into_iter()
        .enumerate()
        .filter(|(i, node)| visible[*i] && node.kind == NodeKind::CodeEditor)
        .filter_map(|(i, node)| {
            let t = styled(theme, node);
            let unit = laid.unit;
            let face = match label_font(node) {
                Some((font, size)) => crate::code_editor::Face::Font {
                    id: font.to_owned(),
                    size: size * unit,
                },
                None => crate::code_editor::Face::Vanilla,
            };
            let line_height = match node.style.get("line_height") {
                Some(StyleValue::Int(n)) => Some(*n as f32 * unit),
                _ => None,
            };
            let padding = match node.style.get("padding") {
                Some(StyleValue::Edges(v)) => v.map(|x| x as f32 * unit),
                _ => [0.0; 4],
            };
            Some(EditorSpot {
                id: node.id.clone()?,
                language: node.language.clone().unwrap_or_else(|| "plain".into()),
                bind: node.bind.clone(),
                style: t.code_editor,
                face,
                rect: *laid.exact.get(i)?,
                unit,
                line_height,
                padding,
            })
        })
        .collect()
}

/// The registered font and the size (in the screen's units) a label is drawn in, if its style
/// names a font the game has; otherwise it is drawn in the resource pack's font.
fn label_font(node: &Node) -> Option<(&str, f32)> {
    let Some(StyleValue::Font(font)) = node.style.get("font") else {
        return None;
    };
    if !screen_fonts::is_registered(font) {
        return None;
    }
    let size = match node.style.get("size") {
        Some(StyleValue::Int(n)) => *n as f32,
        _ => DEFAULT_TEXT_SIZE,
    };
    Some((font, size))
}

/// A value a bind reads: a number (a bar's fill, a label's figure) or a string (a label's text).
#[derive(Clone, Debug, PartialEq)]
pub enum Bound {
    Number(f64),
    Text(String),
}

impl Bound {
    fn number(&self) -> Option<f64> {
        match self {
            Bound::Number(n) => Some(*n),
            Bound::Text(_) => None,
        }
    }
    /// The value as a label shows it.
    pub fn text(&self) -> String {
        match self {
            Bound::Number(n) => format!("{n}"),
            Bound::Text(s) => s.clone(),
        }
    }
}

/// The text a label shows: its translation with each `{arg}` replaced by the value its `args`
/// bind reads (`?` when that is not known), else its bound value as a plain number or string, or
/// `?` when the value is not known.
fn label_string(
    node: &Node,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<Bound>,
) -> String {
    match (&node.text, &node.bind) {
        (Some(key), _) => {
            // One pass over the translation, so a value that reads `{other}` stays as it is.
            let template = translate(key);
            let mut text = String::with_capacity(template.len());
            let mut rest = template.as_str();
            while let Some(open) = rest.find('{') {
                text.push_str(&rest[..open]);
                let after = &rest[open + 1..];
                let bind = after
                    .find('}')
                    .and_then(|close| Some((close, node.args.get(&after[..close])?)));
                match bind {
                    Some((close, bind)) => {
                        match values(bind) {
                            Some(v) => text.push_str(&v.text()),
                            None => text.push('?'),
                        }
                        rest = &after[close + 1..];
                    }
                    None => {
                        text.push('{');
                        rest = after;
                    }
                }
            }
            text.push_str(rest);
            text
        }
        (None, Some(bind)) => values(bind).map_or_else(|| "?".to_owned(), |v| v.text()),
        (None, None) => String::new(),
    }
}

/// Every node of the tree in preorder, the root first.
fn preorder(root: &Node) -> Vec<&Node> {
    let mut out = Vec::new();
    push_preorder(root, &mut out);
    out
}

fn push_preorder<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    out.push(node);
    for child in &node.children {
        push_preorder(child, out);
    }
}

fn right(r: &Rect) -> i32 {
    r.x.saturating_add(r.w)
}

fn bottom(r: &Rect) -> i32 {
    r.y.saturating_add(r.h)
}

fn contains(r: &Rect, (x, y): (i32, i32)) -> bool {
    x >= r.x && y >= r.y && x < right(r) && y < bottom(r)
}

/// Whether an ARGB colour has any alpha at all.
fn visible(argb: i32) -> bool {
    (argb as u32) >> 24 != 0
}

/// The rounded, bordered box a container or button is drawn as when its style asks for more than
/// vanilla's fills give: a `radius`, a `border_width`, a `fill_hover`, a selected look, or (a row
/// or column, which vanilla draws nothing for) a `fill` or `border`. `None`: the node is drawn as
/// before. `e` is its rect in GUI pixels, `unit` GUI pixels per unit of the screen; `selected`
/// draws `fill_selected` and `border_selected` where the style gives them.
fn box_look(
    node: &Node,
    t: &Theme,
    e: [f32; 4],
    unit: f32,
    mouse: (i32, i32),
    selected: bool,
) -> Option<Look> {
    let sides = |key: &str| match node.style.get(key) {
        Some(StyleValue::Edges(v)) => Some(v.map(|x| x as f32 * unit)),
        _ => None,
    };
    let color = |key: &str| match node.style.get(key) {
        Some(StyleValue::Color(c)) => Some(*c),
        _ => None,
    };
    let (radius, widths, hover) = (sides("radius"), sides("border_width"), color("fill_hover"));
    let (fill_selected, border_selected) = (color("fill_selected"), color("border_selected"));
    let (mx, my) = (mouse.0 as f32, mouse.1 as f32);
    let hovered = mx >= e[0] && my >= e[1] && mx < e[0] + e[2] && my < e[1] + e[3];
    let (fill, border) = match node.kind {
        NodeKind::Panel => (t.panel.fill as u32, t.panel.border as u32),
        NodeKind::Button => {
            let fill = if hovered {
                t.button.fill_hover.or(t.button.fill)
            } else {
                t.button.fill
            };
            (
                fill.unwrap_or(0) as u32,
                t.button.border.unwrap_or(0) as u32,
            )
        }
        _ => (color("fill").unwrap_or(0), color("border").unwrap_or(0)),
    };
    let plain = matches!(node.kind, NodeKind::Row | NodeKind::Column | NodeKind::List)
        && (fill >> 24 != 0 || border >> 24 != 0);
    let looks_selected = fill_selected.is_some() || border_selected.is_some();
    let asked = match node.kind {
        // A button's `fill_hover` is its theme's; a sprite button stays a sprite.
        NodeKind::Button => (radius.is_some() || widths.is_some()) && t.button.sprite.is_none(),
        _ => radius.is_some() || widths.is_some() || hover.is_some() || plain || looks_selected,
    };
    if !asked {
        return None;
    }
    // Selected wins over hovered: the row a player picked stays marked under the mouse.
    let (fill, border) = match (selected, fill_selected, border_selected) {
        (true, f, b) if f.is_some() || b.is_some() => (f.unwrap_or(fill), b.unwrap_or(border)),
        _ => match hover {
            Some(h) if hovered && node.kind != NodeKind::Button => (h, border),
            _ => (fill, border),
        },
    };
    Some(Look::Shape {
        rect: e,
        radius: radius.unwrap_or_default(),
        fill,
        border,
        // A visible border without a width is one unit wide, as a panel's always was.
        widths: widths.unwrap_or([unit; 4]),
    })
}

/// A panel: its border (when visible), then its fill inside the border, then its sprite on top.
fn draw_panel(out: &mut Vec<Draw>, p: &PanelStyle, r: &Rect) {
    let inset = if visible(p.border) {
        d::fill(out, r.x, r.y, right(r), bottom(r), p.border);
        1
    } else {
        0
    };
    d::fill(
        out,
        r.x.saturating_add(inset),
        r.y.saturating_add(inset),
        right(r).saturating_sub(inset),
        bottom(r).saturating_sub(inset),
        p.fill,
    );
    if let Some(sprite) = &p.sprite {
        out.push(Draw::Sprite {
            sprite: sprite.clone(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            color: -1,
        });
    }
}

/// A button drawn from its sprite, or from its fill and border, or else as vanilla draws one.
#[allow(clippy::too_many_arguments)]
fn draw_button(
    out: &mut Vec<Draw>,
    m: &Measure,
    node: &Node,
    b: &ButtonStyle,
    r: &Rect,
    translate: &dyn Fn(&str) -> String,
    mouse: (i32, i32),
    now_ms: i64,
) {
    let label = Text::literal(button_label(node, translate));
    let hovered = contains(r, mouse);
    let sprite = if hovered {
        b.sprite_hover.as_ref().or(b.sprite.as_ref())
    } else {
        b.sprite.as_ref()
    };
    if let Some(sprite) = sprite {
        out.push(Draw::Sprite {
            sprite: sprite.clone(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            color: -1,
        });
    } else if let Some(fill) = b.fill {
        let fill = if hovered {
            b.fill_hover.unwrap_or(fill)
        } else {
            fill
        };
        let inset = if let Some(border) = b.border {
            d::fill(out, r.x, r.y, right(r), bottom(r), border);
            1
        } else {
            0
        };
        d::fill(
            out,
            r.x.saturating_add(inset),
            r.y.saturating_add(inset),
            right(r).saturating_sub(inset),
            bottom(r).saturating_sub(inset),
            fill,
        );
    } else {
        d::button(out, m, &label, r.x, r.y, r.w, r.h, true, hovered, now_ms);
        return;
    }
    let x = r.x.saturating_add(r.w.saturating_sub(m.width(&label)) / 2);
    let y = r.y.saturating_add(r.h.saturating_sub(LINE_H) / 2);
    d::text(out, label, x, y, b.color.unwrap_or(WHITE), true);
}

/// A text field's box: its border (the focused colour when `focused`), then its fill inside it.
fn draw_text_field(out: &mut Vec<Draw>, f: &TextFieldStyle, r: &Rect, focused: bool) {
    let border = if focused { f.border_focused } else { f.border };
    d::fill(out, r.x, r.y, right(r), bottom(r), border);
    d::fill(
        out,
        r.x.saturating_add(1),
        r.y.saturating_add(1),
        right(r).saturating_sub(1),
        bottom(r).saturating_sub(1),
        f.fill,
    );
}

/// One item slot's frame at `(x, y)`: its border, its fill inside the border, then its sprite.
fn draw_slot(out: &mut Vec<Draw>, s: &SlotStyle, x: i32, y: i32) {
    let r = Rect {
        x,
        y,
        w: s.width,
        h: s.height,
    };
    d::fill(out, r.x, r.y, right(&r), bottom(&r), s.border);
    d::fill(
        out,
        r.x.saturating_add(1),
        r.y.saturating_add(1),
        right(&r).saturating_sub(1),
        bottom(&r).saturating_sub(1),
        s.fill,
    );
    if let Some(sprite) = &s.sprite {
        out.push(Draw::Sprite {
            sprite: sprite.clone(),
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            color: -1,
        });
    }
}

/// A player inventory's 27 frames (3 rows of 9), then its 9 hotbar frames 58 px below the first row.
fn draw_player_inventory(out: &mut Vec<Draw>, s: &SlotStyle, r: &Rect) {
    for row in 0..INVENTORY_ROWS {
        for col in 0..INVENTORY_COLS {
            let x = r.x.saturating_add(col * SLOT_PITCH);
            let y = r.y.saturating_add(row * SLOT_PITCH);
            draw_slot(out, s, x, y);
        }
    }
    for col in 0..INVENTORY_COLS {
        let x = r.x.saturating_add(col * SLOT_PITCH);
        draw_slot(out, s, x, r.y.saturating_add(HOTBAR_OFFSET));
    }
}

/// Whether `node` is included in layout and drawing: no `visible` bind, or one that reads a
/// finite number other than 0. A missing or nonnumeric value hides it.
pub fn is_visible(node: &Node, values: &dyn Fn(&str) -> Option<Bound>) -> bool {
    node.visible.as_deref().is_none_or(
        |bind| matches!(values(bind), Some(Bound::Number(n)) if n.is_finite() && n != 0.0),
    )
}

/// For each node in preorder, whether it and every ancestor are visible. A hidden node hides its
/// whole subtree.
pub fn visibility(screen: &Screen, values: &dyn Fn(&str) -> Option<Bound>) -> Vec<bool> {
    let nodes = preorder(&screen.root);
    let ends = subtree_ends(&screen.root);
    let mut visible = vec![true; nodes.len()];
    let mut skip_to = 0;
    for (i, node) in nodes.iter().enumerate() {
        if i < skip_to {
            visible[i] = false;
            continue;
        }
        if !is_visible(node, values) {
            visible[i] = false;
            skip_to = ends[i];
        }
    }
    visible
}

/// The GUI calls that paint `screen` at `laid`. A button is highlighted when the mouse is over
/// it; a bar shows its bound value as a fraction from 0 to 1 (an unknown value is empty).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    screen: &Screen,
    laid: &Laid,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<Bound>,
    theme: &Theme,
    mouse: (i32, i32),
    now_ms: i64,
    focused: Option<&str>,
) -> Vec<Draw> {
    let mut out = Vec::new();
    let ends = subtree_ends(&screen.root);
    let visible = visibility(screen, values);
    // The preorder indexes where an open clip ends, innermost last.
    let mut clips: Vec<usize> = Vec::new();
    for (i, (node, r)) in preorder(&screen.root)
        .into_iter()
        .zip(&laid.rects)
        .enumerate()
    {
        while clips.last() == Some(&i) {
            clips.pop();
            out.push(Draw::NoScissor);
        }
        if !visible[i] {
            continue;
        }
        let t = styled(theme, node);
        let e = laid
            .exact
            .get(i)
            .copied()
            .unwrap_or([r.x as f32, r.y as f32, r.w as f32, r.h as f32]);
        let selected = is_selected(node, values);
        match node.kind {
            NodeKind::Panel | NodeKind::Row | NodeKind::Column | NodeKind::List => {
                match box_look(node, &t, e, laid.unit, mouse, selected) {
                    Some(look) => {
                        out.push(Draw::Look(look));
                        if let (NodeKind::Panel, Some(sprite)) = (node.kind, &t.panel.sprite) {
                            out.push(Draw::Look(Look::Image {
                                sprite: sprite.clone(),
                                rect: e,
                                color: u32::MAX,
                                slice: true,
                            }));
                        }
                    }
                    None if node.kind == NodeKind::Panel => draw_panel(&mut out, &t.panel, r),
                    None => {}
                }
            }
            NodeKind::Label => {
                let text = label_string(node, translate, values);
                let color = match node.style.get("color_selected") {
                    Some(StyleValue::Color(c)) if selected => *c as i32,
                    _ => t.label.color,
                };
                match label_font(node) {
                    Some((font, size)) => out.push(Draw::Look(Look::Text {
                        text,
                        font: font.to_owned(),
                        size: size * laid.unit,
                        x: e[0],
                        y: e[1],
                        color: color as u32,
                    })),
                    None => d::text(
                        &mut out,
                        Text::literal(text),
                        r.x,
                        r.y,
                        color,
                        t.label.shadow,
                    ),
                }
            }
            NodeKind::Button => match box_look(node, &t, e, laid.unit, mouse, selected) {
                Some(look) => {
                    out.push(Draw::Look(look));
                    let label = Text::literal(button_label(node, translate));
                    let x = r.x.saturating_add(r.w.saturating_sub(m.width(&label)) / 2);
                    let y = r.y.saturating_add(r.h.saturating_sub(LINE_H) / 2);
                    d::text(&mut out, label, x, y, t.button.color.unwrap_or(WHITE), true);
                }
                None => draw_button(&mut out, m, node, &t.button, r, translate, mouse, now_ms),
            },
            // The game draws an editor over the screen with its text ([`editors`]).
            NodeKind::CodeEditor => {}
            NodeKind::Image => {
                if let Some(StyleValue::Sprite(sprite)) = node.style.get("sprite") {
                    let color = match node.style.get("color") {
                        Some(StyleValue::Color(c)) => *c,
                        _ => u32::MAX,
                    };
                    out.push(Draw::Look(Look::Image {
                        sprite: sprite.clone(),
                        rect: e,
                        color,
                        slice: false,
                    }));
                }
            }
            NodeKind::Bar => {
                let value = node
                    .bind
                    .as_deref()
                    .and_then(values)
                    .and_then(|v| v.number())
                    .unwrap_or(0.0);
                let frac = (value / f64::from(t.bar.max.max(1))).clamp(0.0, 1.0);
                let fill_w = ((r.w as f64) * frac) as i32;
                d::fill(&mut out, r.x, r.y, right(r), bottom(r), t.bar.back);
                d::fill(
                    &mut out,
                    r.x,
                    r.y,
                    r.x.saturating_add(fill_w),
                    bottom(r),
                    t.bar.fill,
                );
            }
            NodeKind::TextField => {
                let is_focused = node.id.as_deref().is_some_and(|id| Some(id) == focused);
                draw_text_field(&mut out, &t.text_field, r, is_focused);
            }
            NodeKind::ItemSlot => draw_slot(&mut out, &t.item_slot, r.x, r.y),
            NodeKind::PlayerInventory => draw_player_inventory(&mut out, &t.item_slot, r),
        }
        // `clip`: what the node's children draw is cut to its rect.
        if node.style.get("clip") == Some(&StyleValue::Bool(true)) && ends[i] > i + 1 {
            out.push(Draw::Scissor {
                x0: r.x,
                y0: r.y,
                x1: right(r),
                y1: bottom(r),
            });
            clips.push(ends[i]);
        }
    }
    for _ in clips {
        out.push(Draw::NoScissor);
    }
    out
}

/// For each node in preorder, the preorder index just past its subtree.
fn subtree_ends(root: &Node) -> Vec<usize> {
    fn walk(node: &Node, out: &mut Vec<usize>) {
        let at = out.len();
        out.push(0);
        for child in &node.children {
            walk(child, out);
        }
        out[at] = out.len();
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

/// Whether a node's `selected` bind reads a number other than 0.
/// Whether `node` shows its selected looks: its `selected` bind reads a number other than 0.
pub fn is_selected(node: &Node, values: &dyn Fn(&str) -> Option<Bound>) -> bool {
    node.selected
        .as_deref()
        .and_then(values)
        .and_then(|v| v.number())
        .is_some_and(|n| n != 0.0)
}

/// What a press under the mouse names: the pressed node's id, and the index of the list entry it
/// repeats in ([`model::Expanded::entries`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub id: String,
    pub index: Option<u32>,
    /// The built-in editor action the node triggers instead of a `ui_screen_action` press.
    pub action: Option<String>,
}

/// The button or clickable node under `mouse`, if one is. When they overlap, the one drawn last
/// wins, so a close button inside a clickable tab takes the press. A node without an id gives
/// `None`. `entries` is the expanded screen's (empty for a screen without lists). A press outside
/// an ancestor `clip` does not hit, as drawing would not show that node there. A node hidden by
/// its `visible` bind does not hit either.
pub fn click(
    screen: &Screen,
    laid: &Laid,
    mouse: (i32, i32),
    entries: &[Option<u32>],
    values: &dyn Fn(&str) -> Option<Bound>,
) -> Option<Press> {
    hit(screen, laid, mouse, values, |node, r, mouse| {
        (node.kind == NodeKind::Button || node.clickable) && contains(r, mouse)
    })
    .and_then(|(i, node)| {
        Some(Press {
            id: node.id.clone()?,
            index: entries.get(i).copied().flatten(),
            action: node.action.clone(),
        })
    })
}

/// The id and rect of every visible text field with an id, in preorder.
pub fn field_rects(
    screen: &Screen,
    laid: &Laid,
    values: &dyn Fn(&str) -> Option<Bound>,
) -> Vec<(String, Rect)> {
    let visible = visibility(screen, values);
    preorder(&screen.root)
        .into_iter()
        .zip(&laid.rects)
        .zip(&visible)
        .filter(|((node, _), shown)| **shown && node.kind == NodeKind::TextField)
        .filter_map(|((node, r), _)| node.id.clone().map(|id| (id, *r)))
        .collect()
}

/// The id of the text field under `mouse`, if one is. When fields overlap, the one drawn last
/// wins. A field without an id gives `None`. Outside an ancestor `clip`, or hidden by its
/// `visible` bind, there is none, as for [`click`].
pub fn field_at(
    screen: &Screen,
    laid: &Laid,
    mouse: (i32, i32),
    values: &dyn Fn(&str) -> Option<Bound>,
) -> Option<String> {
    hit(screen, laid, mouse, values, |node, r, mouse| {
        node.kind == NodeKind::TextField && contains(r, mouse)
    })
    .and_then(|(_, node)| node.id.clone())
}

/// The last preorder node under `mouse` that `want` accepts, respecting ancestor `clip` rects the
/// way [`draw`] scissors and skipping nodes hidden by their `visible` bind.
fn hit<'a>(
    screen: &'a Screen,
    laid: &Laid,
    mouse: (i32, i32),
    values: &dyn Fn(&str) -> Option<Bound>,
    want: impl Fn(&Node, &Rect, (i32, i32)) -> bool,
) -> Option<(usize, &'a Node)> {
    let ends = subtree_ends(&screen.root);
    let visible = visibility(screen, values);
    let mut clips: Vec<(usize, Rect)> = Vec::new();
    let mut found = None;
    for (i, (node, r)) in preorder(&screen.root)
        .into_iter()
        .zip(&laid.rects)
        .enumerate()
    {
        while clips.last().is_some_and(|(end, _)| *end == i) {
            clips.pop();
        }
        let inside_clips = clips.iter().all(|(_, clip)| contains(clip, mouse));
        if visible[i] && inside_clips && want(node, r, mouse) {
            found = Some((i, node));
        }
        if visible[i] && node.style.get("clip") == Some(&StyleValue::Bool(true)) && ends[i] > i + 1
        {
            clips.push((ends[i], *r));
        }
    }
    found
}

/// The engine's menu layout for a laid-out screen: the root's size, each `item_slot`'s item position
/// (its frame's top left plus 1, relative to the root) at its `slot` index, and the player inventory's
/// first row. The screen draws its own labels (a title is a `label` node). A container slot no `item_slot` names is hidden. Vanilla's inventory position is used
/// when the screen has no `player_inventory`.
pub fn menu_layout(screen: &Screen, laid: &Laid, slot_count: usize) -> mod_api::Screen {
    let root = laid.rects().first().copied().unwrap_or(Rect {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    });
    let mut slots = vec![None; slot_count];
    let mut inventory = None;
    for (node, r) in preorder(&screen.root).into_iter().zip(laid.rects()) {
        // The item sits 1 px inside its 18x18 frame, as vanilla's slot position is the item's.
        let at = [
            (r.x.saturating_sub(root.x).saturating_add(1)) as f32,
            (r.y.saturating_sub(root.y).saturating_add(1)) as f32,
        ];
        match node.kind {
            NodeKind::ItemSlot => {
                if let Some(i) = node.slot.map(usize::from).filter(|&i| i < slot_count) {
                    slots[i] = Some(at);
                }
            }
            NodeKind::PlayerInventory => {
                inventory.get_or_insert(at);
            }
            _ => {}
        }
    }
    let [inventory_x, inventory_y] =
        inventory.unwrap_or([VANILLA_INVENTORY_X, VANILLA_INVENTORY_Y]);
    mod_api::Screen {
        width: root.w as f32,
        height: root.h as f32,
        slots,
        inventory_x,
        inventory_y,
        own_background: true,
        own_labels: true,
        recipe_book: None,
        recipe_book_toggle: None,
    }
}

/// The mod screens and themes of the loaded mods. A dev reload replaces either list as a whole.
struct Registry {
    screens: Vec<std::sync::Arc<Screen>>,
    themes: Vec<std::sync::Arc<ThemeDef>>,
}

static REGISTRY: std::sync::RwLock<Registry> = std::sync::RwLock::new(Registry {
    screens: Vec::new(),
    themes: Vec::new(),
});

fn read_registry() -> std::sync::RwLockReadGuard<'static, Registry> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner())
}

fn write_registry() -> std::sync::RwLockWriteGuard<'static, Registry> {
    REGISTRY.write().unwrap_or_else(|e| e.into_inner())
}

/// Replaces the registered screens with `screens`, in the order given. Snapshots taken earlier
/// keep the screens they hold.
pub fn set_screens(screens: impl IntoIterator<Item = Screen>) {
    let screens: Vec<std::sync::Arc<Screen>> =
        screens.into_iter().map(std::sync::Arc::new).collect();
    write_registry().screens = screens;
}

/// The registered screens, in registry order.
pub fn registered_screens() -> Vec<std::sync::Arc<Screen>> {
    read_registry().screens.clone()
}

/// The registered screen with the id `<namespace>:<name>`.
pub fn registered_screen(id: &str) -> Option<std::sync::Arc<Screen>> {
    read_registry().screens.iter().find(|s| s.id == id).cloned()
}

/// Replaces the registered mod themes with `themes`, in the order given. Snapshots taken earlier
/// keep the themes they hold.
pub fn set_themes(themes: impl IntoIterator<Item = ThemeDef>) {
    let themes: Vec<std::sync::Arc<ThemeDef>> =
        themes.into_iter().map(std::sync::Arc::new).collect();
    write_registry().themes = themes;
}

/// The registered themes, in registry order.
pub fn registered_themes() -> Vec<std::sync::Arc<ThemeDef>> {
    read_registry().themes.clone()
}

/// The registered theme with the id `<namespace>:<name>`.
pub fn registered_theme(id: &str) -> Option<std::sync::Arc<ThemeDef>> {
    read_registry().themes.iter().find(|t| t.id == id).cloned()
}

/// What republishes the content of the dev mods a script host runs (only the mod with the given id, when given),
/// for a reload: the pack folder of each, or why one failed. The executable above the game installs it; the game cannot name the host.
type ContentRepublisher =
    Box<dyn Fn(Option<&str>) -> Vec<Result<std::path::PathBuf, String>> + Send + Sync>;

static REPUBLISHER: std::sync::OnceLock<ContentRepublisher> = std::sync::OnceLock::new();

/// Installs the dev content republisher, once (a second call changes nothing).
pub fn install_content_republisher(republisher: ContentRepublisher) {
    let _ = REPUBLISHER.set(republisher);
}

/// The fresh pack folders of the dev mods' content, or the errors; empty when no republisher is installed.
pub fn republish_dev_content(only: Option<&str>) -> Vec<Result<std::path::PathBuf, String>> {
    REPUBLISHER.get().map_or_else(Vec::new, |f| f(only))
}

/// Resolves the theme `id` with the registry's mod themes, all from one snapshot of the list.
pub fn resolve_theme(id: &str) -> Result<Theme, String> {
    let themes = registered_themes();
    resolve_theme_with(id, &|want: &str| {
        themes.iter().find(|t| t.id == want).map(|t| &**t)
    })
}

/// Resolves the theme `id`: the built-in themes, or a mod theme looked up with `lookup`. A
/// theme builds on its `parent` (a theme without one builds on vanilla): the ancestors' props
/// apply first, then its own, each in the order the file gives them. A cycle, or a chain
/// longer than [`MAX_THEME_DEPTH`] themes, is an error.
pub fn resolve_theme_with<'a>(
    id: &str,
    lookup: &dyn Fn(&str) -> Option<&'a ThemeDef>,
) -> Result<Theme, String> {
    let mut chain: Vec<&'a ThemeDef> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut cur = id.to_owned();
    let base = loop {
        match cur.as_str() {
            BUILTIN_VANILLA => break Theme::vanilla(),
            BUILTIN_HORIZON => break Theme::horizon(),
            _ => {}
        }
        if seen.contains(&cur) {
            return Err(format!("theme {id} builds on itself through {cur}"));
        }
        let def = lookup(&cur).ok_or_else(|| format!("unknown theme {cur}"))?;
        seen.push(cur.clone());
        chain.push(def);
        if chain.len() > MAX_THEME_DEPTH {
            return Err(format!(
                "theme {id} builds on more than {MAX_THEME_DEPTH} themes"
            ));
        }
        match &def.parent {
            Some(parent) => cur = parent.clone(),
            None => break Theme::vanilla(),
        }
    };
    let mut theme = base;
    for def in chain.iter().rev() {
        for (key, value) in &def.props {
            if let Some((element, prop)) = key.split_once('.') {
                theme.apply(element, prop, value);
            }
        }
    }
    Ok(theme)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::HudAtlas;
    use std::{collections::BTreeMap, path::PathBuf};

    const BAR_W: i32 = 100;

    fn atlas() -> HudAtlas {
        HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            PathBuf::from("/nonexistent/horizon-test-assets"),
        ))
        .unwrap()
    }

    fn node(
        kind: NodeKind,
        id: Option<&str>,
        text: Option<&str>,
        bind: Option<&str>,
        children: Vec<Node>,
    ) -> Node {
        Node {
            kind,
            id: id.map(str::to_owned),
            text: text.map(str::to_owned),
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

    /// A node whose `visible` bind reads zero is left out of layout, drawing and hits, with its
    /// subtree; a nonzero value brings it back.
    #[test]
    fn declared_screen_a_visible_bind_hides_a_node_and_its_subtree() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let mut panel = node(
            NodeKind::Panel,
            Some("hidden"),
            None,
            None,
            vec![label("ui.hidden")],
        );
        panel.visible = Some("@editor.dirty".into());
        panel.clickable = true;
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![label("ui.shown"), panel],
        ));
        let clean = |_: &str| Some(Bound::Number(0.0));
        let dirty = |_: &str| Some(Bound::Number(1.0));

        assert_eq!(
            visibility(&s, &clean),
            vec![true, true, false, false],
            "the panel and its label are hidden"
        );
        assert_eq!(visibility(&s, &dirty), vec![true, true, true, true]);

        let hidden_laid = layout_with(&s, &m, &key_text, &clean, &theme, (320, 240));
        let shown_laid = layout_with(&s, &m, &key_text, &dirty, &theme, (320, 240));
        assert_eq!(hidden_laid.rects().len(), 4, "preorder keeps every node");
        assert_eq!((hidden_laid.rects()[2].w, hidden_laid.rects()[2].h), (0, 0));
        assert!(shown_laid.rects()[2].w > 0 && shown_laid.rects()[2].h > 0);

        let text_draws = |values: &dyn Fn(&str) -> Option<Bound>, laid: &Laid| {
            draw(&s, laid, &m, &key_text, values, &theme, (-1, -1), 0, None)
                .iter()
                .filter(|draw| matches!(draw, Draw::Text { .. }))
                .count()
        };
        assert_eq!(text_draws(&clean, &hidden_laid), 1, "only ui.shown");
        assert_eq!(text_draws(&dirty, &shown_laid), 2);

        let panel = shown_laid.rects()[2];
        assert_eq!(
            click(&s, &shown_laid, (panel.x + 1, panel.y + 1), &[], &dirty).map(|press| press.id),
            Some("hidden".to_owned())
        );
        assert!(
            click(&s, &shown_laid, (panel.x + 1, panel.y + 1), &[], &clean).is_none(),
            "a hidden node does not take the press"
        );
    }

    #[test]
    fn declared_screen_a_node_action_is_reported_with_the_press() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let mut save = button("save", "ui.save");
        save.action = Some("save".into());
        let s = screen(save);
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let r = laid.rects()[0];
        let press = click(&s, &laid, (r.x + r.w / 2, r.y + r.h / 2), &[], &no_values)
            .expect("the save button is pressed");
        assert_eq!(press.id, "save");
        assert_eq!(press.action.as_deref(), Some("save"));
    }

    /// The node with its own style overrides, keys without the element name.
    fn with_style(mut n: Node, style: Vec<(&str, StyleValue)>) -> Node {
        n.style = style.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        n
    }

    fn label(key: &str) -> Node {
        node(NodeKind::Label, None, Some(key), None, Vec::new())
    }

    fn button(id: &str, key: &str) -> Node {
        node(NodeKind::Button, Some(id), Some(key), None, Vec::new())
    }

    fn screen(root: Node) -> Screen {
        Screen {
            id: "test".to_owned(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root,
        }
    }

    fn key_text(key: &str) -> String {
        key.to_owned()
    }

    fn translated(key: &str) -> String {
        format!("T:{key}")
    }

    fn no_values(_: &str) -> Option<Bound> {
        None
    }

    fn value(v: f64) -> impl Fn(&str) -> Option<Bound> {
        move |key: &str| (key == "p").then_some(Bound::Number(v))
    }

    fn inside(outer: Rect, inner: Rect) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && right(&inner) <= right(&outer)
            && bottom(&inner) <= bottom(&outer)
    }

    fn fill_widths(out: &[Draw]) -> Vec<i32> {
        out.iter()
            .filter_map(|draw| match draw {
                Draw::Fill { x0, x1, .. } => Some(x1 - x0),
                _ => None,
            })
            .collect()
    }

    fn fill_colors(out: &[Draw]) -> Vec<i32> {
        out.iter()
            .filter_map(|draw| match draw {
                Draw::Fill { color, .. } => Some(*color),
                _ => None,
            })
            .collect()
    }

    fn sprites(out: &[Draw]) -> Vec<String> {
        out.iter()
            .filter_map(|draw| match draw {
                Draw::Sprite { sprite, .. } => Some(sprite.clone()),
                _ => None,
            })
            .collect()
    }

    fn def(id: &str, parent: Option<&str>, props: &[(&str, StyleValue)]) -> ThemeDef {
        ThemeDef {
            id: id.to_owned(),
            parent: parent.map(str::to_owned),
            props: props
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        }
    }

    fn resolve(id: &str, defs: &[ThemeDef]) -> Result<Theme, String> {
        resolve_theme_with(id, &|want: &str| defs.iter().find(|d| d.id == want))
    }

    #[test]
    fn declared_screen_root_is_centred_in_the_area() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Panel,
            None,
            None,
            None,
            vec![label("ui.title"), button("ok", "ui.ok")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let r = laid.rects()[0];
        assert!((2 * r.x + r.w - 320).abs() <= 1, "{r:?}");
        assert!((2 * r.y + r.h - 240).abs() <= 1, "{r:?}");
    }

    /// A node with layout style, parsed as a screen file writes it (`width: 50%`...).
    fn laid_out(kind: NodeKind, style: &[(&str, &str)], children: Vec<Node>) -> Node {
        let mut n = node(kind, None, None, None, children);
        n.style = style
            .iter()
            .map(|(k, v)| {
                let value =
                    horizon_mod_package::content::style::parse_node_value("t", kind.name(), k, v)
                        .unwrap();
                ((*k).to_owned(), value)
            })
            .collect();
        n
    }

    /// The Figma "Script terminal" (file 2dYgZLW5MdqgnBzGiK8W04, frame 2:2) as plain panels in dp:
    /// every region lands on its Figma rect, relative to the frame's top left.
    #[test]
    fn declared_screen_flexbox_lays_out_the_script_terminal_at_its_figma_rects() {
        use NodeKind::{Panel, Row};
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let fixed = |w: &'static str| laid_out(Panel, &[("width", w), ("padding", "0")], vec![]);
        let tabs = laid_out(
            Row,
            &[("height", "40"), ("align", "stretch"), ("gap", "0")],
            vec![fixed("200"), fixed("152"), fixed("44")],
        );
        let editor = laid_out(
            Panel,
            &[
                ("grow", "1"),
                ("align", "stretch"),
                ("padding", "0"),
                ("gap", "0"),
            ],
            vec![
                tabs,
                laid_out(Panel, &[("height", "37"), ("padding", "0")], vec![]),
                laid_out(Panel, &[("grow", "1"), ("padding", "0")], vec![]),
            ],
        );
        let workspace = laid_out(
            Row,
            &[("height", "434"), ("align", "stretch"), ("gap", "0")],
            vec![fixed("216"), fixed("1"), editor],
        );
        let item = |w: &'static str| laid_out(Row, &[("width", w), ("height", "14")], vec![]);
        let status = laid_out(
            Row,
            &[
                ("height", "32"),
                ("padding", "0 16 0 16"),
                ("justify", "space_between"),
            ],
            vec![item("54"), item("253")],
        );
        let frame = laid_out(
            Panel,
            &[
                ("width", "880"),
                ("height", "466"),
                ("padding", "1 1 0 1"),
                ("align", "stretch"),
                ("gap", "0"),
                ("clip", "true"),
            ],
            vec![workspace, status],
        );
        let laid = layout(&screen(frame), &m, &key_text, &Theme::vanilla(), (880, 466));
        let at = |x, y, w, h| Rect { x, y, w, h };
        let figma = [
            ("frame", at(0, 0, 880, 466)),
            ("workspace", at(1, 1, 878, 434)),
            ("sidebar", at(1, 1, 216, 434)),
            ("divider", at(217, 1, 1, 434)),
            ("editor", at(218, 1, 661, 434)),
            ("tab bar", at(218, 1, 661, 40)),
            ("first tab", at(218, 1, 200, 40)),
            ("second tab", at(418, 1, 152, 40)),
            ("tab actions", at(570, 1, 44, 40)),
            ("breadcrumb", at(218, 41, 661, 37)),
            ("buffer", at(218, 78, 661, 357)),
            ("status bar", at(1, 435, 878, 32)),
            // Figma puts both at y 9.5 in the bar; centring in whole units gives 9.
            ("save status", at(17, 444, 54, 14)),
            ("editor status", at(610, 444, 253, 14)),
        ];
        assert_eq!(laid.rects().len(), figma.len());
        for ((name, want), got) in figma.iter().zip(laid.rects()) {
            let near = |a: i32, b: i32| (a - b).abs() <= 1;
            assert!(
                near(got.x, want.x)
                    && near(got.y, want.y)
                    && near(got.w, want.w)
                    && near(got.h, want.h),
                "{name}: laid out at {got:?}, Figma has {want:?}"
            );
        }
        // The frame clips what is inside it.
        let draws = draw(
            &screen(laid_out(Panel, &[("clip", "true")], vec![label("a")])),
            &layout(
                &screen(laid_out(Panel, &[("clip", "true")], vec![label("a")])),
                &m,
                &key_text,
                &Theme::vanilla(),
                (100, 100),
            ),
            &m,
            &key_text,
            &no_values,
            &Theme::vanilla(),
            (0, 0),
            0,
            None,
        );
        let scissor = draws.iter().position(|d| matches!(d, Draw::Scissor { .. }));
        let text = draws.iter().position(|d| matches!(d, Draw::Text { .. }));
        assert!(
            scissor < text && matches!(draws.last(), Some(Draw::NoScissor)),
            "{draws:?}"
        );
    }

    /// A code editor has no size of its own: in a stretched column it takes the column's whole
    /// width and, growing, the height its siblings leave; in a tiny box it keeps its least size.
    #[test]
    fn a_code_editor_fills_its_column_and_keeps_its_least_size() {
        use NodeKind::{CodeEditor, Panel};
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut editor = laid_out(CodeEditor, &[("grow", "1")], vec![]);
        editor.id = Some("buffer".to_owned());
        let column = laid_out(
            Panel,
            &[
                ("width", "600"),
                ("height", "400"),
                ("padding", "0"),
                ("gap", "0"),
                ("align", "stretch"),
            ],
            vec![laid_out(Panel, &[("height", "40")], vec![]), editor.clone()],
        );
        let laid = layout(
            &screen(column),
            &m,
            &key_text,
            &Theme::vanilla(),
            (600, 400),
        );
        assert_eq!(
            laid.rects()[2],
            Rect {
                x: 0,
                y: 40,
                w: 600,
                h: 360
            }
        );

        let tiny = laid_out(Panel, &[("width", "20"), ("height", "20")], vec![editor]);
        let laid = layout(&screen(tiny), &m, &key_text, &Theme::vanilla(), (600, 400));
        let r = laid.rects()[1];
        assert_eq!((r.w, r.h), EDITOR_SIZE, "{r:?}");
    }

    /// A dp screen's row with a rounded, bordered box around a TrueType label: the border takes
    /// room in the layout, the label is as big as its text in the font, and both are drawn as
    /// looks at the window's precision (a dp is half a GUI pixel here).
    #[test]
    fn declared_screen_looks_draw_rounded_borders_and_truetype_text_in_dp() {
        screen_fonts::register("test:mono", horizon_theme::fonts::GEIST_MONO.to_vec()).unwrap();
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut label = laid_out(
            NodeKind::Label,
            &[("font", "test:mono"), ("size", "12")],
            vec![],
        );
        label.text = Some("terminal.status".into());
        let row = laid_out(
            NodeKind::Row,
            &[
                ("fill", "#122219"),
                ("border", "#53B973"),
                ("border_width", "1 1 1 3"),
                ("radius", "5"),
                ("padding", "0"),
            ],
            vec![label],
        );
        let mut s = screen(row);
        s.units = Units::Dp;
        let translate = |_: &str| "Ln 11, Col 21".to_owned();
        let laid = layout_gui(&s, &m, &translate, &Theme::vanilla(), (400, 200), 0.5);
        let (w, line) = screen_fonts::measure("test:mono", 12.0, "Ln 11, Col 21").unwrap();
        let [row, text] = laid.rects() else {
            panic!("two rects: {:?}", laid.rects());
        };
        // The row is the label plus its border, 3 dp on the left and 1 elsewhere, in GUI pixels.
        assert_eq!(laid.exact[0][2], (w.ceil() + 4.0) * 0.5);
        assert_eq!(laid.exact[0][3], (line.ceil() + 2.0) * 0.5);
        assert_eq!(laid.exact[1][0] - laid.exact[0][0], 1.5);
        assert!(text.x > row.x);
        let draws = draw(
            &s,
            &laid,
            &m,
            &translate,
            &no_values,
            &Theme::vanilla(),
            (0, 0),
            0,
            None,
        );
        assert_eq!(
            draws,
            vec![
                Draw::Look(Look::Shape {
                    rect: laid.exact[0],
                    radius: [2.5; 4],
                    fill: 0xFF12_2219,
                    border: 0xFF53_B973,
                    widths: [0.5, 0.5, 0.5, 1.5],
                }),
                Draw::Look(Look::Text {
                    text: "Ln 11, Col 21".into(),
                    font: "test:mono".into(),
                    size: 6.0,
                    x: laid.exact[1][0],
                    y: laid.exact[1][1],
                    color: Theme::vanilla().label.color as u32,
                }),
            ]
        );
    }

    /// A TrueType label with only a bind is as wide as the value it shows, so the next node in its
    /// row starts after it (a breadcrumb of bound labels does not overlap).
    #[test]
    fn declared_screen_a_bound_truetype_label_is_as_wide_as_its_value() {
        screen_fonts::register("test:mono", horizon_theme::fonts::GEIST_MONO.to_vec()).unwrap();
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut title = laid_out(
            NodeKind::Label,
            &[("font", "test:mono"), ("size", "12")],
            vec![],
        );
        title.bind = Some("model.title".into());
        let mut after = title.clone();
        after.bind = Some("model.document".into());
        let row = laid_out(
            NodeKind::Row,
            &[("gap", "0"), ("padding", "0")],
            vec![title, after],
        );
        let mut s = screen(row);
        s.units = Units::Dp;
        let values =
            |bind: &str| (bind == "model.title").then(|| Bound::Text("circuit 02ad50e7".into()));
        let laid = layout_gui_with(
            &s,
            &m,
            &key_text,
            &values,
            &Theme::vanilla(),
            (400, 200),
            1.0,
        );
        let (w, _) = screen_fonts::measure("test:mono", 12.0, "circuit 02ad50e7").unwrap();
        assert_eq!(laid.exact[1][2], w.ceil());
        assert_eq!(
            laid.exact[2][0] - laid.exact[1][0],
            w.ceil(),
            "the next label starts after it"
        );
    }

    /// A label's `{arg}` is the value its bind reads, a string or a number; an unknown one is `?`.
    #[test]
    fn declared_screen_label_args_fill_the_translation_from_binds() {
        let mut n = label("terminal.pos");
        n.args = [
            ("line".to_owned(), "t:editor.line".to_owned()),
            ("col".to_owned(), "t:editor.col".to_owned()),
            ("lang".to_owned(), "t:editor.lang".to_owned()),
        ]
        .into();
        let translate = |_: &str| "Ln {line}, Col {col} {lang}".to_owned();
        let values = |bind: &str| match bind {
            "t:editor.line" => Some(Bound::Number(11.0)),
            "t:editor.lang" => Some(Bound::Text("{col}".into())),
            _ => None,
        };
        // A value that reads like another arg is shown as it is, not filled again.
        assert_eq!(label_string(&n, &translate, &values), "Ln 11, Col ? {col}");
    }

    /// A label with args is laid out as wide as the text it shows, not as its template.
    #[test]
    fn a_label_with_args_is_laid_out_as_wide_as_its_values() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut n = label("Ln {line}, Col {col}");
        n.args = [
            ("line".to_owned(), "cursor_line".to_owned()),
            ("col".to_owned(), "cursor_col".to_owned()),
        ]
        .into();
        let s = screen(node(NodeKind::Row, None, None, None, vec![n]));
        let values = |bind: &str| (bind == "cursor_line").then_some(Bound::Number(201.0));
        let laid = layout_with(&s, &m, &key_text, &values, &Theme::vanilla(), (320, 240));
        let shown = m.width(&Text::literal("Ln 201, Col ?".to_owned()));
        assert_eq!(laid.rects()[1].w, shown);
    }

    #[test]
    fn declared_screen_in_dp_is_laid_out_in_dp_and_drawn_in_gui_pixels() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let side =
            |w: &'static str| laid_out(NodeKind::Panel, &[("width", w), ("padding", "0")], vec![]);
        let row = laid_out(
            NodeKind::Row,
            &[
                ("width", "301"),
                ("height", "100"),
                ("align", "stretch"),
                ("gap", "0"),
            ],
            vec![side("101"), side("200")],
        );
        let mut s = screen(row);
        // A window at scale factor 1 under GUI scale 2: one dp is half a GUI pixel, and the
        // 640 by 480 GUI pixels are 1280 by 960 dp.
        s.units = Units::Dp;
        let laid = layout_gui(&s, &m, &key_text, &Theme::vanilla(), (640, 480), 0.5);
        let [row, left, rest] = laid.rects() else {
            panic!("{laid:?}");
        };
        assert_eq!((row.w, row.h), (151, 50), "{row:?}");
        assert_eq!(
            (row.x, row.y),
            (245, 215),
            "centred at (490, 430) dp: {row:?}"
        );
        assert_eq!(left.x + left.w, rest.x, "flush: {left:?} {rest:?}");
        assert_eq!(rest.x + rest.w, row.x + row.w, "{rest:?} {row:?}");
        // A screen in GUI pixels is not scaled.
        s.units = Units::Gui;
        let gui = layout_gui(&s, &m, &key_text, &Theme::vanilla(), (640, 480), 0.5);
        assert_eq!((gui.rects()[0].w, gui.rects()[0].h), (301, 100));
    }

    #[test]
    fn declared_screen_column_children_stack_top_to_bottom() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![label("a"), label("bb"), button("ok", "ui.ok")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let rects = laid.rects();
        assert_eq!(rects.len(), 4);
        for r in &rects[1..] {
            assert!(inside(rects[0], *r), "{r:?} outside {:?}", rects[0]);
        }
        for pair in rects[1..].windows(2) {
            assert!(pair[1].y >= bottom(&pair[0]), "{pair:?}");
        }
    }

    #[test]
    fn declared_screen_row_children_go_left_to_right() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Row,
            None,
            None,
            None,
            vec![button("a", "ui.a"), button("b", "ui.b"), label("c")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let rects = laid.rects();
        assert_eq!(rects.len(), 4);
        for r in &rects[1..] {
            assert!(inside(rects[0], *r), "{r:?} outside {:?}", rects[0]);
        }
        for pair in rects[1..].windows(2) {
            assert!(pair[1].x >= right(&pair[0]), "{pair:?}");
        }
    }

    #[test]
    fn declared_screen_panel_is_its_content_plus_padding() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let s = screen(node(
            NodeKind::Panel,
            None,
            None,
            None,
            vec![label("ui.title")],
        ));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let (panel, child) = (laid.rects()[0], laid.rects()[1]);
        let p = theme.panel.padding;
        assert_eq!(child.w, m.width(&Text::literal("ui.title")));
        assert_eq!(child.h, LINE_H);
        assert_eq!(panel.w, child.w + 2 * p);
        assert_eq!(panel.h, child.h + 2 * p);
        assert_eq!(child.x - panel.x, p);
        assert_eq!(child.y - panel.y, p);
    }

    #[test]
    fn declared_screen_label_draws_its_translated_text() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let s = screen(label("ui.title"));
        let laid = layout(&s, &m, &translated, &theme, (320, 240));
        let out = draw(
            &s,
            &laid,
            &m,
            &translated,
            &no_values,
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert!(out.iter().any(|draw| matches!(
            draw,
            Draw::Text { text, .. } if text.plain() == "T:ui.title"
        )));
    }

    #[test]
    fn declared_screen_bar_fill_follows_its_bound_value() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![node(NodeKind::Bar, None, None, Some("p"), Vec::new())],
        ));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        assert_eq!(laid.rects()[1].w, BAR_W);
        let half = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &value(0.5),
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(fill_widths(&half), vec![BAR_W, BAR_W / 2]);
        let over = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &value(2.0),
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(fill_widths(&over), vec![BAR_W, BAR_W]);
        let unknown = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(fill_widths(&unknown), vec![BAR_W, 0]);
    }

    #[test]
    fn declared_screen_bar_max_scales_the_bound_value() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let mut bar = node(NodeKind::Bar, None, None, Some("p"), Vec::new());
        bar.style.insert("max".into(), StyleValue::Int(100));
        let s = screen(node(NodeKind::Column, None, None, None, vec![bar]));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let at = |v: f64| {
            draw(
                &s,
                &laid,
                &m,
                &key_text,
                &value(v),
                &theme,
                (-1, -1),
                0,
                None,
            )
        };
        assert_eq!(fill_widths(&at(25.0)), vec![BAR_W, BAR_W / 4]);
        assert_eq!(fill_widths(&at(100.0)), vec![BAR_W, BAR_W]);
        assert_eq!(
            fill_widths(&at(400.0)),
            vec![BAR_W, BAR_W],
            "over max is full"
        );
        // A max of 0 is read as 1, so it cannot divide by zero.
        let mut zero = node(NodeKind::Bar, None, None, Some("p"), Vec::new());
        zero.style.insert("max".into(), StyleValue::Int(0));
        let z = screen(node(NodeKind::Column, None, None, None, vec![zero]));
        let laid = layout(&z, &m, &key_text, &theme, (320, 240));
        let full = draw(
            &z,
            &laid,
            &m,
            &key_text,
            &value(1.0),
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(fill_widths(&full), vec![BAR_W, BAR_W]);
    }

    #[test]
    fn declared_screen_click_finds_the_button_under_the_mouse() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![button("ok", "ui.ok"), button("cancel", "ui.cancel")],
        ));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let r = laid.rects()[2];
        assert_eq!(
            click(&s, &laid, (r.x + r.w / 2, r.y + r.h / 2), &[], &no_values),
            Some(Press {
                id: "cancel".to_owned(),
                index: None,
                action: None,
            })
        );
        assert_eq!(click(&s, &laid, (-1, -1), &[], &no_values), None);
    }

    /// A model of two file rows, the second selected.
    fn files_model() -> horizon_core::nbt::Compound {
        use horizon_core::nbt::Tag;
        let row = |name: &str, selected: i8| {
            Tag::Compound(
                [
                    ("name".into(), Tag::String(name.into())),
                    ("selected".into(), Tag::Byte(selected)),
                ]
                .into(),
            )
        };
        [(
            "files".into(),
            Tag::List(vec![row("a.lua", 0), row("b.lua", 1)]),
        )]
        .into()
    }

    /// A clickable list of rows (`file`), each a label and a clickable `close` image, that marks
    /// the selected row with `fill_selected`.
    fn files_screen() -> Screen {
        let mut close = with_style(
            node(NodeKind::Image, Some("close"), None, None, Vec::new()),
            vec![
                ("sprite", StyleValue::Sprite("ruby:close".into())),
                ("width", StyleValue::Length(Length::Units(8))),
                ("height", StyleValue::Length(Length::Units(8))),
            ],
        );
        close.clickable = true;
        let mut row = with_style(
            node(
                NodeKind::Row,
                None,
                None,
                None,
                vec![
                    node(NodeKind::Label, None, None, Some("item.name"), Vec::new()),
                    close,
                ],
            ),
            vec![
                ("width", StyleValue::Length(Length::Units(100))),
                ("fill", StyleValue::Color(0xFF00_0001)),
                ("fill_selected", StyleValue::Color(0xFF00_0002)),
            ],
        );
        row.selected = Some("item.selected".into());
        let mut list = node(
            NodeKind::List,
            Some("file"),
            None,
            Some("model.files"),
            vec![row],
        );
        list.clickable = true;
        screen(node(NodeKind::Column, None, None, None, vec![list]))
    }

    #[test]
    fn declared_screen_a_press_in_a_list_names_the_entry_and_the_innermost_clickable() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let model = files_model();
        let expanded = model::expand(&files_screen(), &model);
        let values = |bind: &str| model::value(&model, bind);
        let laid = layout_with(&expanded.screen, &m, &key_text, &values, &theme, (320, 240));
        // Preorder: column, the list's column, then per entry its row, label and close image.
        let (row1, close1) = (laid.rects()[5], laid.rects()[7]);
        assert_eq!(
            click(
                &expanded.screen,
                &laid,
                (row1.x + 1, row1.y + 1),
                &expanded.entries,
                &values,
            ),
            Some(Press {
                id: "file".to_owned(),
                index: Some(1),
                action: None,
            })
        );
        assert_eq!(
            click(
                &expanded.screen,
                &laid,
                (close1.x + 1, close1.y + 1),
                &expanded.entries,
                &values,
            ),
            Some(Press {
                id: "close".to_owned(),
                index: Some(1),
                action: None,
            })
        );
    }

    /// A clickable child that draws past a `clip` panel is only pressed where the panel shows it.
    #[test]
    fn declared_screen_a_press_outside_a_clip_misses() {
        use NodeKind::Panel;
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut child = laid_out(
            Panel,
            &[("width", "80"), ("height", "80"), ("padding", "0")],
            vec![],
        );
        child.id = Some("inside".into());
        child.clickable = true;
        let frame = laid_out(
            Panel,
            &[
                ("width", "40"),
                ("height", "40"),
                ("padding", "0"),
                ("clip", "true"),
            ],
            vec![child],
        );
        let screen = screen(frame);
        let laid = layout(&screen, &m, &key_text, &Theme::vanilla(), (100, 100));
        let clip = laid.rects()[0];
        let child_rect = laid.rects()[1];
        assert!(
            child_rect.w > clip.w || child_rect.h > clip.h,
            "the child must overflow the clip for this check: clip={clip:?} child={child_rect:?}"
        );
        assert_eq!(
            click(&screen, &laid, (clip.x + 1, clip.y + 1), &[], &no_values),
            Some(Press {
                id: "inside".to_owned(),
                index: None,
                action: None,
            }),
            "inside the clip hits"
        );
        assert_eq!(
            click(
                &screen,
                &laid,
                (clip.x + clip.w + 5, clip.y + 5),
                &[],
                &no_values,
            ),
            None,
            "past the clip does not hit, even where the child's laid rect reaches"
        );
    }

    #[test]
    fn declared_screen_a_selected_row_draws_its_selected_fill() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let model = files_model();
        let expanded = model::expand(&files_screen(), &model);
        let values = |bind: &str| model::value(&model, bind);
        let laid = layout_with(&expanded.screen, &m, &key_text, &values, &theme, (320, 240));
        let fills: Vec<u32> = draw(
            &expanded.screen,
            &laid,
            &m,
            &key_text,
            &values,
            &theme,
            (-1, -1),
            0,
            None,
        )
        .into_iter()
        .filter_map(|d| match d {
            Draw::Look(Look::Shape { fill, .. }) => Some(fill),
            _ => None,
        })
        .collect();
        assert_eq!(
            fills,
            vec![0xFF00_0001, 0xFF00_0002],
            "a.lua plain, b.lua selected"
        );
    }

    #[test]
    fn declared_screen_deep_tree_lays_out_and_draws() {
        // 15 containers, 16 levels deep, and 241 labels at the bottom: 256 nodes in all.
        let mut tree = node(
            NodeKind::Column,
            None,
            None,
            None,
            (0..241).map(|i| label(&format!("ui.n{i}"))).collect(),
        );
        for _ in 0..14 {
            tree = node(NodeKind::Panel, None, None, None, vec![tree]);
        }
        fn count(n: &Node) -> usize {
            1 + n.children.iter().map(count).sum::<usize>()
        }
        let s = screen(tree);
        assert_eq!(count(&s.root), 256);
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let laid = layout(&s, &m, &translated, &theme, (320, 240));
        assert_eq!(laid.rects().len(), 256);
        let out = draw(
            &s,
            &laid,
            &m,
            &translated,
            &no_values,
            &theme,
            (0, 0),
            0,
            None,
        );
        assert!(!out.is_empty());
    }

    #[test]
    fn declared_screen_vanilla_numbers_are_unchanged() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Panel,
            None,
            None,
            None,
            vec![button("ok", "ui.ok")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let (panel, btn) = (laid.rects()[0], laid.rects()[1]);
        assert_eq!((panel.w, panel.h), (60 + 12, 20 + 12));
        assert_eq!((btn.w, btn.h), (60, 20));
        assert_eq!((btn.x - panel.x, btn.y - panel.y), (6, 6));
    }

    #[test]
    fn declared_screen_horizon_draws_its_own_colours() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::horizon();
        let s = screen(node(
            NodeKind::Panel,
            None,
            None,
            None,
            vec![button("ok", "ui.ok")],
        ));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let out = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(
            fill_colors(&out),
            vec![
                0xFF2B_2244u32 as i32, // panel border
                0xFFF8_F6FDu32 as i32, // panel fill
                0xFF3A_2694u32 as i32, // button border
                0xFF5B_3FD6u32 as i32, // button fill
            ]
        );
    }

    #[test]
    fn declared_screen_node_style_overrides_the_theme() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let plain = screen(node(
            NodeKind::Panel,
            None,
            None,
            None,
            vec![label("ui.title")],
        ));
        let overridden = screen(with_style(
            node(NodeKind::Panel, None, None, None, vec![label("ui.title")]),
            vec![
                ("padding", StyleValue::Int(10)),
                ("fill", StyleValue::Color(0xFF33_6699u32)),
            ],
        ));
        let base = layout(&plain, &m, &key_text, &theme, (320, 240)).rects()[0];
        let laid = layout(&overridden, &m, &key_text, &theme, (320, 240));
        let r = laid.rects()[0];
        assert_eq!((r.w, r.h), (base.w + 8, base.h + 8));
        let out = draw(
            &overridden,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (-1, -1),
            0,
            None,
        );
        let fills = fill_colors(&out);
        assert!(fills.contains(&(0xFF33_6699u32 as i32)), "{fills:x?}");
        assert!(!fills.contains(&theme.panel.fill), "{fills:x?}");
    }

    #[test]
    fn declared_screen_builtin_themes_resolve() {
        assert_eq!(resolve("minecraft:vanilla", &[]), Ok(Theme::vanilla()));
        assert_eq!(resolve("horizon:default", &[]), Ok(Theme::horizon()));
    }

    #[test]
    fn declared_screen_mod_theme_overrides_one_value_over_vanilla() {
        let defs = [def(
            "ruby:dark",
            Some("minecraft:vanilla"),
            &[("label.color", StyleValue::Color(0xFFFF_0000))],
        )];
        let mut want = Theme::vanilla();
        want.label.color = 0xFFFF_0000u32 as i32;
        assert_eq!(resolve("ruby:dark", &defs), Ok(want));
    }

    #[test]
    fn declared_screen_theme_without_parent_builds_on_vanilla() {
        let defs = [def(
            "ruby:plain",
            None,
            &[("bar.fill", StyleValue::Color(0xFF00_00FF))],
        )];
        let mut want = Theme::vanilla();
        want.bar.fill = 0xFF00_00FFu32 as i32;
        assert_eq!(resolve("ruby:plain", &defs), Ok(want));
    }

    #[test]
    fn declared_screen_unknown_theme_is_an_error() {
        let err = resolve("ruby:missing", &[]).unwrap_err();
        assert!(err.contains("ruby:missing"), "{err}");
    }

    #[test]
    fn declared_screen_theme_cycle_is_an_error() {
        let defs = [
            def("ruby:a", Some("ruby:b"), &[]),
            def("ruby:b", Some("ruby:a"), &[]),
        ];
        assert!(resolve("ruby:a", &defs).is_err());
    }

    #[test]
    fn declared_screen_theme_chain_is_capped_at_eight() {
        // `n` themes, each building on the next; the last one builds on vanilla.
        let chain = |n: usize| -> Vec<ThemeDef> {
            (0..n)
                .map(|i| {
                    let parent = (i + 1 < n).then(|| format!("ruby:t{}", i + 1));
                    ThemeDef {
                        id: format!("ruby:t{i}"),
                        parent,
                        props: BTreeMap::new(),
                    }
                })
                .collect()
        };
        assert!(resolve("ruby:t0", &chain(8)).is_ok());
        assert!(resolve("ruby:t0", &chain(9)).is_err());
    }

    /// Serialises the tests that touch the process-wide registry.
    static REGISTRY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn registry_screen(id: &str) -> Screen {
        Screen {
            id: id.to_owned(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts: Default::default(),
            root: label("screen.title"),
        }
    }

    #[test]
    fn declared_screen_registry_set_screens_replaces_the_whole_list() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_screens([registry_screen("ruby:a"), registry_screen("ruby:b")]);
        let old_a = registered_screen("ruby:a").unwrap();
        assert!(registered_screen("ruby:b").is_some());

        set_screens([registry_screen("ruby:c")]);
        assert!(registered_screen("ruby:a").is_none());
        assert!(registered_screen("ruby:b").is_none());
        assert_eq!(registered_screen("ruby:c").unwrap().id, "ruby:c");
        assert_eq!(registered_screens().len(), 1);
        // The snapshot taken before the replacement still holds the old screen.
        assert_eq!(old_a.id, "ruby:a");

        set_screens(Vec::<Screen>::new());
    }

    #[test]
    fn declared_screen_registry_set_themes_replaces_the_whole_list() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_themes([def("ruby:a", None, &[]), def("ruby:b", None, &[])]);
        let old_a = registered_theme("ruby:a").unwrap();
        assert!(registered_theme("ruby:b").is_some());

        set_themes([def("ruby:c", None, &[])]);
        assert!(registered_theme("ruby:a").is_none());
        assert!(registered_theme("ruby:b").is_none());
        assert_eq!(registered_theme("ruby:c").unwrap().id, "ruby:c");
        assert_eq!(registered_themes().len(), 1);
        // The snapshot taken before the replacement still holds the old theme.
        assert_eq!(old_a.id, "ruby:a");

        set_themes(Vec::<ThemeDef>::new());
    }

    #[test]
    fn declared_screen_registry_resolve_theme_follows_the_registry() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_themes([def(
            "ruby:dark",
            Some("minecraft:vanilla"),
            &[("label.color", StyleValue::Color(0xFFFF_0000))],
        )]);
        let mut want = Theme::vanilla();
        want.label.color = 0xFFFF_0000u32 as i32;
        assert_eq!(resolve_theme("ruby:dark"), Ok(want));

        set_themes(Vec::<ThemeDef>::new());
        let err = resolve_theme("ruby:dark").unwrap_err();
        assert!(err.contains("unknown theme ruby:dark"), "{err}");
    }

    #[test]
    fn declared_screen_sprite_button_draws_the_hover_sprite() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let mut theme = Theme::vanilla();
        theme.apply(
            "button",
            "sprite",
            &StyleValue::Sprite("ruby:btn".to_owned()),
        );
        theme.apply(
            "button",
            "sprite_hover",
            &StyleValue::Sprite("ruby:btn_hover".to_owned()),
        );
        let s = screen(button("ok", "ui.ok"));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let r = laid.rects()[0];
        let idle = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(sprites(&idle), vec!["ruby:btn".to_owned()]);
        let hover = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (r.x, r.y),
            0,
            None,
        );
        assert_eq!(sprites(&hover), vec!["ruby:btn_hover".to_owned()]);
    }

    #[test]
    fn declared_screen_fill_button_draws_the_hover_fill() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::horizon();
        let s = screen(button("ok", "ui.ok"));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let r = laid.rects()[0];
        let idle = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (-1, -1),
            0,
            None,
        );
        assert_eq!(
            fill_colors(&idle),
            vec![0xFF3A_2694u32 as i32, 0xFF5B_3FD6u32 as i32]
        );
        let hover = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (r.x, r.y),
            0,
            None,
        );
        assert_eq!(
            fill_colors(&hover),
            vec![0xFF3A_2694u32 as i32, 0xFF80_69EFu32 as i32]
        );
    }

    fn text_field(id: &str) -> Node {
        node(NodeKind::TextField, Some(id), None, None, Vec::new())
    }

    #[test]
    fn declared_screen_text_field_vanilla_size() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![text_field("name")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        assert_eq!((laid.rects()[1].w, laid.rects()[1].h), (120, 20));
    }

    #[test]
    fn declared_screen_text_field_horizon_size() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![text_field("name")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::horizon(), (320, 240));
        assert_eq!((laid.rects()[1].w, laid.rects()[1].h), (140, 20));
    }

    #[test]
    fn declared_screen_text_field_node_style_overrides_the_width() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(with_style(
            text_field("name"),
            vec![("width", StyleValue::Int(200))],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        assert_eq!((laid.rects()[0].w, laid.rects()[0].h), (200, 20));
    }

    #[test]
    fn declared_screen_text_field_draws_its_box_and_no_text() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let theme = Theme::vanilla();
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![text_field("a"), text_field("b")],
        ));
        let laid = layout(&s, &m, &key_text, &theme, (320, 240));
        let out = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &theme,
            (-1, -1),
            0,
            Some("b"),
        );
        // Each box: its border over the whole rect, then the fill inset by one pixel.
        assert_eq!(fill_widths(&out), vec![120, 118, 120, 118]);
        assert_eq!(
            fill_colors(&out),
            vec![
                0xFFA0_A0A0u32 as i32, // a, unfocused border
                0xFF00_0000u32 as i32, // a fill
                0xFFFF_FFFFu32 as i32, // b, focused border
                0xFF00_0000u32 as i32, // b fill
            ]
        );
        assert!(!out.iter().any(|draw| matches!(draw, Draw::Text { .. })));
    }

    #[test]
    fn declared_screen_text_field_rects_list_fields_in_preorder() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![
                text_field("a"),
                label("ui.x"),
                node(NodeKind::Panel, None, None, None, vec![text_field("b")]),
            ],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let r = laid.rects();
        assert_eq!(
            field_rects(&s, &laid, &no_values),
            vec![("a".to_owned(), r[1]), ("b".to_owned(), r[4])]
        );
    }

    #[test]
    fn declared_screen_text_field_hit_test_finds_the_field_under_the_mouse() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::Column,
            None,
            None,
            None,
            vec![text_field("a"), text_field("b")],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let (a, b) = (laid.rects()[1], laid.rects()[2]);
        let centre = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        assert_eq!(
            field_at(&s, &laid, centre(a), &no_values),
            Some("a".to_owned())
        );
        assert_eq!(
            field_at(&s, &laid, centre(b), &no_values),
            Some("b".to_owned())
        );
        assert_eq!(field_at(&s, &laid, (-1, -1), &no_values), None);
    }

    fn item_slot(slot: u16) -> Node {
        let mut n = node(NodeKind::ItemSlot, None, None, None, Vec::new());
        n.slot = Some(slot);
        n
    }

    #[test]
    fn declared_screen_menu_layout_places_slots_and_inventory_relative_to_the_root() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        // Vanilla's panel: padding 6, gap 4. The row is 18 + 4 + 18 = 40 wide, so it is centred in the
        // panel's inner 162 px: 6 + (162 - 40) / 2 = 67. Slot 1 is first in the row, slot 0 second.
        // The inventory is 162 x 76, so it starts at the panel's padding: (6, 6 + 18 + 4).
        let s = screen(node(
            NodeKind::Panel,
            None,
            None,
            None,
            vec![
                node(
                    NodeKind::Row,
                    None,
                    None,
                    None,
                    vec![item_slot(1), item_slot(0)],
                ),
                node(NodeKind::PlayerInventory, None, None, None, Vec::new()),
            ],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (400, 300));
        let menu = menu_layout(&s, &laid, 3);
        // The panel is 162 + 12 = 174 wide and 18 + 4 + 76 + 12 = 110 tall.
        assert_eq!((menu.width, menu.height), (174.0, 110.0));
        assert_eq!(menu.slots[1], Some([68.0, 7.0]));
        assert_eq!(menu.slots[0], Some([90.0, 7.0]));
        assert_eq!(menu.slots[2], None);
        assert_eq!((menu.inventory_x, menu.inventory_y), (7.0, 29.0));
        assert!(menu.own_background);
        assert!(menu.own_labels);
    }

    #[test]
    fn declared_screen_menu_layout_uses_vanilla_inventory_without_one() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(item_slot(0));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let menu = menu_layout(&s, &laid, 1);
        assert_eq!(menu.slots, vec![Some([1.0, 1.0])]);
        assert_eq!((menu.inventory_x, menu.inventory_y), (8.0, 84.0));
    }

    #[test]
    fn declared_screen_item_slot_draws_its_frame_in_the_theme_colour() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(with_style(
            item_slot(0),
            vec![("fill", StyleValue::Color(0xFFFF_0000))],
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let r = laid.rects()[0];
        let out = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &Theme::vanilla(),
            (-1, -1),
            0,
            None,
        );
        // Vanilla's border 0xFF373737, then the node's own fill 0xFFFF0000 inset 1 px.
        assert_eq!(
            out,
            vec![
                Draw::Fill {
                    x0: r.x,
                    y0: r.y,
                    x1: r.x + 18,
                    y1: r.y + 18,
                    color: 0xFF37_3737u32 as i32,
                },
                Draw::Fill {
                    x0: r.x + 1,
                    y0: r.y + 1,
                    x1: r.x + 17,
                    y1: r.y + 17,
                    color: 0xFFFF_0000u32 as i32,
                },
            ]
        );
    }

    #[test]
    fn declared_screen_player_inventory_draws_36_frames_with_the_hotbar_58_px_down() {
        let atlas = atlas();
        let m = Measure(&atlas.font);
        let s = screen(node(
            NodeKind::PlayerInventory,
            None,
            None,
            None,
            Vec::new(),
        ));
        let laid = layout(&s, &m, &key_text, &Theme::vanilla(), (320, 240));
        let r = laid.rects()[0];
        assert_eq!((r.w, r.h), (162, 76));
        let out = draw(
            &s,
            &laid,
            &m,
            &key_text,
            &no_values,
            &Theme::vanilla(),
            (-1, -1),
            0,
            None,
        );
        let border = 0xFF37_3737u32 as i32;
        let frames: Vec<&Draw> = out
            .iter()
            .filter(|d| matches!(d, Draw::Fill { color, .. } if *color == border))
            .collect();
        assert_eq!(frames.len(), 36);
        // The first hotbar frame is the 28th: 3 rows of 18 px plus the 4 px gap = 58 px below the first row.
        assert_eq!(
            frames[27],
            &Draw::Fill {
                x0: r.x,
                y0: r.y + 58,
                x1: r.x + 18,
                y1: r.y + 76,
                color: border,
            }
        );
    }
}
