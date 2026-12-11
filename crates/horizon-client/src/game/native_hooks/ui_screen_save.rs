use super::*;

/// The hook point. Does nothing in Horizon until a mod listens.
impl Game<'_> {
    /// `player` saved `text` from the code editor `editor` of the declared UI screen `screen` the server
    /// opened on their window, for `document`, after the server checked the screen, the editor, the text and
    /// the rate and put the text's parts together (`guest_ui_action`). Server-side.
    pub(in crate::game) fn native_ui_screen_save(
        &mut self,
        player: PlayerRef,
        screen: &str,
        editor: &str,
        document: &str,
        text: &str,
    ) {
        self.fire_ui_screen_save(player, screen, editor, document, text);
    }
}
