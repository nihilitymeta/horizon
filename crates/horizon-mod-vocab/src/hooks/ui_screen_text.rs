//! The `ui_screen_text` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// A player submitted (Enter) the text of a `text_field` of a mod-declared UI screen that the server opened
    /// on their window with `PlayerRef::open_screen`. `screen` is the screen's id, `field` the text field's `id`
    /// in the screen file and `text` what the box held. The server checks, before any mod hears of it, that this
    /// screen is the one it opened for that player, that the screen has a text field with that id, that the text
    /// has no control character and is at most the field's `max_length` characters (32 when the field sets none),
    /// and that the player is not sending faster than 10 times in a second; anything else is dropped. The text is
    /// the player's own input: validate it like any other. Server-side.
    #[hook(
        side = "server",
        contract = "listen",
        neoforge = "none (a mod screen's text field; NeoForge has no counterpart)"
    )]
    fn ui_screen_text();
}
