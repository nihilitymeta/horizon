# Design: new screens for Lua mods

Goal: a Lua mod can open its own screen (a status panel, a harvest window, a settings page) without Rust
written per screen. Rule from [rust-or-lua.md](rust-or-lua.md): Rust provides the verbs, Lua composes them.
The parasite mod needs this for new UIs (see the handoffs). This note is the design and the split into cards;
nothing in it is built yet.

## What exists today (checked in the code, 2026-12-01)

- `horizon.menu_part(menu_type, handlers)` binds one handler to Lua: `menu_still_valid`. The other three
  (`menu_screen`, `menu_slot_rules`, `menu_transfer`) are listed but not bound
  (`crates/event-horizon-lua/src/generated/menu_parts.rs`). A part attaches to an existing menu type; Lua
  cannot declare a menu type.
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
5. **Slots and menus come later.** A screen with item slots is a server-backed menu (a content menu, the
   `menu_screen` side); that is the biggest piece and depends on the unbound menu hooks, so it is its own
   card after the rest works.
6. **No UI library to depend on.** It is part of the engine, like the Lua host.

## Looks: a screen can look like anything

Appearance is data too, never hardcoded in the drawing code. A style says how an element looks: colours,
sprites (with nine-slice borders, so a panel stretches), a font, sizes, padding, spacing and alignment. Styles
come from a **theme**, a data file (JSON or XML like the screens), and any element can override a property.
Two themes are built in: `minecraft:vanilla` (vanilla's panel, button and slot sprites) and `horizon:default`
(the design system's tokens). A mod ships its own theme, with its own sprites and fonts under its namespace
(the same ownership rule as a mob's `texture`), and a screen names the theme it uses. So the same screen file
can be drawn vanilla, Horizon or something no one has seen yet by changing one name. The HUD kit's pieces are
what the built-in themes draw with; a mod theme draws through the same pieces from its own sprites.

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
