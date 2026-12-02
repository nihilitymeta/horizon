//! A mod-declared UI screen ([`horizon_mod_package::content::Screen`]) turned into data: [`layout`]
//! places every node, [`draw`] gives the GUI calls that paint it and [`click`] finds the button
//! under the mouse. Nothing here reaches the game or the renderer. Rects are in the screen's own
//! pixels, and the root is centred in the area it is laid out in. Every colour and spacing comes
//! from [`Theme`]; the sizes of the controls are fixed here.

use crate::{
    screen_draw::{self as d, Draw, Measure},
    text::Text,
};
use horizon_mod_package::content::{Node, NodeKind, Screen};

/// The height of a line of text, as the font draws it.
const LINE_H: i32 = 9;
/// A button is this tall, and at least this wide, with its label padded on both sides.
const BUTTON_H: i32 = 20;
const BUTTON_MIN_W: i32 = 60;
const BUTTON_TEXT_PAD: i32 = 16;
/// A bar is this wide and tall.
const BAR_W: i32 = 100;
const BAR_H: i32 = 8;
/// A label that shows a bound value has this width, whatever the value is.
const BOUND_LABEL_W: i32 = 40;

/// The look of a screen: colours, the gap between siblings and the padding inside a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub panel_fill: i32,
    pub panel_border: i32,
    pub text_color: i32,
    pub text_shadow: bool,
    pub bar_back: i32,
    pub bar_fill: i32,
    pub gap: i32,
    pub padding: i32,
}

impl Theme {
    /// The vanilla look: a dark translucent panel, white shadowed text and green bars.
    pub fn vanilla() -> Self {
        Self {
            panel_fill: 0xC010_1010u32 as i32,
            panel_border: 0xFF00_0000u32 as i32,
            text_color: 0xFFFF_FFFFu32 as i32,
            text_shadow: true,
            bar_back: 0xFF40_4040u32 as i32,
            bar_fill: 0xFF55_FF55u32 as i32,
            gap: 4,
            padding: 6,
        }
    }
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    rects: Vec<Rect>,
}

impl Laid {
    /// The rects in preorder, the root first.
    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }
}

/// A node's size, with the sizes of its children in order.
struct Sized {
    w: i32,
    h: i32,
    children: Vec<Sized>,
}

/// Lays out `screen` in `area` (width, height). A label with a key shows its translation, a
/// label with only a bound value is 40 wide, and a button is as wide as its label plus room
/// around it. Columns and panels stack their children top to bottom, rows lay them out left to
/// right, and every child is centred across the container's width or height.
pub fn layout(
    screen: &Screen,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    theme: &Theme,
    area: (i32, i32),
) -> Laid {
    let sized = size(&screen.root, m, translate, theme);
    let x = area.0.saturating_sub(sized.w) / 2;
    let y = area.1.saturating_sub(sized.h) / 2;
    let mut rects = Vec::new();
    place(&screen.root, &sized, x, y, theme, &mut rects);
    Laid { rects }
}

fn size(node: &Node, m: &Measure, translate: &dyn Fn(&str) -> String, theme: &Theme) -> Sized {
    let children: Vec<Sized> = node
        .children
        .iter()
        .map(|c| size(c, m, translate, theme))
        .collect();
    let (w, h) = match node.kind {
        NodeKind::Panel => {
            let (w, h) = stack_down(&children, theme.gap);
            let pad = theme.padding.saturating_mul(2);
            (w.saturating_add(pad), h.saturating_add(pad))
        }
        NodeKind::Column => stack_down(&children, theme.gap),
        NodeKind::Row => stack_across(&children, theme.gap),
        NodeKind::Label => (label_width(node, m, translate), LINE_H),
        NodeKind::Button => (button_width(node, m, translate), BUTTON_H),
        NodeKind::Bar => (BAR_W, BAR_H),
    };
    Sized { w, h, children }
}

/// The size of children stacked top to bottom with `gap` between them.
fn stack_down(children: &[Sized], gap: i32) -> (i32, i32) {
    let w = children.iter().map(|c| c.w).max().unwrap_or(0);
    let h = children.iter().fold(0i32, |h, c| h.saturating_add(c.h));
    (w, h.saturating_add(gaps(children.len(), gap)))
}

/// The size of children laid out left to right with `gap` between them.
fn stack_across(children: &[Sized], gap: i32) -> (i32, i32) {
    let w = children.iter().fold(0i32, |w, c| w.saturating_add(c.w));
    let h = children.iter().map(|c| c.h).max().unwrap_or(0);
    (w.saturating_add(gaps(children.len(), gap)), h)
}

/// The room taken by the gaps between `n` children.
fn gaps(n: usize, gap: i32) -> i32 {
    let count = i32::try_from(n.saturating_sub(1)).unwrap_or(i32::MAX);
    gap.saturating_mul(count)
}

/// Writes the rect of `node`, then those of its children, at the origin `(x, y)`. Only
/// containers place their children; a leaf's children sit at its origin.
fn place(node: &Node, s: &Sized, x: i32, y: i32, theme: &Theme, out: &mut Vec<Rect>) {
    out.push(Rect {
        x,
        y,
        w: s.w,
        h: s.h,
    });
    match node.kind {
        NodeKind::Panel | NodeKind::Column => {
            let (ix, iy, iw) = if node.kind == NodeKind::Panel {
                let pad = theme.padding;
                (
                    x.saturating_add(pad),
                    y.saturating_add(pad),
                    s.w.saturating_sub(pad.saturating_mul(2)),
                )
            } else {
                (x, y, s.w)
            };
            let mut cy = iy;
            for (child, cs) in node.children.iter().zip(&s.children) {
                let cx = ix.saturating_add(iw.saturating_sub(cs.w) / 2);
                place(child, cs, cx, cy, theme, out);
                cy = cy.saturating_add(cs.h).saturating_add(theme.gap);
            }
        }
        NodeKind::Row => {
            let mut cx = x;
            for (child, cs) in node.children.iter().zip(&s.children) {
                let cy = y.saturating_add(s.h.saturating_sub(cs.h) / 2);
                place(child, cs, cx, cy, theme, out);
                cx = cx.saturating_add(cs.w).saturating_add(theme.gap);
            }
        }
        NodeKind::Label | NodeKind::Button | NodeKind::Bar => {
            for (child, cs) in node.children.iter().zip(&s.children) {
                place(child, cs, x, y, theme, out);
            }
        }
    }
}

fn label_width(node: &Node, m: &Measure, translate: &dyn Fn(&str) -> String) -> i32 {
    match (&node.text, &node.bind) {
        (Some(key), _) => m.width(&Text::literal(translate(key))),
        (None, Some(_)) => BOUND_LABEL_W,
        (None, None) => 0,
    }
}

fn button_label(node: &Node, translate: &dyn Fn(&str) -> String) -> String {
    node.text.as_deref().map(translate).unwrap_or_default()
}

fn button_width(node: &Node, m: &Measure, translate: &dyn Fn(&str) -> String) -> i32 {
    let text = m.width(&Text::literal(button_label(node, translate)));
    BUTTON_MIN_W.max(text.saturating_add(BUTTON_TEXT_PAD))
}

/// The text a label shows: its translation, else its bound value as a plain number, or `?`
/// when the value is not known.
fn label_string(
    node: &Node,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<f64>,
) -> String {
    match (&node.text, &node.bind) {
        (Some(key), _) => translate(key),
        (None, Some(bind)) => match values(bind) {
            Some(v) => format!("{v}"),
            None => "?".to_owned(),
        },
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

/// The GUI calls that paint `screen` at `laid`. A button is highlighted when the mouse is over
/// it; a bar shows its bound value as a fraction from 0 to 1 (an unknown value is empty).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    screen: &Screen,
    laid: &Laid,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
    values: &dyn Fn(&str) -> Option<f64>,
    theme: &Theme,
    mouse: (i32, i32),
    now_ms: i64,
) -> Vec<Draw> {
    let mut out = Vec::new();
    for (node, r) in preorder(&screen.root).into_iter().zip(&laid.rects) {
        match node.kind {
            NodeKind::Panel => {
                d::fill(&mut out, r.x, r.y, right(r), bottom(r), theme.panel_border);
                d::fill(
                    &mut out,
                    r.x.saturating_add(1),
                    r.y.saturating_add(1),
                    right(r).saturating_sub(1),
                    bottom(r).saturating_sub(1),
                    theme.panel_fill,
                );
            }
            NodeKind::Label => d::text(
                &mut out,
                Text::literal(label_string(node, translate, values)),
                r.x,
                r.y,
                theme.text_color,
                theme.text_shadow,
            ),
            NodeKind::Button => {
                let label = Text::literal(button_label(node, translate));
                d::button(
                    &mut out,
                    m,
                    &label,
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    true,
                    contains(r, mouse),
                    now_ms,
                );
            }
            NodeKind::Bar => {
                let frac = node
                    .bind
                    .as_deref()
                    .and_then(values)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let fill_w = ((r.w as f64) * frac) as i32;
                d::fill(&mut out, r.x, r.y, right(r), bottom(r), theme.bar_back);
                d::fill(
                    &mut out,
                    r.x,
                    r.y,
                    r.x.saturating_add(fill_w),
                    bottom(r),
                    theme.bar_fill,
                );
            }
            NodeKind::Row | NodeKind::Column => {}
        }
    }
    out
}

/// The id of the button under `mouse`, if one is. When buttons overlap, the one drawn last
/// wins. A button without an id gives `None`.
pub fn click(screen: &Screen, laid: &Laid, mouse: (i32, i32)) -> Option<String> {
    preorder(&screen.root)
        .into_iter()
        .zip(&laid.rects)
        .rev()
        .find(|(node, r)| node.kind == NodeKind::Button && contains(r, mouse))
        .and_then(|(node, _)| node.id.clone())
}

/// The screens of the loaded mods, set once at startup (a change needs a restart, as menu types do).
static SCREENS: std::sync::OnceLock<Vec<Screen>> = std::sync::OnceLock::new();

/// Registers the content mods' screens, a list set once per process (false when it already was).
pub fn register_screens(screens: impl IntoIterator<Item = Screen>) -> bool {
    if SCREENS.get().is_some() {
        return false;
    }
    SCREENS.set(screens.into_iter().collect()).is_ok()
}

/// The registered screens, in registry order.
pub fn registered_screens() -> &'static [Screen] {
    SCREENS.get().map_or(&[], Vec::as_slice)
}

/// The registered screen with the id `<namespace>:<name>`.
pub fn registered_screen(id: &str) -> Option<&'static Screen> {
    registered_screens().iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::HudAtlas;
    use std::path::PathBuf;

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
            children,
        }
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
            root,
        }
    }

    fn key_text(key: &str) -> String {
        key.to_owned()
    }

    fn translated(key: &str) -> String {
        format!("T:{key}")
    }

    fn no_values(_: &str) -> Option<f64> {
        None
    }

    fn value(v: f64) -> impl Fn(&str) -> Option<f64> {
        move |key: &str| (key == "p").then_some(v)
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
        let p = theme.padding;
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
        let out = draw(&s, &laid, &m, &translated, &no_values, &theme, (-1, -1), 0);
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
        let half = draw(&s, &laid, &m, &key_text, &value(0.5), &theme, (-1, -1), 0);
        assert_eq!(fill_widths(&half), vec![BAR_W, BAR_W / 2]);
        let over = draw(&s, &laid, &m, &key_text, &value(2.0), &theme, (-1, -1), 0);
        assert_eq!(fill_widths(&over), vec![BAR_W, BAR_W]);
        let unknown = draw(&s, &laid, &m, &key_text, &no_values, &theme, (-1, -1), 0);
        assert_eq!(fill_widths(&unknown), vec![BAR_W, 0]);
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
            click(&s, &laid, (r.x + r.w / 2, r.y + r.h / 2)),
            Some("cancel".to_owned())
        );
        assert_eq!(click(&s, &laid, (-1, -1)), None);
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
        let out = draw(&s, &laid, &m, &translated, &no_values, &theme, (0, 0), 0);
        assert!(!out.is_empty());
    }
}
