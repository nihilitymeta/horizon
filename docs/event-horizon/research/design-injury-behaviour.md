# Design: injury-driven mob behaviour (EVE-145, replaces #39)

> **Proposal.** Not the roadmap itself. Do not implement from this note alone: see
> [DIRECTION.md](../DIRECTION.md). Cards 1 to 9 are Linear Roadmap issues (table below).

Status: design session of 2026-12-15, owner decisions below. Replaces the first framing of
[#39](https://github.com/nihilitymeta/horizon/issues/39) (custom behaviour that runs instead of vanilla's), which is
still the source of the goal-replacement cards in [design-custom-behaviour.md](design-custom-behaviour.md). Related:
[design-hit-zones.md](design-hit-zones.md) (where an injury comes from) and
[design-limp-hobble.md](design-limp-hobble.md) (the speed rule that already works). Rule from
[rust-or-lua.md](../rust-or-lua.md): Rust provides the verbs, Lua composes them.

## The need

An entity's state on one limb should change how it moves, how it looks while moving, and how it decides. Example: a
cow with an injured front left leg limps during its walk and run animations, and acts more carefully (slower,
avoids jumps, flees later or less far). The same mechanism covers a leech with a shrunken leg or a mob that lost an
arm, and any mod's own idea of "hurt".

**Universal (owner, 2026-12-15, mid-session):** the cow is only an example. The feature is for any entity: mod mobs,
vanilla mobs and players. Seeing another player limp after an injury on a multiplayer world is a requirement for
later. The pose cards (1, 2, 7, 9) therefore cover mobs and players; goals do not exist for players, so the goal
cards (3 to 6) cover mobs only. For a player, "more careful" is a server-side attribute change from Lua (movement
speed, jump strength, EVE-131): an assumption of this note, to confirm.

The injury is the mod's data, a synced attachment on the mob. Lua sets it from any hook (for example
`living_zone_hit`, hit-zones card 6). The engine never decides what a value means; the three effects only read it.

| Effect | Where | Status |
|---|---|---|
| Movement | Lua writes speed when the state changes | Works (`set_attribute_base`, design-limp-hobble.md slice 2). A named modifier (EVE-131) stacks on the base. |
| Animation | Client, per frame, from the synced state | Open: nothing changes how a leg moves. |
| Decisions | Server goals | Open: a mod can replace a type's goals at construction (`replace_goals`, boolean only) but cannot gate one or change its numbers while the mob is injured. |

## What the code check found (2026-12-15)

- The renderer poses legs by name. Vanilla's walk animation writes each leg's rotation (a quadruped uses
  `left_front_leg`, `right_front_leg`, `left_hind_leg`, `right_hind_leg`, `mobs/anim.rs` `quadruped`), then
  `apply_part_scales` runs last over the same named poses. A limp is one more pass of the same kind from the same
  synced value, client only, no packet.
- `part_scales` is read from a mod entity type's row (`mobs.rs` near line 617), so it reaches mod types only.
  `horizon.entity_part` takes `goals`, `behaviors`, `replace_goals` and `body_rotation`: it cannot give a vanilla
  cow `part_scales` or a limp yet.
- Remote players are drawn through the same pose map as mobs (they already take a body-pose override,
  `BodyPose`, applied after vanilla's animation), so the same pass can cover them. A player has its own attachment
  holder (`Holder::Player`), separate from a mob's.
- Not verified: whether a native goal can read an attachment through its mob handle; whether a player's attachment
  reaches other players' clients and under which holder a remote player's value is read; whether the local player in
  third person goes through the same pass; and whether every vanilla model rests its legs at rotation 0 (the stride
  scale is defined against the rest pose so it does not matter).

## Decisions (owner, 2026-12-15)

1. **Existing types.** Opt-in keys on `entity_part` for a named vanilla type, logged once per type at load. A cow
   with no injury state is unchanged; only mobs carrying the attachment change. Widened on 2026-12-15 to any entity,
   players included (card 9).
2. **The limp.** Pose modifiers in data: per-part entries read from a synced attachment field, working for any mob
   and any part by name.
3. **Careful goals.** Gate and tune by attachment: a goal entry may be skipped above a threshold and its numbers
   may scale with the value. Native, no Lua per tick. This replaces the goal enable/disable verb of hit-zones card
   18.
4. **Limb state.** No engine standard. The injury is each mod's own convention.

## Cards

Shared contracts: `PoseMod { part, attachment, field, stride, rotate, offset }` (cards 1, 2, 7, 9);
`GoalGate { attachment, field, above }` and `GoalScale { attachment, field, param, base, per_unit, min, max }`
(cards 5, 6). Each card builds against a fixture of its contract.

| # | Card | Size | Depends on | Issue | Status |
|---|---|---|---|---|---|
| 1 | `pose_mods` schema in `horizon-mod-package` | S | none | | EVE-146 | Todo |
| 2 | Pose pass in the renderer, after `apply_part_scales` | S | none (fixture `PoseMod`) | | EVE-147 | Todo |
| 3 | `replace_goals` list form | S | none | | EVE-148 | Todo |
| 4 | Vanilla goal kinds named from Lua (custom-behaviour card 5) | S | 3 | | EVE-149 | Backlog |
| 5 | Goal gate by attachment (`enabled_when`) | S | 4 | | EVE-150 | Backlog |
| 6 | Goal numbers from an attachment | S | 4 | | EVE-151 | Backlog |
| 7 | `part_scales` and `pose_mods` for a named vanilla type | M | 1, 2 | | EVE-152 | Backlog |
| 8 | Injured cow sample in `horizon-lua-examples` | S | 1 to 7 | | EVE-153 | Backlog |
| 9 | Players: another player's limp | M | 1, 2 | | EVE-154 | Backlog |

1. **`pose_mods` schema.** Task: a `pose_mods` key on an entity type, at most 16 entries. Each names `part`,
   `attachment`, `field` and up to three effects, each `clamp(base + per_unit * value, min, max)` as `part_scales`
   does: `stride` (multiplies the rotation the walk animation wrote, relative to the rest pose; base 1), `rotate`
   (radians added on x, y, z; base 0) and `offset` (model units added; base 0). An absent value reads as 0, so the
   modifier is its base and the mob looks as before. Done when: package tests accept a valid cow entry and refuse an
   unknown effect, a `min` above `max`, 17 entries and a non-finite number, naming the part; `lua-modding.md` has the
   key rows.
2. **Pose pass.** Task: after `apply_part_scales`, a pass over `Mob::pose_mods`, values read from the synced
   attachment each tick on the `part_scales.rs` path. Done when: an offscreen render of a quadruped with
   `left_front_leg` `stride` 0.3 swings that leg through about 30% of the control's angle and the other legs match
   the control; a mob with no entries costs one empty check; a real game with a second player shows the same on both
   screens.
3. **`replace_goals` list form.** Task: `replace_goals = { "stroll", "panic" }` removes only the named goals at
   construction. Ids are the ones `goal_id` reads. Done when: a zombie clone with the list keeps every other goal in
   `/goals`, an unknown id fails the declaration naming it, and a zombie with no mod keeps every goal.
4. **Vanilla goal kinds from Lua.** Task: a `goals` entry may carry `kind` and a flat parameter table
   (`{ kind = "minecraft:panic", priority = 1, speed = 1.25 }`) built through `boxed_goal`. Done when: a cow clone
   whose goals are `minecraft:panic` and `minecraft:stroll` from Lua panics and strolls with no Lua turn counted by
   the goal budget.
5. **Goal gate.** Task: `enabled_when = { attachment, field, above }` skips the goal while the synced value is above
   the threshold. First step: confirm a native goal reads the attachment through its mob handle in `can_use` and
   `can_continue`; add that read if it cannot. Done when: a cow with `stroll` gated at 0.5 stops strolling at 0.6
   and resumes at 0.4 (unit test and real game); a goal with no gate costs nothing extra.
6. **Goal numbers.** Task: a kind's parameter may take `{ attachment, field, base, per_unit, min, max }` instead of
   a number. Done when: a cow's panic speed is 1.25 with no injury and 0.8 at 0.6, saved and reloaded; a bad
   parameter name fails the declaration.
7. **Vanilla reach.** Task: `entity_part` for a named vanilla type accepts `part_scales` and `pose_mods`, logged once
   per type. First step: find where the vanilla kind's row is built and how a mod overlay applies. Done when: a mod
   gives `minecraft:cow` a `pose_mods` entry; a cow with the attachment limps in a real game and one without is
   unchanged; with no mod installed nothing runs and the parity harnesses stay green.
8. **Injured cow sample.** Task: a hit on the front left leg sets the attachment (`living_zone_hit` once it has
   landed, a command meanwhile); the cow limps, panics slower and avoids a jump. It is also the caller script path
   for the binder freeze (EVE-59) on cards 5 to 7. Done when: checked in a real game with a second player and the
   result written here.

9. **Players: another player's limp.** Task: `pose_mods` apply to players, through
   `entity_part("minecraft:player", ...)` or the key the first step finds fits better, with the same `PoseMod`
   contract. First step: check how a player's attachments reach other clients (`Holder::Player` against the remote
   player's entity id) and where the pass reads the value for a remote player and for the local player in third
   person. No new packet if the attachment already syncs, and no new Lua verb. Done when: with a host and a LAN
   guest in a real game, a mod sets the injury attachment on the host's player and the guest's screen shows the
   host's front left leg with a reduced stride while walking; the same the other way round; the host sees their own
   limp in third person; clearing the value restores the walk; a player with no attachment is unchanged; the
   player-model parity checks stay green.

## Not in scope

Own-mob riding and the latch goal from [design-custom-behaviour.md](design-custom-behaviour.md) (cards 7 to 9, 13),
models with their own `.jem` and keyframe clips (cards 10 to 12), and a Lua runtime goal API (`EntityRef:mob()`,
card 14). A timed limp hitch (an uneven gait, not only a shorter stride) is a later card if `stride` and `rotate` look
wrong together.
