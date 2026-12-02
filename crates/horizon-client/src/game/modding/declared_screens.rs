//! A mod-declared UI screen (`data/<ns>/horizon/screen/*.json|xml`, docs/event-horizon/design-ui-screens.md)
//! on the window. It rides on the native mod screen's life (`Screen::Mod`: over the world, Escape closes
//! it, it does not pause), owned by the reserved name [`DECLARED_SCREEN_OWNER`]; the layout, drawing and
//! hit test are `horizon_client::declared_screen`, which touch nothing of the game.

use super::Game;
use crate::game::Screen;
use horizon_client::{
    declared_screen::{self, Theme},
    hud::HudBatch,
    screen_draw::Measure,
};

/// The name a declared screen opens under as the owner of `Screen::Mod`; no mod has this id.
pub(in crate::game) const DECLARED_SCREEN_OWNER: &str = "horizon:declared_screen";

impl Game<'_> {
    /// Opens the registered screen `id` (`<namespace>:<name>`) over the world. False when there is no
    /// such screen, or one cannot open now (another screen is up, no window, the title screen).
    pub(in crate::game) fn open_declared_screen(&mut self, id: &str) -> bool {
        let Some(screen) = declared_screen::registered_screen(id) else {
            return false;
        };
        if !self.mod_screen_open(DECLARED_SCREEN_OWNER) {
            return false;
        }
        self.declared_screen = Some(screen);
        true
    }

    /// The declared screen being shown, when `Screen::Mod` is open for one.
    fn open_declared(&self) -> Option<&'static horizon_mod_package::content::Screen> {
        self.declared_screen
            .filter(|_| self.screen == Screen::Mod && self.mod_screen() == Some(DECLARED_SCREEN_OWNER))
    }

    /// Whether a declared screen is the open one (the click and draw arms ask).
    pub(in crate::game) fn declared_screen_open(&self) -> bool {
        self.open_declared().is_some()
    }

    /// Lays the screen out in the batch's area and draws it.
    pub(in crate::game) fn draw_declared_screen(&self, batch: &mut HudBatch) {
        let Some(screen) = self.open_declared() else {
            return;
        };
        let m = Measure(&self.gui.atlas.font);
        let translate = |key: &str| horizon_client::lang::get(key);
        // Bindings arrive with the bindings card: until then no value is known.
        let values = |_: &str| None;
        let theme = Theme::vanilla();
        let area = (batch.width as i32, batch.height as i32);
        let laid = declared_screen::layout(screen, &m, &translate, &theme, area);
        let [mx, my] = self.cursor();
        let draws = declared_screen::draw(
            screen,
            &laid,
            &m,
            &translate,
            &values,
            &theme,
            (mx as i32, my as i32),
            0,
        );
        horizon_client::screen_draw::paint(batch, &self.gui.atlas, &draws);
    }

    /// A left click on the open declared screen: the id of the button under the mouse, if any.
    /// Nothing answers it yet (a Lua event is the buttons card): it is logged.
    pub(in crate::game) fn declared_screen_click(&mut self) -> Option<String> {
        let screen = self.open_declared()?;
        let (w, h) = self.gui_size();
        let area = (w as i32, h as i32);
        let m = Measure(&self.gui.atlas.font);
        let translate = |key: &str| horizon_client::lang::get(key);
        let theme = Theme::vanilla();
        let laid = declared_screen::layout(screen, &m, &translate, &theme, area);
        let [mx, my] = self.cursor();
        let id = declared_screen::click(screen, &laid, (mx as i32, my as i32))?;
        log::info!("Horizon: screen {} button {id} pressed", screen.id);
        Some(id)
    }
}
