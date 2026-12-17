# Declared screens

[Sketch workflow](screens.md) · [Screen JSON](schema/screen.schema.json) · [Screen XML](schema/screen.xsd) · [Theme JSON](schema/theme.schema.json) · [Theme XML](schema/theme.xsd)

## Files and layout

`data/<namespace>/horizon/screen/<name>.json` declares `<namespace>:<name>`.
XML is an alternative syntax. Use one file per ID. Themes live under `horizon/theme/`.
Keep translated strings in `assets/<namespace>/lang/en_us.json`.

| Element | Use |
|---|---|
| `panel`, `row`, `column` | Group children. Use `gap`, `padding`, `align` and `justify` for spacing. |
| `label`, `bar`, `image` | Show text, a value or a sprite. Use translation keys for static text. |
| `button`, clickable nodes | Give each action a unique `id`. |
| `list` | Bind a collection such as `model.files`. Bind the repeated children to `item.name`, `item.selected`, etc. |
| `text_field`, `code_editor` | Edit a short value or a document. Give a code editor a `document` binding as well as a text binding. |

Layout uses flexbox. Use `grow` to fill remaining space and `shrink` where the
layout can contract. Screens default to GUI pixels. `units: "dp"` uses
density-independent pixels; menus with inventory slots use GUI pixels.

## Editor controls

A `code_editor` or `text_field` may set `"autofocus": true` (one per screen) so typing starts
as soon as the screen opens. Any node may set `"visible": "<bind>"`: while the bind reads a
nonzero number the node and its subtree are laid out and drawn; a missing, zero or nonnumeric
value omits them. Outside a list template the bind can be `model.*`, `@editor.*` (for example
`@editor.dirty`, the `[modified]` marker) or a synced attachment field; inside a template it
reads `item.*` or `model.*`.

A button or clickable node may set `"action": "save"` or `"action": "cut_line"` to run that
built-in action on the focused (or first) code editor instead of sending a `ui_screen_action`
press. A `save` click sends the same multipart `ui_screen_save` as Ctrl+S. Each save carries an
id; when the server has the whole text and accepts it, it answers on `horizon:ui_screen`, and the
editor clears `@editor.dirty` for the version that was sent without reloading the buffer (caret,
undo and scroll stay). Later typing is dirty again. A refused or rate-limited save is answered
with a refusal, and a dropped or unfinished save stays dirty too. The ack is about the client's
dirty bit: `ui_screen_save` remains the write path, and the mod still validates `event.document`
and reports its own status.

A screen may declare `"shortcuts": { "<chord>": "<action>" }`, with `ctrl`, `alt` and `shift`
in any combination around one key (`ctrl+x`, `up`, `ctrl+shift+f`). Declared chords take
precedence over the editor's own bindings. `save` and `cut_line` run on the focused editor;
any other action id reaches the mod as `ui_screen_action`'s `button` (for example `exit`,
`history_prev`, `find`). A code editor's `caret_style` style is `bar` (the default) or `block`.

## Lua and player input

Request the [players power](lua-modding.md#write-powers) for screen writes.
`player:open_screen(id, theme, model)` opens a declared screen for that player.
Use `nil` for the default theme. Check the return value: the client may already
have a screen open. `player:update_screen(patch)` replaces each supplied top-level
model key, so send an entire updated list when changing its contents.
`player:close_screen()` dismisses the screen.

| Event | Check before acting |
|---|---|
| `ui_screen_action` | `event.player`, `event.screen`, `event.button` and optional `event.index`. List indices start at zero; Lua arrays start at one. |
| `ui_screen_text` | Verify `event.field` and validate `event.text` submitted with Enter. |
| `ui_screen_save` | Verify `event.editor` and `event.document` against the player's open document. Ctrl+S submits the whole buffer in `event.text`. |

`ui_screen_save` is a shared server event: every listening Lua mod can read the whole document and
its path, whichever mod owns the screen. Filtering on `event.screen` picks which saves to handle; it does
not make them private. Keep secrets out of a code editor unless you mean to share them with every
listening mod.

A `code_editor` text bind takes a string or an ordered list of strings, for a document too large for one
string. Split the UTF-8 text at character boundaries into strings of at most 32,767 bytes each and send all
the chunks together; they are joined with no separator. The joined text is capped at 256 KiB, and a
non-string chunk is refused. The retained model must fit in one Model message of 1,040,000 bytes. A patch
that goes over that budget, or whose editor text is invalid, is ignored whole, including its editor
changes, and the screen keeps its old model.

Keep authoritative state on the server. A screen showing an item does not give
the player that item. For inventory transfers use a declared menu and server-side
`menu_clicked` handling. See [developer tools](dev-tools.md) for preview and reload.
