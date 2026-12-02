use super::*;

/// The hook point. Does nothing in Horizon until a mod listens.
impl Game<'_> {
    /// `player` submitted `text` from the text field `field` of the declared UI screen `screen` the server opened on
    /// their window, after the server checked the screen, the field, the text and the rate (`guest_ui_action`).
    /// Server-side.
    pub(in crate::game) fn native_ui_screen_text(
        &mut self,
        player: PlayerRef,
        screen: &str,
        field: &str,
        text: &str,
    ) {
        self.fire_ui_screen_text(player, screen, field, text);
    }
}
