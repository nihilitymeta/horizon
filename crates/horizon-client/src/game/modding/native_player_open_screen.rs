//! `player_open_screen`: a server mod opens one of its declared UI screens on a player's window, by
//! the engine payload `horizon:ui_screen` (docs/event-horizon/design-ui-screens.md). The server only
//! sends a screen and theme it has registered itself; the client draws it as `screen-open` does.

use super::Game;
use horizon_client::{declared_screen, raw_payloads::Endpoint};
use horizon_protocol::ui_screen::{self, Message};
use mod_api::{PayloadBytes, PayloadId, PlayerRef};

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
        let Some(sender) = self.open_screen_target(player) else {
            return false;
        };
        let message = Message::Open {
            screen: screen.to_owned(),
            theme: theme.map(str::to_owned),
        };
        let Ok(body) = ui_screen::encode(&message) else {
            return false;
        };
        self.queue_current_payload(
            Endpoint::server(sender),
            &PayloadId(ui_screen::CHANNEL.into()),
            PayloadBytes(body),
        )
        .is_ok()
    }

    /// The sender of a placed, online player whose client reads the channel: the single-player owner
    /// too, whose window is a guest of its own server.
    fn open_screen_target(&self, player: PlayerRef) -> Option<horizon_client::lan::conn::PlayerSender> {
        (self.native_lifecycle.epoch()? == player.entity().epoch()).then_some(())?;
        let hub = &self.lan.as_ref()?.hub;
        let guest = hub.guests.get(
            hub.guests
                .identity_index(player.uuid(), player.entity().id())?,
        )?;
        (guest.placed && guest.participates_online() && guest.negotiated_ui_screen())
            .then(|| guest.sender.clone())
    }
}
