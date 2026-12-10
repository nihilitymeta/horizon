# Design: the script terminal, and what the screen system needs for it

> **Proposal.** The owner asked for it (2026-12-07) as the first UI of the parasite mod's wetware-circuit test
> branch (`wetware-circuits-test` in horizon-parasite-mod). Cards below land one at a time, each when that
> branch's script needs it ([DIRECTION.md](DIRECTION.md)).

The target is a Figma mock, "Script terminal" (the owner's Figma file `script-terminal`, frame `2:2`): an 880×466
code editor for the Lua a circuit runs. Minecraft's art style is not a goal for this screen. What the frame holds:

| Part | Figma | What it needs |
|---|---|---|
| Frame | black, 1 px `#52D77B` border, 12 px corner radius, clips its contents | border width, corner radius, clip |
| File sidebar (216 wide) | `#121212`; folders `scripts` (open) and `lib` (closed) with chevron, folder icon, a 21×21 "new file" button; under `scripts` a "New folder" row and four `.lua` files; the open file is a row with `#122219` fill, `#53B973` border, radius 5 and a dot | a tree or list from data, icons, a selected state on any row, clickable rows |
| Divider | 1 px `#327A48` | fixed width, grow to full height |
| Tabs (40 high) | an active tab (2 px `#64F58F` accent on top, close icon) and an inactive one, then a "+" button | list from data, selected state, per-side border (right edge only) |
| Breadcrumb (37 high) | `scripts › door_control.lua`, 11 px | text from data, icon between |
| Buffer | 22 px lines; a 57 px gutter with right-aligned numbers; the current line on `#141414` with its number in green; a 1.5 px green caret; Lua coloured by token (keyword `#64F58F`, function name `#A5D9B4`, string `#C9EDB8`, comment `#909090`, text `#E6E6E6`) | a multi-line code editor widget |
| Status bar (32 high) | left "✓ Saved"; right `Ln 11, Col 21`, `Spaces: 2`, `UTF-8`, `Lua`, spread apart (`justify-between`) | client-side values (caret, dirty flag), text with arguments |
| Type | Inter Semi Bold 12 (folder names), IBM Plex Mono 11 to 13 (everything else) | a TrueType font and a size per text node |

## What the screen system has today

Screens are data (`data/<ns>/horizon/screen/*.json|xml`, [design-ui-screens.md](design-ui-screens.md)); Rust lays
them out and draws them (`crates/horizon-client-render/src/declared_screen.rs`); Lua opens them and hears buttons
and text fields. Nodes: `panel`, `row`, `column`, `label`, `button`, `bar`, `text_field`, `item_slot`,
`player_inventory`. Style (`crates/horizon-mod-package/src/content/style.rs`): fill and one border colour, a sprite,
padding and gap, a few sizes up to 512, label colour and shadow.

Not one region of the mock can be drawn with that. The gaps, by what blocks the mock:

1. **Layout.** A row or column centres every child across and has no size of its own. There's no fixed or
   percentage width/height, no grow (`flex: 1` on the editor and the buffer), no `justify` (the status bar's
   `space-between`), no `align` (everything here is start-aligned), no per-side padding, and no clipping.
2. **Units.** Layout is in Minecraft GUI pixels with sizes capped at 512. An 880 px wide design doesn't fit at GUI
   scale 2 on 1080p (960 GUI px across), and 12 px text at scale 2 is 24 physical px. The mock is in logical
   pixels, as the launcher and `ui_theme.rs` already lay out (`dp`).
3. **Looks.** There's no corner radius, border width or per-side border, no font family or size (only the vanilla
   8 px font), no image or icon node (a sprite is only a panel or button background), and only a button has a
   hover state. Nothing can look selected.
4. **Text.** Every text is a translation key; a `bind` reads only a number. File names, paths and code aren't
   numbers, and "Ln {line}, Col {col}" needs a key with arguments.
5. **Dynamic content.** The tree, the tabs and the lines change with the circuit's files. A screen file is fixed.
6. **Editing.** `text_field` is one line through `screen_draw::TextField`, without copy and paste. What it sends
   up is at most 1024 bytes with no control characters, so no newlines (`horizon-protocol/src/ui_action.rs`).

The engine already has most of the drawing pieces: `ui_theme.rs` draws rounded rectangles and 1 px rounded
borders, rasterizes TrueType with `ab_glyph` (the theme ships Geist and Geist Mono), and lays out in dp.
`screen_draw::Draw::Scissor` clips. The vanilla font system takes `ttf` providers. `horizon-client-input` has
the clipboard. A synced attachment's value is a whole NBT compound, not only a number
(`Attachments::encoded_value`).

## Proposed: a more modern screen system

The current helper copied LDLib2's three layers (tree, file, code). This keeps them and modernises each one.

- **Layout is flexbox, by [Taffy](https://github.com/DioxusLabs/taffy).** Figma's auto layout is flexbox, so a
  frame maps 1:1. `get_design_context` already describes this mock in flex terms (`flex-col`, `gap`, `px`,
  `justify-between`, `flex-[1_0_0]`). Taffy is the layout crate behind Bevy UI and Dioxus, and the launcher's
  lockfile already carries it (0.15, through GPUI). It replaces the hand-written stacking in `declared_screen::layout`.
  `row` and `column` stay as names for a flex container; `panel` becomes a flex container with a background.
- **Style properties become CSS-like, on every element:** `width`, `height` (px or %), `min_*`/`max_*`, `grow`,
  `shrink`, `justify`, `align`, `padding` (one or four values), `gap`, `border` (colour, width, per side),
  `radius`, `fill`, `fill_hover`, `fill_selected`, `clip`, `font`, `size`, `color`. The 512 cap rises to the dp
  screen size. Themes and per-node overrides stay as they are.
- **A screen says its units:** `"units": "dp"` lays out in logical pixels at the window's scale factor, drawn
  through `ui_theme`'s path with smooth fonts. Leaving it out keeps GUI pixels and the vanilla font, so existing
  screens don't change.

### New nodes

| Node | What |
|---|---|
| `image` | A mod's PNG sprite at a size, optionally tinted. Icons are exported from Figma as PNG at 2× or 4×. |
| `text` | `label` with `font`, `size` and `color`; `text` is a key with arguments (`"key": "terminal.status.pos", "args": {"line": "@editor.line"}`) or a bound string. |
| `list` | Repeats a `template` child for each entry of a bound list (`"bind": "model.files"`); `@item.<field>` inside the template reads the entry. Clicking an entry sends `ui_action` with the list id and the entry's index. |
| `code_editor` | Multi-line editor: caret, selection, mouse and keys, vertical and horizontal scroll, gutter with line numbers, current-line fill, tab inserts N spaces, copy/cut/paste, undo/redo. Syntax colours come from a tokenizer per `language` (Lua first: keyword, builtin, function name, string, number, comment), coloured by the theme's token keys. All editing is local; only **save** (Ctrl+S or a button bound to `save`) sends the text. |

Any node with an `id` and `"clickable": true` becomes a hit target with hover and pressed looks, so rows and tabs
don't need to be buttons.

### Data in and out

- **In: a screen model.** Instead of one synced attachment per number, the server sends the open screen a model:
  an NBT compound on the existing `horizon:ui_screen` payload (`Open {screen, theme?, model?}` plus a new
  `Model {patch}` kind). Lua calls `player:open_screen(id, theme, model)` and `player:update_screen(patch)`, both
  under the same `players` power. Binds read paths in it (built as `model.files.2.name`: see design-ui-screens.md, EVE-69). Attachment binds keep working.
  A model is one per open screen, so it doesn't leak to other players.
- **Client-only values** (LDLib2's third kind of binding): `@<node id>.<field>` reads a widget's own state:
  `@editor.line`, `@editor.col`, `@editor.dirty`, `@editor.language`. The status bar reads these and never asks
  the server.
- **Out: save.** A new `ui_action` kind, `Save {screen, editor id, document id, text}`. Its text allows `\n` and
  `\t` (no other control characters) and has its own cap, 16 KiB to start: a serverbound custom payload can't go
  past 32767 bytes, so anything larger is sent in parts. The server checks the screen is the one it opened, the
  editor exists, the cap and a rate. Then it fires `ui_screen_save(player, screen, editor, document, text)` to Lua,
  which validates and stores the file. Tree and tab clicks are plain presses with an index.

## Cards, in the order the parasite branch needs them

| # | Card | Done when |
|---|---|---|
| 1 | Taffy layout + dp units + CSS-like sizing | The mock's frame, sidebar, divider, tab bar, breadcrumb, buffer area and status bar lay out at their Figma rects (±1 dp) as static panels. Existing screens draw the same. |
| 2 | Looks: radius, border width/sides, clip, fonts and sizes, `image`, `text` with args | A static copy of the whole mock (fixed text, PNG icons) matches the Figma screenshot by eye. |
| 3 | `code_editor` (local editing, Lua colours, gutter, scroll, clipboard, undo) | A 200-line file scrolls, edits and colours like the mock's buffer; the client-only `@editor.line/col` fill the status bar. |
| 4 | Screen model + `update_screen` + `list` + clickable/selected | The tree and tabs come from Lua's model; clicking a file opens it in the editor, and the active row and tab show selected. |
| 5 | `Save` action + `ui_screen_save` hook | Ctrl+S reaches Lua with the exact multi-line text; refusals (size, wrong screen, rate) are tested. |
| 6 | Figma → screen converter (`tools/figma_screen.py`, dev only) | Given the frame's design-context JSON, it writes the screen file and theme. Layers named with a prefix (`list:`, `editor:`, `@`) become live nodes, and icons are listed for export. |

Cards 1 to 3 are client-only and generic. Card 4 needs a Lua verb (`update_screen`), so under the binder freeze
(EVE-59) it gets a filed "blocked by missing verb" issue citing the parasite branch's script.

## Not part of the UI, but blocking the circuit

The lore's design ([SUB-005 Wetware Circuits](https://github.com/nihilitymeta/lore/blob/main/substrate/SUB-005-wetware-circuits.md),
ADR-0011 and ADR-0012) makes the circuit an in-world computer. It's a stationary block assembled from parts,
programmed in Lua against the `cortical` library (`open`, `status`, `stim`, `read`, `loop`, `record`) and a
curated world interface (use, place, break, attack, interact, containers, redstone on six sides, sensing),
acting through an invisible proxy body at the block. The mock's code (`world:find`, `door:setOpen`) is that
kind of API.

Running it means running a **player's** Lua on the server. It can't run in the mod's own VM, which holds the
mod's powers. It needs a separate Luau sandbox per circuit: memory, time and instruction budgets, a watchdog that
stops the program and leaves the circuit alive (the lore's failure table), no `horizon`, no `require` beyond the
curated libraries, and only the calls the mod exposes. That's an Event Horizon host feature with its own
security review, separate from these cards.

## Decided (2026-12-07, the owner)

- **Font:** IBM Plex Mono (SIL OFL 1.1), shipped in the parasite mod's assets and named by the theme. The
  folder headers' Inter is drawn in Plex Mono too for now. Icons are placeholders: this screen is a test of
  what the engine can do, not of art.
- **The circuit is the item; the block is a wetware container** (a life support unit) you put a circuit into.
  The container keeps the culture alive and gives the circuit its body, redstone and terminal.
- **A circuit has a filesystem, not an NBT blob.** Like a ComputerCraft computer, a program can read and write any
  files, so NBT on the item isn't enough (see below).
- **Simple text editor first.** A node-based editor is a later idea.

## Circuit storage: files, as ComputerCraft does it

ComputerCraft gives each computer and floppy disk an id. The item holds only the id and a label; the files live
in the world save (`computercraft/computer/<id>/`, `computercraft/disk/<id>/`) under a per-drive quota (1 MB for a
computer, 125 KB for a disk by default, both configurable). Programs use `fs` (list, open, read, write, copy,
move, delete, make a directory, free space) on any file, text or binary. Copying a program to another computer
is a file copy between mounted drives, not an item copy.

The same for circuits:

- **The circuit item holds an id** (`custom_data`: `{circuit: "<uuid>", label?}`): a few bytes, so slot sync,
  chests and saves stay cheap, and no NBT string limit applies to programs.
- **Files live in a volume in the world save,** under the mod's own folder
  (`<world>/horizon-mod-data/event_horizon_lua/volumes/<mod id>/<volume id>/`, built: EVE-74, see
  [lua-modding.md](lua-modding.md#volumes-files-in-the-world-save)). One volume per circuit, and later one per program disk.
  Server only: the source isn't synced to clients (the lore's "Sync" line). The terminal is sent the files it
  opens.
- **A mod reaches volumes through a new host verb family** (Rust), scoped to its own folder:
  `horizon.volume(id)` gives a `VolumeRef` with `list`, `read`, `write`, `append`, `delete`, `exists`, `is_dir`,
  `mkdir`, `move`, `copy`, `size`, `free`, and `copy_volume(from, to)`. Lua strings are binary-safe, so any data
  works.
- **Paths are checked by the host:** relative, normalised, no `..` or absolute paths, a character set and a
  depth and name-length cap, a file-count cap. Writes are atomic (temp file then rename).
- **Quotas are owner limits:** bytes and files per volume, volumes per mod, with defaults like ComputerCraft's
  (1 MiB per circuit) and owner ceilings, the same way `[limits]` works for explosions.
- **Player programs get `fs`** inside their sandbox (EVE-71), scoped to their circuit's volume, plus a mounted
  disk's volume when one is present, as `disk/` is in ComputerCraft.
- **Copying programs** is a file copy: from the terminal (copy to or from a program disk) or `fs.copy` in a
  program. A circuit item duplicated by creative pick-block or a dupe shares its volume, as a duplicated
  ComputerCraft computer does. Decided (the owner, 2026-12-07): sharing is fine for now; circuits don't need
  to be unique.

The NBT limits (64 KiB per NBT string, 32 KiB serverbound payload) no longer touch program size. The save action
(EVE-70) still sends a file up from the editor, in parts when it's large, and its cap is the volume's free space.
