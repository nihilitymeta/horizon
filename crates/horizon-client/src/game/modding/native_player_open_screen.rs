//! `player_open_screen`, `player_close_screen` and the button press that comes back
//! (docs/event-horizon/design-ui-screens.md). A server mod opens one of its declared UI screens on a player's
//! window by the engine payload `horizon:ui_screen`; the window answers a button press on `horizon:ui_action`,
//! which the server checks before any mod hears it as `ui_screen_action`. The server only sends a screen and
//! theme it has registered itself, and only takes a press for the screen it opened for that guest.

use super::Game;
use horizon_client::{declared_screen, lan::conn::PlayerSender, raw_payloads::Endpoint};
use horizon_mod_package::content::{Node, NodeKind};
use horizon_protocol::{
    ui_action::{self, Message as Action},
    ui_screen::{self, Message},
};
use mod_api::{PayloadBytes, PayloadId, PlayerRef};

/// A guest may press at most this many buttons in one window of [`PRESS_WINDOW_TICKS`] ticks (a second).
const MAX_PRESSES_PER_WINDOW: u32 = 10;
const PRESS_WINDOW_TICKS: u64 = 20;

/// What the server knows of the declared screen it opened for one guest.
pub(in crate::game) struct UiScreenOpen {
    screen: String,
    window_start: u64,
    presses: u32,
}

impl UiScreenOpen {
    /// Counts one press at game tick `ticks`: true while the guest is within
    /// [`MAX_PRESSES_PER_WINDOW`] presses in the current [`PRESS_WINDOW_TICKS`]-tick window; a new window
    /// starts once the last one has run its length.
    fn press_allowed(&mut self, ticks: u64) -> bool {
        if ticks.saturating_sub(self.window_start) >= PRESS_WINDOW_TICKS {
            self.window_start = ticks;
            self.presses = 0;
        }
        if self.presses >= MAX_PRESSES_PER_WINDOW {
            return false;
        }
        self.presses += 1;
        true
    }
}

/// Whether `node` or a node under it is a button with the id `id`.
fn has_button(node: &Node, id: &str) -> bool {
    (node.kind == NodeKind::Button && node.id.as_deref() == Some(id))
        || node.children.iter().any(|child| has_button(child, id))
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
    /// Tells the player's client to open `screen` (with `theme` or the screen's own). False for a
    /// stale, fake or connectionless player, a client without the channel, and a screen or theme the
    /// game does not have.
    pub(super) fn player_open_screen(
        &mut self,
        player: PlayerRef,
        screen: &str,
        theme: Option<&str>,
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
        let sent = self.send_ui_screen(
            sender,
            &Message::Open {
                screen: screen.to_owned(),
                theme: theme.map(str::to_owned),
            },
        );
        if sent {
            // Only the guests still here keep a record.
            let here: Vec<u32> = self
                .lan
                .as_ref()
                .map(|lan| lan.hub.guests.iter().map(|g| g.conn).collect())
                .unwrap_or_default();
            self.ui_screens_open.retain(|c, _| here.contains(c));
            self.ui_screens_open.insert(
                conn,
                UiScreenOpen {
                    screen: screen.to_owned(),
                    window_start: self.ticks,
                    presses: 0,
                },
            );
        }
        sent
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

    /// A `horizon:ui_action` payload from guest `conn`: a button press or a text field's text. It reaches the
    /// mods (`ui_screen_action`, `ui_screen_text`) only for the screen the server opened for that guest, a
    /// button or text field that screen has, a text within the field's length, and a guest within
    /// [`MAX_PRESSES_PER_WINDOW`] messages a second; anything else is dropped.
    pub(in crate::game) fn guest_ui_action(&mut self, conn: u32, data: &[u8]) {
        let Ok(message) = ui_action::decode(data) else {
            return;
        };
        let screen_id = match &message {
            Action::Press { screen, .. } | Action::Text { screen, .. } => screen.clone(),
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
            Action::Press { button, .. } => has_button(&screen.root, button),
            Action::Text { field, value, .. } => find_field(&screen.root, field)
                .is_some_and(|node| text_fits(value, field_limit(node))),
        };
        if !valid || !open.press_allowed(ticks) {
            return;
        }
        let Some(player) = self.player(uuid) else {
            return;
        };
        match message {
            Action::Press { screen, button } => {
                self.native_ui_screen_action(player, &screen, &button)
            }
            Action::Text {
                screen,
                field,
                value,
            } => self.native_ui_screen_text(player, &screen, &field, &value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(kind: NodeKind, id: Option<&str>, children: Vec<Node>) -> Node {
        Node {
            kind,
            id: id.map(str::to_owned),
            text: None,
            bind: None,
            args: Default::default(),
            language: None,
            children,
            max_length: None,
            slot: None,
            style: Default::default(),
        }
    }

    #[test]
    fn a_press_window_allows_ten_presses_a_second_then_starts_over() {
        let mut open = UiScreenOpen {
            screen: "ruby:card".into(),
            window_start: 100,
            presses: 0,
        };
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
        assert!(has_button(&tree, "go"), "the nested button");
        assert!(!has_button(&tree, "bar"), "a bar is not a button");
        assert!(!has_button(&tree, "nope"));
        let labels_only = node(
            NodeKind::Panel,
            None,
            vec![node(NodeKind::Label, Some("go"), vec![])],
        );
        assert!(
            !has_button(&labels_only, "go"),
            "a label with that id is not a button"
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
}
