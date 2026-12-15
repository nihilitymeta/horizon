# Design: AI spatial queries after the rewrite

> **Research and design history.** For current code see [navigation](../../../crates/horizon-navigation/src/lib.rs)
> and [herd steering](../../../crates/horizon-navigation/src/host/herd.rs). The proposed planners and
> example API names below are not a list of available Lua calls. See [DIRECTION.md](../DIRECTION.md).
> `modkit.Goal` and similar names here are historical.

Status: proposal only. This note replaces the pre-rewrite assumptions in
[#58](https://github.com/nihilitymeta/horizon/issues/58),
[#59](https://github.com/nihilitymeta/horizon/issues/59), and
[#60](https://github.com/nihilitymeta/horizon/issues/60), grouped by
[#107](https://github.com/nihilitymeta/horizon/issues/107). It adds no runtime code.

## Decision

The three reports no longer describe three missing engine systems.

| Issue | Recommendation | Why |
|---|---|---|
| #58, line of sight | **Drop as an implementation issue.** Keep at most an XS Lua-goal integration test/documentation card. | The current API already exposes both vanilla entity LOS and point-to-point block clipping to Lua and native mods. The traversal already caches the current chunk section. |
| #59, vertical awareness | **Rewrite.** Add only a bounded heightmap read to `LevelRef`; leave distance, pitch, “pillared”, and tactical scoring to the mod. Add a native-only vanilla random-position primitive later only when a native goal needs it. | `dy`, horizontal distance, and pitch are arithmetic; “pillared” and a preferred viewing angle are game-specific policy, not Minecraft primitives. Horizon already owns cached heightmaps and vanilla random-position implementations. |
| #60, modern pathing and group movement | **Rewrite and expand. This feature is wanted.** Keep vanilla movement as the parity default, add opt-in realistic herd movement for vanilla mob kinds, and give new native mod mobs hierarchical, action-capable, tactical, and shared planners. | Horizon already has the vanilla local pathfinder. The missing system is a layered native navigation service above it: section data and invalidation, planners, group steering, and bounded mod intents. Benchmarks choose representations and budgets; they do not decide whether modern pathing exists. |

The label's premise that all three need a new shared chunk-access layer is also stale. Current code has three
purpose-built mechanisms:

- `mobs/world.rs` has `RaycastBlockCache`, a four-entry chunk cache plus current-section cache used by LOS rays;
- `mobs/path.rs` has a per-search last-chunk cache, reusable A* buffers, and the logical server's shared static
  `PathTypeCache`;
- `horizon-client-render/src/chunk.rs` has lazily built, per-column `WORLD_SURFACE` and `MOTION_BLOCKING`
  heightmaps whose stale columns are rescanned after writes.

Do not put a generic “AI chunk snapshot” in front of the synchronous #58/#59 queries. It would duplicate storage
and weaken their query-specific fast paths. #60 does need a navigation data layer of its own: movement-profile
passability, section revisions, abstract portals, and immutable worker snapshots. That layer is deliberately not the
LOS cache or heightmap cache, even though all three ultimately read the same resident chunks.

## What the original records did and did not say

The issue records have not been edited. GitHub's `userContentEdits` is empty and `lastEditedAt` is null for the
bodies and every comment on #58, #59, #60, and #107. The timelines also contain label, cross-reference,
parent/sub-issue, close, and reopen metadata, but no `edited` event. The only comments are the 2026-11-16 deferrals
and 2026-12-02 reopen notes. There is no hidden earlier wording.

| Record | Flow fields | SVO / sparse voxel octree | Herds, flocking, or realism |
|---|---|---|---|
| #58 body and two comments | Not mentioned. | Not mentioned. | Not mentioned. It is only the parasite mod's FOV and LOS cost. |
| #59 body and two comments | Not mentioned. | Not mentioned. | Not mentioned. It is vertical context, standoff, and ground lookup. |
| #60 body and two comments | **Explicitly present.** “Crowds & Swarms” proposes one dynamic flow field for hundreds of mobs, `horizon.create_flow_field`, attract/repel sampling, a compact byte buffer, and BFS. | Not mentioned. | “Parasite broods or mob crowds” and “swarm steering” are present; animal herds, flocking, boids, formations, panic propagation, and improving vanilla animals are not. |
| #107 body | Says #60 is independent but touches the same chunk-access code. | Not mentioned. | Not mentioned. |

Repository history contains one additional pre-rewrite proposal:
commit [`2b254355dafd5bde9f3ad89dc57275b7dbfc48e0`](https://github.com/nihilitymeta/horizon/commit/2b254355dafd5bde9f3ad89dc57275b7dbfc48e0)
(2026-11-12),
`event-horizon-docs/spatial-queries-and-3d-navigation.md`. It repeats background 3D A*, a compact byte-buffer BFS
flow field, attract/repel, and O(1) sampling. It does not mention SVOs, octrees, herds, flocking, boids, formations,
or realistic vanilla-animal movement. Targeted current-tree and history searches found no other design for those
terms. The SVO and herd/realism goals therefore are owner clarification, not lost issue text; flow fields really
were in both #60 and its historical companion proposal.

The current engine does use nearby words in vanilla-parity code, but not as this proposal: commit `35345be102`
ported `FollowFlockLeaderGoal` for vanilla fish schools, and `mobs.rs` retains their leader/follower counts. Commit
`0c66d4678d` added equine parity scenarios whose test description says “herd”; mob-island and spatial-index tests
also use “herd” as a fixture name for dense groups. None implements boids, herd cohesion, formations, or the
optional realism layer described below.

## Current API and implementation

The reports name `MobView`, `mob_tick`, `modkit.Goal`, and `mob_ai_register`. None is the current authoring model.

- Lua attaches an entity part with `horizon.entity_part(type, { goals = {...}, behaviors = {...} })`.
- Native mods attach an `EntityPart`; its `register_goals` adds `Goal` objects through `GoalRegistrar`, and
  `register_behaviors` adds `Behavior` objects through `BehaviorRegistrar`.
- `GoalContext` and `BehaviorCx` expose the ticking mob and its read-only tick view. Their writes target the
  ticking mob through engine controls.
- Lua goal/behavior turns share 4 ms per 50 ms window, at most 2 ms per mod when another mod is enrolled, and
  have a 1 ms per-turn deadline. Three consecutive deadline failures quarantine that handler
  (`event-horizon-lua/src/goal_budget.rs`).

### Visibility already present

Rust:

```rust
let visible: Option<bool> = viewer.has_line_of_sight(host, target);
let hit: Option<ClipHit> =
    level.clip(host, from, to, ClipBlock::Collider, ClipFluid::None);
```

Lua:

```lua
local visible = viewer:has_line_of_sight(target)
local hit = level:clip(from, to, "collider", "none")
```

`LivingRef::has_line_of_sight` is server-side, eye-to-eye, collision-context-aware, fluid-ignoring, and capped at
vanilla's 128 blocks. `LevelRef::clip` is a general point-to-point empty-context ray against collider or outline
shapes. It returns the hit block, face, exact point, and miss state; it refuses unloaded columns rather than loading
them. The Lua budget charges LOS as an ordinary read (1 unit) and a general clip as a heavy read (100 units).

Internally, `MobWorld::line_of_sight_for` and `clear_between_for` use collision shapes, not “non-air means opaque”.
Their voxel traversal uses `RaycastBlockCache`, skips uniform-air sections, and reuses cached static shapes.
`LevelRef::clip` uses the general `horizon_world::world_ray::clip_world` path. No persistent LOS result cache is
needed for correctness. If profiling finds the same `(viewer, target)` tested repeatedly in one AI tick, the
vanilla-shaped optimization is a tick-local `Sensing` seen/unseen cache, not another public query.

### Other spatial reads and indexes

The broader spatial surface also does not require a new general query service:

- `LevelRef::line_of_sight` is the point-to-point collider/no-fluid convenience over `LevelRef::clip`.
- `LevelRef::ray_trace_entities` clips a segment against entity bounding boxes after obtaining candidates from
  `entities_in`.
- `LevelRef::entities_in` provides a bounded AABB entity query, but currently walks entity lists rather than a
  vanilla-style public section tree. Large boxes on entity-heavy levels therefore need explicit result and
  candidate limits before being used as a frequent Lua sensor.
- `ChunkRef::sections_with_block` returns section Y values whose palettes contain a requested block. It is a
  search-pruning primitive, not an arbitrary section-voxel API.
- AI's internal `Seen` snapshot and 4×4-cell `SeenGrid` accelerate the engine's per-mob collision/push queries
  while preserving snapshot semantics. They are not live world indexes and should not be exposed as one.

These distinctions matter for future sensors: a scheduled native sensor may justify a dedicated entity-section
index after profiling, but #58–#60 are block/path queries and should not acquire one as incidental “shared
infrastructure”.

### Height and block reads already present

- `LevelRef::block_state` is available to Lua and native mods.
- Native server mods already have `surface_heights(dimension, columns, Heightmap)` and `read_columns`, both bounded
  and restricted to loaded columns.
- `Chunk::world_surface` and `Chunk::motion_blocking` are lazy shared heightmaps. A block write at or near a
  column's top marks only that column stale; the next reader rescans it. `MotionBlockingNoLeaves` and `OceanFloor`
  are not separately cached: the bulk helper scans downward from cached motion-blocking height until their
  predicate matches.
- The public `Heightmap` type already names `WorldSurface`, `MotionBlocking`, `MotionBlockingNoLeaves`, and
  `OceanFloor`.

The real gap is an ergonomic, bounded `LevelRef` height query that the generated Lua handle surface can call.
Lua should not descend a column one block call at a time.

### Navigation already present

`mobs/nav.rs` and `mobs/path.rs` already implement:

- ground and wall-climber navigation;
- water, flying, and amphibious navigation;
- walking, swimming, flying, and amphibious node evaluators;
- A* with a binary heap, multi-target search, visit bounds, path maluses, collision checks, partial results,
  corner cutting, stuck detection, and block-change recomputation;
- `DefaultRandomPos`, `LandRandomPos`, and `AirAndWaterRandomPos` equivalents in `mobs/goals.rs`.

Native and Lua goal code normally asks the existing navigation to move:

```rust
let started: bool = cx.move_to(target, speed);
```

```lua
e.ctx:move_to(target.x, target.y, target.z, speed)
```

Native handles can also submit a precomputed `Vec<PathNode>` through `MobRef::move_to_path` /
`GoalContext::move_to_path`; the engine classifies and follows those nodes. That escape hatch is not a reason to
expose the engine's own A* result to Lua.

## Vanilla and mod practice

Vanilla 26.3 uses small, composable primitives rather than an environment-query system:

- `LivingEntity.hasLineOfSight` clips eye to eye; `Sensing.hasLineOfSight` memoizes seen and unseen entity IDs for
  the sensing tick.
- `Level.clip(ClipContext)` chooses collider, outline, or visual block shapes and a fluid mode.
- `PathNavigation` owns a `NodeEvaluator`; ground, flying, swimming, amphibious, and wall-climber navigation choose
  movement-specific evaluators and follow the resulting paths.
- `RandomPos`, `LandRandomPos`, and `AirAndWaterRandomPos` sample a bounded number of candidates and score them with
  the mob's pathfinding preference. Heightmaps answer a column in constant time after maintenance.

Established mod libraries follow the same division. SmartBrainLib sensors populate memories and behaviors consume
them; `MoveToWalkTarget` delegates route calculation to Minecraft's `PathNavigation` rather than implementing
another pathfinder. Its sensors use explicit cadences and predicates instead of exposing one universal tactical
query. Baritone uses A* over a deliberately simplified chunk cache, segments work at loaded-chunk boundaries, and
rechecks real terrain before acting. It is a long-distance player bot, not a drop-in mob navigator.

Flow fields are less established than per-agent Minecraft navigation, so their representation and crossover need
measurement. The public SwarmFlyers project replaced flow-field pathfinding with waypoints and boid steering,
while FIW Bosses ships squad-shared path searches rather than claiming per-minion independent planning. A separate
Minecraft synthetic benchmark demonstrates a same-target flow-field crossover but is not a shipped mod. Together
these support the layered design: cohort-specific shared planning and local steering are wanted tools, not a
universal replacement pathfinder. Baritone's chunk cache and the group projects are comparisons, not code to copy.

## Shared rules for any new query

1. **Logical server only for AI decisions.** Queries run from the authoritative mob tick. Client reads may exist
   for rendering tools, but never decide server AI.
2. **Loaded data only.** A query never loads or generates a chunk. It returns `None`/`unavailable` when its bounded
   region leaves resident columns.
3. **Use the mob's movement profile.** Clearance, step height, fall distance, fluids, doors, path maluses, and
   modded path-type hooks matter. A generic “solid voxel” result is not a valid ground or flying path.
4. **Deterministic order.** Candidate order and tie-breaking are explicit. Vanilla-equivalent primitives use the
   mob's random stream in vanilla's draw order. Horizon-only shared fields do not consume that stream.
5. **No unbounded Lua work.** A Lua call performs one bounded native operation. It does not return a giant voxel
   array or thousands of waypoints.
6. **No user-visible default change.** New mod API reads change no vanilla behavior. A shared-field movement mode is
   used only by a mod that requests it; no vanilla mob or existing mod silently switches to it.

## #58: line of sight and visibility

### What is covered

Everything needed for the stated parasite sight check is present:

- entity-to-entity vanilla LOS: `LivingRef::has_line_of_sight`;
- arbitrary point-to-point ray: `LevelRef::clip`;
- block and shape metadata when a mod needs to interpret the hit;
- a section-cached native traversal with no per-voxel Lua crossing;
- availability inside a Lua goal's read-only `GoalContext` host.

The issue's claimed 50–100 µs versus 1–2 µs timings were estimates from the old tree, not measurements. They should
not become acceptance criteria.

### Real gap

There is no demonstrated runtime gap. There may be a documentation/test gap: one generated-surface test should show
that a Lua goal can call both methods through its goal host and that an unloaded column returns unavailable.

`see_through = "translucent"` should not be added as written. Vanilla LOS uses collision shapes, so glass blocks
LOS despite being visually translucent. “Ignore these blocks/tags” is a different, mod-defined ray policy; it can
make a ray pass through a solid wall and must not be named LOS.

### Proposed API and location

No new runtime API.

- Rust declarations: `horizon-mod-vocab/src/host/living.rs` and `host/levels.rs`.
- Lua generated methods: `event-horizon-lua/src/generated/handles.rs` and
  `event-horizon-lua/lua-types/horizon.d.luau`.
- engine traversal: `horizon-client/src/mobs/world.rs` and `horizon-world/src/world_ray.rs`;
- game-side host: `game/modding/native_living_position.rs` and `native_entity_refs.rs`.

If a real mod later needs a filtered ray, specify it separately:

```rust
pub struct RayFilter {
    pub ignored_block_tag: Option<Identifier>,
    pub fluids: ClipFluid,
}

fn level_clip_filtered(
    &self,
    level: LevelRef,
    from: [f64; 3],
    to: [f64; 3],
    filter: RayFilter,
) -> Result<ClipHit, ClipError>;
```

```lua
local hit = level:clip_filtered(from, to, {
  ignored_block_tag = "parasite:transparent_to_sight",
  fluids = "none",
})
```

That optional API would be a heavy read, allow one tag rather than an arbitrary Lua predicate, cap traversal at the
existing ray limit, and remain explicitly non-vanilla. Do not build it without a concrete block tag and caller.

### Threading, determinism, budget, and caching

LOS remains synchronous in the mob tick against the tick's immutable world view. It allocates no world snapshot and
does not dispatch work. Block writes cannot interleave with that borrowed view. The section cache is per traversal,
so it needs no invalidation; every call reads the current `Arc<Section>`. Collision-shape tables are resource
caches, invalidated by resource reload rather than block edits.

For Lua, prefer one `living:has_line_of_sight(target)` over a point ray when both endpoints are entities: it costs
1 host-call unit and includes the viewer's collision context. A custom point clip costs 100 units. The wall-clock
time still counts against the 1 ms turn and 4 ms window. A Lua goal should cache its tactical decision for several
ticks when game design allows; the engine must not keep visibility true across a block edit.

### Cards

| Card | Size | Depends on | Done when |
|---|---:|---|---|
| Lua goal visibility contract test and example | XS | none | A declared Lua goal calls entity LOS and point clip through its goal host; hit, miss, and unloaded refusal are covered. |
| Tick-local repeated-entity LOS memoization | S | profiling evidence | A benchmark with repeated `(viewer, target)` calls shows a win, and block changes between ticks cannot reuse a result. |
| Filtered non-vanilla ray | M | a concrete mod tag and semantics | One tag-filtered bounded ray works without a Lua callback per voxel; clearly named as filtered clipping, not LOS. |

Recommended order: only the XS card now. The other two are conditional.

### Open questions for the owner

- Does the parasite mod require vanilla LOS, or intentionally see through a named set of solid blocks?
- Is an existing `LivingRef` available for every target, or are some sensory rays point-to-point?
- Is there a profile from the rewritten tree showing the current native call is still material?

### Proposed replacement issue text

No replacement runtime issue is warranted. If the integration coverage is wanted:

> **Lua goals: cover existing LOS and clip reads**
>
> The current API already provides `LivingRef:has_line_of_sight(EntityRef)` and
> `LevelRef:clip(from, to, ClipBlock, ClipFluid)` to Lua goals. Add one generated-surface/integration test and a
> short example showing entity LOS, a point-ray hit, and unloaded-column refusal. Do not add `horizon.query_los`
> or another ray implementation. This is documentation/test work only and changes no gameplay.

## #59: vertical awareness and tactical positions

### What is covered

- Entity positions and eye positions are readable.
- `dy`, horizontal distance, 3D distance, and pitch are cheap Lua/Rust arithmetic.
- Heightmap storage and native bulk reads already exist.
- Vanilla random land/air/water candidate selection exists internally.
- Existing navigation validates and follows a selected destination.
- LOS validation is already public.

### Real gap

Lua has no direct bounded `LevelRef` heightmap method. Its alternatives are a sequence of block reads or a
non-handle bulk API that is not generated onto the Lua surface. Native goal authors also lack an ergonomic public
wrapper around the engine's vanilla random-position helpers.

There is no engine-level definition of `is_pillared`, `has_high_ground`, or “comfortable viewing standoff”, and
there should not be one:

- a one-block pillar, a cliff, scaffolding, a tree, and a flying target can share the same local geometry but have
  different tactical meaning;
- acceptable pitch depends on the mob's model, look control, attack, and mod balance;
- “high ground” is relative to a combat rule, not a block fact.

### Proposed API and location

First, expose the already maintained heightmap through the level handle:

```rust
#[non_exhaustive]
pub enum HeightQueryError {
    Stale,
    Unavailable,
    TooManyColumns { max: u32 },
}

pub enum ColumnHeight {
    Available(i32),
    Unavailable,
}

fn level_heights(
    &self,
    level: LevelRef,
    columns: &[[i32; 2]],
    heightmap: Heightmap,
) -> Result<Vec<ColumnHeight>, HeightQueryError>;
```

Ergonomic Rust handle:

```rust
let ys = level.heights(host, &[[x, z]], Heightmap::MotionBlockingNoLeaves)?;
```

Generated Lua:

```lua
local ys = level:heights({{x = x, y = z}}, "motion_blocking_no_leaves")
local ground_y = ys and ys[1].available and ys[1].y or nil
```

The generated vector convention uses `{x, y}` for a two-component value; the documentation must call out that its
second component is world Z. A later API-version cleanup may introduce a named `ColumnPos`, but this card should not
add a parallel coordinate type only for one call.

Rules:

- at most 256 columns from Lua and 65,536 through the existing native bulk backend;
- preserves input order and repeats;
- `Unavailable` per unloaded column; never loads a chunk;
- Lua maps every result to `{available = false}` or `{available = true, y = n}` rather than `nil`, preserving
  array cardinality and reliable `#`/`ipairs` behavior;
- one heavy Lua read (100 units), irrespective of one or 256 columns;
- uses cached world-surface/motion-blocking heights and their write invalidation; no-leaves/ocean-floor refine
  downward natively from motion-blocking rather than crossing Lua per block.

Implementation belongs in the platform host surface (`horizon-mod-vocab/src/host/levels.rs`), generated bindings,
and `game/modding/native_world_columns.rs`, delegating to `loaded_column_heights`. Do not add a second height cache.

Second, only when a native goal needs the vanilla sampler, expose a native-only goal-context primitive:

```rust
#[non_exhaustive]
pub enum RandomPositionKind {
    Land,
    Default,
    AirAndWater { start_height: i32 },
}

pub struct RandomPositionQuery {
    pub horizontal: i32,
    pub vertical: i32,
    pub toward: Option<[f64; 3]>,
    pub max_angle: f64,
    pub kind: RandomPositionKind,
}

impl GoalContext<'_> {
    pub fn random_position(
        &mut self,
        query: RandomPositionQuery,
    ) -> Option<[f64; 3]>;
}
```

This runs the existing `Mob` methods and consumes the mob's RNG in the same order as vanilla. It is native-only
initially. Making it an immediate Lua `GoalCtx` query would require changing the current queued-action boundary and
would encourage every Lua mob to perform multi-candidate work inside the shared 4 ms window. Lua can use one
height batch plus its own infrequent deterministic ring scoring; a hot per-tick standoff goal belongs in a native
`EntityPart`.

Example policy in Lua, deliberately outside the engine:

```lua
local dx, dy, dz = target.x - mob.x, target.y - mob.y, target.z - mob.z
local horizontal = math.sqrt(dx * dx + dz * dz)
local pitch = math.deg(math.atan2(dy, math.max(horizontal, 1e-9)))
-- The mod decides whether this is "pillared" and whether to ask e.ctx:move_to.
```

### Threading, determinism, budget, and caching

Heightmap reads are synchronous and lock-free after initialization. A block write marks the affected cached column
stale; the next reader rescans only that column. Concurrent helper readers obtain the same refreshed value.

The height query itself draws no random numbers and cannot affect parity. The native `random_position` wrapper must
stay in the mob's server tick and use `GoalContext::random`; do not move it to a worker. Its candidate count and
tie order remain vanilla's, so the existing mob-AI differential harness can cover it.

Lua should run a tactical rescore on a state change or a coarse cadence (for example when the target changes,
navigation ends, or every 5–10 ticks), not every goal callback. A 256-column read is the hard API cap, not a target;
a standoff ring normally needs tens of columns. The call's native time counts toward the Lua turn's 1 ms deadline.

### Cards

| Card | Size | Depends on | Done when |
|---|---:|---|---|
| `LevelRef::heights` vocabulary and generated Lua binding | S | none | Loaded, unloaded, repeated, over-limit, and all four heightmap modes have host/binding tests. |
| Delegate level heights to native column reads | XS | previous | The new handle uses `loaded_column_heights`; it adds no cache and preserves the existing bounded downward refinement for no-leaves/ocean-floor. |
| Parasite vertical-policy sample | XS | height binding | Lua computes `dy`, horizontal distance, and pitch, batches a small candidate ring, and calls existing LOS/navigation without per-block descent. |
| Native `GoalContext::random_position` | M | a native goal caller | Land/default/air-water modes match the existing vanilla implementations and mob RNG order in the `mob_ai` parity harness. |
| Native standoff goal in the consuming mod | M | random-position API, concrete behavior | One mob-specific goal scores pitch/LOS and navigability; no engine-level `is_pillared` boolean is introduced. |

Recommended order: the first three. The native cards wait for a native goal with a measured need.

### Open questions for the owner

- Which heightmap expresses “ground” for the parasite: world surface, motion blocking, no-leaves, or ocean floor?
- Does “pillared” affect only panic scoring, or must it change navigation/attack selection?
- What entity types and attacks impose the pitch limit? Is 35° a balance value or a model constraint?
- How stale may a standoff choice be, and what event should trigger recomputation?
- Must candidates work in caves? A top-of-column heightmap does not answer the nearest floor below an arbitrary Y;
  that would need a separate bounded vertical-floor query with explicit cave semantics.

### Proposed replacement issue text

> **Mod API: bounded loaded-column height reads for AI goals**
>
> Lua goals can already read blocks, use `LivingRef:has_line_of_sight`, and ask native navigation to move, while
> Horizon maintains cached vanilla heightmaps. Add `LevelRef:heights(columns, heightmap)` to the generated Lua and
> Rust handle API, capped at 256 columns for Lua and returning `nil` entries for unloaded columns without loading
> them. Delegate to the existing `loaded_column_heights` path and heightmap invalidation.
>
> Do not add `query_elevation_context`, `is_pillared`, `has_high_ground`, or `find_viewing_standoff`: distance and
> pitch are arithmetic, and those classifications are mod policy. A separate native-goal card may expose the
> existing vanilla random-position sampler when a concrete native goal needs it.

## #60: modern pathing and herd/group movement

### Goal and boundary

This is a wanted feature with two consumers:

1. an optional realism layer for selected vanilla mob kinds: herds, schools, flocks, packs, grazing drift,
   coordinated panic, and less crowding; and
2. a native planning stack for new mod mobs that can route through difficult 3D terrain, share plans, alter terrain
   when their declared abilities permit it, and make tactical choices.

The benchmark is an engineering checkpoint for choosing data structures, planner crossover points, and budgets. It
is not a gate on whether Horizon provides modern pathing.

Vanilla behavior remains the default. None of this changes `NavKind`, vanilla goals, RNG order, or parity paths
unless a native entity part opts a mob kind into a new movement profile. An official “realistic animals” consumer,
if shipped, belongs in the Horizon layer behind `horizon-extras`; the engine and platform only provide reusable
mechanisms. A server may select exact parity mode and register none of them.

### What is already covered

Horizon already has the correct local executor:

- ground, wall-climber, water, flying, and amphibious navigation;
- walking, swimming, flying, and amphibious node evaluators;
- bounded A* with path maluses, collision clearance, partial results, stuck detection, and block-update
  recomputation;
- `GoalContext::move_to` and `MobRef::move_to` for native and Lua goals;
- `move_to_path` for a native mod that has already computed waypoints.

Flying and swimming are genuinely 3D. Ground navigation is deliberately terrain-following, with steps, jumps,
drops, doors, fences, fluids, and hazards. Wall-climber navigation is ground navigation plus target/fallback
steering, not a general “climb any voxel face” evaluator. Keep this machinery as the short-range refinement and
execution layer; modern planning supplies better destinations, corridors, shared costs, and preferred velocities.

### Layered architecture

The dependency direction is:

```text
resident chunks + entity snapshots
    -> navigation data and revisions
        -> local, hierarchical, incremental, action-space, and shared planners
            -> group steering and tactical planning
                -> native Goal/Behavior intents
                    -> bounded declarative Lua actions and memories
```

Each layer has a separate contract. LOS and heightmaps feed tactical scoring but do not become the navigation
representation. Group steering consumes a safe preferred direction from a planner but cannot declare a blocked
voxel traversable.

#### 1. Navigation data layer

Add a profile-keyed, server-only `NavigationWorld` in a platform navigation crate. It consumes narrow engine seams
for resident section snapshots, path classification, block-change notices, and the existing local executor:

- a canonical effective request profile containing `NavigationProfileId`, evaluator kind, body dimensions,
  step/drop limits, every evaluator/passability flag (including fence walking and standing on lava), every
  `PathType` malus as normalized `f32::to_bits`, and declared action abilities;
- a section revision incremented for a real block-state change that can affect passability;
- a compact section-local occupancy/clearance representation;
- profile-specific connected standable volumes plus boundary portals carrying clearance, direction, and traversal
  type (walk/jump/drop/swim/climb/action) for hierarchical search;
- immutable `Arc` snapshots for any off-thread preprocessing;
- a bounded LRU keyed by `(level epoch, section, profile, revision)`.

A 16³ section contains 4,096 cells. A one-bit occupancy plane costs 512 bytes; one byte of clearance or path class
per cell costs 4 KiB. These dense arrays have predictable lookup and update costs in Minecraft's already sectioned
world. Build them lazily only for profiles with requests, and derive them from the existing `PathType` logic so
local and abstract planners cannot disagree about walls. A section is an invalidation/storage unit, not one graph
node: caves, bridges, shafts, and overhangs may create several disconnected or one-way components. Cache
portal-to-portal distances lazily because a section with `k` portals otherwise has `O(k²)` intra-section pairs.

A block edit normally invalidates its section plus neighbors whose body clearance or boundary portals overlap it.
Rebuild those sections in coordinate order. Chunk unload drops their nodes; load does not happen on demand.
Resource reload invalidates every affected profile. #58's ray cache and #59's heightmap invalidation remain
independent.

The existing positional `block_path_type` and `adjacent_block_path_type` hooks can read the owning level, so an
unrelated block change may alter either answer. Local section invalidation is sound only for vanilla/static path
types or a future hook declaration that guarantees section-local dependencies. While any unrestricted positional
hook is active, either classify that profile synchronously without reusable section artifacts or conservatively
bump a level-wide path-rules generation on every block write and resource reload. The existing `PathTypeCache` must
also be bypassed or keyed by that generation; invalidating only the new navigation artifacts would leave its
position entry stale. Never run either hook on a worker.

#### Sparse voxel octrees

An SVO is a credible option, not the architecture's assumed foundation. Warframe's published flight navigator
searches a graph of mixed-size empty octree cells; Baritone's native Nether/Elytra pathfinder similarly stores
chunks in a linear octree and lets A* cross large all-air cubes. This can greatly reduce nodes in huge homogeneous
air or water volumes.

Minecraft also makes the tradeoff unusually close:

- chunks already partition space into 16³ sections;
- block collision and mob clearance must ultimately resolve at block precision;
- ordinary Overworld terrain creates many mixed leaves where an SVO cannot collapse;
- one block edit may split/merge ancestors and repair cross-level neighbor links, while a bitmap changes one cell
  and a few portals;
- an SVO node needs bounds/level, child state, and cross-level neighbors. In a mixed region its metadata can exceed
  a 512-byte occupancy bitmap plus a sparse portal graph;
- different body sizes and movement abilities need different erosion/clearance even over one occupancy tree.

Therefore build an A/B fixture, not an article of faith: compare a linear 16³ bitmap plus section portal graph
and a fixed-depth `16³ -> 8³ -> 4³ -> 2³` empty-space mip hierarchy against a sparse Morton-ordered SVO on open
Nether, ocean, cave, forest, and edited-structure workloads. The mip hierarchy can skip homogeneous cubes while
retaining fixed section-local storage and one short update chain per block edit. Measure resident bytes, nodes
expanded, rebuild bytes and time per edit, mixed-resolution neighbor work, clearance correctness, and path quality.
Use the SVO for large-volume flying/swimming profiles if it wins there; otherwise keep section grids/mips for
predictable updates and deterministic traversal. “SVO” is a representation choice below the public API.

#### 2. Planner layer

| Planner | Horizon fit | State and invalidation |
|---|---|---|
| Existing vanilla A* | Canonical short-range planner and fallback for every profile. | Existing node budget, `PathTypeCache`, and block-write recomputation. |
| HPA* over section portals | Primary long-range planner. Search chunk/section connectivity, then refine only the next corridor sections with the existing evaluator. | Cache portal-to-portal costs per profile/revision. A block edit rebuilds one section and overlapping neighbor portals, not the whole level. |
| Reverse weighted flow field | Primary shared-goal planner for compatible cohorts. Use Dijkstra, not BFS, when maluses differ. | Key by level, profile, quantized goal/goal set, bounded region, and section revisions. Invalidate intersecting fields. |
| LPA* / D* Lite | Selective repair for a long-lived route or shared target under sparse edge changes. Not a replacement for every short mob path. | Keeps `g`/`rhs` and queue state proportional to visited graph nodes; feed changed section edges in deterministic order and discard when goal/profile changes broadly. |
| Action-space A* | Opt-in planner for scary mod mobs and bots that may jump, climb, dig, open, pillar, or bridge. | Nodes include locomotion state and relevant inventory/action state. Edges carry time, danger, damage, hardness, scarcity, and griefing costs. World-altering actions require explicit server/mod permission and revalidation before execution. |
| Tactical planner | Chooses goals and candidate positions; it does not replace geometric pathfinding. | Consumes LOS, heights/support, path cost, target velocity, memory, and team facts under a candidate/expansion budget. |

HPA* is a natural match for chunks and sections. Portals are maximal traversable boundary runs/volumes for one
profile; abstract A* finds a section corridor; local A* validates and refines as the mob approaches it. Cache only
loaded terrain. A partial corridor ending at the loaded boundary is a normal partial result.

LPA* and D* Lite reuse prior search state when edge costs change. They pay memory for two costs and queue state per
remembered node, so use them for expensive long-lived routes, not a cow's short stroll. If block churn touches much
of the retained graph or the target continually changes section, discard and run hierarchical A* again.

Action-space planning follows Baritone's useful lesson: “can climb/dig/bridge” is not a boolean on a normal path
request. Each capability introduces actions with preconditions, effects, duration, resource cost, and failure
checks. Start with non-destructive jump/climb/fall/swim edges; add doors, digging, and block placement as separate M
cards. The executor reserves no inventory speculatively and checks the world again immediately before an action.

#### Flow fields and continuum crowds

Flow fields are part of the target design. They solve one specific case: many compatible agents share a destination
or destination region. A Minecraft synthetic benchmark demonstrates the expected crossover—individual A* for a
few agents, one shared field for a large same-target cohort—while FIW Bosses provides a shipped shared-path-search
precedent without documenting a field. Continuum-crowd work shows how a shared dynamic potential can also
incorporate density and average velocity, but rebuilding a congestion-sensitive potential every server tick is a
later specialization. Do not use one-vector-per-node fields for destructive or inventory-dependent action edges:
digging, bridging, pillaring, and asymmetric jumps retain action-space plans and explicit preconditions/effects.

The first field stores a quantized weighted integration cost and predecessor direction:

- use a fixed scale of 256 units per path-cost unit: axial movement is 256, 2-axis diagonal 362, and 3-axis
  diagonal 443; multiply each nonnegative malus/danger/action component by 256 and round half upward, then clamp a
  traversable edge to at least one unit;
- a negative/non-finite malus is forbidden, not a number to quantize; the maximum rounding error is half a unit
  per converted component. Ordering is guaranteed only when alternatives differ by more than their summed error
  bounds; closer alternatives use deterministic field tie order and may differ from the `f32` A* choice;
- start with `u32` cost and `u8` direction per navigation node, reserve `u32::MAX` for unreachable, use checked
  addition, and reject the whole field build on overflow rather than silently changing reachability;
- a 49×49 **single-valued surface** specialization at radius 24 uses about 12 KiB at five bytes/cell, before
  profile/key metadata; it rejects a region with caves, bridges, or other multiple walkable Y levels;
- a generic ground field is indexed by `(x,y,z)` evaluator nodes and costs roughly `5 × node_count` bytes; a 49³
  flying field is about 574 KiB before metadata;
- hierarchical fields may store section/portal directions globally and dense cells only around agents and goals;
- use a per-level byte cap and deterministic LRU, not a count cap.

Build fields by reverse Dijkstra with fixed neighbor and tie order. A field is immutable once published. Quantize a
moving target with hysteresis and rebuild at most once per key per configured interval. Block changes invalidate
fields that cite the changed section revision. “Repel” is not simply negating an attract vector: escape needs a
bounded safe-region objective or multi-source threat costs, otherwise it steers into dead ends.

#### 3. Group and steering layer

Global planning answers “which corridor or preferred direction reaches the goal?” Group steering answers “how do
nearby bodies move believably this tick?” It layers on top:

1. sample the next local path segment, portal, leader route, or flow field as preferred velocity;
2. combine bounded social/local-avoidance terms;
3. project the result back through the mob's collision and movement controller;
4. replan individually when blocked, detached, or outside the shared field.

Supported styles should be composable:

- **Separation, alignment, cohesion:** Reynolds' local boid rules. Separation has highest priority; alignment and
  cohesion run against a capped neighbor set. Good for fish and flying mobs; for ground herds, project onto the
  walkable surface and let navigation reject cliffs.
- **Leader or informed-neighbor following:** one or a few members carry a route; followers seek an offset behind
  the leader, avoid the leader's forward corridor, and separate from one another. A straggler runs ordinary A*
  back to the herd. Couzin et al. show a small informed minority can guide a group through local interactions, so a
  hard permanent leader is optional.
- **Herd cohesion and grazing drift:** calm members choose phase-offset local forage points, spread while grazing,
  and regroup when isolation exceeds a threshold. Do not synchronize starts; cadence is derived from entity ID and
  group key.
- **Panic propagation and stampede:** damage or a visible threat creates a bounded alarm event with source,
  direction, intensity, TTL, and decay. Nearby members integrate doses and may become alarmed; their escape heading
  and speed can propagate locally. Process each edge once in sorted entity-ID order with a per-group event cap.
- **Formation keeping:** an anchor owns a path and stable slot IDs; members steer to predicted slot positions and
  fall back to individual A* when obstructed. This suits patrols or mod squads, not ordinary grazing animals.
- **Local collision avoidance:** start with predictive separation. ORCA/RVO is an optional stronger solver for
  dense, similarly constrained ground cohorts. ORCA's common implementation models 2D discs; run it in XZ within a
  compatible vertical layer, feed static obstacles from the local corridor, cap neighbors, and keep the normal
  collision solver authoritative. RVO2-3D does not model static obstacles and is not a drop-in flying navigator.

Neighbor discovery needs an authoritative section/cell bucket, because `LevelRef::entities_in` is linear and
AI's `SeenGrid` is a pass-local snapshot implementation detail. The group service owns deterministic membership and
bounded neighbor queries: same level/profile/species policy, radius cap, at most (for example) 12 nearest neighbors,
distance then entity-ID order. Updating cohesion/alignment every 2–5 ticks with deterministic phase offsets is
enough; collision avoidance and final movement stay per tick.

#### 4. Tactical and behavior layer

Smart movement is not only a better shortest path. Native tactical behaviors may:

- score flank points that are reachable but outside the target's current view;
- choose ambush points with cover and LOS to a predicted intercept;
- cut off escape by scoring section portals ahead of a target rather than chasing its current block;
- extrapolate a target over a small bounded horizon from server-known velocity;
- coordinate roles so several mobs do not select the same flank or doorway;
- use #58 LOS/clip and #59 heights/support reads as facts and candidate filters.

Utility scoring is the first fit for continuous choices such as distance, pitch, cover, risk, and path cost. GOAP
or HTN belongs one level above for sequences such as “reach flank -> wait out of sight -> attack” or “obtain block
-> bridge gap -> pursue”. They search symbolic actions and then ask navigation for geometric costs; they do not put
every voxel into the GOAP state. Plans have fact/action/expansion limits, deterministic tie order, and a TTL.

Lua may declare goals, weights, cadence, and consume compact memories/results. It must not enumerate candidate
voxels, run A*/D* Lite, update boids per neighbor, own SVO nodes, or retain a flow-field handle inside the shared
4 ms/50 ms budget. Hot planning and steering are native Rust.

### Proposed native and Lua API shape

Register immutable profiles once rather than passing capability flags on every call:

```rust
pub struct NavigationProfile {
    pub id: Identifier,
    pub movement: MovementKind,
    pub body: [f32; 2],
    pub abilities: TraversalAbilities,
    pub limits: NavigationLimits,
    pub base_maluses: PathMaluses,
}

pub struct GroupMovementProfile {
    pub id: Identifier,
    pub style: GroupStyle,
    pub neighbor_radius: f32,
    pub max_neighbors: u8,
    pub planner: PlannerPolicy,
}

pub trait NavigationRegistrationExt {
    fn navigation_profile(&mut self, profile: NavigationProfile) -> Result<(), RegistrationError>;
    fn group_movement_profile(
        &mut self,
        profile: GroupMovementProfile,
    ) -> Result<(), RegistrationError>;
}
```

The platform implements this extension for the existing `RegistrationContext`, so profiles register once during mod
registration. `EntityPart::register_goals` and `register_behaviors` still run per mob/brain and merely construct
consumers that reference profile IDs.

Goals and brain behaviors submit intents, not raw planner ownership:

```rust
pub struct NavigationIntent {
    pub target: NavigationTarget,
    pub profile: Identifier,
    pub policy: PlannerPolicy, // Auto, Vanilla, Hierarchical, SharedField
    pub group: Option<GroupKey>,
    pub tactical: Option<TacticalIntent>,
    pub speed: f64,
}

impl GoalContext<'_> {
    pub fn navigate(&mut self, intent: NavigationIntent) -> NavigationStatus;
    pub fn alarm_group(&mut self, alarm: GroupAlarm) -> bool;
}

impl BehaviorCx<'_> {
    pub fn navigate(&mut self, intent: NavigationIntent) -> NavigationStatus;
    pub fn alarm_group(&mut self, alarm: GroupAlarm) -> bool;
}
```

At request time the platform service snapshots the mob's effective maluses and passability flags through the engine
seam and combines them with the registered defaults. This must use the same values as `Mob::malus`, including
amphibious evaluator overrides. Reject non-finite costs. Serialize the complete canonical effective profile into
the cache key; a fingerprint may accelerate lookup, but a full equality check prevents hash collisions. `Auto`
deterministically chooses vanilla A*, HPA*, incremental repair, or a cached field from request distance, cohort
size, effective profile, and artifacts whose deterministic eligibility tick has arrived. Mere worker/prefetch
availability cannot change the choice. Selector thresholds are data/config and recorded in diagnostics. An
advanced native mod can register action edges and tactical scorers; it does not replace the world's cache or
scheduler.

After native use proves the shape, Lua gets bounded declarations and queued actions:

```lua
horizon.entity_part("example:stalker", {
  navigation_profiles = {
    hunter = { movement = "ground", jump = true, climb = true },
  },
  group_styles = {
    pack = { style = "leader_cohesion", max_neighbors = 12 },
  },
  goals = { ... },
})

e.ctx:navigate_to(x, y, z, {
  profile = "example:hunter",
  policy = "auto",
  group = "example:pack",
})
```

Registration enforces hard maxima. `navigate_to` is one 10-unit queued action. Lua reads status and tactical results
from a compact next-turn memory/event; it receives no waypoint array, graph, field, or planner future.

Likely placement:

- engine seams and unchanged vanilla execution: path classification/local refinement in `mobs/path.rs` and
  `mobs/nav.rs`, plus hooks that lend loaded immutable section data and report invalidation;
- engine-vocabulary DTOs named by `GoalContext`/`BehaviorCx`: `NavigationIntent`, `NavigationStatus`,
  `NavigationTarget`, `PlannerPolicy`, `GroupKey`, and `GroupAlarm`; these plain bounded types live at the existing
  engine seam because engine APIs mention them;
- reusable profiles, section artifacts, HPA*/incremental/flow planners, steering, tactical scheduling, and
  registration: a new platform-layer crate (working name `horizon-navigation`) reached through
  `horizon-platform`, re-exporting the seam DTOs;
- vocabulary/re-export glue may follow the current `horizon-mod-vocab`/`horizon-mod-api` layout, but the opt-in
  planner implementation does not live in or get called downward from the engine;
- queued Lua actions/declarations: `event-horizon-lua/src/goal_actions.rs` and entity-part generation, delegating to
  the platform service;
- optional vanilla-animal realism consumer: a Horizon-layer entity part behind `horizon-extras`.

Because `GoalContext`/`BehaviorCx` and their game backends are engine-owned today, they cannot name or call a
platform crate directly. Add an engine-owned plain-data hook/backend extension point (at the existing layer seam);
the platform registers its implementation before worlds start. The engine may invoke that callback without
depending on platform types. The callback receives bounded intents and engine snapshot handles, and returns compact
status—not planner objects or platform-owned graph references.

### Threading, determinism, budgets, and caches

The authoritative scheduler runs at a fixed server-tick phase over a stable mob/entity snapshot:

- assign every request a `(tick, sequence)` key in entity-ID order;
- advance gameplay-affecting searches by fixed node/edge expansion counts, not wall-clock duration;
- process changed sections, groups, alarms, candidates, and ties in stable coordinate/entity order;
- consume no mob RNG except where a declared behavior explicitly uses `GoalContext::random`;
- publish immutable paths/fields only at tick boundaries and only if all captured section revisions still match;
- keep the previous plan or use vanilla A* when an authoritative server-scheduled cache is absent, stale, over
  budget, or outside loaded terrain.

Workers may build immutable section artifacts from captured `Arc<Chunk>` data, but worker completion order must not
select a plan, planner kind, or activation tick. The first implementation uses deterministic incremental work on
the server scheduler. An off-thread artifact may affect gameplay only behind a barrier that waits for the same
bounded job set and publishes at a predetermined tick; otherwise it is diagnostics/prefetch only and `Auto` ignores
whether it happens to be ready. Code must not inspect such readiness when choosing a fallback, planner, publication,
or eviction. No worker calls Lua, mod hooks, or mutates a mob.

Initial configurable ceilings, to be tuned by benchmarks:

- 12 social neighbors and 32 broad-phase candidates per mob;
- cohesion/alignment update every 2–5 ticks, avoidance every tick;
- one group alarm edge per neighbor per alarm generation;
- planner quotas in node/edge expansions per tick and per level;
- radius 24 for a dense first field;
- 8 MiB navigation-cache budget per level, accounted by bytes;
- one field rebuild per key per configured cadence;
- bounded tactical candidates (for example 32) and symbolic plan expansions.

These are safety defaults, not performance claims. Diagnostics report requests, expansions, cache bytes,
rebuilds, stale discards, fallbacks, detached herd members, and p50/p95 scheduler cost.

### Testing and benchmark checkpoints

Vanilla parity remains untouched because no vanilla kind opts in. Keep the existing parity harness on the vanilla
path. Add Horizon-only behavior fixtures for:

- boid separation/alignment/cohesion, leader loss, straggler recovery, grazing spread/regroup, panic TTL/decay,
  formation obstruction, and local-avoidance deadlock;
- portal connectivity and local refinement across steps, doors, fluids, and unloaded boundaries;
- action preconditions and revalidation for jump/climb/dig/bridge;
- HPA* path reachability, LPA*/D* repair after edits, field shortest weighted costs, stale-result rejection, and
  deterministic publication under varied worker completion order;
- fixed-point field quantization preserves route ordering for representative malus/action costs and rejects
  overflow instead of turning it into a reachable low cost;
- tactical flank/intercept candidate scoring with independent expected values;
- memory caps and deterministic eviction.

Benchmarks are mandatory checkpoints:

1. existing A* versus HPA* over short/long paths and block churn;
2. individual A*, leader paths, and weighted fields for 1/10/50/100/250 same-target mobs;
3. bitmap+portal versus SVO on open and mixed 3D fixtures;
4. predictive separation versus ORCA for dense ground cohorts;
5. action-space and tactical planner expansion budgets.

A losing technique is narrowed or replaced, not grounds to remove the feature. For example, if SVO loses in mixed
Overworld terrain, flying still gets the section graph; if a continuum field is too expensive per tick, cached
integration fields plus local steering remain.

### Phased cards

| Phase / card | Size | Depends on | Done when |
|---|---:|---|---|
| 0A. Record issue/history provenance | XS | none | The exact flow-field/SVO/herd history above is reviewable. |
| 0B. Fixed navigation benchmark fixtures and counters | S | none | Ground, air, water, churn, crowd, and action-space workloads report expansions, bytes, and tick cost. |
| 1A. `NavigationProfile` vocabulary and registry | S | none | Profiles are immutable and bounded; request keys include effective per-mob maluses. |
| 1B. Section revisions and profile cache | M | 1A | Local classifiers invalidate overlapping artifacts; unrestricted hooks take the conservative generation path. |
| 1C. Dense occupancy/clearance section artifact | M | 1B | Loaded-only 16³ data agrees with existing evaluators for body sizes and cache-safe classifiers. |
| 1D. Section portal graph | M | 1C | Deterministic profile-specific portals connect and invalidate locally. |
| 1E. Internal native navigation/group intent seam | S | 1A | First-party consumers can submit bounded intents without committing the public mod API. |
| 2A. Herd/group identity and bounded neighbor buckets | M | 1E | Membership and nearest-neighbor results are deterministic and capped. |
| 2B. Separation/alignment/cohesion plus leader following | M | 2A | Groups steer over existing vanilla paths; detached members re-path. |
| 2C. Grazing drift and regroup | S | 2B | Phase-offset calm movement spreads and regroups without synchronized starts. |
| 2D. Alarm propagation and stampede | M | 2A | Bounded LOS-aware alarms propagate, decay, and settle deterministically. |
| 2E. Formation anchor and slots | M | 2A | Stable slots follow a route and blocked members recover individually. |
| 2F. Predictive separation / ORCA comparison | M | 2A, 0B | One bounded local solver ships for dense cohorts based on fixtures. |
| 3A. HPA* corridor planner | M | 1D, 1E | Long routes search abstract sections and refine through existing A*. |
| 3B. Non-destructive action edges | M | 1A | Jump, fall, climb, and swim actions have deterministic costs and revalidation. |
| 3C. Destructive/building action edges | M | 3B | Door/dig/bridge/pillar actions require capability, permission, resources, and revalidation. |
| 3D. LPA*/D* Lite retained-route repair | M | 1D, 0B | Sparse edits repair a retained corridor within memory/expansion caps. |
| 4A. Weighted ground flow field | M | 1C, 2A | Same-profile cohorts share an immutable revision-checked field. |
| 4B. 3D bitmap/mip/portal versus SVO A/B | S | 0B, 1C | Open/mixed flight fixtures select representations from measured bytes, edits, and expansions. |
| 4C. Chosen 3D volume representation | M | 4B | Flying/swimming long-range planning uses the winning representation. |
| 4D. 3D shared field | M | 4C, 4A | Compatible flying/swimming cohorts share bounded weighted fields. |
| 5A. Tactical candidate service | M | #58/#59, 3A | Native flank, ambush, cutoff, and intercept candidates are bounded and path-scored. |
| 5B. Utility scorer and role claims | M | 5A | Mobs choose distinct candidates with deterministic utility/tie order. |
| 5C. Bounded GOAP/HTN action sequences | M | 5B, 3B | Symbolic plans call navigation for costs and obey fact/action/expansion caps. |
| 6A. Stabilize public platform navigation/group API | S | 1E, platform prototypes/tests above | Entity parts opt into versioned profiles/intents without changing default mobs. |
| 6B. Lua declarations, actions, and result memories | S | 6A | Lua submits one bounded intent and receives compact status, never planner internals. |
| 6C. Optional vanilla-animal realism entity part | M | 2B–2D, 6A | Selected kinds opt in behind `horizon-extras`; parity mode registers nothing. |

The tracks can overlap after Phase 1: herd algorithms can be built and validated over existing A* before HPA*,
while smart-mod planners develop in parallel. The Horizon realism entity part ships only after the platform API in
6A is stable. Flow fields and SVO build on the same profile/revision contracts rather than blocking group behavior.

### Open questions for the owner

- Which vanilla kinds should the first opt-in realism profile cover: schooling fish, sheep/cows, horses, wolves, or
  flying mobs?
- Should realism be one official `horizon-extras` switch, a per-kind data setting, or only a sample native mod?
- Which first scary mob proves smart planning, and which actions may it take: climb, jump, dig, bridge, pillar,
  open doors, or break doors?
- Must destructive planners honor claims/protection through a mod hook before even considering an edge?
- What replay/cross-platform determinism level is required for opt-in AI, especially floating-point ORCA?
- How far may prediction extrapolate player motion, and what information may an AI know without seeing/hearing it?
- Should groups persist identity across save/load, or be reconstructed deterministically from nearby compatible
  members?
- Which flight workload should decide SVO versus section graph: Nether/Elytra-scale open flight, caves, oceans, or
  all three?

### Proposed replacement issue text

> **AI: opt-in modern navigation, tactical planning, and herd/group movement**
>
> Build a layered native navigation stack while leaving vanilla behavior and parity mode unchanged by default.
> Existing vanilla A* remains the local executor and fallback.
>
> **Navigation data:** add movement profiles, loaded-section revisions, compact occupancy/clearance data, local
> invalidation, and section/chunk portal graphs. Benchmark a linear 16³ bitmap plus fixed-depth empty-space mips and
> portal graph against a sparse voxel octree for large open 3D flying/swimming spaces; SVO is an internal
> representation, not a promised API.
>
> **Planners:** add HPA* for long routes, weighted shared flow fields for compatible same-goal cohorts, selective
> LPA*/D* Lite repair for long-lived routes under sparse edits, and opt-in action-space edges for jump/climb/dig/
> bridge-capable mobs. Add bounded native tactical scoring for flanks, ambushes, cutoffs, and target interception;
> utility/GOAP/HTN chooses intents above geometric navigation.
>
> **Groups:** layer separation/alignment/cohesion, informed-leader following, grazing drift/regrouping, bounded panic
> propagation, formations, and predictive local avoidance over planner-preferred velocities. Detached or blocked
> members fall back to ordinary navigation.
>
> **API and safety:** native entity parts register immutable profiles and submit intents. Lua gets bounded
> declarations/actions and compact next-turn results, not graphs, SVO nodes, fields, or pathfinding loops. All work
> is loaded-only, server-authoritative, expansion-budgeted, revision-checked, deterministically ordered, and capped
> by bytes/candidates. Optional realistic behavior for vanilla kinds is off by default and registered per kind;
> existing parity harnesses continue to exercise the unchanged vanilla path.
>
> Benchmarks choose representation, crossover, cache sizes, and budgets. They are checkpoints within the feature,
> not a prerequisite for deciding whether modern pathing is wanted.

## Recommended cross-issue order

1. #58's XS contract test/example; otherwise consider #58 covered.
2. #59's `LevelRef::heights` API and consuming-mod sample. If caves/bridges are in scope, specify a separate bounded
   “support below this Y” query rather than overloading a top-of-column heightmap.
3. Establish #60's profile, section-revision, benchmark-fixture, and neighbor-bucket contracts.
4. Ship the first herd track (separation/cohesion, leader/informed following, grazing, panic) over existing vanilla
   A*. This delivers the realism goal without waiting for every planner.
5. In parallel, build the section portal graph, HPA*, and non-destructive action-space edges for the first smart mod
   mob.
6. Add weighted ground fields at the measured cohort crossover; select bitmap/mip/portal versus SVO for 3D from
   the dedicated A/B fixture, then add the chosen flying/swimming representation.
7. Add tactical candidates using #58 LOS and #59 height/support facts, followed by utility roles and bounded
   GOAP/HTN only where a concrete mob needs action sequences.
8. Expose the proven native profile/intent shapes declaratively to Lua. Keep all hot loops native.

Benchmarks run throughout to select representations, crossover thresholds, budgets, and cache sizes. They may reject
SVO, ORCA, continuum-density updates, or incremental repair for a workload; they do not reject modern navigation or
group movement as a product goal.

## Sources

Vanilla 26.3 and mappings:

- [`Sensing` 26.3 source](https://mc-packet-reference.netlify.app/26.x/source/net/minecraft/world/entity/ai/sensing/sensing/):
  tick-local seen/unseen sets around `Mob.hasLineOfSight`.
- [`ClipContext` 26.3 source](https://mc-packet-reference.netlify.app/26.x/source/net/minecraft/world/level/clipcontext/)
  and [`BlockGetter.clip` mappings](https://mappings.relativitymc.org/26.3/net/minecraft/world/BlockView.html):
  shape- and fluid-aware block clipping.
- [`EntityNavigation` 26.3 mappings](https://mappings.relativitymc.org/26.3/net/minecraft/entity/ai/pathing/EntityNavigation.html),
  [`MobNavigation`](https://mappings.relativitymc.org/26.3/net/minecraft/entity/ai/pathing/MobNavigation.html),
  [`LandPathNodeMaker`](https://mappings.relativitymc.org/26.3/net/minecraft/entity/ai/pathing/LandPathNodeMaker.html),
  and [`NavigationType`](https://mappings.relativitymc.org/26.3/net/minecraft/entity/ai/pathing/NavigationType.html):
  navigation, node evaluation, and land/water/air profiles.
- [`WorldView` 26.3 mappings](https://mappings.relativitymc.org/26.3/net/minecraft/world/WorldView.html),
  [`Heightmap`](https://mappings.relativitymc.org/26.3/net/minecraft/world/Heightmap.html), and
  [`Heightmap.Type`](https://mappings.relativitymc.org/26.3/net/minecraft/world/Heightmap$Type.html):
  maintained column-height queries.
- Mapped `RandomPos`, [`LandRandomPos`](https://mappings.dev/1.21.11/net/minecraft/world/entity/ai/util/LandRandomPos.html),
  and [`AirAndWaterRandomPos`](https://mappings.dev/1.21.11/net/minecraft/world/entity/ai/util/AirAndWaterRandomPos.html).
  The 1.21.11 Mojang names correspond to 26.3's mapped `FuzzyPositions`/`LandTargeting`/
  `NoPenaltySolidTargeting` family; Horizon's ports are checked against its pinned 26.3 data and harnesses.

Game-AI and collective-movement literature:

- Reynolds,
  [“Flocks, Herds, and Schools: A Distributed Behavioral Model”](https://doi.org/10.1145/37402.37406)
  (SIGGRAPH 1987): separation/collision avoidance, velocity matching/alignment, and local flock centering/cohesion.
- Reynolds,
  [“Steering Behaviors for Autonomous Characters”](https://www.red3d.com/cwr/papers/1999/gdc99steer.pdf)
  (GDC 1999): preferred-velocity steering, arrival, obstacle avoidance, and leader following.
- Couzin et al.,
  [“Effective leadership and decision-making in animal groups on the move”](https://doi.org/10.1038/nature03236)
  (Nature 2005): small informed minorities guide groups through local avoidance/alignment/attraction.
- Herbert-Read et al.,
  [“Initiation and spread of escape waves within animal groups”](https://ncbi.nlm.nih.gov/pmc/articles/PMC4448869/)
  (Royal Society Open Science 2015), and Ginelli et al.,
  [intermittent grazing/regrouping in sheep](https://www.pnas.org/doi/full/10.1073/pnas.1503749112)
  (PNAS 2015): local panic propagation and the exploration/cohesion tradeoff.
- van den Berg et al.,
  [“Reciprocal n-Body Collision Avoidance”](https://gamma.cs.unc.edu/ORCA/publications/ORCA.pdf)
  and the [RVO2 implementation](https://gamma.cs.unc.edu/RVO2/): local preferred-velocity constraints for dense
  reciprocal avoidance; the standard obstacle-aware library is 2D.
- Treuille, Cooper, and Popović,
  [“Continuum Crowds”](https://grail.cs.washington.edu/projects/continuum-crowds/continuum-crowds.pdf)
  (SIGGRAPH 2006): group potential fields coupled to density and average velocity; Emerson,
  [Supreme Commander 2's tiled flow fields](http://www.gameaipro.com/GameAIPro/GameAIPro_Chapter23_Crowd_Pathfinding_and_Steering_Using_Flow_Field_Tiles.pdf):
  portal-linked cost, integration, and direction tiles for shared-goal game units.
- Botea, Müller, and Schaeffer,
  [“Near Optimal Hierarchical Path-Finding”](https://www.cs.usask.ca/ftp/pub/horsch/hpa.pdf)
  (2004): cluster portals, cached crossing costs, and abstract-path refinement; the
  [HPA* enhancements](https://skatgame.net/mburo/ps/hpaenh.pdf) include lazy recalculation of stale intra-cluster
  distances.
- Koenig, Likhachev, and Furcy,
  [“Lifelong Planning A*”](https://www.cs.cmu.edu/~maxim/files/aij04.pdf), and Koenig and Likhachev,
  [“D* Lite”](https://cdn.aaai.org/AAAI/2002/AAAI02-072.pdf): retaining search state across graph-cost changes.
- Brewer,
  [“3D Flight Navigation Using Sparse Voxel Octrees”](http://www.gameaipro.com/GameAIPro3/GameAIPro3_Chapter21_3D_Flight_Navigation_Using_Sparse_Voxel_Octrees.pdf),
  and the follow-up [3D voxel benchmark](https://doi.org/10.1609/socs.v9i1.18464): Warframe's mixed-resolution
  free-space graph and its speed/memory/path-quality tradeoff.
- Orkin,
  [“Three States and a Plan: The A.I. of F.E.A.R.”](https://www.gamedevs.org/uploads/three-states-plan-ai-of-fear.pdf):
  bounded symbolic GOAP above movement; Graham,
  [“An Introduction to Utility Theory”](https://www.gameaipro.com/GameAIPro/GameAIPro_Chapter09_An_Introduction_to_Utility_Theory.pdf):
  contextual action scoring; and
  [HTN strategic game-AI case studies](https://doi.org/10.1609/aiide.v1i1.18717): decomposition of high-level tasks
  into executable actions.

Mod practice:

- [SmartBrainLib](https://github.com/Tslat/SmartBrainLib) and its
  [entity/sensor guide](https://github.com/Tslat/SmartBrainLib/wiki/Making-an-Entity-With-SmartBrainLib):
  sensors populate memories; behaviors consume them. Its
  [`MoveToWalkTarget`](https://github.com/Tslat/SmartBrainLib/blob/deb015003801ee6bc4de02b0e936e5abd124f93d/common/src/main/java/net/tslat/smartbrainlib/api/core/behaviour/custom/move/MoveToWalkTarget.java)
  delegates to Minecraft navigation.
- [Baritone features and pathing method](https://github.com/cabaletta/baritone/blob/master/FEATURES.md) and
  [A* implementation](https://github.com/cabaletta/baritone/blob/1.19.4/src/main/java/baritone/pathing/calc/AStarPathFinder.java):
  simplified chunk caching, bounded/segmented A*, and loaded-boundary handling.
- [Baritone's native Nether pathfinder](https://github.com/babbaj/nether-pathfinder) and
  [Elytra integration](https://github.com/cabaletta/baritone/blob/054092e4/src/main/java/baritone/process/elytra/NetherPathfinderContext.java):
  a Minecraft-specific linear octree that lets 3D A* cross large homogeneous air cubes.
- [FIW Bosses](https://github.com/Fi3w0/Fiw-Bosses#shared-path-finding) provides an opt-in `"pathfinding":
  "shared"` mode where large minion squads share one path search and replan less often; vanilla pathfinding remains
  the default. This is shared-path precedent, not evidence that the mod uses a flow field.
- The separate [Minecraft server parallelism study](https://github.com/tsurutanmen/minecraft-server-parallelism)
  reports a synthetic 128×128, 25%-wall same-target workload where a one-core flow field took about 0.161 ms versus
  18.5 ms for per-mob A* at 1,000 mobs. It is a one-machine benchmark, not a shipped mod or a Horizon performance
  claim, but illustrates the cohort-size crossover that 0B must measure here.
- [Boids](https://github.com/Tomate0613/boids): an MIT-licensed Fabric mod applying Reynolds'
  separation/alignment/cohesion to Minecraft fish.
- [Better Herds](https://www.curseforge.com/minecraft/mc-mods/better-herds): an opt-in mod that layers shared
  destinations, spacing, grazing/foraging pauses, and local panic propagation on vanilla ground navigation.
- [SwarmFlyers](https://github.com/anobss/SwarmFlyers) and its
  [published version history](https://modrinth.com/mod/swarm-flyers): a relevant server-side boid project whose
  public description says flow-field pathfinding was replaced by waypoints.

## Built (#58, #59), 2026-12-02
- **#58:** no new runtime API, as the note says. A test (`a_goal_reads_clip_line_of_sight_and_heights_through_its_host`)
  and a real-game run show a Lua goal on a real zombie calling `has_line_of_sight`, `clip` and `heights` through its goal
  host. Line of sight from the ticking mob itself works (the unit test's stub could not show that).
- **#59:** `LevelRef:heights(columns, heightmap)`: columns are `{x, y}` with y the world Z; the answer is an array of
  `{available, y}` in order, repeats included, `available = false` for a column whose chunk is not loaded (never loaded for
  the read); nil for a stale level. One heavy read (100 units). The cap is 4,096 columns, not the 256 proposed above: one
  read runs on the tick, and an ungated read has no per-call argument guard to hold a smaller one. Delegates to
  the cached heightmaps (a block edit shows at once: a pillar raised a column from 69 to 75 in a real game).
  Sample: [vertical sight](https://github.com/nihilitymeta/horizon-lua-examples/tree/main/vertical-sight).

## Decisions taken for the open questions (2026-12-02)
The owner said to go with sane answers and revise later if one becomes a problem. These are the answers the work follows;
change them here first.
- **First realism kinds:** herd land animals (sheep, cows, horses), then schooling fish. Flying and packs come after.
- **Realism switch:** one official `horizon-extras` switch (off by default) plus a per-kind data setting; parity mode
  registers nothing.
- **First smart mob and its actions:** the parasite mod's leech. Jump, climb and open doors only. Dig, bridge, pillar and
  break-door edges are not built until a mob needs them.
- **Destructive edges:** never considered without a declared capability and a mod hook that can veto (claims and
  protection), checked again when the edge is followed.
- **Determinism:** one server process, the same inputs and seed give the same choices (fixed iteration and tie order, no
  wall-clock input). No cross-platform floating-point guarantee; the predictive local solver (ORCA) is not built first, plain
  separation is.
- **Prediction and knowledge:** player motion is extrapolated linearly for at most 10 ticks; an AI knows what it can see
  (line of sight) or hear within a fixed radius, nothing else.
- **Group identity:** not saved. Groups are rebuilt deterministically from nearby compatible members after a load.
- **Flight workload for the SVO decision:** all three (open Nether/Elytra-scale flight, caves, oceans); the 4B fixture
  runs each and picks per workload.

## Status after the design session, 2026-12-15

The owner went through the three issues with the built code. Built means merged on 2026-12-02 and 2026-12-03
(read from the commit history and the crate layout; not run in this session).

| Phase | State |
|---|---|
| 0B, 1A, 1B, 1C, 1D, 1E | Built |
| 2A, 2B, 2C, 2D | Built (herd goals for cows, sheep and wild horses, grazing drift, alarm) |
| 2E (formations), 2F (predictive separation) | In the crate, no caller in the game. Left unpromoted by decision. |
| 3A (corridor planner, corridor-guided intents) | Built |
| 3B to 3D, 4A to 4D, 5A to 5C, 6A to 6C | Not built |

Decisions (2026-12-15):

- **#58 (EVE-22): canceled.** The existing line-of-sight reads cover it; no `horizon.query_los`.
- **#59 (EVE-23): canceled.** `LevelRef:heights` is the rewrite; no `is_pillared` or `find_viewing_standoff`. A native
  `random_position` and a cave-floor query stay here, unpromoted, until a native goal needs them.
- **#60: split by track**, each with its own design session. The first split (EVE-24, EVE-155, EVE-156, EVE-157) was
  canceled and recreated the same day as EVE-160 (flow fields and 3D volumes, phase 4), EVE-161 (action edges and route
  repair, 3B to 3D), EVE-162 (tactical planning, phase 5) and EVE-163 (public API for navigation intents, phase 6).
- **Nothing from #60 is promoted to the Roadmap yet.**

Later the same day the owner scrapped `LevelRef:heights` (EVE-158) and asked for a fresh design of navigation, herding and
animal behaviour. That design is [design-animal-behaviour.md](design-animal-behaviour.md) (EVE-159); the four #60 tracks
above sit under it and wait for it.
