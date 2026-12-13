# Design: new screens for Lua mods

> **Proposal only.** Not the roadmap. Do not implement from this note alone — see
> [DIRECTION.md](DIRECTION.md).

Goal: a Lua mod can open its own screen (a status panel, a harvest window, a settings page) without Rust
written per screen. Rule from [rust-or-lua.md](rust-or-lua.md): Rust provides the verbs, Lua composes them.
The parasite mod needs this for new UIs (see the handoffs). This note is the design and the split into cards;
nothing in it is built yet.

## What exists today (checked in the code, 2026-12-01)

- A mod package already declares menu *types* as data: `data/<ns>/horizon/menu/<name>.json` gives a slot count,
  data slots, take-only result slots, and optionally a crafting grid or linked slots
  (`MenuType`, `crates/horizon-mod-package/src/content.rs`). What it does not give is a layout: the slots are
  placed by a native mod's `menu_screen` hook.
- `horizon.menu_part(menu_type, handlers)` attaches Lua to a menu type. One handler is bound to Lua:
  `menu_still_valid`. The other three (`menu_screen`, `menu_slot_rules`, `menu_transfer`) are listed but not
  bound (`crates/event-horizon-lua/src/generated/menu_parts.rs`).
- `menu_screen` (the hook that would lay a content menu out) answers a `Screen`
  (`crates/horizon-mod-vocab/src/client/types.rs`): a size, one position per container slot, where the player
  inventory sits, and flags for drawing its own title and background. It is a slot layout, not a widget tree,
  and it is for native mods.
- Client screen hooks (`screen_key_pressed_pre`, ...) exist in the generated hook list but are not exposed to
  Lua (handoff: client Lua hooks are not exposed).
- Horizon's own overlays are drawn in Rust by the HUD kit (`crates/horizon-client-render/src/hud_kit/`,
  [ui-kit.md](../ui-kit.md)): immediate mode, no state of its own. Horizon-only UI follows
  [design-system.md](../design-system.md).
- Synced attachments reach every client (`Attachments::encoded_value`, used by `part_scales`), and a mod can
  send payloads over negotiated channels (`raw_payloads`). Both are candidates for the data going into a screen
  and the events coming out of it; the payload side has not been checked for this use.

## What other libraries do (read 2026-12-01)

LDLib2 (NeoForge) and owo-ui (Fabric), the two UI libraries most mods lean on:

- **Three layers.** A tree of components with a flex-style layout engine; a declarative file for the tree
  (LDLib2: XML plus a CSS-like stylesheet; owo-ui: XML models with templates); code for bindings and logic.
- **The file is a resource.** owo-ui loads `assets/<mod>/owo_ui/<name>.xml` through the resource packs, so a
  pack can override a UI and dev mode reloads it. LDLib2 ships an XSD so editors validate and autocomplete.
- **Server-backed and client-only screens are different things.** LDLib2's server-backed UI is a vanilla-style
  Menu with the server authoritative, and bindings come in three kinds: two-way, server-to-client read-only,
  and client-only. Events go back to the server as RPCs.
- **A UI opens by id from a trigger.** LDLib2 has a block factory, a held-item factory and a "player" factory
  (any server-side call: a command, a key). The mod registers a builder under an id on both sides, and the
  server opens it by id.
- **Scripting exposes the whole toolkit.** LDLib2's KubeJS binding hands scripts every UI class
  (`@KJSBindings`), and scripts build element trees directly.
- **The library is an ordinary dependency** (a Maven artifact, or a jar required on both sides).

## Proposed design

Horizon does not copy the last two points. Its Lua host is guarded (powers, reviewed writes, time budgets), and
Lua is throttled per turn, so a widget tree built from Lua every frame is the wrong shape. Instead:

1. **A screen is a data file in the mod package**, `data/<namespace>/horizon/screen/<name>.json` or
   `<name>.xml`. JSON and XML can say exactly the same things: both parse into one in-memory tree, and a test
   holds that the same screen written both ways gives the same tree, so neither is second class. The tree is
   small: `panel`, `row`, `column`, `label`, `button`, `bar`, later `item_slot` and `text_field`. Text is always
   a translation key (the repo rule: no hardcoded user-facing strings), never a literal. The package validates
   it as it does `part_scales`: limits on count and depth, namespaced ids, ids that buttons and bindings refer
   to must exist. A JSON schema and an XSD ship beside the docs for editors.
2. **Rust lays out and draws it**, with the HUD kit's pieces. No Lua runs per frame.
3. **Lua opens it and answers it.** A server-side verb opens a screen by id for a player. A button press comes
   back as one event (`screen_action`: screen id, button id, player) that the server validates against the
   declared buttons and rate-limits before it reaches Lua. Lua then writes attachments, inventories or runs its
   rules, as it does elsewhere.
4. **Labels and bars read synced attachments** (`bind: "<namespace>:<name>.<field>"`, read-only,
   server-to-client), the way `part_scales` already does. This is the cheap, multiplayer-correct first
   version of data binding.
5. **Slots and menus come later, and the layout is the missing half.** A screen file can name a declared menu
   type (`menu: "<ns>:<name>"`) and place its slots with `item_slot` elements (slot index, position), which is
   exactly what `menu_screen` answers for native mods today. The menu type itself already exists as data, so
   this reuses it: the screen file supplies the layout, the server stays authoritative as vanilla's menus are.
   It is still its own card, after the rest works.
6. **No UI library to depend on.** It is part of the engine, like the Lua host.

## File format (built in the package, 2026-12-01)

`data/<namespace>/horizon/screen/<name>.json` or `<name>.xml`; the id is `<namespace>:<name>`. Two files for
one id (`a.json` and `a.xml`) are refused. Both give one `Screen` (`crates/horizon-mod-package/src/content/screen.rs`).

```json
{"theme": "ruby:dark", "menu": "ruby:press",
 "root": {"type": "panel", "id": "x", "children": [
   {"type": "label", "text": "ruby.ui.title"},
   {"type": "button", "id": "go", "text": "ruby.ui.go"},
   {"type": "bar", "bind": "ruby:seat.level"}]}}
```

```xml
<screen theme="ruby:dark" menu="ruby:press">
  <panel id="x">
    <label text="ruby.ui.title"/>
    <button id="go" text="ruby.ui.go"/>
    <bar bind="ruby:seat.level"/>
  </panel>
</screen>
```

Rules (one checker for both): at most 256 nodes and 16 levels; an `id` is `[a-z0-9_]` up to 32 and unique in the
screen; only a panel, row or column has children; only a label or button has `text`, and it is a translation key,
never a sentence; only a label or bar has `bind` (`<namespace>:<name>.<field>`, the namespace one the mod owns);
a label needs `text` or `bind`, a button needs `id` and `text`, a bar needs `bind`. In XML, `<screen>` holds exactly
one node, and a DOCTYPE, CDATA, processing instructions and text content are refused. `theme` and `menu` are
checked for syntax only here; whether they exist is checked when they are used. Editors validate with
[schema/screen.schema.json](schema/screen.schema.json) and [schema/screen.xsd](schema/screen.xsd).

## Drawing (built, 2026-12-02, issue #91)

- `horizon_client::declared_screen` (`crates/horizon-client-render/src/declared_screen.rs`) is pure: `layout`
  places every node, `draw` gives a `screen_draw::Draw` list, `click` finds the button under the mouse. Row and
  column stack children with a gap and centre them across; a panel adds padding and a background; the root is
  centred in the GUI area. A bar shows its bound value as a fraction from 0 to 1 (an unknown value is empty).
  Every colour, the gap and the padding come from a `Theme`; only `Theme::vanilla()` exists until the themes card.
- The screens of the loaded mods are registered once at startup (`register_screens`; a change needs a restart,
  as menu types do).
- The game hosts a screen on the native mod screen's life (`Screen::Mod`, owner `horizon:declared_screen`): over
  the world only, Escape closes it, it does not pause. `game/modding/declared_screens.rs` opens, draws and
  clicks it. A click on a button is logged (`screen <id> button <id> pressed`); the Lua event is the buttons card.
- `horizon-ctl screen-open <namespace>:<name>` opens one without Lua (the Lua verb is its own card).
- Checked in a real game (IntegratedGpu, GUI scale 3): the parasite sample's `status` screen, written as JSON
  and as XML, draws the same panel, translated text, vanilla buttons and an empty bar; both buttons log their
  press, a click on empty space and a right click do nothing, Escape closes it and it reopens.

## Opening from Lua (built, 2026-12-02, issue #92)

- `PlayerRef:open_screen(screen, theme?)` (vocab `player_open_screen`, behind the `players` power: opening a screen
  takes over a player's view, as `send_map` and `disconnect` act on a player's client, so it needs the owner's
  grant; this refines the "a power named `ui`" idea above, which would have added a thirteenth power for one verb).
  It returns true when the player's client was told.
- The server checks the screen and theme exist in its own registry, finds the player's connection (the
  single-player owner's window too) and sends the engine payload `horizon:ui_screen` (clientbound, optional like
  attachment sync, codec in `crates/horizon-protocol/src/ui_screen.rs`: `Open {screen, theme?}` or `Close`). A
  vanilla client never offers the channel, so the call returns false. The window opens only screens it has
  registered itself.
- The guard (`powers.rs`) refuses before the host sees the call: ids that are not `<namespace>:<path>` strings of
  at most 128 bytes without control characters, and more than 8 opens in one hook turn.
- Checked in a real game: the parasite sample's `/parasite_status` command opens the status screen on the player
  who typed it, with the grant; without the grant the call is refused naming the `players` power; a LAN guest who
  typed it got the screen on its own window while the host's stayed on the world.

## Button events (built, 2026-12-02, issue #93)

- A press of a declared screen's button is told to the server on the serverbound engine payload `horizon:ui_action`
  (codec `crates/horizon-protocol/src/ui_action.rs`: the screen id and the button id, the button `[a-z0-9_]` up to
  32 bytes). The window sends it whenever a button is pressed; only a connection that negotiated the channel
  has it read.
- The server (`game/modding/native_player_open_screen.rs`) remembers the one screen it opened for each guest
  (`ui_screens_open`, by connection, kept only for guests still here) and drops a press unless: the screen is the one
  it opened for that guest, the screen has a button with that id, and the guest is within 10 presses in a
  20-tick window. What passes fires the server hook `ui_screen_action(player, screen, button)` (listen), so a Lua mod
  hears `event.player` (a handle it can answer through), `event.screen` and `event.button`.
- `PlayerRef:close_screen()` (the `players` power, like `open_screen`) closes the screen from the server.
- Not tracked: the server does not learn when the player closes a screen with Escape, so after that a modded client
  could still send a press for the last screen the server opened. It can only cause the event its own player could
  cause by opening the screen again, and the rate window bounds it.
- This card also reserved both engine channels in `horizon-protocol`'s channel table
  (`packets/custom_payload.rs`), which #92 had left out: with them reserved, a mod cannot declare `horizon:ui_screen`
  or `horizon:ui_action` itself.
- Checked in a real game: pressing the sample's `other` button logs the event on the server and leaves the screen;
  pressing `close` runs the Lua handler, which closes the screen from the server; a click on empty space does
  nothing; the same with a LAN guest, whose presses crossed the real connection and whose screen the host's
  handler closed while the host's window stayed on the world.

## Bindings (built, 2026-12-02, issue #94)

- A `bind` (`<namespace>:<name>.<field>`) on a label or bar reads that field of the **viewing player's own** synced
  attachment `<namespace>:<name>`: the one holder every screen has, which the server already syncs to its owner
  wherever they are. A mod sets it with `horizon.attachment_set(player, key, {field = n}, {sync = true})`; the
  screen follows it live, with no reopening. It reads the same way as `part_scales` (`Attachments::encoded_value`).
- A label shows the number as it is (`60`), or `?` while the attachment or field is absent or not a number. A bar
  shows `value / max` clamped to 0..1, where `max` is the bar's style property (a whole number, default 1; a `max` of 0
  is read as 1): `"style": {"max": 100}` makes a 0 to 100 value fill the bar.
- Other holders (a mob the player looks at, the level) are not bindable yet; that needs a way for a screen to name
  them and is not on a card.
- Checked in a real game: the sample's status screen opens with `?` and an empty bar, then `/parasite_infect 60` and
  `100` move the label and bar live; a LAN guest's own typed value shows on its own screen, and the host changing
  its own level did not change the guest's.

## Text fields (built, 2026-12-02, issue #96)

- A `text_field` node: `{"type": "text_field", "id": "name", "text": "<hint key>", "max_length": 16}` or
  `<text_field id="name" text="<hint key>" max_length="16"/>`. The `id` is required; `text` is the hint shown while
  the box is empty and unfocused (a translation key); `max_length` is 1 to 256 characters, 32 when left out; it has
  no `bind` and no children. A theme styles it with `fill`, `border`, `color`, `width` and `height` (the focused border
  colour belongs to the theme and has no property yet).
- The window keeps each field's editing state in the open screen and uses the existing `screen_draw::TextField` widget
  for the text, caret, selection and keys, so editing matches Horizon's other text boxes: click to focus and place the
  caret, type (the keyboard, an IME commit or `horizon-ctl type`), Backspace, Delete, arrows, Home, End and Ctrl+A edit,
  Tab moves to the next field, Escape closes the screen, and Enter submits. Copy, paste and cut are not wired yet.
- Enter sends the text on the serverbound `horizon:ui_action` payload (now a press or a text: a varint kind, then the
  screen id, the field id and the value; at most 1024 bytes of UTF-8 and no control character).
- The server (`guest_ui_action`) drops it unless: the screen is the one it opened for that guest, the screen has a text
  field with that id, the text is at most the field's `max_length` characters (32 by default; characters, not bytes),
  and the guest is within 10 messages a second. What passes fires the server hook
  `ui_screen_text(player, screen, field, text)`, which a Lua mod hears as `event.player`, `event.screen`,
  `event.field` and `event.text`. The text is the player's own input: a mod validates it as it needs.
- Checked in a real game: the sample's `/parasite_name` screen opens a field; clicking focuses it with the highlighted
  border, `horizon-ctl type` is cut at the field's 12 characters, Backspace edits, Enter reaches the Lua handler with
  exactly the edited text, and the handler closes the screen; the same with a LAN guest over the real connection.

## Reload and inspector (built, 2026-12-02, issue #97)

- The screen and theme registries are replaceable (`set_screens`, `set_themes`; the lists are `Arc` snapshots, so a
  screen being drawn keeps what it holds), no longer set once at startup. The schemas for screens and themes
  (`schema/*.schema.json`, `schema/*.xsd`) shipped with the cards that added each kind.
- `horizon-ctl screen-reload [MOD]` reads the screens and themes again: of every mod whose package is a folder
  (remembered at startup), and of the dev script mods, whose content pack is published again from their folder
  (`event_horizon_lua::reload::republish_content`) through a callback the executable installs
  (`install_content_republisher`: the game cannot name the script host). All or nothing: any failing file names
  itself and nothing is replaced. An open screen is looked up again by id, its theme resolved again (the old theme is
  kept when that fails), and its text fields keep their text (cut to the new `max_length`) and focus.
- Only screens and themes reload: sprites, lang and scripts wait for a restart or `/luareload`.
- `horizon-ctl screen-inspect` returns the open screen's id, theme, GUI size, every node in preorder with kind, id,
  translated text, bind and rect, and each text field's value and focus.
- Checked in a real game (dev mod started with `EH_LUA_MODS`): editing the sample status screen's root style
  (fill, border, padding) and running `screen-reload` changed the open screen's rect from 136x83 to 156x103 and
  its look at once; a file with an unknown node type was refused by name and the old screen stayed; an unknown
  mod id was refused.

## Looks: a screen can look like anything

Appearance is data too, never hardcoded in the drawing code. A style says how an element looks: colours,
sprites (with nine-slice borders, so a panel stretches), a font, sizes, padding, spacing and alignment. Styles
come from a **theme**, a data file (JSON or XML like the screens), and any element can override a property.
Two themes are built in: `minecraft:vanilla` (vanilla's panel, button and slot sprites) and `horizon:default`
(the design system's tokens). A mod ships its own theme, with its own sprites and fonts under its namespace
(the same ownership rule as a mob's `texture`), and a screen names the theme it uses. So the same screen file
can be drawn vanilla, Horizon or something no one has seen yet by changing one name. The HUD kit's pieces are
what the built-in themes draw with; a mod theme draws through the same pieces from its own sprites.

## Themes and styling (built, 2026-12-02, issue #98)

A theme is `data/<namespace>/horizon/theme/<name>.json` or `.xml` (id `<namespace>:<name>`; `a.json` and `a.xml`
for one id are refused). It sets properties per element, and may build on a `parent` theme (none means vanilla):

```json
{"parent": "minecraft:vanilla",
 "panel": {"sprite": "lua_parasite_slice:panel/flesh", "fill": "#FF6B1F2B", "border": "#FF2A0A10", "padding": 8, "gap": 6},
 "label": {"color": "#FFFFD9D9", "shadow": true},
 "button": {"fill": "#FF9B2D3F", "fill_hover": "#FFC84458", "border": "#FF2A0A10", "color": "#FFFFFFFF"},
 "bar": {"back": "#FF2A0A10", "fill": "#FFE0485B"}}
```

```xml
<theme parent="minecraft:vanilla">
  <panel sprite="lua_parasite_slice:panel/flesh" fill="#FF6B1F2B" padding="8"/>
  <button fill="#FF9B2D3F" fill_hover="#FFC84458" color="#FFFFFFFF"/>
</theme>
```

- **Properties** (one table, `crates/horizon-mod-package/src/content/style.rs`): panel `fill`, `border`, `sprite`,
  `padding`, `gap`; row and column `gap`; label `color`, `shadow`; button `sprite`, `sprite_hover`, `fill`,
  `fill_hover`, `border`, `color`, `min_width`, `height`; text_field `fill`, `border`, `color`, `width`, `height`; bar `back`, `fill`, `width`, `height`, `max`. Colours are
  `#RRGGBB` or `#AARRGGBB`; sizes are whole numbers from 0 to 512; a sprite is `<namespace>:<path>`. Schemas:
  [schema/theme.schema.json](schema/theme.schema.json) and [schema/theme.xsd](schema/theme.xsd).
- **Per-node overrides:** a node's `style` lies over the theme for that node only: a JSON object
  (`"style": {"padding": 16}`) or an XML attribute (`style="padding:16; gap:10"`). A property the node's element
  does not have is refused when the package loads.
- **Built-in themes:** `minecraft:vanilla` (the vanilla look; a button without a sprite or fill is vanilla's own
  button) and `horizon:default` (the design system's light look). A screen picks one with its `theme` key;
  `horizon-ctl screen-open <screen> <theme>` overrides it for a test.
- **Sprites:** a panel or button `sprite` is a GUI sprite the resources hold. A mod ships its own under
  `assets/<its asset namespace>/textures/gui/sprites/<path>.png`, with a `.png.mcmeta` for nine-slice scaling,
  and names it `<asset namespace>:<path>` (a Lua mod's asset namespace is `lua_<mod id>`). A missing sprite
  draws nothing, so give a theme a `fill` as well.
- **Resolved once:** a theme resolves when its screen opens (a parent chain of at most 8, no cycles); an unknown
  theme refuses the open with its name. Mod themes are registered at startup, so a change needs a restart.
- **Checked in a real game** (IntegratedGpu): the parasite sample's `status` screen drawn with `minecraft:vanilla`,
  `horizon:default` and the sample's own `parasite_slice:flesh` theme (a nine-sliced panel sprite and red buttons);
  an unknown theme refused by name; the sample's `styled` screen, whose node styles resize and recolour its
  panel, title, bar and one button.

## Flexbox layout and dp units (built, 2026-12-07, EVE-66)

Screens are laid out with flexbox (the `taffy` crate), the model Figma's auto layout uses, so a frame from a
design file maps onto nodes one to one (`declared_screen::layout`).

- **Containers:** a column stacks down, a row across, and a panel down unless its `direction` is `row`.
  The theme's `gap` and a panel's `padding` still apply; a node's style can now set `padding` as one length or
  four (`"0 16 0 16"`, top right bottom left), and `justify` (`start`, `center`, `end`, `space_between`,
  `space_around`, `space_evenly`) and `align` (`start`, `center`, `end`, `stretch`) on any container.
- **Sizes:** any node takes `width`, `height`, `min_width`, `max_width`, `min_height`, `max_height` as a length
  (0 to 4096) or a percent of its parent (`"50%"`), and `grow` and `shrink` (0 to 100). These are a node's own:
  a theme keeps its old properties (a button's `min_width`, a bar's `width`). Without them a leaf keeps its
  intrinsic size and a container wraps its children, as before; `shrink` defaults to 0 and `align` to `center`,
  so existing screens draw where they did.
- **clip:** `clip: true` on a container cuts its children to its rect (a scissor), for a scrolled buffer.
- **Units:** `units: "dp"` on the screen (`<screen units="dp">`) lays it out in density-independent pixels: the
  GUI area in dp is the window's size over its scale factor, and each rect's edges are scaled back to GUI pixels
  and rounded, so neighbours stay flush. A dp screen keeps its size whatever the GUI scale, as a Figma frame of
  880×466 stays 880×466 dp. `gui` (the default) counts GUI pixels. A menu screen (one with slots) is always laid
  out in GUI pixels, because vanilla's slot grid is.
- **Known limits:** text and fills of a dp screen are still painted at GUI-pixel precision (a dp-native painter,
  like `ui_theme.rs`, comes with the looks card, EVE-67).
- **Tested** against the Script terminal mock (`design-script-terminal.md`): its frame, workspace, sidebar,
  divider, editor, tab bar, tabs, breadcrumb, buffer and status bar land at Figma's rects within a pixel.

## Looks: fonts, rounded borders and images (built, 2026-12-07, EVE-67)

A screen can now look like the Script terminal mock ([design-script-terminal.md](design-script-terminal.md))
instead of vanilla's GUI. All of these are a node's own style, not a theme's:

- **Boxes:** a panel, row or column takes `fill`, `fill_hover` and `border` (a row and a column drew nothing
  before); a panel, row, column or button takes `radius` (one value or four: top left, top right, bottom right,
  bottom left, as CSS's `border-radius`) and `border_width` (one value or four sides). A border takes room inside
  the node, as Figma's "included in layout" does. A visible border without a width is one unit wide.
- **Text:** a label's `font` names a TrueType font the mod ships, `<namespace>:<path>` for
  `assets/<namespace>/font/<path>.ttf`, and `size` is its em in the screen's units (1 to 256, 8 by default). The
  label is as big as its text in that font, with the font's own line height ("auto" in Figma). The game
  registers each font a mod's screen names when the mod loads and on `screen-reload`; a font the mod doesn't ship
  is logged, and its labels draw in the resource pack's font.
- **`image`:** a new node, a GUI sprite (style `sprite`, required) at `width` by `height` (16 by 16 by default),
  tinted by `color`. A mod ships its sprites as a panel's (`assets/<namespace>/textures/gui/sprites/`).
- **Text with arguments:** a label's `args` maps a name to a bind (`"args": {"line": "ns:editor.line"}`, or
  `args="line:ns:editor.line"` in XML); `{line}` in its translation is the bound value. A bind now reads a
  string as well as a number, so a bound label shows a synced string as it is.
- **Painting:** these looks are drawn by `screen_fonts` (`crates/horizon-client-render/src/screen_fonts.rs`),
  `ui_theme`'s way: glyphs and corner masks rasterized with `ab_glyph` into their own atlas region
  (`horizon/screen-text`), every edge snapped to the window's physical pixels. A dp screen's rects keep their
  fractional GUI-pixel positions for this (`Laid::exact`), so its text is sharp at any GUI scale.
- **Not yet:** a clip is rectangular, so a
  rounded frame's children round their own corners to match (the mock gives its sidebar and status bar
  `radius`); vanilla text (a label without a font, a button's label) is still in GUI pixels.
- **The static mock:** the parasite mod's `horizon_parasite_mod:script_terminal_mock` (branch
  `wetware-circuits-test`), IBM Plex Mono (OFL, its licence at the mod's root: the content fence takes no text file under `assets/`) and placeholder icons, written by
  hand from the Figma frame's values. `horizon-ctl screen-open horizon_parasite_mod:script_terminal_mock`.

## Code editor (built, 2026-12-07, EVE-68)

A `code_editor` node is a multi-line text editor, edited on the client only: nothing reaches the server until
the player saves it with Ctrl+S (EVE-70, below).

```json
{"type": "code_editor", "id": "buffer", "language": "lua", "bind": "ns:files.open",
 "style": {"font": "ns:plex_mono", "size": 13, "line_height": 22, "padding": "10 0 10 0", "grow": 1}}
```

- **Its text:** the synced string its `bind` names when the screen opens (none: empty); `screen-reload` keeps
  an editor's text, caret and undo. An editor bound to the screen model (`model.<key>...`) follows it while the
  screen is open (EVE-69, below).
- **Editing:** a caret and a selection under the mouse (a press places, Shift extends, a drag selects);
  arrows (Ctrl by word), Home (the indent, then the line's start), End, Ctrl+Home and Ctrl+End, Page Up and Down;
  Enter keeps the line's indent; Tab inserts spaces to the next stop or indents the selected lines, Shift+Tab
  takes one stop off; Backspace and Delete (Ctrl by word); Ctrl+A, C, X, V through the system clipboard; Ctrl+Z
  undoes, Ctrl+Y or Ctrl+Shift+Z redoes, a typed word one step at a time. Escape closes the screen. A text holds
  at most 256 KiB.
- **Drawing:** the gutter's numbers right-aligned, the caret line filled across the gutter, the selection, the
  caret blinking while the editor has the focus; scrolled by the wheel (Shift turns it across) and kept on the
  caret. A tab in a loaded text is drawn as `tab_size` spaces and stays a tab. Only the lines in sight are drawn.
- **Colours:** `language` is `lua` or `plain`. Lua's tokenizer colours keywords, builtins (`print`, `pairs`,
  `string`, `self`...), strings and long strings, numbers, comments and long comments over lines, and as functions
  the names called (`find(`, `require "x"`), declared (`function a.b:c`, `local function f`, `f = function`) and,
  anywhere in the file, a declared function's name (the mock's `door:on("interact", onInteract)`).
- **Looks:** a theme's (or the node's) `code_editor` element: `fill`, `color`, `gutter`, `line_number`,
  `line_number_current`, `current_line`, `selection`, `caret`, `keyword`, `builtin`, `function`, `string`,
  `number`, `comment` and `tab_size`. The node's own style adds `font`, `size`, `line_height` and `padding`.
  Without a font the editor draws in the pack's font.
- **What it tells the screen:** a label or bar binds `@editor.line`, `@editor.col` (the caret, from 1),
  `@editor.dirty` (1 once edited, 0 again when undone back or reloaded) or `@editor.lines`: the focused editor's,
  else the screen's first. The status bar's `"Ln {line}, Col {col}"` follows the caret without the server.
- **Code:** `crates/horizon-client-render/src/code_editor.rs` (the buffer, the tokenizer, the painting);
  `declared_screen::editors` places them; `game/modding/declared_screens/editors.rs` keeps one per editor and
  takes the keys, mouse, wheel and clipboard. `screen-inspect` lists each editor's caret, size, dirty flag and
  scroll.
- **Try it:** the parasite mod's `horizon_parasite_mod:script_terminal_editor` is the mock with a live editor
  for its buffer: `horizon-ctl screen-open horizon_parasite_mod:script_terminal_editor`, click in the buffer, then
  type, or paste a file with Ctrl+V (`horizon-ctl type` sends one line: the control socket is line-based).
- **A label with `args`** is laid out as wide as the text it shows, its values filled in, not as its template:
  the game lays the open screen out with the values it draws with, so clicks land where things are drawn.

## Figma frames to screen files (built, 2026-12-07, EVE-72)

`tools/figma_screen.py` (a dev tool) turns a Figma auto-layout frame into a `units: "dp"` screen file, its text
into translation keys and its icons into a list to export. The whole path, from the design to a screen Lua fills, is in
[figma-to-screen.md](figma-to-screen.md). Its input is Figma's REST answer for the frame
(`GET /v1/files/<key>/nodes?ids=<frame>`, or `--figma-file <key>` with `FIGMA_TOKEN`).

- **What maps one to one:** a horizontal frame is a `row`, a vertical one a `column`, with its padding, gap,
  `justify` and `align`; a child set to fill grows along its parent or stretches across it, a fixed one keeps its
  size, a hugging one takes its content's; fills, inside strokes (per side too) and corner radii become `fill`,
  `border`, `border_width` and `radius`; a clipping frame whose children overflow it clips.
- **What it works out:** text is a `label` per run of one colour (a row of them when a text has several);
  `--font "Family/Style=<font id>"` picks each face's font. A frame with no fill or stroke that holds only vector
  shapes is an `image` (`<namespace>:<icon dir>/<name>`, or `--icon name=sprite`). A clipping rounded frame gives
  its radius, less its border, to the children in its corners, since a screen's clip is square.
- **Live nodes, by layer name** (or `--name <id>=<name>` without touching the design): `editor:<id>[:<language>]`
  is a `code_editor` whose font, line height, padding, gutter and token colours come from the sample lines drawn
  inside it; a text named `@Ln {@editor.line}, Col {@editor.col}` is a label with those `args`. A `list:<id>:<key>` layer
  repeats its first visible child for each entry in `model.<key>`. `--style <id>:<key>=<value>` adds what Figma has no field for (an editor's `selection`).
- **Checking it:** `--rects-out` writes each screen node's rect in the frame; `screen-inspect` gives the rects the
  game lays out. The Script terminal frame (file `2dYgZLW5MdqgnBzGiK8W04`, frame `2:2`) converts to 169 nodes with
  two font warnings (missing Inter Semi Bold), and 113 of its 120 rects land within 2 dp of Figma's; see
  [`script-terminal/`](script-terminal/README.md). The rest: "scripts" and "lib" are Inter in Figma and Plex Mono
  here, and a code line split into coloured runs drifts past 2 dp, each run's width being rounded up to a whole dp.

## Screen model, lists, clickable and selected (built, 2026-12-10, EVE-69)

The server can now give an open screen data of its own, a **model**, and a screen can repeat a row for each entry
of a list in it. The Script terminal's file tree and tabs are made this way.

- **The model:** `PlayerRef:open_screen(screen, theme?, model?)` takes a Lua table, sent as an NBT compound on
  `horizon:ui_screen` right after the `Open` (a new `Model {patch}` kind; the channel is now version 2).
  `PlayerRef:update_screen(patch)` sends another table: the patch replaces each top-level key it names and keeps
  the others. Both are behind the `players` power; `update_screen` returns false when the server opened no
  screen for that player, and either returns false for a model or patch too long to send. A model is at most 1,040,000 bytes encoded (a clientbound payload is at most 1 MiB),
  and a hook turn sends at most 16 updates. The model goes on that player's connection only, so a LAN guest
  never sees the host's.
- **Binds read it:** `model.<key>.<key>...` on a label, a bar, a label's `args`, a code editor or a list. A number
  key indexes a list from 0 (`model.files.0.name`). Keys are `[a-z0-9_]`, 1 to 32 characters, at most 8 in a
  bind. A string or a number shows as it is; anything else, or nothing at that path, shows `?` as an attachment
  bind does. A Lua boolean arrives as a number, 1 or 0, and an empty Lua table as an empty compound, which a
  list reads as no entries.
- **`list`:** `{"type": "list", "id": "file", "bind": "model.files", "clickable": true, "children": [...]}`
  holds exactly one child, its template, repeated for each entry of the list its bind names (at most 256
  entries, and at most 4096 nodes in the whole screen once repeated: the entries past that are left out).
  Inside the template, `item.<key>` reads the entry. A list lays out as a column, or a row with
  `"direction": "row"`, and takes a container's style. A template holds no other list, text field, code editor
  or item slot.
- **`clickable`:** a node with an id, other than a button, text field, code editor or slot, takes
  `"clickable": true` (XML `clickable="true"`) and is pressed like a button.
  A clickable list makes each of its entries a press named after the list, so its template has no id of its own;
  a clickable node inside a template (the tab's close cross, `tab_close`) is pressed with its own id. The
  innermost clickable node under the mouse wins.
- **The press:** `horizon:ui_action` (now version 3) carries the entry's index, from 0, for a press inside a list,
  and `ui_screen_action` gives it to Lua as `event.index` (nil outside a list). The server drops a press whose
  index doesn't fit the screen: an index for a node outside a list, none for one inside, or 256 and over.
  Whether the entry is still in the model is the mod's to check, since a patch may be on its way.
- **`selected`:** a node's `selected` names a bind (`"selected": "item.selected"`, XML `selected="item.selected"`).
  While it reads a number other than 0, the node draws `fill_selected` and `border_selected` in place of its
  fill and border, hover included, and a label draws `color_selected`.
- **A code editor bound to the model** loads the bound text when it arrives and again whenever an update changes
  that text, which drops the editor's undo and unsaved edits (the terminal switching tabs). An update that leaves
  the text alone keeps them.
- **Code:** the codecs in `crates/horizon-protocol/src/ui_screen.rs` and `ui_action.rs`; the node and its checks in
  `crates/horizon-mod-package/src/content/screen.rs`; `declared_screen::model`
  (`crates/horizon-client-render/src/declared_screen/model.rs`) repeats the templates before layout, so layout,
  drawing and `screen-inspect` see an ordinary tree, a repeated node carrying its `"entry"` in the inspector;
  `game/modding/declared_screens.rs` keeps the model and applies patches; `native_player_open_screen.rs` sends
  them and checks the presses.
- **Trees:** `list:<id>:<key>` converts the first visible child into a template. `indent` on that
  panel, row or column adds left padding per level of `item.depth`, capped at 4096 units total.
  Inside the template, `visible` reads an item or model bind. Missing, zero and nonnumeric values
  omit the subtree before layout; hidden entries still count toward the 256-entry list cap.
- **Model budget:** the whole retained model must fit in a single 1,040,000-byte Model message.
  A patch that would exceed this budget is ignored in full, including any editor changes.
- **Large documents:** a `code_editor` text bind accepts a string or an ordered list of strings.
  Split UTF-8 at character boundaries into strings of at most 32,767 bytes each. For example,
  `editor = {document = "notes.lua", text = {first, rest}}` loads `first .. rest`, with no
  separator. Send all chunks together. The client rejects a patch with non-string chunks or
  more than 256 KiB of joined text. Document IDs and other text binds remain scalar.
- **Checked in a real game:** a scratch copy of the parasite mod (never pushed) opens the Script terminal with its
  file tree and tabs as lists, from `terminal.luau`'s model. A click on a file row opens it in the editor; the row
  and its tab take the selected looks. A click on a tab switches the editor back; a tab's cross closes it; the "+"
  makes `untitled.lua`; a click on the `lib` folder opens it. `screen-inspect` showed each step's bound values,
  selected nodes and entries. Over LAN, a host and a guest each opened the terminal on their own circuit, and the
  guest's click changed only the guest's screen.
- **A TrueType label with only a bind** is laid out as wide as the value it shows, as a label with `args` is, so
  a row of bound labels (the terminal's breadcrumb) doesn't overlap.

## Saving a code editor (built, 2026-12-10, EVE-70)

Ctrl+S in a focused code editor sends the editor's whole text to the server, and a server mod hears it as
`ui_screen_save`. The Script terminal writes it into the circuit's file.

```json
{"type": "code_editor", "id": "buffer", "language": "lua", "bind": "model.editor.text",
 "document": "model.editor.document"}
```

- **`document`:** a code editor's `document` names a bind (as `bind`; XML `document="model.editor.document"`).
  Its value when the player saves is the save's document id, so the mod knows which file the text is for; without
  one the id is empty. A document id is at most 256 bytes with no control characters.
- **What goes:** the editor's text exactly, line feeds and tabs kept, up to the editor's 256 KiB. A text is cut
  into parts of at most 30,000 bytes (a serverbound payload is at most 32,767 bytes), sent in order on
  `horizon:ui_action` (now version 4) as a new `Save` kind: the screen, the editor, the document, the whole
  length, the part's offset and its bytes. A part may end inside a character. Queuing all parts does not confirm a write.
  The editor stays dirty until reloaded or undone back to the loaded version.
- **The server's checks**, before any mod hears of it: the screen is the one it opened for that player, the screen
  has a code editor with that id, the parts follow on from each other (a part at offset 0 starts a new text in
  place of any unfinished one; a part that doesn't follow drops the unfinished text), the whole text is UTF-8 with
  no control characters but line feeds and tabs, and the player starts at most 2 saves a second. Parts after the
  first don't count against the 10 presses a second.
- **Save visibility:** `ui_screen_save` is a shared server event. Every listening Lua mod can
  read the entire document and its path, regardless of which mod owns the screen. Filtering
  on `event.screen` selects which saves to handle; it does not make them private. Keep secrets
  out of this editor unless you intend to share them with all listening mods.
- **The hook:** `ui_screen_save` gives Lua `event.player`, `event.screen`, `event.editor`, `event.document` and
  `event.text`. The document and the text are the player's word: check the document against the model you sent
  (the terminal only writes a file that is open in a tab) before writing anything.
- **Code:** the codec and `save_parts` in `crates/horizon-protocol/src/ui_action.rs`; the attribute in
  `crates/horizon-mod-package/src/content/screen.rs`; Ctrl+S in `game/modding/declared_screens/editors.rs`;
  the parts put together and checked in `native_player_open_screen.rs`.

## Slots and menus (built, 2026-12-02, issue #99)

- An `item_slot` node places one slot of the screen's menu: `{"type": "item_slot", "slot": 3}` or
  `<item_slot slot="3"/>`. The `slot` is the index in the menu's slots, 0 up, and is required; the `id` is optional;
  a theme or the node's `style` sets `width` and `height`. A `player_inventory` node marks where the 3x9 inventory and
  the hotbar sit (`{"type": "player_inventory"}`); it takes an optional `id` and `style` only. Both need the screen's
  `menu`, a screen has at most one `player_inventory`, and no two item slots share an index. When the menu type is
  declared in the same package, a slot at or past its `slots` is refused.

## Item slots drawn (built, #100)

- The client draws an `item_slot` as one frame from the theme's `item_slot` look (`fill`, `border`, `sprite`, `width`,
  `height`; vanilla's 18x18 grey frame, Horizon's lavender one), and a `player_inventory` as 27 frames plus the 9 hotbar
  frames 58 px below the first row, 162x76 in all. `menu_layout` turns a laid-out screen into the engine's menu
  layout: each item's position relative to the root (its frame plus 1 px), the root's size, and the inventory's
  position (vanilla's 8, 84 without a `player_inventory`). A container slot no `item_slot` names is hidden. The
  menu sets `own_background` and not `own_labels`: the screen draws its own background (the frames above), and the
  engine draws the items and leaves out the plain panel and the slot frames.

## Declared menus (built, #101)

- A declared screen whose `menu` names a content menu type is that menu's layout. When the type opens with no block
  of its own, the window uses this screen before the native `menu_screen` hook; with several screens naming the same
  menu, the smallest id wins and a warning says so. An unplaced container slot refuses the screen, as the hook's
  layout is refused. The screen's nodes (its panel, labels, slot frames) are drawn behind the slots, as the menu's
  background, and the slots, tooltips, clicks, shift-click and Escape stay the engine's.

## Split into cards (all in the Backlog)

| Card | Size | Done when |
|---|---|---|
| UI screens: file format and package validation | S | A `screen` file loads from JSON or XML into one tree, validated in the package, with refusal tests, a test that both formats give the same tree, and schema files. |
| UI screens: themes and styling | M | A screen is drawn vanilla, Horizon and from a mod's own theme by changing the theme name; element overrides work. |
| UI screens: client layout and drawing | M | A client-only screen (panel, row, column, label, button, bar) draws from a screen file in a real game, using the HUD kit and a theme. |
| UI screens: open a screen from Lua | S | A server-side verb opens a screen by id for a player; checked on the host and a second client. |
| UI screens: button events to Lua | M | A button press reaches a Lua handler through a validated, rate-limited event; refusal tests. |
| UI screens: bindings to synced attachments | M | A label and a bar follow a synced attachment value on every client. |
| UI screens: item slots and server-backed menus | L, split again | A screen with slots moves items with the server authoritative. Needs the `menu_screen` and slot-rule hooks bound. |
| UI screens: text field input | S | A text field's value reaches Lua through a validated event. |
| UI screens: schema, hot reload and an inspector | S | A reload shows an edited screen file without restarting; a schema validates in an editor. |

## Decided (2026-12-01)

- **Both JSON and XML**, with the same capabilities (the user: no reason not to support both).
- **Any look**: vanilla, Horizon or a mod's own, through themes (the user).
- **Opening a screen is behind a power** (the assistant's call, at the user's request): opening a screen takes
  over a player's view and input, so it is a gated write like `disconnect` or `spawn`, asked for in the
  manifest and granted by the owner. The name (`ui`) is settled when the verb is built. A mod that only declares
  screens, without opening one, needs nothing.
- **What the parasite mod needs is not known yet.** The first slices are generic and are driven by tests, not by
  a parasite screen; slots wait until something needs them.

## Open questions

- Item slots: do they come before or after a mod asks for one? (They are the largest piece; see the card.)

## Slot contents and clicks from Lua (built #103)

A mod's menu moves nothing on a click: the server fires `menu_clicked` (`uuid`, `window`, `slot`, `button`, `mode`) and the
mod's handler is the whole rule set. It gets the menu with `player:container_menu()` and works through four `MenuRef`
calls, all behind the `inventory` power: `peek_slot(i)`, `peek_carried()`, `set_slot(i, stack?)` and
`set_carried(stack?)`. A slot index is the menu's own slots first, then the player's inventory (27 main, 9 hotbar).
The decision: reading a player's items through a menu is gated like writing them, so the reads are declared as server
writes (`menu_peek_*`) and the existing power check covers them. A set goes through `ItemPlace` in one transaction, so a
slot that does not give up what it holds (armour, a crafting result) or will not hold the stack refuses and changes nothing.
`set_carried` also sends the client its cursor at once (`sync_containers` sends slots, not the cursor). Checked in a real
game with an organ-box mod: pick up from the hotbar, drop into a box slot, shift-click both ways. The LAN guest is not
checked separately: single player runs the same server path as a guest.

## Event Horizon servers refuse vanilla Java clients
The `event-horizon` executable calls `content_identity::require_horizon_clients()` at start, so any server it runs (single
player's LAN, a LAN host, a dedicated server) disconnects a client whose brand is not `horizon` during configuration, with
"This server is for the Horizon client" (the same reason as `horizon_clients_only`). The check runs before the mod list
comparison, so a vanilla client is not told to install mods it cannot install. Checked with `horizon-bots` (no brand)
against a host with the organ-box mod, and a Horizon guest still joins and uses the box.
