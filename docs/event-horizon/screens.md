# From a sketch to a playable screen

Sketch the view in Figma, Penpot or on paper. A screenshot with notes is enough.
Tell the developer what the player is trying to do, what must stay visible, and
what changes when the player clicks, types or resizes the window.

## Turn the sketch into a layout

For a script terminal, the important detail might be “keep the file tree visible
while editing, and show whether the file is saved.” The exact sidebar width is
less important. A developer could implement that as:

```text
column
  row
    list          files and current selection
    code_editor   takes the remaining width
  label           save status
```

Declare the layout in `data/<namespace>/horizon/screen/<name>.json` or `.xml`.
Use [the JSON schema](schema/screen.schema.json) or [the XML schema](schema/screen.xsd)
for properties. Use rows and columns for layout, flexible sizes where space needs
to grow, and translation keys for static labels. Export individual icons as sprites.
The sketch itself is not an asset or an input to the build.

## Connect the behaviour

With the `players` power, `player:open_screen(id, theme, model)` supplies initial
values. Bind the file list to `model.files`. On `ui_screen_action`, check the screen
and button, then validate the zero-based index against that player's current files.
Use `player:update_screen(patch)` to change the selection and editor contents.
For `ui_screen_save`, check the document belongs to that player before writing.
Rust handles layout, rendering and input. See the [screen reference](design-ui-screens.md)
and [permissions](lua-modding.md#write-powers).

## Adjust it in the game

Start with `--dev-mod PATH` and [developer tools](dev-tools.md). With `horizon-ctl`
connected to the game, substitute your mod and screen IDs:

```sh
horizon-ctl screen-open my_mod:terminal
horizon-ctl screen-inspect
horizon-ctl screen-reload my_mod
```

Preview the layout, then open it through the mod to test the real data and actions.
Try a narrow window, a long filename, an empty list and a save. If the editor gets
cropped, adjust the layout even if the sketch used a fixed width. Review an in-game
screenshot and the interaction together. Pixel matching is not an acceptance test.
