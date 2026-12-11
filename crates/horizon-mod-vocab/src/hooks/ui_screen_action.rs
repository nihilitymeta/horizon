//! The `ui_screen_action` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// A player pressed a button of a mod-declared UI screen (`data/<namespace>/horizon/screen/`) that
    /// the server opened on their window with `PlayerRef::open_screen`, or a node the screen file makes
    /// `clickable`. `screen` is the screen's id (`<namespace>:<name>`) and `button` the node's `id` in the
    /// screen file (a clickable list's entries send the list's). `index` is the entry, from 0, of the `list`
    /// the pressed node repeats in, and none for a node outside any list. The server checks, before any mod
    /// hears of it, that this screen is the one it opened for that player, that the screen has such a node
    /// (with an index exactly when the node repeats in a list), and that the player is not pressing faster
    /// than 10 times in a second; anything else is dropped. The index is the player's word for which entry:
    /// check it against the model you sent.
    /// A press the window sends for a screen opened another way (`horizon-ctl screen-open`) is ignored.
    /// Server-side.
    #[hook(
        side = "server",
        contract = "listen",
        neoforge = "none (a mod screen's button; NeoForge has no counterpart)"
    )]
    fn ui_screen_action();
}
