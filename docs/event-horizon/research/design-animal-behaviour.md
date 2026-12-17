# Design: animal behaviour, perception and herd models (EVE-159)

> **Design record.** Not the roadmap itself: the work is the slice cards
> [EVE-164](https://linear.app/eventhorizonlua/issue/EVE-164) to [EVE-169](https://linear.app/eventhorizonlua/issue/EVE-169),
> promoted to the Roadmap on 2026-12-16. See [DIRECTION.md](../DIRECTION.md).

Status: opened 2026-12-15; design session held 2026-12-16 (outcome below). Linear: [EVE-159](https://linear.app/eventhorizonlua/issue/EVE-159).
It starts the navigation and herding design fresh. The earlier #60 split (EVE-24, EVE-155, EVE-156, EVE-157) was canceled and recreated as EVE-160 to EVE-163 under
EVE-159 (see [design-ai-spatial-queries.md](design-ai-spatial-queries.md)).
`LevelRef:heights` is being removed in EVE-158.

## Need

The owner wants:

- modern pathfinding and herding techniques;
- more realistic animal behaviour, intelligent creatures and reactions to events;
- a way to define the traits of a herding animal in data (birds, cows, a wolf pack and so on).

A call between two mod developers on 2026-11-07 shaped the problem list. Its ideas are in the last section.

## What the navigation crate has today

Read on 2026-12-15 (`crates/horizon-navigation`, about 5,500 lines, deterministic, no RNG or clock in a result).

| Piece | State |
|---|---|
| Locomotion: navigation intents, the vanilla pathfinder as the judge of what is walkable, profiles, section graph, corridor planner | Built |
| Herd steering (`steer`): separation, alignment, cohesion and leader following over the nearest neighbours (at most 12, at most 32 candidates examined, 24 blocks) | Built |
| Herd goal for adult, untamed cows, sheep and wild horses | Built, **off by default** (`HORIZON_HERD_MOVEMENT=1` or `set_enabled`; not a `horizon-extras` build switch) |
| Grazing drift (`drift_target`): a spot within 6 blocks of the herd centre, picked by hashing the entity id and a counter | Built. No memory, no depletion, no heading persistence. |
| Herd alarm: a visible, panicking herd-mate adds a dose that falls with distance; at the threshold the mob bolts 10 blocks away | Built. Reacts only to panicking herd-mates, not to the player, noise or injury. |
| Formation planner and predictive avoidance | Built, **no caller** in any goal |
| Leader | The lowest entity id of the adults in range, and it keeps vanilla behaviour |
| Tuning values | Constants: `SteeringParams::GRAZING`, `AlarmParams::HERD`, flee distance, flee speed, period. Nothing is per species. |
| Perception (field of view, head focus, smell, hearing), needs, memory, event reactions | **Not present** |

## Source check (2026-12-15)

Claims behind the proposal, checked against sources. Excerpts and abstracts were read, not full papers, except the
extension article.

| Claim | Result |
|---|---|
| Cattle see nearly all around, with a small blind spot behind | **Partly verified.** A university extension article says cattle vision is mostly monocular, with a narrow binocular zone in front and a small blind spot behind. The degrees (300 to 330) only came from secondary posts: treat the angle as a tunable default. |
| Cattle have poor depth perception, balk at shadows and colour changes on the ground, move towards lit areas and react to sudden noise | **Verified** (same article). Useful perception traits. |
| Context steering: interest and danger maps in slots around the agent, with danger masking | **Verified.** A. Fray, Game AI Pro 2, chapter 18. |
| A fixed number of nearest neighbours drives flocking, not a distance | **Verified for starlings** (Ballerini et al., PNAS 2008, about 6 to 7 neighbours). No evidence checked for ground herds. |
| Repulsion, orientation and attraction zones | **Verified.** Couzin 2002. |
| Wolf packs are families with a breeding pair, not dominance ladders | **Verified.** Mech 1999 published the correction. His paper does not describe coordinated hunt roles, so none are proposed. |
| Cattle follow whoever moves first (quorum) | **Corrected.** Cattle show graded leadership: dominant animals are nearer the front, but no single animal leads foraging or short moves (Šárová et al. 2010). A horse study finds leadership distributed and cites quorum responses. Model graded influence plus quorum, not one leader. |
| Flight distance scales with the cost of staying | **Verified.** Escape theory: Ydenberg and Dill 1986, Cooper 2007. |
| Grazers leave a patch when its intake rate falls (patch depletion) | **Verified.** Charnov's marginal value theorem, with a field test in cattle. |
| Individual vigilance falls as group size grows | **Verified.** Beauchamp 2003 review. That the nearest animal does the looking is a design idea, not a finding. |
| Sheep alternate slow, dispersed grazing with fast collective moves | **Verified from the abstract** (Ginelli et al., PNAS 2015). A model for stop-and-go herd rhythm. |
| What shipped games do for herds and wildlife | **Not verified.** The search found no usable public write-ups. Utility scoring and correlated random walks are standard techniques I did not source here. |

## Proposed shape: three tunable layers

Each layer is tuned on its own, per species.

1. **Perception.** A wide, low-detail scan around the body for navigation (openings, elevation, blocked space) and a
   narrow, high-detail focus cone where the head points, for threats and attention. Memory of what was noticed
   (last seen position, forgotten after a while). The panoramic angle, blind arc, focus cone, range, hearing and smell
   radii are traits.
2. **Decision.** Needs (graze, drink, rest, stay with the herd, avoid a threat) scored with per-species weights, plus
   a table that maps an event to a response (a hit, a nearby predator, a herd-mate's alarm, an injury). Local choices
   use context steering over interest and danger maps, which needs no global map and cannot solve a maze by magic.
3. **Locomotion.** What exists: intents, the vanilla pathfinder, the corridor planner. The vanilla pathfinder stays the
   judge of what is walkable.

## Species definition: first sketch

A sketch from before the design session, **not a contract**. Where the field is the same as a constant that exists
today, the constant is named. The fields that exist are the ones in each slice's contract (see
[Recommended approach](#recommended-approach-for-implementing-agents)); the rest stay reserved until something reads them.

| Group | Fields (draft) |
|---|---|
| Perception | `panoramic_deg`, `blind_rear_deg`, `focus_deg`, `focus_range`, `hearing_radius`, `smell_radius`, `ground_contrast_hesitation`, `light_preference` |
| Temperament | `boldness`, `curiosity`, `vigilance`, `activity` |
| Social | `group_model` (leaderless, graded or family), `neighbours` (today `MAX_NEIGHBORS` 12), `separation_radius`, `separation_weight`, `alignment_weight`, `cohesion_weight` (today in `SteeringParams`), `leader_weight`, `quorum` |
| Movement | `heading_persistence`, `gait_speeds`, `flee_distance` as a multiple of the avoid distance (today `FLEE_DISTANCE` 10), `flee_speed` (today 1.4), slow-down curve |
| Needs | `graze`, `drink`, `rest`, cycle lengths, `patch_depletion` and recovery |
| Reactions | `event` to `response` rows, with the injury hooks of EVE-145 as one source |

## Decisions needed in the design session (answered)

All seven were answered on 2026-12-16; the table in [Design session outcome](#design-session-outcome-2026-12-16) is the record.

1. Where a species definition lives: package data and Lua from day one; the per-mob loops stay in Rust.
2. Which species first: any entity, not only animals. The cow, sheep and wild horse herd is the first built-in set;
   birds, fish and a wolf family come later as more trait sets.
3. The default leader model: graded influence with quorum; `fixed` and `leaderless` stay available.
4. The per-mob budget for the perception scan: measure first, then set numbers.
5. How injury (EVE-145) and hit zones (EVE-7) feed the reaction table: one table keyed by event kind; `hurt` carries an
   optional `zone`.
6. The environment-variable switch for herd behaviour: none. A developer chooses the feature by enabling the built-in
   trait set package. An entity with no trait set is vanilla.
7. The unused formation and avoidance planners: left unpromoted (no caller). The stale #60 items were canceled and
   recreated as EVE-160 to EVE-163 (see the top of this note).

## Design session outcome (2026-12-16)

The design is settled and filed as six slices, EVE-164 to EVE-169, promoted to the Event Horizon Roadmap on 2026-12-16.
EVE-164 is Todo; EVE-165 to EVE-169 are Backlog behind it. EVE-160 to EVE-163 are parked in Backlog because their own
design outcome is not recorded. EVE-159 stays in Proposals as this design record and is Done. The shape is the three
layers above, and the herd and trait set work applies to any entity. "Trait set" is a working name and may change.

Decisions (owner, 2026-12-16):

| Question | Decision |
|---|---|
| Where a definition lives | Package data **and** Lua from day one. The per-mob loops stay in Rust. |
| Binder freeze (EVE-59) | Lifted for the trait set verbs only. |
| Which entities | Any entity, not only animals. The cow, sheep and horse herd is the first built-in set. |
| Leader model | Graded influence with quorum by default; `fixed` and `leaderless` stay available. |
| Perception budget | Measure first, then set numbers. |
| Injury (EVE-145) and hit zones (EVE-7) | One reaction table keyed by event kind; `hurt` carries an optional `zone`. |
| The environment switch | None. A developer chooses the feature by enabling the built-in trait set package. An entity with no trait set is vanilla. |
| Formation and avoidance planners | Left unpromoted (no caller). |

Slices:

| Slice | Issue | Depends on |
|---|---|---|
| 1 Data format, loader, built-in herd set, no behavior change | [EVE-164](https://linear.app/eventhorizonlua/issue/EVE-164) | none |
| 2 Lua verbs to assign and read a trait set | [EVE-165](https://linear.app/eventhorizonlua/issue/EVE-165) | 1 |
| 3 Perception and the event reaction table (adds `raise_event`) | [EVE-166](https://linear.app/eventhorizonlua/issue/EVE-166) | 1, 2 |
| 4 Memory and graded leadership | [EVE-167](https://linear.app/eventhorizonlua/issue/EVE-167) | 3 |
| 5 Needs and patch depletion | [EVE-168](https://linear.app/eventhorizonlua/issue/EVE-168) | 3 |
| 6 Terrain world view (measure first) | [EVE-169](https://linear.app/eventhorizonlua/issue/EVE-169) | 3 |

Waiting on this design: EVE-160 (flow fields and 3D volumes), EVE-161 (action edges and route repair), EVE-162
(tactical planning) and EVE-163 (public API).

Open: nothing.

## Recommended approach for implementing agents

The design agent's recommendation on schema, Lua surface, budget and slice order. It is a recommendation, not a
decision: owner decisions are in the outcome section above. Change it with a reason.

**Schema.** One JSON file per trait set at `data/<ns>/horizon/trait_set/<name>.json`, validated like `entity_type`
(unknown fields refused, omitted fields inherit defaults). It has `applies_to` (entity type ids) and `group_model`.
Fields are added per slice, as in each card's Expected contract, and only fields something reads exist. The perception
fields of the sketch above that no slice reads (`panoramic_deg`, `blind_rear_deg`, `smell_radius`,
`ground_contrast_hesitation`, `light_preference`) stay reserved. A bad file fails the content build and names the file
and field.

| Slice | Fields added |
|---|---|
| 1 (EVE-164) | `applies_to`; `group_model` (`fixed` only: today's lowest-id leader); the values of `SteeringParams::GRAZING`, `AlarmParams::HERD` and the constants in `host/herd.rs` |
| 3 (EVE-166) | `focus_deg`, `focus_range`, `hearing_radius`, `reactions` (rows `event` to `response`, with optional `min_intensity` and `cooldown`) |
| 4 (EVE-167) | a memory duration, a quorum fraction, a per-member influence rule; `group_model` gains `graded` |
| 5 (EVE-168) | `needs`: `graze`, `drink`, `rest`, cycle lengths, `patch_depletion` and recovery; temperament fields only if a need uses them |
| 6 (EVE-169) | panoramic angle, blind arc, scan range, sample cap, visited-place decay |

Reaction events are `hurt` (optional `zone`), `threat_seen`, `noise`, `herd_alarm` and `lua:<name>`. Responses are
built-in Rust verbs: `flee`, `freeze`, `look_at`, `alarm_herd`, `approach`, `retreat_to_group`. A Lua handler as a
response is not in slice 3. A trait set with no matching row ignores the event.

**Budget: measure first.** The perception scan has no number until it is measured. The comparison workload is a fixed
workload of about 114 clumped cows, one fixed target and a route blocked mid-run, run in three modes: vanilla, herd goal
on, and herd goal plus the scan. EVE-166 builds and commits it, and EVE-169 uses the same workload with the scan. Do not
cite EVE-27 as a fixture: it is a Canceled measurement note (about 114 clumped cows, with 8 empty goals, took about
100 ms in `creature_loop`), not a fixture. Record milliseconds per tick for mob goals, memory, and arrival at the target, and write the numbers into
this note. Slice 4 compares `graded` with `fixed` on the same world before the built-in default changes, and slice 5
compares tick cost with slice 4. Slice 1 first records golden herd steps from today's code, before any change, and the
built-in set must reproduce them exactly.

**Slice order.** 1, then 2, then 3. Slices 4, 5 and 6 each depend on slice 3 only. Slice 6 starts with a measurement,
not code.

## Lua surface

Three verbs on an entity handle. The owner lifted the binder freeze (EVE-59) for these only, so they need no separate
"blocked by missing verb" issue. The freeze stays for every other hook and hostcall family.

| Verb | Slice | Behaviour |
|---|---|---|
| `entity:set_trait_set(id \| nil)` | 2 (EVE-165) | Assigns or clears a trait set; returns true when applied. An unknown id fails with a clear error and changes nothing. |
| `entity:trait_set()` | 2 (EVE-165) | Returns the current id, or nil. |
| `entity:raise_event(kind, data)` | 3 (EVE-166) | Raises an event for the reaction table; a built-in response runs with no Lua turn counted by the goal budget. |

Notes:

- Both slice 2 verbs are plain entity handle calls with no per-tick cost. A per-entity assignment is saved with the
  entity (the existing attachment mechanism, see [lua-modding.md](../lua-modding.md)), and it works for a mob that
  already has a type-level trait set. Whether assigning needs a power is open to the slice; reading needs none.
- There is no per-field override verb: a mod that wants other numbers declares another trait set.
- The runnable sample in `horizon-lua-examples` that attaches a trait set to a mod mob is the caller script path for the
  freeze exception.
- Regenerate the bindings only after the `mod_api` change, as in [sync.md](../sync.md#4-regenerate-the-lua-bindings).

## Ideas from the call of 2026-11-07

Inputs for the design session, not decisions.

- Wander targets inside the field of view, with turning around rare. Turn the body before walking.
- Head and body turn together: the head is capped at 65 degrees and the rest goes to the body.
- Alert look scales with curiosity and with distance to the avoid zone. It stares for a timer. The nearest herd member
  does the looking.
- An animal looks at where it last saw a threat and forgets it if it does not see it again.
- A "world view": body-wide hints that weight openings and elevation without controlling the animal. Places already
  visited get a lower weight that decays. Trapped animals are acceptable, but a one-block exit must not be invisible.
- Retreat towards the herd with a chance that rises with distance from it.
- Herds with food, water and sleep cycles; migration in a persistent direction; settling near food and water within
  about 8 chunks of the player.
- Flee distance proportional to avoidance, about twice the avoid distance, varying with sprint, crouch or walk. The flee
  target updates as the threat moves. If nothing reachable is far enough, pick the farthest reachable point. Never
  route through walls. Slow down gradually, to about 0.7 of the top speed.
- Activity as a coefficient on the time between actions.

## Not in scope here

Flow fields, 3D volumes, action edges, tactical planning and the public navigation API (EVE-160 to EVE-163). They are
parked in Backlog, because their own design outcome is not recorded. The slices above do not depend on them.
