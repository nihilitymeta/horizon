use super::*;

/// The hook point. Does nothing in Horizon until a mod listens.
impl Game<'_> {
    /// `player` pressed `button` of the declared UI screen `screen` the server opened on their window, after
    /// the server checked the screen, the button and the press rate (`guest_ui_action`). Server-side.
    pub(in crate::game) fn native_ui_screen_action(
        &mut self,
        player: PlayerRef,
        screen: &str,
        button: &str,
    ) {
        self.fire_ui_screen_action(player, screen, button);
    }
}
