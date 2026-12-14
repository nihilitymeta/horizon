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

Keep authoritative state on the server. A screen showing an item does not give
the player that item. For inventory transfers use a declared menu and server-side
`menu_clicked` handling. See [developer tools](dev-tools.md) for preview and reload,
and [implementation notes](research/screen-history.md) for the underlying host.
