//! `player_open_screen`, `player_update_screen`, `player_close_screen` and the presses, texts and saves that
//! come back (docs/event-horizon/design-ui-screens.md). A server mod opens one of its declared UI screens on a player's
//! window by the engine payload `horizon:ui_screen`, with a model its binds and lists read, and patches that
//! model while the screen is open; the window answers a button press on `horizon:ui_action`, which the server
//! checks before any mod hears it as `ui_screen_action`. The server only sends a screen and theme it has
//! registered itself, only patches the screen it opened for that guest, and only takes a press for it. Each
//! model goes to one connection, so a guest sees only its own.

use super::Game;
use horizon_client::{declared_screen, lan::conn::PlayerSender, raw_payloads::Endpoint};
use horizon_mod_package::content::{MAX_LIST_ENTRIES, Node, NodeKind, Screen};
use horizon_protocol::{
    ui_action::{self, Message as Action},
    ui_screen::{self, Message},
};
use mod_api::{Compound, PayloadBytes, PayloadId, PlayerRef};

/// A guest may press at most this many buttons in one window of [`PRESS_WINDOW_TICKS`] ticks (a second).
const MAX_PRESSES_PER_WINDOW: u32 = 10;
const PRESS_WINDOW_TICKS: u64 = 20;
/// A guest may start at most this many saves in one window of [`PRESS_WINDOW_TICKS`] ticks: each is up
/// to [`ui_action::MAX_SAVE_BYTES`] for a mod to write. The parts after a save's first don't count.
const MAX_SAVES_PER_WINDOW: u32 = 2;

/// What the server knows of the declared screen it opened for one guest.
pub(in crate::game) struct UiScreenOpen {
    screen: String,
    window_start: u64,
    presses: u32,
    saves: u32,
    /// The saved text arriving in parts, until its last part is in.
    save: Option<SaveAssembly>,
}

/// A saved text arriving in parts from one guest.
struct SaveAssembly {
    save: u32,
    editor: String,
    document: String,
    total: usize,
    bytes: Vec<u8>,
}

/// A code editor's whole saved text, put together and checked.
#[derive(Debug, PartialEq)]
struct Saved {
    save: u32,
    editor: String,
    document: String,
    text: String,
}

/// What one save part did to the save being assembled.
#[derive(Debug, PartialEq)]
enum SaveProgress {
    /// A part for another screen: nothing to answer.
    Ignored,
    /// A valid part, with more to come.
    Pending,
    /// The whole text arrived and passed the server's checks.
    Complete(Saved),
    /// The server refused the save: the client is told so it can stop waiting.
    Refused,
}

/// What one part did to the pending save.
#[derive(Debug, PartialEq)]
enum SavePart {
    Pending,
    Complete(String),
    Refused,
}

impl UiScreenOpen {
    fn new(screen: &str, ticks: u64) -> Self {
        Self {
            screen: screen.to_owned(),
            window_start: ticks,
            presses: 0,
            saves: 0,
            save: None,
        }
    }

    /// Starts a new [`PRESS_WINDOW_TICKS`]-tick window at game tick `ticks` once the last one has run
    /// its length.
    fn roll(&mut self, ticks: u64) {
        if ticks.saturating_sub(self.window_start) >= PRESS_WINDOW_TICKS {
            self.window_start = ticks;
            self.presses = 0;
            self.saves = 0;
        }
    }

    /// Counts one press at game tick `ticks`: true while the guest is within
    /// [`MAX_PRESSES_PER_WINDOW`] presses in the current window.
    fn press_allowed(&mut self, ticks: u64) -> bool {
        self.roll(ticks);
        if self.presses >= MAX_PRESSES_PER_WINDOW {
            return false;
        }
        self.presses += 1;
        true
    }

    /// Takes one part of a saved text, at game tick `ticks`, for the screen under `root`: the whole
    /// text once its last part is in. A part for another screen is ignored. A part for an editor the
    /// screen does not have, a first part past [`MAX_SAVES_PER_WINDOW`] saves in the window, or a part
    /// that doesn't follow on from the unfinished text is refused, and the unfinished text with it.
    fn take_save(&mut self, root: &Node, ticks: u64, message: Action) -> SaveProgress {
        let Action::Save {
            screen,
            editor,
            save,
            document,
            total,
            offset,
            part,
        } = message
        else {
            return SaveProgress::Ignored;
        };
        if screen != self.screen {
            return SaveProgress::Ignored;
        }
        if !has_editor(root, &editor) {
            self.save = None;
            return SaveProgress::Refused;
        }
        if offset == 0 {
            self.roll(ticks);
            if self.saves >= MAX_SAVES_PER_WINDOW {
                self.save = None;
                return SaveProgress::Refused;
            }
            self.saves += 1;
        }
        match take_save_part(
            &mut self.save,
            save,
            &editor,
            &document,
            total,
            offset,
            &part,
        ) {
            SavePart::Pending => SaveProgress::Pending,
            SavePart::Complete(text) => SaveProgress::Complete(Saved {
                save,
                editor,
                document,
                text,
            }),
            SavePart::Refused => SaveProgress::Refused,
        }
    }
}

/// Takes one part of a saved text into `pending`: the whole text once its last part is in, valid
/// UTF-8 within the save rules ([`ui_action::check_save_text`]). A first part (offset 0) starts a new
/// text in place of any unfinished one; any other part must belong to the same save and follow on from
/// the unfinished text, or that text is dropped and the save refused.
fn take_save_part(
    pending: &mut Option<SaveAssembly>,
    save: u32,
    editor: &str,
    document: &str,
    total: u32,
    offset: u32,
    part: &[u8],
) -> SavePart {
    let (total, offset) = (total as usize, offset as usize);
    if offset == 0 {
        *pending = Some(SaveAssembly {
            save,
            editor: editor.to_owned(),
            document: document.to_owned(),
            total,
            bytes: Vec::with_capacity(total),
        });
    }
    let follows = pending.as_ref().is_some_and(|p| {
        p.save == save
            && p.editor == editor
            && p.document == document
            && p.total == total
            && p.bytes.len() == offset
    });
    if !follows {
        *pending = None;
        return SavePart::Refused;
    }
    let assembly = pending.as_mut().expect("followed");
    assembly.bytes.extend_from_slice(part);
    if assembly.bytes.len() < assembly.total {
        return SavePart::Pending;
    }
    let done = pending.take().expect("complete");
    let Ok(text) = String::from_utf8(done.bytes) else {
        return SavePart::Refused;
    };
    if ui_action::check_save_text(&text).is_err() {
        return SavePart::Refused;
    }
    SavePart::Complete(text)
}

/// Whether the screen under `node` has a code editor `id`.
fn has_editor(node: &Node, id: &str) -> bool {
    (node.kind == NodeKind::CodeEditor && node.id.as_deref() == Some(id))
        || node.children.iter().any(|child| has_editor(child, id))
}

/// Whether a press of `id` with `index` names something on the screen under `node`: a button or a
/// clickable node with that id, with an index exactly when it repeats in a list's template (below
/// [`MAX_LIST_ENTRIES`]), or a clickable list with that id and an index.
fn has_press(node: &Node, id: &str, index: Option<u32>) -> bool {
    fn walk(node: &Node, id: &str, index: Option<u32>, in_template: bool) -> bool {
        let named = node.id.as_deref() == Some(id);
        let here = match node.kind {
            NodeKind::List => named && node.clickable && index.is_some(),
            NodeKind::Button => named && index.is_some() == in_template,
            _ => named && node.clickable && index.is_some() == in_template,
        };
        let template = in_template || node.kind == NodeKind::List;
        here || node
            .children
            .iter()
            .any(|child| walk(child, id, index, template))
    }
    index.is_none_or(|i| (i as usize) < MAX_LIST_ENTRIES) && walk(node, id, index, false)
}

/// Whether a press is a button or clickable node of `screen` ([`has_press`]), or an action id one
/// of the screen's declared shortcuts names (with no list index, as shortcuts have none).
fn screen_press(screen: &Screen, id: &str, index: Option<u32>) -> bool {
    (index.is_none() && screen.shortcuts.values().any(|action| action == id))
        || has_press(&screen.root, id, index)
}

/// The text field `id` of the screen under `node`, if there is one.
fn find_field<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.kind == NodeKind::TextField && node.id.as_deref() == Some(id) {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_field(child, id))
}

/// The most characters a text field takes when its screen file sets no `max_length`.
const DEFAULT_TEXT_FIELD_CHARS: usize = 32;

/// The most characters the field `node` takes.
fn field_limit(node: &Node) -> usize {
    node.max_length
        .map_or(DEFAULT_TEXT_FIELD_CHARS, usize::from)
}

/// Whether `value` is at most `limit` characters (characters, not bytes).
fn text_fits(value: &str, limit: usize) -> bool {
    value.chars().count() <= limit
}

impl Game<'_> {
    /// Tells the player's client to open `screen` (with `theme` or the screen's own), with `model` as
    /// its model. False for a stale, fake or connectionless player, a client without the channel, a
    /// screen or theme the game does not have, and a model too long to send.
    pub(super) fn player_open_screen(
        &mut self,
        player: PlayerRef,
        screen: &str,
        theme: Option<&str>,
        model: Option<Compound>,
    ) -> bool {
        if declared_screen::registered_screen(screen).is_none() {
            return false;
        }
        if theme.is_some_and(|t| declared_screen::resolve_theme(t).is_err()) {
            return false;
        }
        let Some((conn, sender)) = self.ui_screen_target(player) else {
            return false;
        };
        // The model is checked before the screen opens, so a model that cannot go leaves nothing open.
        let model = match model.map(|patch| ui_screen::encode(&Message::Model { patch })) {
            Some(Ok(body)) => Some(body),
            Some(Err(_)) => return false,
            None => None,
        };
        let mut sent = self.send_ui_screen(
            sender.clone(),
            &Message::Open {
                screen: screen.to_owned(),
                theme: theme.map(str::to_owned),
            },
        );
        if let (true, Some(body)) = (sent, model) {
            sent = self.send_ui_screen_body(sender, body);
        }
        if sent {
            // Only the guests still here keep a record.
            let here: Vec<u32> = self
                .lan
                .as_ref()
                .map(|lan| lan.hub.guests.iter().map(|g| g.conn).collect())
                .unwrap_or_default();
            self.ui_screens_open.retain(|c, _| here.contains(c));
            self.ui_screens_open
                .insert(conn, UiScreenOpen::new(screen, self.ticks));
        }
        sent
    }

    /// Sends the player's open screen a model patch: its top-level keys replace the model's. False as
    /// `player_open_screen`, for a player the server opened no screen for, and a patch too long to send.
    pub(super) fn player_update_screen(&mut self, player: PlayerRef, patch: Compound) -> bool {
        let Some((conn, sender)) = self.ui_screen_target(player) else {
            return false;
        };
        if !self.ui_screens_open.contains_key(&conn) {
            return false;
        }
        self.send_ui_screen(sender, &Message::Model { patch })
    }

    /// Tells the player's client to close the declared screen it shows. False as `player_open_screen`.
    pub(super) fn player_close_screen(&mut self, player: PlayerRef) -> bool {
        let Some((conn, sender)) = self.ui_screen_target(player) else {
            return false;
        };
        self.ui_screens_open.remove(&conn);
        self.send_ui_screen(sender, &Message::Close)
    }

    /// One `horizon:ui_screen` message to one connection.
    fn send_ui_screen(&mut self, sender: PlayerSender, message: &Message) -> bool {
        let Ok(body) = ui_screen::encode(message) else {
            return false;
        };
        self.send_ui_screen_body(sender, body)
    }

    /// One encoded `horizon:ui_screen` message to one connection.
    fn send_ui_screen_body(&mut self, sender: PlayerSender, body: Vec<u8>) -> bool {
        self.queue_current_payload(
            Endpoint::server(sender),
            &PayloadId(ui_screen::CHANNEL.into()),
            PayloadBytes(body),
        )
        .is_ok()
    }

    /// The connection and sender of a placed, online player whose client reads the channel: the
    /// single-player owner too, whose window is a guest of its own server.
    fn ui_screen_target(&self, player: PlayerRef) -> Option<(u32, PlayerSender)> {
        (self.native_lifecycle.epoch()? == player.entity().epoch()).then_some(())?;
        let hub = &self.lan.as_ref()?.hub;
        let guest = hub.guests.get(
            hub.guests
                .identity_index(player.uuid(), player.entity().id())?,
        )?;
        (guest.placed && guest.participates_online() && guest.negotiated_ui_screen())
            .then(|| (guest.conn, guest.sender.clone()))
    }

    /// The sender of guest `conn` when it can be told a save result.
    fn ui_screen_sender(&self, conn: u32) -> Option<PlayerSender> {
        let lan = self.lan.as_ref()?;
        let guest = lan.hub.guests.iter().find(|g| g.conn == conn)?;
        (guest.placed && guest.participates_online() && guest.negotiated_ui_screen())
            .then(|| guest.sender.clone())
    }

    /// Tells guest `conn` whether the save `save` was accepted. False when it cannot be told.
    fn send_save_result(&mut self, conn: u32, save: u32, saved: bool) -> bool {
        let Some(sender) = self.ui_screen_sender(conn) else {
            return false;
        };
        self.send_ui_screen(sender, &Message::SaveResult { save, saved })
    }

    /// A `horizon:ui_action` payload from guest `conn`: a button press, a text field's text or a part of a
    /// code editor's saved text. It reaches the mods (`ui_screen_action`, `ui_screen_text`,
    /// `ui_screen_save`) only for the screen the server opened for that guest, a button, text field or
    /// code editor that screen has, a text within the field's length or a whole saved text, and a guest
    /// within [`MAX_PRESSES_PER_WINDOW`] presses and texts or [`MAX_SAVES_PER_WINDOW`] saves a second;
    /// anything else is dropped.
    pub(in crate::game) fn guest_ui_action(&mut self, conn: u32, data: &[u8]) {
        let Ok(message) = ui_action::decode(data) else {
            return;
        };
        let screen_id = match &message {
            Action::Press { screen, .. }
            | Action::Text { screen, .. }
            | Action::Save { screen, .. } => screen.clone(),
        };
        let save = match &message {
            Action::Save { save, .. } => *save,
            _ => 0,
        };
        let Some(uuid) = self.lan.as_ref().and_then(|lan| {
            lan.hub
                .guests
                .iter()
                .find(|g| g.conn == conn && g.placed && g.participates_online())
                .map(|g| g.uuid)
        }) else {
            return;
        };
        let ticks = self.ticks;
        if matches!(message, Action::Save { .. }) {
            let progress = {
                let Some(open) = self.ui_screens_open.get_mut(&conn) else {
                    return;
                };
                if open.screen != screen_id {
                    return;
                }
                let Some(screen) = declared_screen::registered_screen(&screen_id) else {
                    return;
                };
                open.take_save(&screen.root, ticks, message)
            };
            match progress {
                SaveProgress::Ignored | SaveProgress::Pending => {}
                SaveProgress::Refused => {
                    self.send_save_result(conn, save, false);
                }
                SaveProgress::Complete(Saved {
                    save,
                    editor,
                    document,
                    text,
                }) => {
                    let Some(player) = self.player(uuid) else {
                        self.send_save_result(conn, save, false);
                        return;
                    };
                    self.native_ui_screen_save(player, &screen_id, &editor, &document, &text);
                    self.send_save_result(conn, save, true);
                }
            }
            return;
        }
        let Some(open) = self.ui_screens_open.get_mut(&conn) else {
            return;
        };
        if open.screen != screen_id {
            return;
        }
        let Some(screen) = declared_screen::registered_screen(&screen_id) else {
            return;
        };
        let valid = match &message {
            Action::Press { button, index, .. } => screen_press(&screen, button, *index),
            Action::Text { field, value, .. } => find_field(&screen.root, field)
                .is_some_and(|node| text_fits(value, field_limit(node))),
            Action::Save { .. } => false,
        };
        if !valid || !open.press_allowed(ticks) {
            return;
        }
        let Some(player) = self.player(uuid) else {
            return;
        };
        match message {
            Action::Press {
                screen,
                button,
                index,
            } => self.native_ui_screen_action(player, &screen, &button, index),
            Action::Text {
                screen,
                field,
                value,
            } => self.native_ui_screen_text(player, &screen, &field, &value),
            Action::Save { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_mod_package::content::Chord;

    fn node(kind: NodeKind, id: Option<&str>, children: Vec<Node>) -> Node {
        Node {
            kind,
            id: id.map(str::to_owned),
            text: None,
            bind: None,
            args: Default::default(),
            language: None,
            document: None,
            children,
            max_length: None,
            slot: None,
            clickable: false,
            selected: None,
            visible: None,
            indent: None,
            autofocus: false,
            action: None,
            style: Default::default(),
        }
    }

    #[test]
    fn a_press_window_allows_ten_presses_a_second_then_starts_over() {
        let mut open = UiScreenOpen::new("ruby:card", 100);
        for _ in 0..10 {
            assert!(open.press_allowed(105));
        }
        assert!(!open.press_allowed(110), "the eleventh press in the window");
        assert!(!open.press_allowed(119), "still the same window");
        assert!(
            open.press_allowed(120),
            "a new window, 20 ticks after it began"
        );
        assert_eq!(open.presses, 1);
    }

    #[test]
    fn a_declared_shortcut_action_is_a_press_without_a_button() {
        let mut shortcuts = std::collections::BTreeMap::new();
        shortcuts.insert(Chord::parse("test", "ctrl+x").unwrap(), "exit".into());
        let screen = Screen {
            id: "ruby:term".into(),
            theme: None,
            menu: None,
            units: Default::default(),
            shortcuts,
            root: editor_screen(),
        };
        assert!(screen_press(&screen, "exit", None));
        assert!(
            !screen_press(&screen, "exit", Some(0)),
            "a shortcut has no list index"
        );
        assert!(!screen_press(&screen, "open", None));
    }

    #[test]
    fn only_a_button_with_that_id_counts_wherever_it_nests() {
        let tree = node(
            NodeKind::Panel,
            None,
            vec![
                node(NodeKind::Label, Some("go"), vec![]),
                node(
                    NodeKind::Row,
                    None,
                    vec![node(NodeKind::Button, Some("go"), vec![])],
                ),
                node(NodeKind::Bar, Some("bar"), vec![]),
            ],
        );
        assert!(has_press(&tree, "go", None), "the nested button");
        assert!(!has_press(&tree, "bar", None), "a bar is not a button");
        assert!(!has_press(&tree, "nope", None));
        let labels_only = node(
            NodeKind::Panel,
            None,
            vec![node(NodeKind::Label, Some("go"), vec![])],
        );
        assert!(
            !has_press(&labels_only, "go", None),
            "a label with that id is not a button"
        );
    }

    #[test]
    fn a_press_in_a_list_needs_an_index_and_one_outside_needs_none() {
        let mut close = node(NodeKind::Image, Some("close"), vec![]);
        close.clickable = true;
        let mut list = node(
            NodeKind::List,
            Some("tab"),
            vec![node(NodeKind::Row, None, vec![close])],
        );
        list.clickable = true;
        let mut status = node(NodeKind::Row, Some("status"), vec![]);
        status.clickable = true;
        let tree = node(
            NodeKind::Column,
            None,
            vec![list, status, node(NodeKind::Row, Some("plain"), vec![])],
        );
        assert!(has_press(&tree, "tab", Some(3)), "an entry of the list");
        assert!(!has_press(&tree, "tab", None), "the list without an entry");
        assert!(
            has_press(&tree, "close", Some(0)),
            "a clickable in the template"
        );
        assert!(
            !has_press(&tree, "close", None),
            "the same without an entry"
        );
        assert!(
            has_press(&tree, "status", None),
            "a clickable outside any list"
        );
        assert!(
            !has_press(&tree, "status", Some(0)),
            "with an entry it has none of"
        );
        assert!(
            !has_press(&tree, "plain", None),
            "a row that is not clickable"
        );
        let past = MAX_LIST_ENTRIES as u32;
        assert!(
            !has_press(&tree, "tab", Some(past)),
            "past the entries a list shows"
        );
    }

    #[test]
    fn a_text_field_is_found_by_id_and_has_its_own_or_the_default_limit() {
        let mut field = node(NodeKind::TextField, Some("name"), vec![]);
        let tree = node(
            NodeKind::Panel,
            None,
            vec![
                node(NodeKind::Button, Some("name"), vec![]),
                node(NodeKind::Column, None, vec![field.clone()]),
            ],
        );
        let found = find_field(&tree, "name").expect("the nested text field");
        assert_eq!(
            found.kind,
            NodeKind::TextField,
            "not the button with that id"
        );
        assert_eq!(field_limit(found), 32, "the default limit");
        field.max_length = Some(5);
        assert_eq!(field_limit(&field), 5);
        assert!(find_field(&tree, "other").is_none());
    }

    #[test]
    fn text_is_limited_by_characters_not_bytes() {
        assert!(text_fits("héllo", 5), "five characters in six bytes");
        assert!(!text_fits("héllos", 5));
        assert!(text_fits("", 1));
    }

    /// A screen holding the code editor `buffer`.
    fn editor_screen() -> Node {
        node(
            NodeKind::Column,
            None,
            vec![node(NodeKind::CodeEditor, Some("buffer"), vec![])],
        )
    }

    fn save(screen: &str, editor: &str, save: u32, document: &str, text: &str) -> Vec<Action> {
        ui_action::save_parts(screen, editor, save, document, text).expect("parts")
    }

    #[test]
    fn a_save_in_parts_reaches_the_mod_whole_and_one_broken_off_or_unclean_does_not() {
        let root = editor_screen();
        let mut open = UiScreenOpen::new("ruby:term", 0);
        // 80,022 bytes: three parts, with two-byte characters cut across the part boundaries.
        let mut text = "-- a file\n\tlocal x = 1\n".to_owned();
        text.push_str(&"é".repeat(40_000));
        let parts = save("ruby:term", "buffer", 7, "lib/util.lua", &text);
        assert_eq!(parts.len(), 3);
        let mut got = SaveProgress::Pending;
        for part in parts.clone() {
            assert_eq!(got, SaveProgress::Pending, "only the last part finishes");
            got = open.take_save(&root, 1, part);
        }
        let whole = Saved {
            save: 7,
            editor: "buffer".into(),
            document: "lib/util.lua".into(),
            text,
        };
        assert_eq!(got, SaveProgress::Complete(whole));
        let [first, _, last] = <[Action; 3]>::try_from(parts).expect("three parts");
        assert_eq!(
            open.take_save(&root, 2, first),
            SaveProgress::Pending,
            "the first part alone starts a new save"
        );
        assert_eq!(
            open.take_save(&root, 2, last),
            SaveProgress::Refused,
            "the middle part is missing"
        );
        assert!(open.save.is_none(), "the broken text is dropped");
        let carriage_return = Action::Save {
            screen: "ruby:term".into(),
            editor: "buffer".into(),
            save: 8,
            document: String::new(),
            total: 3,
            offset: 0,
            part: b"a\rb".to_vec(),
        };
        assert_eq!(
            open.take_save(&root, 40, carriage_return),
            SaveProgress::Refused,
            "a control character other than a line feed or a tab"
        );
    }

    #[test]
    fn a_save_is_dropped_for_another_screen_an_unknown_editor_and_past_two_a_second() {
        let root = editor_screen();
        let mut open = UiScreenOpen::new("ruby:term", 0);
        let one =
            |screen: &str, editor: &str| save(screen, editor, 1, "notes.lua", "x = 1\n").remove(0);
        assert_eq!(
            open.take_save(&root, 1, one("ruby:other", "buffer")),
            SaveProgress::Ignored,
            "another screen than the one the server opened"
        );
        assert_eq!(
            open.take_save(&root, 1, one("ruby:term", "missing")),
            SaveProgress::Refused,
            "an editor the screen does not have"
        );
        assert!(matches!(
            open.take_save(&root, 1, one("ruby:term", "buffer")),
            SaveProgress::Complete(_)
        ));
        assert!(matches!(
            open.take_save(&root, 2, one("ruby:term", "buffer")),
            SaveProgress::Complete(_)
        ));
        assert_eq!(
            open.take_save(&root, 3, one("ruby:term", "buffer")),
            SaveProgress::Refused,
            "a third save in the window"
        );
        assert!(
            matches!(
                open.take_save(&root, 20, one("ruby:term", "buffer")),
                SaveProgress::Complete(_)
            ),
            "a new window"
        );
    }
}
