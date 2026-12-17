# Rust or Lua: where a feature goes, and why

Read this before you start a feature, or before you ask for a new Lua function. It answers one
question: does this go in Lua, or does it need Rust?

Process, packaging, and what not to do: [DIRECTION.md](../../DIRECTION.md). Agent short rules:
[AGENTS.md](AGENTS.md).

*Last checked against `engine-work` at `0aaa493637`, 2026-12-01. The limits below are constants in the
code; the file next to each says where.*

## The rule

**Rust provides the verbs. Lua composes them.**

Rust owns rendering, safety checks and performance-sensitive loops. Lua is for what the mod's author wants to change often:
rules, numbers, content, and the order in which things happen. A Lua mod never runs the game. It answers
questions the game asks it, and asks the game to do things through handles the game gives it.

Authoring is Event Horizon's Lua host, not horizon-modkit.

## Decide in four questions

Ask them in order. The first "yes" decides.

1. **Can existing widgets or content express it?** Use data for layout and Lua for behaviour.
   A new rendering primitive or input mechanism needs Rust; a new panel usually doesn't.
2. **Does it run every tick for many things** (every mob, every block in an area, every player)?
   Rust. Lua has a time budget, and a swarm of Lua handlers will run out of it.
3. **Does it add a new *kind* of thing the game must know about at start-up** (a new registry, a new
   network packet, a new save format)? Rust. The game fixes these before any script runs.
4. **Is it a rule, a number, a recipe, a drop, a command, or a decision made once in a while?** Lua.

If you are unsure, start in Lua. Moving a rule from Lua to Rust later costs a rewrite of that rule.
Starting in Rust when Lua would have done costs a build for every tweak.

## What goes where

| Concern | Where | Why |
|---|---|---|
| Sandbox, time budgets, write powers, sync | Rust (done) | A mod must not be able to harm a player or a server. Only the host can enforce that. |
| The `horizon` API itself | Rust, **generated** | The Lua functions come from the mod API; see "Adding a Lua function" below. |
| Item and block behaviour (use, break, place) | Lua | These are rules. The author tweaks them. |
| Recipes, loot, spawn data, lang files | Data files in the mod's `data/` and `lang/` | No code needed. |
| Custom values on players, mobs, blocks | Lua, through attachments | Saved with the world and synced for you. |
| Balance numbers, which effect does what | Lua or settings | Changed most often, so keep them where they reload without a build. |
| Slow mechanics (spread every N ticks, per player) | Lua | Cheap enough, and easy to tune. |
| Which goals a mob has, and their order and numbers | Lua (`goals = {...}` on an entity part) | Choosing, not running. |
| What a goal *does* each tick (pathing, latching, seeking) | Rust | Hot, and Lua goals are throttled (below). |
| New mob types | Data file plus Rust for anything beyond a re-statted template | See "Mobs" below. |
| A new screen | Declared layout + Lua | [Open it, update its model and respond to input](screens.md). |
| Drawing widgets, models and scaled limbs | Rust | Rendering stays in the client. |
| Shared navigation | Target and policy in Lua where supported; planning and steering in Rust | Share work between mobs. [Flow fields and octrees](../../DIRECTION.md) are candidates, not script functions. |

## Limits you will hit, with the file that sets them

- **Lua mob goals are throttled.** All mods together get 4 ms of Lua per 50 ms window for goals, each
  mod 2 ms, each turn 1 ms, and three over-budget turns in a row stops the goal
  (`crates/event-horizon-lua/src/goal_budget.rs`). One parasite is fine. A swarm is not. Write the goal in
  Rust and let Lua choose it.
- **Every hook turn has a time budget and a cost counter** (`budget.rs`). A hook that runs per entity per
  tick (`entity_tick_post`, `player_tick_post`) works for a few things and is the wrong main loop for
  many.
- **A new mob is a copy of a template.** `data/<mod>/horizon/entity_type/<name>.json` names one of seven
  templates (snowball, cat, parrot, villager, wandering trader, wolf, zombie) and may override its
  attributes, sounds, shadow, passenger points, and box (`width`, `height`, `eye_height`, #113). There is no
  field for a model or a new behaviour class (`crates/horizon-mod-package/src/content/entity_type.rs`).
- **Blocks and items are copies of vanilla templates** too (`BlockRecord`, `ItemRecord` in
  `horizon.d.luau`). Their behaviour is added with parts.
- **Entity parts attach to existing types.** `entity_part` binds handlers to a type; it does not create
  one.
- **A menu part attaches to an existing menu type.** For a standalone screen, declare a layout in
  `data/<namespace>/horizon/screen/`. With the `players` power, call `player:open_screen(...)`
  and `player:update_screen(...)`. Check `event.screen` and validate actions in `ui_screen_action`.
- **Lua can change a living entity's attributes at runtime: yes.** `entity:living():set_attribute_base(id, value)` is a
  plain write (no power) and takes effect at once. Checked in a real game on 2026-12-01 (IntegratedGpu): a
  mob's `minecraft:movement_speed` went from base 0.25 to 0.5, and `attribute_value` read 0.5 straight after
  (log: `attr_lab: id 2 base 0.25 value 0.25 set_returned true -> base 0.5 value 0.5`). What this does not
  show is how the mob then moves or whether a base change survives a save.
- **`minecraft:scale` does not resize a mod mob yet (checked 2026-12-05, #114).** Headless dedicated server
  (`event-horizon` build of `32465cfdfd`, flat world, a force-loaded area, no player), a Lua dev mod with two
  `zombie` clones: `big` with the template attribute `"minecraft:scale": 2.0`, `plain` without. Measured with
  `execute if entity @e[...,x=..,y=..,z=..,dx=0,dy=0,dz=0]` slabs 0.01 inside and outside the expected top and
  side, a marker summoned at `anchored eyes`, `/attribute ... minecraft:scale get`, and the Lua
  `EntityRef:dimensions()` / `eye_height()` / `LivingRef:attribute_value`. Three findings:
  1. A content entity type has no `minecraft:scale` at all: `/attribute @e[type=scalecheck:big,limit=1]
     minecraft:scale get` answers "has no attribute Scale", `LivingRef:set_attribute_base("minecraft:scale", 0.5)`
     returns false and `attribute_value` nil. `big`'s box stays 0.6 x 1.95 with eyes at 1.74. The type has no row
     in the attribute catalog (`attributes.json` is not extended for content types; only a native mod's
     `EntityAttributeCreationEvent` adds one, `game/runtime/resource_load.rs`), so only the attributes a mob keeps itself
     (`mobs/finalize.rs` `Attr`: `max_health`, `movement_speed`, `follow_range`, ...) exist; the rest are missing,
     `armor` included (`/attribute ... minecraft:armor get`: "has no attribute Armor", though the zombie
     template's row has 2).
  2. The server's box ignores `minecraft:scale` for vanilla mobs as well: a zombie set to 3 with
     `/attribute ... base set 3` (with and without `NoAI`) kept a 0.6 x 1.95 box and eyes at 1.74 on the server.
     `Mob::dims_in_pose` multiplies by `extra.model_scale`, which only a client writes, from the attributes
     packet (`network/remote/remote_attributes.rs`). A client is expected to draw and collide the scaled box, so
     the two sides disagree; not checked here, as no second client can run on this machine.
  3. After `stop` and a restart, the zombie's save has `{id:"minecraft:scale",base:3.0d}` and Lua's
     `attribute_value` reads 3, but `/attribute ... minecraft:scale get` answers 1.0 (the command's map is not
     seeded from the save). The box was unscaled before and after.
  Gap 1 is closed (#121): a content mod's living entity type takes its template's attribute-catalog row with the
  type's own `attributes` on top (`with_content_entity_rows`, `game/runtime/resource_load.rs`), so `armor`,
  `minecraft:scale` and the rest exist on a mod mob for `/attribute` and Lua `attribute_value` /
  `set_attribute_base`.
  Gap 3 is closed (#123): the command's own attribute map starts from the mob's live map (what its save loaded and
  what writes set), so `/attribute ... get` after a reload answers the saved base.
  Gap 2 is closed (#122): the server's mob box and eyes follow the live map's `minecraft:scale`
  (`refresh_scale`, `game/mobs/living_attributes.rs`: set at once by a write and read again each tick), vanilla
  mobs included, as `Entity.getDimensions` times `getScale` does. Not done: a mob that grows is not moved to a
  free spot (`fudgePositionAfterSizeChange`), and players' server-side boxes are untouched.
  For a fixed size per type, the `width`, `height` and `eye_height` keys (#113) still work: the server and the
  clients read them from the type's row.
- **Writes need a power** the mod asks for and the owner grants (`powers.rs`, `lua-modding.md`). A write
  nobody has reviewed is denied.
- **Registry content (new types) must reach every client**, so a mod that adds it is side `both`, and a
  client without the mod is refused.

- **A template mob has the template's model, and its texture unless the mod names one.** A `zombie` clone
  is drawn with the zombie model and, by default, the zombie's texture. An entity type's optional `texture`
  key (`"texture": "lua_<mod id>:entity/leech"`, the file `assets/lua_<mod id>/textures/entity/leech.png`)
  replaces the texture; checked in a real game on 2026-12-01 with a solid-colour texture. The model and
  the behaviour class stay the template's, so a different body needs a Rust change; the box can be set
  with `width`, `height` and `eye_height`. Attribute
  overrides work too: `max_health` 8 spawns with 8 health.
- **A mod cannot put files in another namespace.** A texture at `assets/minecraft/...` refuses the whole mod
  (`lua_mod.content.refused`); a mod's files go under its own pack namespace (`lua_<mod id>`).

## Adding a Lua function (a "seam")

The Lua API is **generated** from the mod API in Rust (`horizon-mod-vocab`). You do not grow it by
hand ahead of need, and you do not “generate the next verb” from coverage tables. The unit of growth
is one verb that a real mod cannot proceed without. Check the [binder freeze](../../DIRECTION.md#how-work-is-chosen) first. Ask:

1. **Name the verb and the sentence it completes.** "A script can *set a mob's limb scale* so the
   renderer draws it bigger."
2. **Write the Lua you want to type.** Three lines, as the mod would use it.
3. **Say who needs it.** Name the parasite (or other mod) file or playtest. If nothing running needs
   it yet, do not build it.
4. **Say whether it hurts others:** can it spam, grow memory, or harm a player? That decides its power
   and its limit.
5. **One test**, in a real game if it changes what the player sees or the server does.

Then declare it in the mod API, regenerate bindings ([sync.md](sync.md), section 4), add the host
handler if it is a write, and check it. After it lands, put the three-line example in author-facing
docs (tModLoader-style: short, runnable, how to see it in game) — not only in a design note.

Rewrites and targeted audits are allowed when they serve [DIRECTION.md](../../DIRECTION.md). Do not rewrite
only to feel progress; do not run open-ended audits that mint issue trees.

## Rough cost, so you can choose

| Change | Feedback time |
|---|---|
| Edit a Lua script or data file | `/luareload` in the game, seconds |
| Edit a setting or a lang file | Restart the game |
| Add or change a Rust verb | A build (about 4 to 5 minutes on this machine for `--profile fast`) and a regenerate |
| Anything that touches rendering | A build, and a look at a real screenshot |
