# Design: custom mob behaviour, models and size (#39, #106)

Status: proposal only, no runtime code. Covers
[#39](https://github.com/nihilitymeta/horizon/issues/39) (custom behaviour that runs instead of a mob's vanilla
behaviour: goals, pose, animation) and [#106](https://github.com/nihilitymeta/horizon/issues/106) (custom models,
size and behaviour primitives, "latch onto host"), grouped by the tracker
[#108](https://github.com/nihilitymeta/horizon/issues/108). Hit zones and per-limb boxes are
[#89](https://github.com/nihilitymeta/horizon/issues/89) (designed in parallel, not here); pathfinding and group
movement are [#60](https://github.com/nihilitymeta/horizon/issues/60) and
[design-ai-spatial-queries.md](design-ai-spatial-queries.md) (under way, not redesigned here). The rule is the one in
[rust-or-lua.md](rust-or-lua.md): Rust provides the verbs, Lua composes them.

*Checked against `engine-work` at `e4c2bac`, 2026-12-05. No game was run and no vanilla data was available: every
statement about the tree below is read from the code, not observed in a game.*

## The need

The owner's restatement on 2026-12-02 replaces the first draft's goal-priority API: **a mod dev must be able to give a
mob custom behaviour and have the mob run that instead of its vanilla behaviour.** For the parasite mod that means a
leech that does not act like the zombie it was cloned from: it seeks a host, latches on, feeds, drops off; it looks
like a leech, is the size of a leech, and plays its own animations on every client.

Earlier owner decisions on #39 still stand (2026-11-08):

- pose is written on the server thread only, and clients interpolate what the server sends;
- animation is named data on the client, triggered by name from the server, with nothing sent per frame;
- looping states are synced entity state, one-shots are events, so a player who joins later sees the right state;
- check whether the OptiFine CEM support (`mobs/cem_anim.rs`) can carry the data before inventing a format.

## Decision in one table

| Part | Proposal | Issue |
|---|---|---|
| "Instead of vanilla" | **Replace at construction**, not reorder at runtime: an entity part may drop the template's goals (all, or by id) in the same `register_goals` moment that adds its own. This is what a Forge/Fabric mob class does when it overrides `registerGoals`, and what a Bedrock entity file does by listing its behaviours. No runtime priority API. | #39 |
| Hot behaviour | **Native goal kinds named from Lua**: the `goals` table may name a Rust goal (`minecraft:melee_attack`, `event_horizon:latch`) with numbers, which then runs with no Lua per tick. Lua goals stay for slow decisions. | #39, #106 |
| Pose | Yaw, pitch and head yaw writes already exist. Body yaw is not synced in vanilla, so the torso is a **per-type body-rotation mode** in data (re-port of #38, lost in the rewrite), run the same way on server and client. | #39 |
| Size | `width`, `height`, `eye_height` keys on the entity type (the row already carries them); uniform size is the existing `minecraft:scale` attribute. | #106 |
| Model | A `model` key naming a `.jem` in the mod's own assets, drawn by the existing CEM code. | #106 |
| Animation | Loops: CEM expressions reading **synced attachment fields** as variables. One-shots: named keyframe clips on the client, triggered by a synced `{clip, at}` value (or an event packet: owner's call). | #39 |
| Latch onto host | A Rust goal `event_horizon:latch` (an Event Horizon goal, not engine code), built on two vanilla-shaped own-mob verbs added to `GoalContext` (`start_riding`, `do_hurt_target`), named from Lua with its numbers. | #106 |

## What the current tree already has

The #39 text was written against pre-rewrite code. `MobView`, `mob_tick`, `mob_ai_register`, `horizon.goal`,
`horizon.add_goal`, `horizon.clear_goals`, `replace_goals` and `horizon.set_body_rotation` do not exist in this tree
(a search of `crates/` and `docs/` finds none of them outside sync reports).

### Goals and brains

| What | Where | State |
|---|---|---|
| The engine's selector | `crates/horizon-client/src/mobs/goals.rs:113` (`GoalSelector`), `:175` (`tick`), `:238` (`remove_all`, vanilla's `removeAllGoals`), `:265` (`entries`) | Vanilla's: priorities, four flag locks, interruption. Removing one goal and keeping the rest is native. No priority setter. |
| Species goals then mod goals | `crates/horizon-client/src/mobs.rs:3741` (`part_goals::attach` right after the species' own), `mobs/part_goals.rs:143` | The mod's `register_goals` runs at vanilla's `registerGoals` moment, authoritative side only. |
| Native mod goals | `crates/horizon-mod-vocab/src/entity/goals.rs:105` (`Goal`), `:146` (`GoalRegistrar`: `add_goal` `:156`, `add_target_goal` `:161`, nothing else), `:214` (`GoalContext`: `move_to`, `move_to_path`, `stop_navigation`, `look_at`, `set_target`, `jump`) | A registrar can **add** only. A goal writes only to its own mob, and only through those six controls. |
| Lua goals and behaviours | `crates/event-horizon-lua/src/goal.rs:1`, `behavior.rs:1`; declared as `goals` / `behaviors` of `horizon.entity_part` (`event-horizon-lua-gen/src/horizon_api.d.luau:133`, `:307`) | At most 8 goals per part (`declare.rs:72`), priority 0 to 20 (`declare.rs:92`). Reads only; handle writes raise in a goal turn (`hostcall.rs:91`, `TurnHost::Goal`); `e.ctx` queues `move_to`, `stop_navigation`, `look_at`, `set_target`, `jump`. |
| Lua goal budget | `crates/event-horizon-lua/src/goal_budget.rs:38-51` | 4 ms per 50 ms window for all mods, 2 ms per mod while another has goals, 1 ms per turn, 3 strikes. PR #109 measured an empty Lua `can_use` at about 7 µs, flat with entity count. |
| Runtime goal edits (native) | `crates/horizon-mod-vocab/src/host/mobs.rs:54` (`mob_goals`), `:298` (`mob_remove_goal`), `:315` (`mob_reset_goals`); game side `game/modding/native_mob_goals.rs:134`, `:156`; vanilla kinds by id `native_mob_goals.rs:20` (`goal_id`) and `:314` (`boxed_goal`) | Native mods can list, add (`GoalSpec`, `mod-vocab/src/entity/types.rs:411`: 20 vanilla kinds with their constructor numbers), remove by id and reset. Refused "in a mob's tick" (the mob is lent out). |
| Runtime goal edits (Lua) | `event-horizon-lua/src/generated/handles_coverage.txt:576-631` | `MobRef:remove_goal`, `remove_target_goal` (power `world`) and `reset_goals` are bound; `goals`, `target_goals`, `add_goal`, `add_target_goal` are skipped (unconvertible `GoalSpec` / `MobGoalEntry`). **Not reachable in practice:** Lua gets a `MobRef` only inside a goal or behaviour turn (writes raise there) or from `DragonRef:mob`; no `EntityRef -> MobRef` conversion is bound. |
| Brains | `mod-vocab/src/entity/behaviors.rs:169` (`Behavior`), `:201` (`BehaviorRegistrar`); `mobs/mod_behaviors.rs:352` | A mod adds a behaviour to a brain activity. No removal. Of the seven templates only `villager` is brain-driven. |
| Per-tick entity hook | `event-horizon-lua/src/generated/entity_parts.rs:8` | `general_entity_tick` is deliberately not bound to Lua ("per-mob object, per-tick turn: needs measurement"). |

### Pose

| What | Where | State |
|---|---|---|
| Yaw, pitch, head yaw writes | `mod-vocab/src/host/entities.rs:864` (`entity_set_rotation`), `:870` (`entity_set_head_yaw`); Lua `EntityRef:set_rotation`, `set_head_yaw` (`handles_coverage.txt:226`, `:217`) | Bound, server only, synced by vanilla's own packets. |
| Body yaw | `entities.rs:364` (`entity_body_yaw`, read) | Read only. Vanilla does not send body yaw: both sides compute it. |
| Body rotation | `mobs/control.rs:452` (`body_rotation_tick`), called on the server (`mobs/ai.rs:1297`) and on the client (`game/network/remote/tick_entities.rs:584`) | Vanilla's ramp plus the shulker case. **#38's per-type mode (`vanilla` / `smooth` / `frozen`) is not in this tree**: it landed pre-rewrite (7c956a9c5d) and was not carried over. |

### Models, animation, size

| What | Where | State |
|---|---|---|
| A mod mob's look | `horizon-mod-package/src/content/entity_type.rs:11`, row built in `horizon-client/src/mod_content/entity_sounds.rs:5` | `texture`, `part_scales`, `fire_immune`, `attributes`, `sounds`, `shadow_*`, `passenger_attachments`. No `model`, no size. |
| Part scales from a synced value | `game/modding/part_scales.rs:35` (client reads the synced attachment), `mobs/anim.rs:898` (applied after the pose) | The working precedent for "a synced value drives the model on every client". |
| OptiFine CEM | `mobs/cem.rs:1` (`.jem` per vanilla layer, `zombie.jem` to `zombie#main`; `vanilla_layers` `:197`), `mobs/cem_anim.rs:1` | Geometry plus per-frame expressions over fixed entity parameters (`limb_swing`, `is_aggressive`, `time`...), per-entity `var.*`. Client only, from resource packs, vanilla layers only. No clips, no timeline, no server-chosen input. |
| Keyframe clips | `mobs/keyframes.rs:1` (vanilla `AnimationDefinition`s), `mod-vocab/src/client/keyframe_animation.rs:672` (`AnimationState`: `start`, `stop`, `animate_when`) | The game's own clips and a native mod's (NeoForge JSON files, `hooks/register_json_animation_types.rs`) share one sampler. |
| Native renderers | `mod-vocab/src/hooks/register_entity_renderers.rs:3` | A **native** mod can draw a content mod's living type with its own code. Lua and data mods cannot. |
| Uniform size | `minecraft:scale`: `horizon-world/src/attribute_updates.rs:44` (refreshes dimensions), test `mobs/living_tests.rs:685` | A living entity's box, eyes and model grow with the attribute. Settable as a template attribute or with `set_attribute_base`. Checked 2026-12-05 (#114, `rust-or-lua.md`): a content mod type has no `minecraft:scale` attribute, and a server mob's box ignores the attribute (only clients apply it). |
| Box size | `mobs.rs:564-566` (`width`, `height`, `eye_height` read from the type's row) | Mod rows copy the template's unless the entity type file sets `width`, `height` or `eye_height` (#113). |
| Size hook | `mod-vocab/src/hooks/entity_size.rs:3` (NeoForge's `EntityEvent.Size`; Lua-bound, `hooks_coverage.txt:313`) | Changes a mob's box on the server (up to 32 blocks), but "a client's copies of other entities keep vanilla's size": the box differs between the sides. |

### Latch building blocks

| What | Where | State |
|---|---|---|
| Riding | `entities.rs:950` (`entity_start_riding`), `:956` (`entity_stop_riding`); Lua `EntityRef:start_riding` | A mob may ride a mob, boat, minecart or seat. A player as vehicle is not in the list. Server hooks only, not in a goal. |
| Hurting | `EntityRef:hurt` (`handles_coverage.txt:158`) | Server hooks only. `GoalContext` has no attack. |
| Entity events | `entities.rs:1015` (`entity_broadcast_event`) | Vanilla's event bytes only; no named mod event. |
| Network payloads | `mod-vocab/src/host/payloads.rs:14` | Native mods only; Lua's `send_payload` is skipped (`handles_coverage.txt:738`). |
| Synced attachments | `lua-modding.md` (attachments section) | Per-mob values synced to every tracking client, 512 KiB/s per mod, checked with two players. |

`HANDOFF-parasite-slice.md`, the source named by #105 and #106, is not in this repository or on this machine. The
parasite material that exists is the `parasite-slice` sample (`lua-samples/README.md`) and
[design-limp-hobble.md](design-limp-hobble.md); the latch design below starts from #106's one line.

## How other ecosystems do it

"Fetched" means read on 2026-12-05 for this note or by the research comment on #39 (2026-11-10); "inferred" means
from general knowledge or from Horizon's port of vanilla, not checked against a source.

| Ecosystem | Custom behaviour instead of vanilla | Animation | Source |
|---|---|---|---|
| Vanilla Java | Each mob class overrides `registerGoals` and builds its own two selectors; `removeGoal` / `removeAllGoals(predicate)` exist; a class may override `createBodyControl` (the shulker's empty one is ported at `control.rs:453`). | One-shots: an `AnimationState` started by `broadcastEntityEvent`. Loops: `Pose` / synced entity data. Clips are `AnimationDefinition`s. | GoalSelector methods fetched (2026-11-10 comment); the rest inferred from the port |
| Forge / NeoForge / Fabric | A mod's mob is its own class with its own `registerGoals`. A vanilla mob is edited when it joins the level: find goals by class, remove them, add new ones (Forge forum excerpts); Fabric uses mixins on `registerGoals`. Brains are edited through mixins into the species' `*Ai.makeBrain` (inferred). No mainstream runtime reprioritise API: priority changes are remove plus re-add. | NeoForge adds JSON keyframe files and `RegisterJsonAnimationTypesEvent` (ported, `register_json_animation_types.rs`). | 2026-11-10 comment (excerpts); NeoForge from the in-tree port |
| GeckoLib 4 | n/a (animation library) | A client controller's predicate runs every render frame and picks a looping animation from entity state; `triggerAnim(controller, name)` on the server sends only the entity, controller and name; `setAnimData` syncs a data ticket for state the client reads. | Fetched: wiki "The Animation Controller", "Triggerable Animations", `GeoEntity.java` |
| Bedrock add-ons | An entity JSON lists its behaviour components, each with a `priority` (lower wins, the running one is preempted); component groups are added and removed by events to swap whole behaviour sets. Data only. | Resource-pack animation controllers (Molang state machines) on the client. | Behaviours and groups fetched (Microsoft Learn); controllers inferred |
| OptiFine CEM / EMF | n/a | Client-side expressions per frame over entity parameters; EMF adds more state variables. A server-chosen value needs a synced variable first. | 2026-11-10 comment (excerpts); `cem_anim.rs` |
| Luanti mobs_redo | Behaviour is the mob definition's own Lua. | A named table of frame ranges; the server calls `set_animation(self, "walk")`. | 2026-11-10 comment (commit excerpts) |

What they share: **the mob's behaviour list is declared once, by the type, at construction**, and "instead of
vanilla" means "this type's list does not contain vanilla's entries". Runtime switching, where it exists (Bedrock
groups), swaps whole sets, it does not renumber priorities. Animation choice is client-side from synced state, with
a name-only trigger for one-shots.

## Proposed shape

### Behaviour: replace at construction, name native kinds, keep Lua for decisions

1. **Replace.** `GoalRegistrar` gains `remove_goal(id)`, `remove_target_goal(id)` and `clear_goals()` /
   `clear_target_goals()`, valid only inside `register_goals` (the species' goals are already in the selectors at
   `mobs.rs:3741`). Ids are the ones `goal_id` reads (`stroll`, `melee_attack`, or a species variant's own name).
   Lua: the entity part takes `replace_goals = true` or `replace_goals = { "stroll", "melee_attack" }`, and the
   same for `replace_target_goals`. The removal happens once per mob at construction: nothing runs per tick, and the
   removed goals' `can_use` never draws again.
2. **Name native kinds.** A `goals` entry may carry `kind` instead of handlers:
   `{ kind = "minecraft:melee_attack", priority = 2, speed = 1.0, follow_unseen = true }`. Vanilla kinds map to
   `GoalSpec` through the existing `boxed_goal`; other kinds come from a small registry native mods fill
   (`register_goal_kinds`), so Event Horizon can ship Rust goals (`event_horizon:latch`) that Lua names. Parameters
   are a flat table of numbers, strings and booleans, checked by the kind when the part is declared.
3. **Lua decides, Rust steps.** A Lua goal stays the place for a decision made now and then (which host to pick,
   when to give up) under the existing budget. Its effect is a queued action or a synced value a native goal reads,
   not a per-tick step.
4. **Runtime switching** stays out of the first cards. If a mod needs it, bind `EntityRef:mob()` (server hooks) so
   the existing `remove_goal` / `reset_goals` become reachable, and let `reset_goals` re-run the declared
   replacement. A Bedrock-style named goal set is an option only after a mod shows the need.

Brain-driven types are not covered by this: only the `villager` template has a brain, and the parasite uses the
zombie template. A brain's "instead" (drop an activity's behaviours) waits for a mod that needs it.

### Pose

Yaw, pitch and head yaw are server writes that vanilla's packets already carry; the client interpolates them. Body
yaw is computed on both sides from those and from movement (`ai.rs:1297`, `tick_entities.rs:584`), so the way the
torso follows the head must be **data both sides know**, not a server write: re-port #38 as an entity type key,
`"body_rotation": "vanilla" | "smooth" | "frozen"` or `{ "mode": "smooth", "degrees_per_tick": 5 }`, read by
`body_rotation_tick` on both sides. Vanilla stays bit-for-bit the default branch. A per-tick body yaw written from
Lua would need a new synced value and is an open question, not a card.

### Size

The type's row already carries `width`, `height` and `eye_height` (`mobs.rs:564`), and a mod type is side `both`,
so both sides read the same row. Add the three keys to `entity_type.rs` and `mod_entity_row`, with bounds (for
example 0.1 to 16 blocks, `eye_height` at most `height`). Uniform scale, including at runtime, is
`minecraft:scale` (box, eyes and model together); document it once it is checked in a real game, including after a
save and reload. The `entity_size` hook is the wrong tool for a type's own size: it answers on the server only, so a
client's copy keeps the template's box. Per-limb boxes are #89 ([design-hit-zones.md](design-hit-zones.md)): its
limb boxes choose a zone inside the body box and scale with the size set here.

### Models and animation: what CEM can carry

**Can the CEM support carry the data?** Partly. A `.jem` carries geometry and continuous, procedural animation:
expressions run on the client every frame (`cem_anim.rs`), override the vanilla pose, keep per-entity `var.*`, and
read world `time`. That covers loops (walk, idle, a feeding pulse) if the expression can read the server's chosen
state. It cannot carry named, keyframed one-shot clips: CEM has no clip or timeline concept. Hence two steps:

- **Model.** An entity type key `"model": "lua_<mod>:entity/leech"` names `assets/lua_<mod>/optifine/cem/leech.jem`
  (path to be confirmed) in the mod's own package. `cem.rs` today maps files to vanilla layers only (`:197`); a mod
  type gets a layer of its own keyed by its id, so a resource pack's `zombie.jem` does not reshape it and its file
  does not reshape zombies. `texture` and `part_scales` keep working on the new parts by name. The hitbox stays the
  type's box. Blockbench exports `.jem` (inferred, not checked here), so authors have a tool.
- **Loops from synced state.** The entity type declares which synced attachment fields a `.jem` may read
  (`"model_vars": { "state": { "attachment": "parasite_slice:anim", "field": "state" } }`), and the expression reads
  them under a reserved prefix. This is `part_scales`' path (`part_scales.rs:35`) feeding `cem_anim.rs`' slots: no
  new packet, no new format. A late joiner gets the attachment with the entity, so the loop is right at once.
- **One-shots.** Named keyframe clips, in the vanilla `AnimationDefinition` JSON the game and native mods already
  sample (`keyframes.rs`, `keyframe_animation.rs`), listed by the type: `"animations": { "bite": "lua_<mod>:..." }`.
  The server names a clip; the client starts that clip's `AnimationState` and lays it over the CEM pose. The trigger
  is a synced `{ clip, at }` value (`at` is the server's game time): a client plays it when `at` changes and
  `time - at` is shorter than the clip, so a joiner sees no stale clip and nothing new crosses the wire. Lua sugar
  is `EntityRef:play_animation("bite")`. Whether this should be a dedicated event packet instead is open question 4.

Suppressing the vanilla animation is not a separate switch: a type with its own `.jem` poses every part it names,
after vanilla's.

### Latch onto host

The leech's latch is hot (every tick while attached, possibly many leeches), so it is a Rust goal, chosen from Lua:

```lua
horizon.entity_part("parasite_slice:leech", {
	replace_goals = true,
	goals = {
		{ kind = "event_horizon:latch", priority = 1, reach = 1.5, feed_every = 20, max_ticks = 600,
		  detach_when_wet = true },
		{ kind = "minecraft:melee_attack", priority = 2, speed = 1.2, follow_unseen = false },
		{ kind = "minecraft:stroll", priority = 7, speed = 0.8 },
	},
	replace_target_goals = true,
	-- target goals choose the host; a Lua target goal can choose by infection level
})
```

- **Verbs first.** `GoalContext` gains `start_riding(vehicle)`, `stop_riding()` and `do_hurt_target(target)`, the
  vanilla `Mob` calls a vanilla goal makes on its own mob (`MeleeAttackGoal` calls `doHurtTarget`). They stay
  own-mob writes, so the goal rule ("a goal writes to its own mob") holds. Lua's `GoalCtx` gets the same three as
  queued actions.
- **The goal** (an Event Horizon crate, registered as a goal kind): `can_use` when the target is within `reach` and
  the leech is not riding; `start` rides the target; `tick` hurts it every `feed_every` ticks with the leech's own
  attack damage; `can_continue` false when the host dies, the leech is hurt past a threshold, `max_ticks` passes,
  or a detach rule holds. Flags `MOVE | LOOK | JUMP`. Approach uses `move_to` now and #60's intent seam
  (`design-ai-spatial-queries.md`, card 1E) when it lands.
- **Why riding.** A passenger is positioned by every client from its vehicle's interpolated pose, it is saved with
  the vehicle (`Passengers`), and the dismount path exists. A leech teleported to its host each tick would trail the
  host on clients by one interpolation step. Two gaps: Horizon's mount path does not take a player as vehicle, and
  the seat is the host type's passenger point, not a point the leech chooses. Both are open question 6.
- **Lua's part.** Which hosts (a target goal), what feeding does (attachment writes on the existing hooks), and the
  animations (`play_animation("bite")` from a hook). The latch itself costs no Lua turn.

### Server and client

| Concern | Server thread | Client | Sync |
|---|---|---|---|
| Goals, replacement, latch | Runs them | Never | None needed |
| Yaw, pitch, head yaw | Written | Interpolated | Vanilla packets |
| Body rotation mode | `body_rotation_tick` | The same code, same data | The type's row (mod is side `both`) |
| Box size, `minecraft:scale` | Collision, hits | Hit tests, drawing | Row; scale as a synced attribute (to check) |
| Model, `model_vars`, clips | Nothing | Drawn per frame | Assets in the package; values in synced attachments |
| Latched state | Riding | Passenger positioning | Vanilla passenger packets |

### Cost

- Replacement and native kinds: zero Lua per tick. A replaced template also stops paying for its removed goals.
- The latch: native; one Lua call only where a mod reacts to an event.
- Loops and clips: client only, read from values already synced. A clip trigger is one attachment write (10 units).
- Lua goals keep their budget; a mob that needs many of them is the case #70 measures. A goal per mob that only
  picks a mode now and then is the shape to recommend.

### Off by default and vanilla parity

Every key is opt-in per entity type, and none changes a type no mod names. A mod may name a vanilla type
(`minecraft:zombie`) in an entity part today; replacing that type's goals changes every zombie in the world and its
random stream, which is open question 2. With no mods installed, nothing in this note runs: the parity harnesses keep
comparing vanilla. The body-rotation re-port keeps vanilla's branch untouched behind the default.

## Cards

In order. Each is XS (under a day), S (a day or two) or M (up to a week). From: the issue each comes from.

| # | Card | Size | Depends on | From |
|---|---|---|---|---|
| 1 | Replace a template's goals at construction | S | none | #39 |
| 2 | Body rotation mode per entity type (re-port #38) | S | none | #39 |
| 3 | Box size keys on a mod entity type | XS | none | #106 |
| 4 | Check and document `minecraft:scale` for mod types | XS | none | #106 |
| 5 | Vanilla goal kinds named in a Lua `goals` table | S | 1 | #39 |
| 6 | Goal kinds native mods register, named from Lua | S | 5 | #39, #106 |
| 7 | Own-mob riding and attack verbs on `GoalContext` | S | none | #106 |
| 8 | Riding hosts for a latch (players, seat offset) | S | 7, open question 6 | #106 |
| 9 | `event_horizon:latch` Rust goal | M | 6, 7, 8 | #106 |
| 10 | A mod entity type drawn with its own `.jem` | M | none | #106 |
| 11 | Synced attachment fields as model variables | S | 10 | #39 |
| 12 | Named keyframe clips triggered from the server | M | 10, open question 4 | #39 |
| 13 | Parasite sample: leech with model, size, latch and clips | S | 1, 3, 9, 11, 12 | #106 |
| 14 | `EntityRef:mob()` in Lua for runtime goal edits | XS | none; build on need | #39 |

**1. Replace a template's goals at construction.** Task: `GoalRegistrar::remove_goal`, `remove_target_goal`,
`clear_goals`, `clear_target_goals` (`mod-vocab/src/entity/goals.rs`, game side `mobs/part_goals.rs`), and Lua
`replace_goals` / `replace_target_goals` on `horizon.entity_part` (`declare.rs`, generated types). Done when: a
zombie clone with `replace_goals = true` and one Lua goal shows only that goal in `/goals`, a list form removes only
the named ids, and a zombie with no mod keeps every goal (unit test on the selector plus one real-game check).

**2. Body rotation mode per entity type.** Task: `body_rotation` key (`vanilla`, `smooth`, `frozen`, optional
`degrees_per_tick` 0.1 to 90) on `entity_type.rs` and the row, read in `body_rotation_tick` on both sides. Done
when: a tick-by-tick test pins `vanilla` to today's output, `smooth` turns the stationary torso at the set rate both
ways, and a real game shows a smooth leech on the host and on a second client.

**3. Box size keys.** Task: `width`, `height`, `eye_height` on a living mod type, bounded, written into the row by
`mod_entity_row`. Done when: a leech at 0.4 x 0.3 shows that box (F3+B) on host and client and is hit and pushed by
it; an out-of-bounds value refuses the package with a message.

**4. `minecraft:scale` for mod types.** Task: check in a real game that a template attribute and a runtime
`set_attribute_base("minecraft:scale", ...)` resize box and model on both sides and survive save and reload; record
it in `rust-or-lua.md` and `lua-modding.md`. Done when: the result is written down, with any gap filed.

**5. Vanilla goal kinds in a Lua `goals` table.** Task: a `goals` entry with `kind` and a flat parameter table builds
a `GoalSpec` and goes through `boxed_goal`; bad parameters fail the declaration with the kind's message. Done when:
a leech whose goals are `minecraft:melee_attack` and `minecraft:stroll` from Lua attacks and strolls with no Lua
turn counted by the goal budget.

**6. Goal kinds native mods register.** Task: a registration hook (`register_goal_kinds`: id, parameter schema,
factory) and the Lua path of card 5 resolving non-`minecraft` ids through it. Done when: a test native mod's kind is
named from a Lua part and runs, and an unknown kind fails the declaration naming it.

**7. Own-mob riding and attack verbs.** Task: `GoalContext::start_riding`, `stop_riding`, `do_hurt_target`
(vanilla's `Mob.startRiding`, `stopRiding`, `doHurtTarget` on the ticking mob), the matching queued `GoalCtx` actions
in Lua (`goal_actions.rs`), and the game backend. Done when: a test goal rides a cow and hurts it with its attack
damage; the queued Lua actions do the same in one real-game check.

**8. Riding hosts for a latch.** Task: after the owner answers question 6, either allow a mob to ride a player
through the shared mount path (and check a vanilla client copes), or add a per-passenger seat offset synced with the
passenger. Done when: a leech rides the agreed host kinds at the agreed seat, seen from a second client, and
dismounts on the host's death.

**9. `event_horizon:latch`.** Task: the goal described above, in an Event Horizon crate, registered as a kind with
`reach`, `feed_every`, `max_ticks` and the detach rules as parameters; unit tests on a fixture world. Done when: in a
real game a leech approaches a cow, latches, feeds at the set rate, drops off on each detach rule, and 50 latched
leeches add no Lua time.

**10. A mod type with its own `.jem`.** Task: `model` key; `cem.rs` gives a mod type its own layer, loaded from the
mod's namespace; parts are named by the file for `part_scales` and `texture`. Done when: a leech drawn from a
two-part `.jem` shows on host and client, a pack's `zombie.jem` does not change it, and its file does not change
zombies.

**11. Synced attachment fields as model variables.** Task: `model_vars` key and the client feeding declared fields
into `cem_anim.rs` slots each tick (the `part_scales.rs` path). Done when: setting the field from Lua switches a
`.jem` loop on every client within a tick, and a client that joins later shows the current loop at once.

**12. Named keyframe clips.** Task: `animations` key (name to clip file in the vanilla JSON format), the client
starting the clip's `AnimationState` from the chosen trigger and laying it over the pose, and
`EntityRef:play_animation(name)` on the server. Done when: `play_animation("bite")` plays once on every tracking
client, a client joining afterwards does not replay it, and an unknown name returns false.

**13. Parasite sample.** Task: the `parasite-slice` leech uses cards 1, 3, 9, 11 and 12; update the sample's README
with what was checked. Done when: the sample's leech, in a real game with two players, looks and moves like a leech,
latches, feeds and plays its clips on both screens.

**14. `EntityRef:mob()` in Lua.** Task: bind the host's `mob(entity)` as an `EntityRef` method, so a server hook can
call `remove_goal` / `reset_goals`. Done when: a command handler removes a cow's `stroll` and `reset_goals` brings it
back. Build only when a mod needs runtime switching.

## Open questions

These need the owner's decision; the cards above assume the answer marked "proposed".

1. **The shape.** Replacement at construction plus named native kinds, with no runtime priority API. Proposed: yes;
   drop part A's "reorder" and "change a priority" from #39.
2. **Vanilla types.** May an entity part replace the goals of a vanilla type (`minecraft:zombie`), changing every
   zombie and its random stream, or only of the mod's own types? Forge and Bedrock allow the first. Proposed: allow,
   and log once per type at load.
3. **Brains.** Is "instead of vanilla" for a brain-driven type (the `villager` template) needed now? Proposed: no
   card until a mod uses a brain template.
4. **One-shot channel.** A synced `{ clip, at }` attachment (no new packet; a joiner skips stale clips by time) or a
   dedicated entity animation event packet, as GeckoLib's `triggerAnim`? The 2026-11-08 decision says one-shots
   are events; the attachment form behaves as one but travels as state. Proposed: the attachment form first.
5. **Formats.** `.jem` for models and loops, plus the vanilla keyframe JSON for one-shot clips: two formats an
   author learns. Is that acceptable, or should clips also be CEM expressions over `time - at`? Where exactly do the
   files go in a Lua package (`assets/lua_<mod>/optifine/cem/` or a Horizon path)?
6. **Latching onto players.** Riding needs a player to be a vehicle (Horizon's mount path refuses it; vanilla's
   `/ride` also refuses players, inferred) and a seat the leech chooses. Alternatives: a new "attached to" relation
   positioned by clients from the host's pose (larger, its own save and sync). Which hosts must a leech latch onto,
   and where on the body?
7. **What feeding does.** Fixed in the goal (vanilla `doHurtTarget` with the leech's attack damage) or a hook Lua
   answers each feed (rules in Lua, a turn per feed)? Proposed: damage in the goal, plus `latch_started` /
   `latch_fed` / `latch_ended` events for Lua to react to, only if the sample needs them.
8. **Body yaw from Lua.** Are the three body-rotation modes enough, or must a script set body yaw per tick (a new
   synced value)? Proposed: modes only.
9. **Size and hit zones.** [design-hit-zones.md](design-hit-zones.md) (#89) keeps the body box at first and
   scales limb boxes with the mob's size, so `width` / `height` here stay the whole-body box. If #89 later moves to
   "limbs only", card 3's keys still set the box used for movement and pathing. Settled in #89, not here.

## Sources

- Issues read 2026-12-05 with all comments: #39, #106, #89, #60, #104, #105, #108, #70, #38; PR #109 (goal cost
  probes).
- Fetched for this note: GeckoLib wiki "The Animation Controller (Geckolib4)" and "Triggerable Animations
  (Geckolib4)", `GeoEntity.java` (bernie-g/geckolib); Microsoft Learn "Entity Behavior Introduction", "Entity
  Behavior (AI) Components", "Entity Events".
- From the #39 research comment (2026-11-10): the 26.3 `GoalSelector` mappings page (fetched there), Forge forum
  threads, Fabric yarn javadoc, OptiFine CEM and EMF docs, mobs_redo commits (search excerpts there).
- Inferred, not checked: vanilla `createBodyControl` overrides beyond the shulker, `/ride` refusing players, Fabric
  and Forge brain edits through mixins, Bedrock animation controllers, Blockbench's `.jem` export.
