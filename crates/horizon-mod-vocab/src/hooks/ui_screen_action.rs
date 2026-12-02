//! The `ui_screen_action` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// A player pressed a button of a mod-declared UI screen (`data/<namespace>/horizon/screen/`) that
    /// the server opened on their window with `PlayerRef::open_screen`. `screen` is the screen's id
    /// (`<namespace>:<name>`) and `button` the button's `id` in the screen file. The server checks, before any
    /// mod hears of it, that this screen is the one it opened for that player, that the screen has such a
    /// button, and that the player is not pressing faster than 10 times in a second; anything else is dropped.
    /// A press the window sends for a screen opened another way (`horizon-ctl screen-open`) is ignored.
    /// Server-side.
    #[hook(
        side = "server",
        contract = "listen",
        neoforge = "none (a mod screen's button; NeoForge has no counterpart)"
    )]
    fn ui_screen_action();
}
