//! A mod-declared UI screen (`data/<ns>/horizon/screen/*.json|xml`, docs/event-horizon/design-ui-screens.md)
//! on the window. It rides on the native mod screen's life (`Screen::Mod`: over the world, Escape closes
//! it, it does not pause), owned by the reserved name [`DECLARED_SCREEN_OWNER`]; the layout, drawing and
//! hit test are `horizon_client::declared_screen`, which touch nothing of the game. Its look is a theme,
//! resolved once when the screen opens.

use super::{Game, part_scales::synced_number};
use horizon_mod_runtime::attachments::Holder;
use crate::game::Screen;
use horizon_client::{
    declared_screen::{self, Theme},
    hud::HudBatch,
    screen_draw::Measure,
};

/// The name a declared screen opens under as the owner of `Screen::Mod`; no mod has this id.
pub(in crate::game) const DECLARED_SCREEN_OWNER: &str = "horizon:declared_screen";

/// The theme a screen without one is drawn with.
const DEFAULT_THEME: &str = "minecraft:vanilla";

/// A declared screen being shown, with the theme it was opened with.
pub(in crate::game) struct DeclaredOpen {
    screen: &'static horizon_mod_package::content::Screen,
    theme: Theme,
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
        let screen = declared_screen::registered_screen(id)
            .ok_or_else(|| format!("no screen {id}"))?;
        let theme_id = theme.or(screen.theme.as_deref()).unwrap_or(DEFAULT_THEME);
        let theme = declared_screen::resolve_theme(theme_id)?;
        if !self.mod_screen_open(DECLARED_SCREEN_OWNER) {
            return Err("another screen is open, or the world is not showing".to_owned());
        }
        self.declared_screen = Some(DeclaredOpen { screen, theme });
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
            Err(e) => log::debug!("Horizon: a bad ui screen message: {e}"),
        }
    }

    /// The declared screen being shown, when `Screen::Mod` is open for one.
    fn open_declared(&self) -> Option<&DeclaredOpen> {
        self.declared_screen.as_ref().filter(|_| {
            self.screen == Screen::Mod && self.mod_screen() == Some(DECLARED_SCREEN_OWNER)
        })
    }

    /// Whether a declared screen is the open one (the click and draw arms ask).
    pub(in crate::game) fn declared_screen_open(&self) -> bool {
        self.open_declared().is_some()
    }

    /// Lays the screen out in the batch's area and draws it.
    pub(in crate::game) fn draw_declared_screen(&self, batch: &mut HudBatch) {
        let Some(open) = self.open_declared() else {
            return;
        };
        let m = Measure(&self.gui.atlas.font);
        let translate = |key: &str| horizon_client::lang::get(key);
        // A bind (`<namespace>:<name>.<field>`) reads the viewing player's own synced attachment.
        let own = self
            .remote
            .as_ref()
            .and_then(|remote| remote.attachments.get(&Holder::Player(remote.profile())));
        let values = |bind: &str| -> Option<f64> {
            let (attachment, field) = bind.rsplit_once('.')?;
            synced_number(own?, attachment, field)
        };
        let area = (batch.width as i32, batch.height as i32);
        let laid = declared_screen::layout(open.screen, &m, &translate, &open.theme, area);
        let [mx, my] = self.cursor();
        let draws = declared_screen::draw(
            open.screen,
            &laid,
            &m,
            &translate,
            &values,
            &open.theme,
            (mx as i32, my as i32),
            0,
        );
        horizon_client::screen_draw::paint(batch, &self.gui.atlas, &draws);
    }

    /// A left click on the open declared screen: the id of the button under the mouse, if any. The press is
    /// told to the server (`horizon:ui_action`), which answers only for a screen it opened on this window.
    pub(in crate::game) fn declared_screen_click(&mut self) -> Option<String> {
        let open = self.open_declared()?;
        let (w, h) = self.gui_size();
        let area = (w as i32, h as i32);
        let m = Measure(&self.gui.atlas.font);
        let translate = |key: &str| horizon_client::lang::get(key);
        let laid = declared_screen::layout(open.screen, &m, &translate, &open.theme, area);
        let [mx, my] = self.cursor();
        let id = declared_screen::click(open.screen, &laid, (mx as i32, my as i32))?;
        let screen_id = open.screen.id.clone();
        log::info!("Horizon: screen {screen_id} button {id} pressed");
        self.send_ui_action(&screen_id, &id);
        Some(id)
    }

    /// Tells the server a button of `screen` was pressed, when the connection reads the channel.
    fn send_ui_action(&mut self, screen: &str, button: &str) {
        use horizon_protocol::ui_action::{self, Action};
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        let Ok(body) = ui_action::encode(&Action {
            screen: screen.to_owned(),
            button: button.to_owned(),
        }) else {
            return;
        };
        let endpoint = remote.session.payload_endpoint();
        let _ = self.queue_current_payload(
            endpoint,
            &mod_api::PayloadId(ui_action::CHANNEL.into()),
            mod_api::PayloadBytes(body),
        );
    }
}
