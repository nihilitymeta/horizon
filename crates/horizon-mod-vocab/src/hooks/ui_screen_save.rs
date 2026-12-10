//! The `ui_screen_save` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// A player saved (Ctrl+S) the text of a `code_editor` of a mod-declared UI screen that the server
    /// opened on their window with `PlayerRef::open_screen`. `screen` is the screen's id, `editor` the
    /// code editor's `id` in the screen file, `document` the value of the editor's `document` bind when
    /// it saved (the path your screen model gave it; empty without one) and `text` the editor's whole
    /// text, line feeds and tabs kept. The text crosses the connection in parts, so it can be as long as
    /// an editor holds (256 KiB). The server checks, before any mod hears of it, that this screen is the
    /// one it opened for that player, that the screen has a code editor with that id, that the whole text
    /// arrived, is UTF-8 and has no control character but line feeds and tabs, and that the player starts
    /// at most 2 saves a second; anything else is dropped. The document and the text are the player's own
    /// word: check the document against the model you sent before you write anything. Server-side.
    #[hook(
        side = "server",
        contract = "listen",
        neoforge = "none (a mod screen's code editor; NeoForge has no counterpart)"
    )]
    fn ui_screen_save();
}
