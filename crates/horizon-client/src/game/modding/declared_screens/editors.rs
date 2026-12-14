//! A declared screen's code editors on the window: each one's text ([`Buffer`]) is kept with the
//! open screen and edited here, on the client only; the mouse places the caret, drags a selection
//! and scrolls, the keys edit, and the clipboard copies, cuts and pastes. The screen's other nodes
//! read the caret and the edit state as `@editor.*` binds. Ctrl+S sends the whole text to the
//! server (`horizon:ui_action` save parts), which a server mod hears as `ui_screen_save`.

use super::{DeclaredOpen, Game};
use horizon_client::{
    clipboard::Clipboard,
    code_editor::{Buffer, Motion},
    declared_screen::{self, Bound, EditorSpot, Theme},
    screen_draw::{Draw, Measure},
};
use horizon_mod_package::content::{Node, NodeKind, Screen, style::StyleValue};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU32, Ordering},
    time::Instant,
};
use winit::keyboard::KeyCode;

/// One editor of the open screen.
pub(super) struct Editor {
    pub(super) buffer: Buffer,
    /// The buffer versions of saves waiting for the server's answer, by save id.
    pending_saves: HashMap<u32, u64>,
}

impl Editor {
    /// Answers the save `save`: a refused one is forgotten and leaves the buffer dirty; an accepted
    /// one marks the version that was sent as saved, unless the buffer has moved on since.
    fn acknowledge(&mut self, save: u32, saved: bool) -> bool {
        let Some(version) = self.pending_saves.remove(&save) else {
            return false;
        };
        if saved {
            self.buffer.mark_saved(version);
        }
        true
    }
}

/// Names one save across the client, so an answer can find its editor even after a screen reload.
static NEXT_SAVE: AtomicU32 = AtomicU32::new(1);

fn next_save() -> u32 {
    NEXT_SAVE.fetch_add(1, Ordering::Relaxed)
}

fn collect<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
    if node.kind == NodeKind::CodeEditor {
        out.push(node);
    }
    for child in &node.children {
        collect(child, out);
    }
}

/// A buffer for each editor of `screen`, by id, holding the synced text its bind names
/// (`text_of`), or nothing.
pub(super) fn build(
    screen: &Screen,
    theme: &Theme,
    text_of: &dyn Fn(&str) -> Option<String>,
) -> HashMap<String, Editor> {
    let mut nodes = Vec::new();
    collect(&screen.root, &mut nodes);
    nodes
        .into_iter()
        .filter_map(|node| {
            let tab = match node.style.get("tab_size") {
                Some(StyleValue::Int(n)) => *n,
                _ => theme.code_editor.tab_size,
            };
            let text = node.bind.as_deref().and_then(text_of).unwrap_or_default();
            let buffer = Buffer::new(&text, tab.clamp(1, 8) as usize);
            Some((
                node.id.clone()?,
                Editor {
                    buffer,
                    pending_saves: HashMap::new(),
                },
            ))
        })
        .collect()
}

/// Each editor of `screen` whose bind reads the screen's model, by id: the text bind, and the
/// document bind when that also reads the model (else `None`).
pub(super) fn model_binds(screen: &Screen) -> Vec<(String, String, Option<String>)> {
    let mut nodes = Vec::new();
    collect(&screen.root, &mut nodes);
    nodes
        .into_iter()
        .filter_map(|node| {
            let bind = node.bind.as_ref().filter(|b| b.starts_with("model."))?;
            let document = node
                .document
                .as_ref()
                .filter(|b| b.starts_with("model."))
                .cloned();
            Some((node.id.clone()?, bind.clone(), document))
        })
        .collect()
}

/// Whether a model patch should reload an editor: its text changed, or the document it names did
/// (two empty files still reload when the path changes).
pub(super) fn model_changed(
    before_text: &str,
    before_document: &str,
    now_text: &str,
    now_document: &str,
) -> bool {
    now_text != before_text || now_document != before_document
}

/// `@editor.<value>`: the focused editor's, else the screen's first one's.
pub(super) fn value(open: &DeclaredOpen, value: &str) -> Option<Bound> {
    let mut nodes = Vec::new();
    collect(&open.screen.root, &mut nodes);
    let editor = open
        .focus
        .as_ref()
        .and_then(|id| open.editors.get(id))
        .or_else(|| {
            nodes
                .iter()
                .find_map(|n| n.id.as_ref().and_then(|id| open.editors.get(id)))
        })?;
    let b = &editor.buffer;
    let (line, col) = b.status();
    Some(Bound::Number(match value {
        "line" => line as f64,
        "col" => col as f64,
        "dirty" => f64::from(u8::from(b.dirty())),
        "lines" => b.lines().len() as f64,
        _ => return None,
    }))
}

/// The editor a built-in action runs on: the focused one, or else the screen's first editor when
/// `fallback_first` (a clicked footer button) is set.
fn target_editor(open: &DeclaredOpen, fallback_first: bool) -> Option<String> {
    if let Some(id) = open
        .focus
        .clone()
        .filter(|id| open.editors.contains_key(id))
    {
        return Some(id);
    }
    if !fallback_first {
        return None;
    }
    let mut nodes = Vec::new();
    collect(&open.screen.root, &mut nodes);
    nodes
        .iter()
        .filter_map(|node| node.id.clone())
        .find(|id| open.editors.contains_key(id))
}

impl Game<'_> {
    /// Where the open screen's editors are at the current GUI size.
    fn declared_editor_spots(&self) -> Vec<EditorSpot> {
        let Some(open) = self.open_declared() else {
            return Vec::new();
        };
        let (w, h) = self.gui_size();
        let laid = self.declared_laid(open, (w as i32, h as i32));
        self.with_declared_inputs(|_, _, values| {
            declared_screen::editors(&open.screen, &laid, &open.theme, values)
        })
    }

    /// Draws each editor of `open` with its text over the screen laid out as `laid`.
    pub(super) fn draw_declared_editors(
        open: &DeclaredOpen,
        laid: &declared_screen::Laid,
        m: &Measure,
        values: &dyn Fn(&str) -> Option<Bound>,
        draws: &mut Vec<Draw>,
    ) {
        let blink = open.focus_since.elapsed().as_millis() as u64;
        for spot in declared_screen::editors(&open.screen, laid, &open.theme, values) {
            let Some(editor) = open.editors.get(&spot.id) else {
                continue;
            };
            let view = spot.view(m, editor.buffer.lines().len());
            let focus = (open.focus.as_deref() == Some(spot.id.as_str())).then_some(blink);
            view.draw(draws, &editor.buffer, m, &spot.style, &spot.language, focus);
        }
    }

    /// Whether an editor has the focus, so the keys and typing are its.
    pub(super) fn declared_editor_focused(&self) -> bool {
        self.open_declared().is_some_and(|open| {
            open.focus
                .as_ref()
                .is_some_and(|id| open.editors.contains_key(id))
        })
    }

    /// A left press: one in an editor focuses it and puts its caret under the mouse (Shift extends
    /// the selection) and starts a drag. Whether an editor took it.
    pub(super) fn declared_editor_click(&mut self) -> bool {
        let spots = self.declared_editor_spots();
        let [mx, my] = self.cursor();
        let shift = self.has_shift_down();
        let m = Measure(&self.gui.atlas.font);
        let Some(spot) = self.open_declared().and_then(|open| {
            spots.iter().rev().find(|s| {
                open.editors
                    .get(&s.id)
                    .is_some_and(|e| s.view(&m, e.buffer.lines().len()).contains((mx, my)))
            })
        }) else {
            return false;
        };
        let Some(open) = self.declared_screen.as_mut() else {
            return false;
        };
        for field in open.fields.values_mut() {
            field.focused = false;
        }
        open.focus = Some(spot.id.clone());
        open.focus_since = Instant::now();
        if let Some(editor) = open.editors.get_mut(&spot.id) {
            let view = spot.view(&m, editor.buffer.lines().len());
            let at = view.hit(&editor.buffer, &m, (mx, my));
            editor.buffer.click(at, shift);
            editor.buffer.dragging = true;
        }
        true
    }

    /// The left button let go: no editor drags any more.
    pub(in crate::game) fn declared_screen_release(&mut self) {
        if let Some(open) = self.declared_screen.as_mut() {
            for editor in open.editors.values_mut() {
                editor.buffer.dragging = false;
            }
        }
    }

    /// The mouse moved: an editor being dragged selects to it, scrolling to keep it in sight.
    pub(in crate::game) fn declared_screen_drag(&mut self) {
        if !self.declared_editor_focused() {
            return;
        }
        let spots = self.declared_editor_spots();
        let [mx, my] = self.cursor();
        let m = Measure(&self.gui.atlas.font);
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        let Some(id) = open.focus.clone() else {
            return;
        };
        let (Some(spot), Some(editor)) =
            (spots.iter().find(|s| s.id == id), open.editors.get_mut(&id))
        else {
            return;
        };
        if editor.buffer.dragging {
            let view = spot.view(&m, editor.buffer.lines().len());
            let at = view.hit(&editor.buffer, &m, (mx, my));
            editor.buffer.drag(at);
            view.reveal(&mut editor.buffer, &m);
        }
    }

    /// The wheel over an editor scrolls it: `dy` notches down when negative, `dx` across; Shift
    /// turns the wheel across.
    pub(in crate::game) fn declared_screen_scroll(&mut self, dx: f32, dy: f32) {
        if !self.declared_screen_open() {
            return;
        }
        let spots = self.declared_editor_spots();
        let [mx, my] = self.cursor();
        let (dx, dy) = if self.has_shift_down() {
            (dy, 0.0)
        } else {
            (dx, dy)
        };
        let m = Measure(&self.gui.atlas.font);
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        for spot in spots.iter().rev() {
            let Some(editor) = open.editors.get_mut(&spot.id) else {
                continue;
            };
            let view = spot.view(&m, editor.buffer.lines().len());
            if view.contains((mx, my)) {
                view.wheel(&mut editor.buffer, &m, dy, dx);
                return;
            }
        }
    }

    /// A key in the focused editor. Escape closes the screen; the rest edit or move, and keep the
    /// caret in sight.
    pub(super) fn declared_editor_key(&mut self, key: KeyCode, text: Option<&str>) {
        if key == KeyCode::Escape {
            return self.mod_screen_close(super::DECLARED_SCREEN_OWNER);
        }
        let (ctrl, shift) = (self.has_control_down(), self.has_shift_down());
        if key == KeyCode::KeyS && ctrl {
            return self.declared_editor_save(false);
        }
        let spots = self.declared_editor_spots();
        let m = Measure(&self.gui.atlas.font);
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        let Some(id) = open.focus.clone() else {
            return;
        };
        let (Some(spot), Some(editor)) =
            (spots.iter().find(|s| s.id == id), open.editors.get_mut(&id))
        else {
            return;
        };
        let view = spot.view(&m, editor.buffer.lines().len());
        let page = ((view.rect[3] / view.line).floor() as usize).max(1);
        let b = &mut editor.buffer;
        let clipboard = &mut self.clipboard;
        match key {
            KeyCode::Enter | KeyCode::NumpadEnter => b.newline(),
            KeyCode::Tab if shift => b.untab(),
            KeyCode::Tab => b.tab(),
            KeyCode::Backspace => b.backspace(ctrl),
            KeyCode::Delete => b.delete(ctrl),
            KeyCode::ArrowLeft => b.go(Motion::Left { word: ctrl }, shift),
            KeyCode::ArrowRight => b.go(Motion::Right { word: ctrl }, shift),
            KeyCode::ArrowUp => b.go(Motion::Up(1), shift),
            KeyCode::ArrowDown => b.go(Motion::Down(1), shift),
            KeyCode::PageUp => b.go(Motion::Up(page), shift),
            KeyCode::PageDown => b.go(Motion::Down(page), shift),
            KeyCode::Home if ctrl => b.go(Motion::Start, shift),
            KeyCode::End if ctrl => b.go(Motion::Finish, shift),
            KeyCode::Home => b.go(Motion::Home, shift),
            KeyCode::End => b.go(Motion::End, shift),
            KeyCode::KeyA if ctrl => b.select_all(),
            KeyCode::KeyC if ctrl => {
                if let Some(text) = b.selected_text() {
                    clipboard.set(&text);
                }
            }
            KeyCode::KeyX if ctrl => {
                if let Some(text) = b.cut() {
                    clipboard.set(&text);
                }
            }
            KeyCode::KeyV if ctrl => b.insert(&clipboard.get()),
            KeyCode::KeyZ if ctrl && shift => {
                b.redo();
            }
            KeyCode::KeyZ | KeyCode::KeyY if ctrl => {
                if key == KeyCode::KeyY {
                    b.redo();
                } else {
                    b.undo();
                }
            }
            _ if ctrl => return,
            _ => {
                let Some(text) = text else {
                    return;
                };
                let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                if clean.is_empty() {
                    return;
                }
                b.insert(&clean);
            }
        }
        view.reveal(b, &m);
        open.focus_since = Instant::now();
    }

    /// Ctrl+S in the focused editor: its whole text goes to the server in `horizon:ui_action` save
    /// parts, for the document its `document` bind reads (empty without one). Queuing parts cannot
    /// confirm a write. The editor remembers the version sent under this save's id; when the server's
    /// save result comes back accepted, that version becomes the clean baseline.
    fn declared_editor_save(&mut self, fallback_first: bool) {
        let Some(open) = self.open_declared() else {
            return;
        };
        let Some(id) = target_editor(open, fallback_first) else {
            return;
        };
        let Some(editor) = open.editors.get(&id) else {
            return;
        };
        let (screen, text, version) = (
            open.screen.id.clone(),
            editor.buffer.text(),
            editor.buffer.version(),
        );
        let mut nodes = Vec::new();
        collect(&open.screen.root, &mut nodes);
        let bind = nodes
            .iter()
            .find(|node| node.id.as_deref() == Some(id.as_str()))
            .and_then(|node| node.document.clone());
        let document = bind
            .and_then(|bind| self.with_declared_inputs(|_, _, values| values(&bind)))
            .map(|value| value.text())
            .unwrap_or_default();
        let save = next_save();
        let parts =
            match horizon_protocol::ui_action::save_parts(&screen, &id, save, &document, &text) {
                Ok(parts) => parts,
                Err(e) => {
                    log::warn!("Horizon: screen {screen} editor {id} not saved: {e}");
                    return;
                }
            };
        let count = parts.len();
        if let Some(editor) = self
            .declared_screen
            .as_mut()
            .and_then(|open| open.editors.get_mut(&id))
        {
            editor.pending_saves.insert(save, version);
        }
        for part in parts {
            if !self.send_ui_message(part) {
                if let Some(editor) = self
                    .declared_screen
                    .as_mut()
                    .and_then(|open| open.editors.get_mut(&id))
                {
                    editor.pending_saves.remove(&save);
                }
                log::warn!(
                    "Horizon: screen {screen} editor {id} not saved: the server takes no saves"
                );
                return;
            }
        }
        log::info!(
            "Horizon: screen {screen} editor {id} queued {} bytes for {document:?} in {count} parts",
            text.len()
        );
    }

    /// The server's answer to a save: an accepted one marks the sent version clean, a refused one
    /// leaves it dirty. The save id names one save across every editor of the screen.
    pub(super) fn declared_save_result(&mut self, save: u32, saved: bool) {
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        for editor in open.editors.values_mut() {
            if editor.acknowledge(save, saved) {
                break;
            }
        }
    }

    /// Cuts the focused editor's current line to the clipboard as one undo step. `fallback_first` is
    /// set for a clicked footer button, which acts on the first editor when none has the focus.
    fn declared_editor_cut_line(&mut self, fallback_first: bool) {
        if !self.declared_screen_open() {
            return;
        }
        let Some(open) = self.declared_screen.as_mut() else {
            return;
        };
        let Some(id) = target_editor(open, fallback_first) else {
            return;
        };
        let Some(editor) = open.editors.get_mut(&id) else {
            return;
        };
        let cut = editor.buffer.cut_line();
        if let Some(text) = cut {
            self.clipboard.set(&text);
        }
    }

    /// A built-in editor action named by a shortcut or a node's `action`: `save` sends the focused
    /// editor's text, `cut_line` cuts its line. Whether the action is one.
    pub(super) fn declared_editor_action(&mut self, action: &str, fallback_first: bool) -> bool {
        match action {
            "save" => self.declared_editor_save(fallback_first),
            "cut_line" => self.declared_editor_cut_line(fallback_first),
            _ => return false,
        }
        true
    }

    /// Text typed into the focused editor (a committed character, an input method's text, or
    /// `horizon-ctl type`, whose line breaks and tabs are kept). Whether an editor took it.
    pub(super) fn declared_editor_type(&mut self, text: &str) -> bool {
        if !self.declared_editor_focused() {
            return false;
        }
        let spots = self.declared_editor_spots();
        let m = Measure(&self.gui.atlas.font);
        let Some(open) = self.declared_screen.as_mut() else {
            return false;
        };
        let Some(id) = open.focus.clone() else {
            return false;
        };
        if let (Some(spot), Some(editor)) =
            (spots.iter().find(|s| s.id == id), open.editors.get_mut(&id))
        {
            editor.buffer.insert(text);
            spot.view(&m, editor.buffer.lines().len())
                .reveal(&mut editor.buffer, &m);
            open.focus_since = Instant::now();
        }
        true
    }

    /// The open screen's editors for `screen-inspect`: each one's caret, size, whether it is
    /// edited, its scroll and the start of its text.
    pub(super) fn declared_editors_inspect(open: &DeclaredOpen) -> Vec<serde_json::Value> {
        let mut editors: Vec<_> = open
            .editors
            .iter()
            .map(|(id, e)| {
                let b = &e.buffer;
                let (line, col) = b.status();
                serde_json::json!({
                    "id": id,
                    "focused": open.focus.as_deref() == Some(id.as_str()),
                    "line": line,
                    "col": col,
                    "lines": b.lines().len(),
                    "dirty": b.dirty(),
                    "selection": b.selected_text().map(|t| t.chars().count()),
                    "scroll": b.scroll,
                    "head": b.lines().iter().take(3).cloned().collect::<Vec<_>>(),
                })
            })
            .collect();
        editors.sort_by_key(|e| e["id"].as_str().map(str::to_owned));
        editors
    }
}

#[cfg(test)]
mod tests {
    use super::{Editor, model_changed};
    use horizon_client::code_editor::Buffer;
    use std::collections::HashMap;

    /// Two empty files still reload when only the document path changes.
    #[test]
    fn an_empty_document_switch_still_reloads() {
        assert!(model_changed("", "a.lua", "", "b.lua"));
        assert!(!model_changed("", "a.lua", "", "a.lua"));
        assert!(model_changed("old", "a.lua", "", "a.lua"));
    }

    #[test]
    fn a_save_answer_clears_only_the_version_that_was_sent() {
        let mut editor = Editor {
            buffer: Buffer::new("a", 4),
            pending_saves: HashMap::new(),
        };
        let first = editor.buffer.version();
        editor.pending_saves.insert(1, first);
        editor.buffer.insert("b");
        let second = editor.buffer.version();
        editor.pending_saves.insert(2, second);

        assert!(editor.acknowledge(1, true), "the first save was waiting");
        assert!(
            editor.buffer.dirty(),
            "an older acknowledgement must not clean a newer edit"
        );
        assert!(editor.acknowledge(2, true), "the second save was waiting");
        assert!(!editor.buffer.dirty(), "the sent version is now saved");

        editor.buffer.insert("c");
        let third = editor.buffer.version();
        editor.pending_saves.insert(3, third);
        assert!(editor.acknowledge(3, false), "the refusal was waiting");
        assert!(editor.buffer.dirty(), "a refused save stays dirty");
        assert!(
            !editor.acknowledge(3, true),
            "an answered save is forgotten"
        );
    }
}
