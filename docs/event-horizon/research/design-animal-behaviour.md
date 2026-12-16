# Design: animal behaviour, perception and herd models (EVE-159)

> **Proposal.** Not the roadmap itself. Do not implement from this note alone: see
> [DIRECTION.md](../DIRECTION.md). Nothing here is a Linear Roadmap card yet.

Status: opened 2026-12-15; design session held 2026-12-16 (outcome [below](#design-session-outcome-2026-12-16)). Linear: [EVE-159](https://linear.app/eventhorizonlua/issue/EVE-159).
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

A sketch to settle in the design session, **not a contract**. Where the field is the same as a constant that exists
today, the constant is named.

| Group | Fields (draft) |
|---|---|
| Perception | `panoramic_deg`, `blind_rear_deg`, `focus_deg`, `focus_range`, `hearing_radius`, `smell_radius`, `ground_contrast_hesitation`, `light_preference` |
| Temperament | `boldness`, `curiosity`, `vigilance`, `activity` |
| Social | `group_model` (leaderless, graded or family), `neighbours` (today `MAX_NEIGHBORS` 12), `separation_radius`, `separation_weight`, `alignment_weight`, `cohesion_weight` (today in `SteeringParams`), `leader_weight`, `quorum` |
| Movement | `heading_persistence`, `gait_speeds`, `flee_distance` as a multiple of the avoid distance (today `FLEE_DISTANCE` 10), `flee_speed` (today 1.4), slow-down curve |
| Needs | `graze`, `drink`, `rest`, cycle lengths, `patch_depletion` and recovery |
| Reactions | `event` to `response` rows, with the injury hooks of EVE-145 as one source |

## Decisions needed in the design session

1. Where a species definition lives: package data, Lua, or both.
2. Which species first. The 2026-12-02 decision (see the spatial-queries note) was herd land animals, then schooling
   fish. The owner also named birds and a wolf pack.
3. The default leader model: graded influence with quorum, a fixed leader, or leaderless.
4. The per-mob budget for the perception scan. It has to be measured before it is promised.
5. How injury (EVE-145) and hit zones (EVE-7) feed the reaction table.
6. Whether to keep the environment-variable switch for herd behaviour, or replace it with a setting.
7. What happens to the unused formation and avoidance planners, and to the stale #60 items.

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

## Design session outcome (2026-12-16)

Decided by the owner. These supersede the first sketch above where they differ.

1. **Scope is every entity, not animals.** The definition is a **trait set** (working name; the sketch above called it a
   species). It attaches to an entity type or to one entity, so a mob, a mod entity or anything else can have one. Herd
   land animals (cow, sheep, wild horse) are the first built-in trait sets and the first demonstration, not the scope.
   The 2026-12-02 "herd land animals, then fish, then flying and packs" order is no longer a limit on the design.
   Question 2 is closed. The schema must still be shaped by the first trait sets, not by every entity at once.
2. **Data and Lua from day one.** A trait set is declared in package data. Lua can choose or override one at runtime.
   The per-mob loops (perception, steering, decision scoring) stay in Rust, as [rust-or-lua.md](../rust-or-lua.md)
   requires. The owner **lifts the binder freeze (EVE-59) for this feature**: the Lua verb for trait sets may be built
   with the data format, without a separate "blocked by missing verb" issue. The freeze stays in force for every other
   hook and hostcall family. Regenerate bindings only after the `mod_api` change is made.
3. **Leader model:** graded influence with quorum is the default; `fixed` (today's lowest-id leader) stays available
   as a `group_model` value, and `leaderless` too.
4. **Perception budget:** measure before promising. The design fixes the shape only: a scan staggered by entity id with a
   capped sample count. The baseline is today's herd goal at N mobs on one world; the caps come from that measurement.
5. **Injury and hit zones:** one reaction table keyed by event kind. `hurt` carries an optional `zone`. EVE-145 emits
   `hurt` first; EVE-7 adds `zone` later without a table change.
6. **No environment-variable switch.** Behaviour is a feature a developer chooses by attaching a trait set. An entity with
   none keeps vanilla behaviour, so parity needs no flag. `HORIZON_HERD_MOVEMENT` and `set_enabled` go away when the
   built-in herd trait sets replace them. Replaces the 2026-12-02 "one `horizon-extras` switch" decision. Developers choose: the
   built-in cow, sheep and horse trait sets are a package a developer enables, not applied by default. "Trait set" stays
   as the working name.
7. **Formation and avoidance planners:** left unpromoted, no caller. EVE-160 to EVE-163 stay Proposals, waiting on this
   design.

### First slice (proposed, not yet filed)

1. Move today's constants (`SteeringParams::GRAZING`, `AlarmParams::HERD`, flee distance and speed, period) into a built-in
   trait set for cow, sheep and wild horse with the same values. Same herd steps as before; the test is that equality.
2. Add the focus cone and a player-triggered alarm to the reaction table.
3. Compare arrival, tick cost and memory with the baseline on the same world, including a route blocked mid-run.

Nothing here is a Roadmap card or claimable until the owner files it.

## Not in scope here

Flow fields, 3D volumes, action edges, tactical planning and the public navigation API (EVE-160 to EVE-163). They stay
Proposals until the species definition and perception layers are settled.
