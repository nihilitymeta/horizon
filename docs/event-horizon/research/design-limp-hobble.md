# Design: limp and hobble when a limb changes

> **Proposal / measurement note.** Not a standalone roadmap. See
> [DIRECTION.md](../DIRECTION.md).

Goal: a mob whose leg grows, shrinks or is missing should move differently, not only look different.
Rule from [rust-or-lua.md](../rust-or-lua.md): Rust provides the verbs, Lua composes them.

## The split

| Part | Where | Why |
|---|---|---|
| Which limb has which size | Lua: the mod's synced attachment (`parasite_slice:infection`-style) | Game rules and numbers are the mod's. Synced, so every client sees it. |
| Scaling the model part | Rust, renderer: the data-driven `part_scales` entity-type key (card "Limb scaling") | It runs per frame on the client; Lua is throttled and has no client render hooks. |
| How fast the mob walks | Lua: on a level change, set `movement_speed` from the leg sizes | `LivingRef::set_attribute_base` is a plain write and works at runtime (checked 2026-12-01, `rust-or-lua.md`). Server-side, so it applies in multiplayer with no packet. |
| A limping pose (lean, uneven stride) | Rust, renderer, later and only if needed | Pose is per frame and visual. Derive it from the same scale values, not from Lua. |
| Changed pathing or goals (cannot jump, avoids ledges) | Out of scope | Goals are Rust, and Lua goals are throttled (4 ms per 50 ms window). A new goal is its own card. |

## First slices, in order

1. `part_scales` (existing card): the renderer scales a named part from a synced attachment value. Visual only.
2. Lua speed rule: when an attachment's leg value changes, set `movement_speed` to `base * f(leg scales)`.
   Done when a mob with a shrunken leg covers measurably less ground in 5 s than a control, in a real game.
   Do the write only on a change, not every tick, so it stays inside the hook budget.
3. Only if 1 and 2 look wrong together: the limp pose in the renderer.

## Slice 2 result (2026-12-01, real game, IntegratedGpu)

The parasite sample now does step 2: when a leech's infection changes, `main.luau` sets `movement_speed` to
`0.35 * clamp(1 - 0.08 * level, 0.3, 1)`, and the leech's `right_leg` `part_scales` shrink by the same factor.
Two leeches released together 22 blocks from a survival player: infection 0 (speed 0.35) covered about 10.7 blocks
in 3 s; infection 8 (speed 0.126, leg at 0.36) covered about 1.4. Slower, but not in proportion to the speed
ratio (0.13 against 0.36 of the distance); not investigated (pathing start-up is a guess). The Lua copy of the
factor repeats the JSON's numbers on purpose.

## Open questions (not checked yet)

- Does a base `movement_speed` written from Lua survive a save and reload? Not tested; the sample does not
  re-apply it on `entity_join_level`.
- Writing the base replaces the template's value (0.35 in the sample), so the mod must remember the original.
  Effects such as Slowness use modifiers and stack on top of it.
- Does the hitbox follow a scaled limb? The plan is no (visual only); the user has not answered yet.
