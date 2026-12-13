# From a Figma frame to a screen

This page takes a screen from a Figma design to a working screen in a Lua mod: converted, opened, filled from
Lua and answering clicks. The Script terminal (the parasite mod's test branch, `wetware-circuits-test`) went this
way, and each step names what it did. The reference for every node, bind and style property is
[design-ui-screens.md](design-ui-screens.md); the Lua calls are in [lua-modding.md](lua-modding.md).

## 1. Design the frame for flexbox

A declared screen in `"units": "dp"` is laid out with flexbox, as Figma's auto layout is. So:

- Build the frame from auto-layout frames: a horizontal one becomes a `row`, a vertical one a `column`, with its
  padding, gap and alignment. Set a child to *fill* to make it grow along its parent or stretch across it, and to
  *fixed* or *hug* to keep its size.
- Fills, inside strokes (per side too) and corner radii carry over. A clipping frame with rounded corners clips
  square in the game; the converter rounds the children in its corners instead.
- Keep icons as frames that hold only vector shapes and have no fill or stroke: each becomes an `image`.
- Name the layers that are live (the converter reads the name):
  - `editor:<id>[:<language>]` on a frame with sample code lines inside: a `code_editor`, with its font, line
    height, padding and token colours taken from the sample.
  - `@<template>` on a text layer: a label that shows bound values, `{<bind>}` in the template becoming an
    argument (`@Ln {@editor.line}, Col {@editor.col}`).
  - Name a vertical frame `list:file:files` or a horizontal one `list:tab:tabs`. The first visible child becomes the template. Other sample rows are dropped.

## 2. Convert it

`tools/figma_screen.py` (a dev tool) reads Figma's REST answer for the frame and writes the screen file, its
translation keys and the list of icons to export:

```sh
FIGMA_TOKEN=... python3 tools/figma_screen.py --figma-file <file key> --node <frame id> \
  --namespace my_mod --lang-prefix my_mod.terminal \
  --out data/my_mod/horizon/screen/terminal.json --lang assets/my_mod/lang/en_us.json \
  --font "IBM Plex Mono/Regular=my_mod:plex_mono" --icons-out icons.json --rects-out rects.json
```

Without a token, save the answer of `GET /v1/files/<key>/nodes?ids=<frame>` to a file and pass it instead of
`--figma-file`. What a screen can't say comes out as a warning, never silently. `--name <id>=<name>` gives a layer
a live name for the run without touching the design, and `--style <id>:<key>=<value>` adds what Figma has no field
for (an editor's `selection` colour).

The original Script terminal frame converts to 169 nodes. Supply a font mapping for Inter Semi Bold as well as IBM Plex Mono to cover the two folder labels.

## 3. Ship what it names

- **Text:** each text is a translation key in `assets/<namespace>/lang/en_us.json` (the converter merges them
  with `--lang`). Never put a sentence in the screen file.
- **Fonts:** a TrueType font the mod ships, `assets/<namespace>/font/<path>.ttf`, named `<namespace>:<path>`. Put
  its licence at the mod's root: the content fence takes no text file under `assets/`.
- **Icons:** export each one in `icons.json` as a PNG to `assets/<namespace>/textures/gui/sprites/<icon dir>/`.

## 4. Open it and compare

Start the game with the mod as a dev mod (`--dev-mod PATH`), then:

```sh
horizon-ctl screen-open my_mod:terminal     # open it over the world, no Lua needed
horizon-ctl screen-inspect                  # every node's rect as the game lays it out
horizon-ctl screen-reload my_mod            # after editing the file: swap it in without a restart
```

Compare `screen-inspect`'s rects with `rects.json`. On the Script terminal snapshot in
[`script-terminal/`](script-terminal/README.md), 113 of 120 rects landed within 2 dp of Figma's; the rest were
a font Figma had and the mod didn't, and code lines split into coloured runs.

## 5. Make it live

A screen the converter wrote is a picture. Five things make it a screen:

- **A model.** The mod opens the screen with a Lua table, its model, and changes it while the screen is open:

  ```lua
  player:open_screen("my_mod:terminal", nil, {
      title = "circuit 02ad50e7",
      files = { { name = "startup.lua", selected = true }, { name = "notes.lua", selected = false } },
      editor = { document = "startup.lua", text = "print('hi')\n" },
  })
  player:update_screen({ status = { text = "saved" } })  -- replaces only the keys it names
  ```

  Both need the `players` power. Each player's model goes to that player only.
- **Binds.** A label, a bar or a code editor reads the model with `"bind": "model.<key>..."`
  (`model.editor.text`, `model.files.0.name`).
- **Lists.** Bind the template label to `item.name`. Set `indent` on the template row (a panel, row or column) to add left padding per level of `item.depth`. On a child such as a chevron, `"visible": "item.open"` includes it only when the bind is a nonzero number or true. Supply a separate `item.closed` flag for the other chevron.
  Inside it, `item.<key>` reads the entry:

  ```json
  {"type": "list", "id": "file", "bind": "model.files", "clickable": true, "children": [
    {"type": "row", "indent": 12, "selected": "item.selected",
     "style": {"fill_selected": "#122219", "border_selected": "#53B973"},
     "children": [{"type": "label", "bind": "item.name", "selected": "item.selected",
                   "style": {"color": "#A8A8A8", "color_selected": "#64F58F"}}]}
  ]}
  ```

  `"direction": "row"` lays a list out across (the terminal's tabs).
- **Clicks.** `"clickable": true` on a node with an id makes it a press. A clickable list makes each entry a press
  named after the list. The mod hears it:

  ```lua
  horizon.on("ui_screen_action", function(event)
      if event.screen == "my_mod:terminal" and event.button == "file" and event.index ~= nil then
          local row = rows[event.index + 1] -- the index is from 0, and the player's word: check it
          ...
          event.player:update_screen({ files = rows_now, editor = editor_now })
      end
  end)
  ```

- **Saving.** A code editor whose `document` names a bind sends its whole text on Ctrl+S, for the document that
  bind reads. The converter doesn't write `document`: add it by hand.

  ```json
  {"type": "code_editor", "id": "buffer", "language": "lua",
   "bind": "model.editor.text", "document": "model.editor.document"}
  ```

  The mod hears the text, line feeds and tabs kept:

  ```lua
  horizon.on("ui_screen_save", function(event)
      if event.screen ~= "my_mod:terminal" or event.editor ~= "buffer" then
          return
      end
      if not is_open(event.player, event.document) then
          return -- the document is the player's word: write only what you offered
      end
      local ok = pcall(function() volume:write(event.document, event.text) end)
      event.player:update_screen({ status = { text = if ok then "saved " .. event.document else "save failed" } })
  end)
  ```

  Ctrl+S queues a request. A rate limit or a failed write can still prevent saving. Show success only
  after the write succeeds. `@editor.dirty` stays set until a reload or undo back to the loaded version.
  A status-only patch leaves the buffer untouched; to clear dirty without losing caret and undo, echo
  the saved text back into the editor's model bind (that reloads the buffer). A server ack that clears
  dirty without a reload is a follow-up.


## 6. Check it in the game

`screen-inspect` prints, for each node, the value its bind reads, whether it shows selected and the list entry
it repeats in, so a script can click a row by its value (`click-at` takes the rect's centre) and check what changed.
Check a screen with two players too: over LAN, each player's screen shows only their own model.

## Limits

- A model is at most 1,040,000 bytes encoded; a string in it at most 32767 bytes. A list shows at most 256 entries,
  and a screen at most 4096 nodes once its lists are repeated.
- A turn sends at most 16 updates and opens at most 8 screens.
- A save is at most 256 KiB (all an editor holds), and a player saves at most twice a second.
