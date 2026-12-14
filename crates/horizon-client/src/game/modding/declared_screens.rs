//! A mod-declared UI screen (`data/<ns>/horizon/screen/*.json|xml`, docs/event-horizon/design-ui-screens.md)
//! on the window. It rides on the native mod screen's life (`Screen::Mod`: over the world, Escape closes
//! it, it does not pause), owned by the reserved name [`DECLARED_SCREEN_OWNER`]; the layout, drawing and
//! hit test are `horizon_client::declared_screen`, which touch nothing of the game. Its look is a theme,
//! resolved once when the screen opens. A text field's editing state (the value, the caret) is a
//! `screen_draw::TextField` kept here; the themed box is drawn by the module, the text and caret by the widget.
//! The server's model for the screen (`horizon:ui_screen` Model patches) is kept here too: `model.` binds
//! read it, its lists are expanded into the screen that is laid out, and an editor bound to it follows it.

use super::{
    Game,
    part_scales::{synced_number, synced_text},
};
use crate::game::Screen;
use horizon_client::{
    declared_screen::{self, Rect, Theme, model},
    hud::HudBatch,
    screen_draw::{Measure, TextField},
    text::Text,
};
use horizon_core::nbt::Compound;
use horizon_mod_package::content::{
    Chord, Node, NodeKind, Screen as ContentScreen, style::StyleValue,
};
use horizon_mod_runtime::attachments::Holder;
use std::{collections::HashMap, sync::Arc, time::Instant};
use winit::keyboard::KeyCode;

#[path = "declared_screens/editors.rs"]
mod editors;

/// The name a declared screen opens under as the owner of `Screen::Mod`; no mod has this id.
pub(in crate::game) const DECLARED_SCREEN_OWNER: &str = "horizon:declared_screen";

/// The theme a screen without one is drawn with.
const DEFAULT_THEME: &str = "minecraft:vanilla";

/// The most characters a text field takes when its screen file sets no `max_length`.
const DEFAULT_FIELD_CHARS: usize = 32;

/// A declared screen being shown, with the theme it was opened with and its text fields.
pub(in crate::game) struct DeclaredOpen {
    /// The screen as it is laid out and drawn: `declared` with its lists expanded against `model`.
    screen: Arc<ContentScreen>,
    /// The registered screen file.
    declared: Arc<ContentScreen>,
    /// The model the server sent, empty until its first patch.
    model: Compound,
    /// For each node of `screen` in preorder, the index of the list entry it repeats in.
    entries: Vec<Option<u32>>,
    /// The id of the theme it was opened with (`screen-reload` resolves it again).
    theme_id: String,
    theme: Theme,
    /// Each text field's editing state, by the field's id.
    fields: HashMap<String, TextField>,
    /// Each code editor's text, by the editor's id.
    editors: HashMap<String, editors::Editor>,
    /// The text field or code editor that takes typing, by id.
    focus: Option<String>,
    focus_since: Instant,
}

/// `declared` with its lists expanded against `model`, and each node's list entry; a screen without
/// lists is shown as it is.
fn shown(
    declared: &Arc<ContentScreen>,
    model: &Compound,
) -> (Arc<ContentScreen>, Vec<Option<u32>>) {
    fn has_list(node: &Node) -> bool {
        node.kind == NodeKind::List || node.children.iter().any(has_list)
    }
    if !has_list(&declared.root) {
        return (Arc::clone(declared), Vec::new());
    }
    let expanded = model::expand(declared, model);
    (Arc::new(expanded.screen), expanded.entries)
}

/// The text fields under `node`, in preorder.
fn collect_fields<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    if node.kind == NodeKind::TextField {
        out.push(node);
    }
    for child in &node.children {
        collect_fields(child, out);
    }
}

/// Every node of the tree in preorder, the root first.
fn preorder<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    out.push(node);
    for child in &node.children {
        preorder(child, out);
    }
}

/// The id of the code editor or text field the screen opens focused (`autofocus`), if one has it.
fn autofocus_id(screen: &ContentScreen) -> Option<String> {
    let mut nodes = Vec::new();
    preorder(&screen.root, &mut nodes);
    nodes
        .into_iter()
        .find(|node| {
            node.autofocus && matches!(node.kind, NodeKind::CodeEditor | NodeKind::TextField)
        })
        .and_then(|node| node.id.clone())
}

/// What a declared shortcut does when its chord is pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ShortcutRoute {
    /// A built-in action on the focused editor (`save`, `cut_line`).
    Editor(&'static str),
    /// Any other action id, delivered to the screen's mod as a `ui_screen_action` button.
    Action(String),
}

/// The name a key has in a shortcut chord.
fn chord_key_name(key: KeyCode) -> Option<&'static str> {
    use KeyCode::*;
    Some(match key {
        KeyA => "a",
        KeyB => "b",
        KeyC => "c",
        KeyD => "d",
        KeyE => "e",
        KeyF => "f",
        KeyG => "g",
        KeyH => "h",
        KeyI => "i",
        KeyJ => "j",
        KeyK => "k",
        KeyL => "l",
        KeyM => "m",
        KeyN => "n",
        KeyO => "o",
        KeyP => "p",
        KeyQ => "q",
        KeyR => "r",
        KeyS => "s",
        KeyT => "t",
        KeyU => "u",
        KeyV => "v",
        KeyW => "w",
        KeyX => "x",
        KeyY => "y",
        KeyZ => "z",
        Digit0 => "0",
        Digit1 => "1",
        Digit2 => "2",
        Digit3 => "3",
        Digit4 => "4",
        Digit5 => "5",
        Digit6 => "6",
        Digit7 => "7",
        Digit8 => "8",
        Digit9 => "9",
        ArrowUp => "up",
        ArrowDown => "down",
        ArrowLeft => "left",
        ArrowRight => "right",
        Enter | NumpadEnter => "enter",
        Escape => "escape",
        Tab => "tab",
        Space => "space",
        Backspace => "backspace",
        Delete => "delete",
        Home => "home",
        End => "end",
        PageUp => "pageup",
        PageDown => "pagedown",
        Insert => "insert",
        F1 => "f1",
        F2 => "f2",
        F3 => "f3",
        F4 => "f4",
        F5 => "f5",
        F6 => "f6",
        F7 => "f7",
        F8 => "f8",
        F9 => "f9",
        F10 => "f10",
        F11 => "f11",
        F12 => "f12",
        _ => return None,
    })
}

/// The chord a key press names.
fn key_chord(key: KeyCode, ctrl: bool, alt: bool, shift: bool) -> Option<Chord> {
    Some(Chord {
        ctrl,
        alt,
        shift,
        key: chord_key_name(key)?.to_owned(),
    })
}

/// The screen's declared shortcut for this key, if it has one. A `save` or `cut_line` action is
/// the focused editor's built-in; any other id is the mod's.
fn shortcut_route(
    screen: &ContentScreen,
    key: KeyCode,
    ctrl: bool,
    alt: bool,
    shift: bool,
) -> Option<ShortcutRoute> {
    let chord = key_chord(key, ctrl, alt, shift)?;
    let action = screen.shortcuts.get(&chord)?;
    Some(match action.as_str() {
        "save" => ShortcutRoute::Editor("save"),
        "cut_line" => ShortcutRoute::Editor("cut_line"),
        _ => ShortcutRoute::Action(action.clone()),
    })
}

/// A fresh editing state for each text field of `screen`, by id.
fn build_fields(
    screen: &horizon_mod_package::content::Screen,
    theme: &Theme,
) -> HashMap<String, TextField> {
    let mut nodes = Vec::new();
    collect_fields(&screen.root, &mut nodes);
    nodes
        .into_iter()
        .filter_map(|node| {
            let mut field = TextField::new(0, 0, 10, 9);
            field.bordered = false;
            field.text_shadow = false;
            field.max_length = node.max_length.map_or(DEFAULT_FIELD_CHARS, usize::from);
            field.text_color = match node.style.get("color") {
                Some(StyleValue::Color(c)) => *c as i32,
                _ => theme.text_field.color,
            };
            field.hint = node
                .text
                .as_deref()
                .map(|key| Text::literal(horizon_client::lang::get(key)));
            Some((node.id.clone()?, field))
        })
        .collect()
}

/// Where a field's text sits inside its box rect: text height 9, 4 pixels in from the sides.
fn place(field: &mut TextField, rect: &Rect) {
    field.x = rect.x + 4;
    field.y = rect.y + (rect.h - 9) / 2;
    field.width = rect.w - 8;
    field.height = 9;
}

/// The area a declared screen is first laid out in to find its size: large enough for any screen.
const MENU_PROBE_AREA: i32 = 4096;

/// The declared screen that is the layout of content menu `menu` (its `menu` names it): the registered
/// screen with the smallest id when several name it (a warning says so). Returns the screen, its theme
/// and the menu's layout with `slot_count` container slots, the root at the origin. None when no screen
/// names the menu, or its theme does not resolve.
pub(in crate::game) fn declared_menu(
    menu: &str,
    slot_count: usize,
    m: &Measure,
    translate: &dyn Fn(&str) -> String,
) -> Option<(
    Arc<horizon_mod_package::content::Screen>,
    Theme,
    mod_api::Screen,
)> {
    let mut matching: Vec<_> = declared_screen::registered_screens()
        .into_iter()
        .filter(|s| s.menu.as_deref() == Some(menu))
        .collect();
    matching.sort_by(|a, b| a.id.cmp(&b.id));
    let screen = matching.first()?.clone();
    if matching.len() > 1 {
        log::warn!(
            "Horizon: {} screens name the menu {menu}; {} is used",
            matching.len(),
            screen.id
        );
    }
    let theme_id = screen.theme.as_deref().unwrap_or(DEFAULT_THEME);
    let theme = match declared_screen::resolve_theme(theme_id) {
        Ok(theme) => theme,
        Err(why) => {
            log::warn!("Horizon: screen {} for menu {menu}: {why}", screen.id);
            return None;
        }
    };
    let probe = declared_screen::layout(
        &screen,
        m,
        translate,
        &theme,
        (MENU_PROBE_AREA, MENU_PROBE_AREA),
    );
    let root = *probe.rects().first()?;
    let laid = declared_screen::layout(&screen, m, translate, &theme, (root.w, root.h));
    let layout = declared_screen::menu_layout(&screen, &laid, slot_count);
    Some((screen, theme, layout))
}

impl Game<'_> {
    /// Opens the registered screen `id` (`<namespace>:<name>`) over the world, drawn with `theme` (a
    /// theme id) or else the screen's own, or else vanilla's. Errors say why it did not open: no such
    /// screen, no such theme, or another screen is up (or no window, or the title screen).
    pub(in crate::game) fn open_declared_screen(
        &mut self,
        id: &str,
        theme: Option<&str>,
    ) -> Result<(), String> {
        let screen =
            declared_screen::registered_screen(id).ok_or_else(|| format!("no screen {id}"))?;
        let theme_id = theme
            .or(screen.theme.as_deref())
            .unwrap_or(DEFAULT_THEME)
            .to_owned();
        let theme = declared_screen::resolve_theme(&theme_id)?;
        if !self.mod_screen_open(DECLARED_SCREEN_OWNER) {
            return Err("another screen is open, or the world is not showing".to_owned());
        }
        let model = Compound::new();
        let (shown, entries) = shown(&screen, &model);
        let fields = build_fields(&shown, &theme);
        let editors = editors::build(&shown, &theme, &|bind| self.declared_synced_text(bind));
        let focus = autofocus_id(&shown);
        self.declared_screen = Some(DeclaredOpen {
            screen: shown,
            declared: screen,
            model,
            entries,
            theme_id,
            theme,
            fields,
            editors,
            focus,
            focus_since: Instant::now(),
        });
        Ok(())
    }

    /// A `horizon:ui_screen` payload the server sent the window: open a registered screen, or close the
    /// declared one being shown. The window opens only screens it has registered itself.
    pub(in crate::game) fn remote_ui_screen(&mut self, data: &[u8]) {
        use horizon_protocol::ui_screen::{self, Message};
        match ui_screen::decode(data) {
            Ok(Message::Open { screen, theme }) => {
                if let Err(why) = self.open_declared_screen(&screen, theme.as_deref()) {
                    log::debug!("Horizon: the server's screen {screen} did not open: {why}");
                }
            }
            Ok(Message::Close) => self.mod_screen_close(DECLARED_SCREEN_OWNER),
            Ok(Message::Model { patch }) => self.patch_declared_model(patch),
            Ok(Message::SaveResult { save, saved }) => self.declared_save_result(save, saved),
            Err(e) => log::debug!("Horizon: a bad ui screen message: {e}"),
        }
    }

    /// A Model patch for the open screen: its keys replace the model's, the lists are expanded again,
    /// and an editor whose `model.` text or document bind now reads another value loads the new text
    /// (so switching between two empty files still clears the old buffer). A patch with no declared
    /// screen open is dropped.
    fn patch_declared_model(&mut self, patch: Compound) {
        if !self.declared_screen_open() {
            log::debug!("Horizon: a screen model patch with no declared screen open");
            return;
        }
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        let text = |model: &Compound, bind: &str| match model::value(model, bind) {
            Some(declared_screen::Bound::Text(text)) => text,
            _ => String::new(),
        };
        let Some(next) = model::patched(&open.model, patch) else {
            log::debug!("Horizon: refused oversized declared screen model");
            return;
        };
        let mut reloads = Vec::new();
        for (id, bind, document) in editors::model_binds(&open.screen) {
            let Some(now_text) = model::editor_text(&next, &bind) else {
                log::debug!("Horizon: refused invalid editor chunks");
                return;
            };
            let before_text = model::editor_text(&open.model, &bind).unwrap_or_default();
            let document_of = |model| {
                document
                    .as_deref()
                    .map(|key| text(model, key))
                    .unwrap_or_default()
            };
            if editors::model_changed(
                &before_text,
                &document_of(&open.model),
                &now_text,
                &document_of(&next),
            ) {
                reloads.push((id, now_text));
            }
        }
        open.model = next;
        (open.screen, open.entries) = shown(&open.declared, &open.model);
        for (id, text) in reloads {
            if let Some(editor) = open.editors.get_mut(&id) {
                editor.buffer.load(&text);
            }
        }
    }

    /// The declared screen being shown, when `Screen::Mod` is open for one.
    fn open_declared(&self) -> Option<&DeclaredOpen> {
        self.declared_screen.as_ref().filter(|_| {
            self.screen == Screen::Mod && self.mod_screen() == Some(DECLARED_SCREEN_OWNER)
        })
    }

    /// How many GUI pixels one dp covers: the window's scale factor over the GUI scale. A
    /// `"units": "dp"` screen is laid out in dp and drawn at this scale. 1 dp is one physical
    /// pixel without a window.
    /// The open screen laid out in `area` (GUI pixels) as it draws now, a label's `args` filled in
    /// from the values they bind, so clicks, fields and editors land where they are drawn.
    fn declared_laid(&self, open: &DeclaredOpen, area: (i32, i32)) -> declared_screen::Laid {
        self.with_declared_inputs(|m, translate, values| {
            declared_screen::layout_gui_with(
                &open.screen,
                m,
                translate,
                values,
                &open.theme,
                area,
                self.gui_per_dp(),
            )
        })
    }

    fn gui_per_dp(&self) -> f32 {
        let density = self.window.as_ref().map_or(1.0, |w| w.scale_factor()) as f32;
        let size = self
            .renderer
            .as_ref()
            .map_or([1280, 720], |r| [r.config.width, r.config.height]);
        let scale = HudBatch::new(size, self.settings.gui_scale_inputs()).scale;
        density / scale.max(f32::MIN_POSITIVE)
    }

    /// Whether a declared screen is the open one (the click and draw arms ask).
    pub(in crate::game) fn declared_screen_open(&self) -> bool {
        self.open_declared().is_some()
    }

    /// The string a bind (`<namespace>:<name>.<field>`) names in the viewing player's own synced
    /// attachment. A `model.` bind reads nothing here: the model comes after the screen opens.
    fn declared_synced_text(&self, bind: &str) -> Option<String> {
        if bind.starts_with("model.") {
            return None;
        }
        let (attachment, field) = bind.rsplit_once('.')?;
        let remote = self.remote.as_ref()?;
        let own = remote.attachments.get(&Holder::Player(remote.profile()))?;
        synced_text(own, attachment, field)
    }

    /// Whether a declared screen's text field or code editor has the focus, so typing and editing
    /// keys are its.
    pub(in crate::game) fn declared_screen_text_focus(&self) -> bool {
        self.open_declared()
            .is_some_and(|open| open.focus.is_some())
    }

    /// The rects of the open screen's visible text fields at the current GUI size.
    fn declared_field_rects(&self, area: (i32, i32)) -> Vec<(String, Rect)> {
        let Some(open) = self.open_declared() else {
            return Vec::new();
        };
        let laid = self.declared_laid(open, area);
        self.with_declared_inputs(|_, _, values| {
            declared_screen::field_rects(&open.screen, &laid, values)
        })
    }

    /// The measure, the translation and the bound values the declared screens draw with. A bind
    /// (`<namespace>:<name>.<field>`) reads the viewing player's own synced attachment, a `model.`
    /// bind the open screen's model, an `@editor.` bind its editor.
    fn with_declared_inputs<R>(
        &self,
        draw: impl FnOnce(
            &Measure<'_>,
            &dyn Fn(&str) -> String,
            &dyn Fn(&str) -> Option<declared_screen::Bound>,
        ) -> R,
    ) -> R {
        let m = Measure(&self.gui.atlas.font);
        let translate = |key: &str| horizon_client::lang::get(key);
        let own = self
            .remote
            .as_ref()
            .and_then(|remote| remote.attachments.get(&Holder::Player(remote.profile())));
        let values = |bind: &str| -> Option<declared_screen::Bound> {
            if let Some(value) = bind.strip_prefix("@editor.") {
                return self
                    .open_declared()
                    .and_then(|open| editors::value(open, value));
            }
            if bind.starts_with("model.") {
                return self
                    .open_declared()
                    .and_then(|open| model::value(&open.model, bind));
            }
            let (attachment, field) = bind.rsplit_once('.')?;
            let own = own?;
            synced_number(own, attachment, field)
                .map(declared_screen::Bound::Number)
                .or_else(|| synced_text(own, attachment, field).map(declared_screen::Bound::Text))
        };
        draw(&m, &translate, &values)
    }

    /// Lays the screen out in the batch's area and draws it.
    pub(in crate::game) fn draw_declared_screen(&self, batch: &mut HudBatch) {
        let Some(open) = self.open_declared() else {
            return;
        };
        let area = (batch.width as i32, batch.height as i32);
        let [mx, my] = self.cursor();
        let blink = open.focus_since.elapsed().as_millis() as u64;
        self.with_declared_inputs(|m, translate, values| {
            let laid = declared_screen::layout_gui_with(
                &open.screen,
                m,
                translate,
                values,
                &open.theme,
                area,
                self.gui_per_dp(),
            );
            let mut draws = declared_screen::draw(
                &open.screen,
                &laid,
                m,
                translate,
                values,
                &open.theme,
                (mx as i32, my as i32),
                0,
                open.focus.as_deref(),
            );
            // The text and caret of each field, over its themed box.
            for (id, rect) in declared_screen::field_rects(&open.screen, &laid, values) {
                let Some(field) = open.fields.get(&id) else {
                    continue;
                };
                let mut field = field.clone();
                place(&mut field, &rect);
                field.focused = open.focus.as_deref() == Some(id.as_str());
                field.draw(&mut draws, m, blink, None);
            }
            Self::draw_declared_editors(open, &laid, m, values, &mut draws);
            horizon_client::screen_draw::paint(batch, &self.gui.atlas, &draws);
        });
    }

    /// Draws the declared screen of a content menu (`screen`, laid out by [`declared_menu`]) as the
    /// menu's background: its root's top left at `(ox, oy)`, its size `(w, h)`. The engine draws the
    /// slots over it.
    pub(in crate::game) fn draw_declared_menu(
        &self,
        batch: &mut HudBatch,
        screen: &horizon_mod_package::content::Screen,
        theme: &Theme,
        (ox, oy): (i32, i32),
        (w, h): (i32, i32),
    ) {
        // The layout centres the root, so an area of twice the origin plus the size puts it there.
        let area = (2 * ox + w, 2 * oy + h);
        let [mx, my] = self.cursor();
        self.with_declared_inputs(|m, translate, values| {
            let laid = declared_screen::layout_with(screen, m, translate, values, theme, area);
            let draws = declared_screen::draw(
                screen,
                &laid,
                m,
                translate,
                values,
                theme,
                (mx as i32, my as i32),
                0,
                None,
            );
            horizon_client::screen_draw::paint(batch, &self.gui.atlas, &draws);
        });
    }

    /// A left click on the open declared screen. A click in a text field focuses it and places its caret;
    /// a click elsewhere unfocuses; a button under the mouse is pressed: its id is returned, and told to the
    /// server (`horizon:ui_action`), which answers only for a screen it opened on this window.
    pub(in crate::game) fn declared_screen_click(&mut self) -> Option<String> {
        self.open_declared()?;
        if self.declared_editor_click() {
            return None;
        }
        let (w, h) = self.gui_size();
        let area = (w as i32, h as i32);
        let rects = self.declared_field_rects(area);
        let [mx, my] = self.cursor();
        let mouse = (mx as i32, my as i32);
        let hit = rects
            .iter()
            .rev()
            .find(|(_, r)| {
                mouse.0 >= r.x && mouse.1 >= r.y && mouse.0 < r.x + r.w && mouse.1 < r.y + r.h
            })
            .map(|(id, _)| id.clone());
        if let Some(id) = hit {
            let m = Measure(&self.gui.atlas.font);
            if let Some(open) = self.declared_screen.as_mut() {
                for (field_id, rect) in &rects {
                    if let Some(field) = open.fields.get_mut(field_id) {
                        place(field, rect);
                    }
                }
                if open.focus.as_deref() != Some(id.as_str()) {
                    open.focus = Some(id.clone());
                    open.focus_since = Instant::now();
                }
                for (field_id, field) in &mut open.fields {
                    field.focused = *field_id == id;
                }
                if let Some(field) = open.fields.get_mut(&id) {
                    field.click(&m, f64::from(mx), false, false);
                }
            }
            return None;
        }
        if let Some(open) = self.declared_screen.as_mut() {
            open.focus = None;
            for field in open.fields.values_mut() {
                field.focused = false;
            }
        }
        let open = self.open_declared()?;
        let laid = self.declared_laid(open, area);
        let press = self.with_declared_inputs(|_, _, values| {
            declared_screen::click(&open.screen, &laid, mouse, &open.entries, values)
        })?;
        let screen_id = open.screen.id.clone();
        if let Some(action) = press.action.clone() {
            log::info!(
                "Horizon: screen {screen_id} editor action {action} from {}",
                press.id
            );
            self.declared_editor_action(&action, true);
            return Some(press.id);
        }
        log::info!(
            "Horizon: screen {screen_id} button {} pressed (entry {:?})",
            press.id,
            press.index
        );
        self.send_ui_message(horizon_protocol::ui_action::Message::Press {
            screen: screen_id,
            button: press.id.clone(),
            index: press.index,
        });
        Some(press.id)
    }

    /// The screen's declared shortcut for `key`, when its modifiers match.
    fn declared_shortcut(&self, key: KeyCode) -> Option<ShortcutRoute> {
        let open = self.open_declared()?;
        shortcut_route(
            &open.declared,
            key,
            self.has_control_down(),
            self.modifiers.alt_key(),
            self.has_shift_down(),
        )
    }

    /// A shortcut action id for the screen's mod, delivered as a button press.
    fn declared_screen_action(&mut self, action: &str) {
        let Some(open) = self.open_declared() else {
            return;
        };
        let screen = open.screen.id.clone();
        log::info!("Horizon: screen {screen} shortcut action {action}");
        self.send_ui_message(horizon_protocol::ui_action::Message::Press {
            screen,
            button: action.to_owned(),
            index: None,
        });
    }

    /// A key press while a text field has the focus (`text` is what the key types, when the window gives it): Enter submits its text, Tab moves the focus, Escape
    /// closes the screen, and the editing keys (Backspace, Delete, arrows, Home, End, Ctrl+A) edit; any other
    /// key types the text it carries. A screen's declared shortcut takes precedence over these.
    pub(in crate::game) fn declared_screen_key(&mut self, key: KeyCode, text: Option<&str>) {
        if let Some(route) = self.declared_shortcut(key) {
            match route {
                ShortcutRoute::Editor(action) => {
                    self.declared_editor_action(action, false);
                }
                ShortcutRoute::Action(action) => self.declared_screen_action(&action),
            }
            return;
        }
        if self.declared_editor_focused() {
            return self.declared_editor_key(key, text);
        }
        match key {
            KeyCode::Escape => return self.mod_screen_close(DECLARED_SCREEN_OWNER),
            KeyCode::Enter | KeyCode::NumpadEnter => return self.declared_screen_submit(),
            KeyCode::Tab => return self.declared_screen_next_field(),
            _ => {}
        }
        let (ctrl, shift) = (self.has_control_down(), self.has_shift_down());
        let m = Measure(&self.gui.atlas.font);
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        let Some(field) = open.focus.as_ref().and_then(|id| open.fields.get_mut(id)) else {
            return;
        };
        if field.key(&m, key, shift, ctrl).is_none()
            && !ctrl
            && let Some(text) = text
        {
            let clean: String = text.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                field.insert_text(&m, &clean);
            }
        }
    }

    /// Text typed into the focused text field (a committed character, or `horizon-ctl type`).
    pub(in crate::game) fn declared_screen_type(&mut self, text: &str) {
        if self.declared_editor_type(text) {
            return;
        }
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        let m = Measure(&self.gui.atlas.font);
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        if let Some(field) = open.focus.as_ref().and_then(|id| open.fields.get_mut(id)) {
            field.insert_text(&m, &clean);
        }
    }

    /// Enter in a text field: its text goes to the server (`horizon:ui_action`).
    fn declared_screen_submit(&mut self) {
        let Some(open) = self.open_declared() else {
            return;
        };
        let Some(id) = open.focus.clone() else {
            return;
        };
        let Some(field) = open.fields.get(&id) else {
            return;
        };
        let message = horizon_protocol::ui_action::Message::Text {
            screen: open.screen.id.clone(),
            field: id.clone(),
            value: field.value.clone(),
        };
        log::info!(
            "Horizon: screen {} text field {id} submitted",
            open.screen.id
        );
        self.send_ui_message(message);
    }

    /// Tab: the focus moves to the next text field in the screen's order, wrapping round.
    fn declared_screen_next_field(&mut self) {
        let (w, h) = self.gui_size();
        let order: Vec<String> = self
            .declared_field_rects((w as i32, h as i32))
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        if order.is_empty() {
            return;
        }
        let next = match open
            .focus
            .as_ref()
            .and_then(|id| order.iter().position(|o| o == id))
        {
            Some(at) => order[(at + 1) % order.len()].clone(),
            None => order[0].clone(),
        };
        open.focus = Some(next.clone());
        open.focus_since = Instant::now();
        for (id, field) in &mut open.fields {
            field.focused = *id == next;
        }
    }

    /// Tells the server about a press, a text or a part of a saved text, when the connection reads the
    /// channel: whether the message was queued.
    fn send_ui_message(&mut self, message: horizon_protocol::ui_action::Message) -> bool {
        use horizon_protocol::ui_action;
        let Some(remote) = self.remote.as_ref() else {
            return false;
        };
        let Ok(body) = ui_action::encode(&message) else {
            return false;
        };
        let endpoint = remote.session.payload_endpoint();
        self.queue_current_payload(
            endpoint,
            &mod_api::PayloadId(ui_action::CHANNEL.into()),
            mod_api::PayloadBytes(body),
        )
        .is_ok()
    }

    /// `screen-reload`: reads the screens and themes of the mods read from a folder again (only `only` when
    /// given), then refreshes the open screen to the new file. A failure changes nothing and says why.
    pub(in crate::game) fn reload_declared_screens(
        &mut self,
        only: Option<&str>,
    ) -> Result<String, String> {
        let report = super::declared_reload::reload(only)?;
        let note = self.refresh_declared_screen();
        Ok(format!(
            "reloaded {} screens and {} themes of {}{}",
            report.screens,
            report.themes,
            report.mods.join(", "),
            note.map_or_else(String::new, |n| format!("; {n}")),
        ))
    }

    /// After a reload the open declared screen is looked up again by id and drawn with its theme read again
    /// (the old theme if that no longer resolves); its text fields keep what was typed (cut to the field's
    /// new length) and the focus when the field is still there. A screen that is gone closes. A note when
    /// something did not carry over.
    fn refresh_declared_screen(&mut self) -> Option<String> {
        if !self.declared_screen_open() {
            return None;
        }
        let old = self.declared_screen.take()?;
        let Some(declared) = declared_screen::registered_screen(&old.screen.id) else {
            self.mod_screen_close(DECLARED_SCREEN_OWNER);
            return Some(format!(
                "the open screen {} is gone and was closed",
                old.screen.id
            ));
        };
        let (theme, note) = match declared_screen::resolve_theme(&old.theme_id) {
            Ok(theme) => (theme, None),
            Err(why) => (
                old.theme.clone(),
                Some(format!("kept the old theme: {why}")),
            ),
        };
        let (screen, entries) = shown(&declared, &old.model);
        let mut fields = build_fields(&screen, &theme);
        for (id, field) in &mut fields {
            if let Some(before) = old.fields.get(id) {
                let kept: String = before.value.chars().take(field.max_length).collect();
                let len = kept.chars().count();
                field.value = kept;
                field.cursor = len;
                field.highlight = len;
            }
        }
        // An editor still on the screen keeps its text, caret and undo; a new one starts afresh.
        let mut kept = old.editors;
        let editors = editors::build(&screen, &theme, &|bind| self.declared_synced_text(bind))
            .into_iter()
            .map(|(id, fresh)| {
                let editor = kept.remove(&id).unwrap_or(fresh);
                (id, editor)
            })
            .collect::<HashMap<_, _>>();
        let focus = old
            .focus
            .filter(|id| fields.contains_key(id) || editors.contains_key(id));
        self.declared_screen = Some(DeclaredOpen {
            screen,
            declared,
            model: old.model,
            entries,
            theme_id: old.theme_id,
            theme,
            fields,
            editors,
            focus,
            focus_since: old.focus_since,
        });
        note
    }

    /// `screen-inspect`: the open declared screen as the game lays it out now, for a developer or an agent:
    /// its id and theme, every node in preorder with its kind, id, text, bind and the value it reads,
    /// whether it shows selected, the list entry it repeats in and its rect, and the text fields.
    pub(in crate::game) fn declared_screen_inspect(&self) -> Option<serde_json::Value> {
        let open = self.open_declared()?;
        let (w, h) = self.gui_size();
        let translate = |key: &str| horizon_client::lang::get(key);
        let laid = self.declared_laid(open, (w as i32, h as i32));
        let mut nodes = Vec::new();
        let mut order = Vec::new();
        preorder(&open.screen.root, &mut order);
        self.with_declared_inputs(|_, _, values| {
            let visible = declared_screen::visibility(&open.screen, values);
            for (i, (node, rect)) in order.into_iter().zip(laid.rects()).enumerate() {
                nodes.push(serde_json::json!({
                    "kind": node.kind.name(),
                    "id": node.id,
                    "text": node.text.as_deref().map(translate),
                    "bind": node.bind,
                    "value": node.bind.as_deref().and_then(values).map(|v| v.text()),
                    "selected": declared_screen::is_selected(node, values),
                    "visible": visible.get(i).copied().unwrap_or(true),
                    "entry": open.entries.get(i).copied().flatten(),
                    "rect": [rect.x, rect.y, rect.w, rect.h],
                }));
            }
        });
        let mut fields: Vec<_> = open
            .fields
            .iter()
            .map(|(id, f)| {
                serde_json::json!({
                    "id": id,
                    "value": f.value,
                    "focused": open.focus.as_deref() == Some(id.as_str()),
                })
            })
            .collect();
        fields.sort_by_key(|f| f["id"].as_str().map(str::to_owned));
        Some(serde_json::json!({
            "screen": open.screen.id,
            "theme": open.theme_id,
            "gui": [w as i32, h as i32],
            "nodes": nodes,
            "fields": fields,
            "editors": Self::declared_editors_inspect(open),
        }))
    }
}

#[cfg(test)]
mod declared_menu_tests {
    use super::*;
    use horizon_client::{font::Font, hud::Rect as HudRect, screen_draw::Measure};
    use horizon_mod_package::content::{Node, NodeKind, Screen as ContentScreen};
    use std::collections::HashMap;

    fn font() -> Font {
        // The missing-glyph metrics let this test run without game assets.
        Font::load(
            &horizon_assets::resource_source::ResourceSource::default(),
            &HashMap::new(),
            &[],
            (1, 1),
            (0, 0),
            HudRect {
                u0: 0.0,
                v0: 0.0,
                u1: 1.0,
                v1: 1.0,
                w: 1,
                h: 1,
            },
        )
    }

    fn node(kind: NodeKind, slot: Option<u16>, children: Vec<Node>) -> Node {
        Node {
            kind,
            id: None,
            text: None,
            bind: None,
            args: Default::default(),
            language: None,
            document: None,
            max_length: None,
            slot,
            clickable: false,
            selected: None,
            visible: None,
            indent: None,
            autofocus: false,
            action: None,
            style: Default::default(),
            children,
        }
    }

    #[test]
    fn a_declared_screen_naming_a_menu_is_its_layout_and_other_menus_have_none() {
        let menu = "ruby:declared_press_test";
        let panel = node(
            NodeKind::Panel,
            None,
            vec![node(NodeKind::ItemSlot, Some(0), Vec::new())],
        );
        let previous = declared_screen::registered_screens();
        declared_screen::set_screens([ContentScreen {
            id: "ruby:press_test".to_owned(),
            theme: None,
            menu: Some(menu.to_owned()),
            units: Default::default(),
            shortcuts: Default::default(),
            root: panel,
        }]);
        let f = font();
        let m = Measure(&f);
        let translate = |key: &str| key.to_owned();
        let found = declared_menu(menu, 1, &m, &translate);
        let other = declared_menu("ruby:no_declared_menu_test", 1, &m, &translate);
        declared_screen::set_screens(previous.into_iter().map(|s| (*s).clone()));

        let (screen, _theme, layout) = found.expect("the declared screen answers its menu");
        assert_eq!(screen.id, "ruby:press_test");
        // A vanilla panel pads its item slot by 6 on each side: the slot's frame is 18 px at (6, 6),
        // and its item sits 1 px inside the frame.
        assert_eq!(layout.slots, vec![Some([7.0, 7.0])]);
        assert_eq!((layout.width, layout.height), (30.0, 30.0));
        assert!(other.is_none());
    }

    #[test]
    fn a_declared_screen_names_its_editor_and_shortcuts() {
        let mut editor = node(NodeKind::CodeEditor, None, Vec::new());
        editor.id = Some("buffer".to_owned());
        editor.autofocus = true;
        let mut shortcuts = std::collections::BTreeMap::new();
        for (chord, action) in [
            ("ctrl+x", "exit"),
            ("ctrl+k", "cut_line"),
            ("ctrl+s", "save"),
            ("up", "history_prev"),
            ("down", "history_next"),
            ("ctrl+t", "terminate"),
        ] {
            shortcuts.insert(Chord::parse("test", chord).unwrap(), action.to_owned());
        }
        let screen = ContentScreen {
            id: "ruby:term".to_owned(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts,
            root: node(
                NodeKind::Column,
                None,
                vec![editor, node(NodeKind::Label, None, Vec::new())],
            ),
        };
        assert_eq!(autofocus_id(&screen).as_deref(), Some("buffer"));
        assert_eq!(
            shortcut_route(&screen, KeyCode::KeyX, true, false, false),
            Some(ShortcutRoute::Action("exit".to_owned())),
            "a declared Ctrl+X is the mod's exit, not the editor's cut"
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::KeyK, true, false, false),
            Some(ShortcutRoute::Editor("cut_line"))
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::KeyS, true, false, false),
            Some(ShortcutRoute::Editor("save"))
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::ArrowUp, false, false, false),
            Some(ShortcutRoute::Action("history_prev".to_owned()))
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::ArrowDown, false, false, false),
            Some(ShortcutRoute::Action("history_next".to_owned()))
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::KeyT, true, false, false),
            Some(ShortcutRoute::Action("terminate".to_owned()))
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::KeyX, false, false, false),
            None,
            "the modifiers are part of the chord"
        );
        assert_eq!(
            shortcut_route(&screen, KeyCode::KeyV, true, false, false),
            None,
            "an undeclared Ctrl chord falls through to the editor"
        );
    }
}
