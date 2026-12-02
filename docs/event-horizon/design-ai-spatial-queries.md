# Design: AI spatial queries after the rewrite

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
| #60, 3D pathfinding and flow fields | **Rewrite and split.** Drop `find_path`: normal movement already invokes the mob's ground, wall-climber, water, flying, or amphibious pathfinder. Treat a shared flow field as a separately measured, opt-in swarm feature, not as the replacement pathfinder. | Horizon already ports vanilla A* and all relevant node evaluators. A flow field has different semantics, invalidation, memory, and movement-profile requirements; it is useful only when many mobs share a destination. |

The label's premise that all three need a new shared chunk-access layer is also stale. Current code has three
purpose-built mechanisms:

- `mobs/world.rs` has `RaycastBlockCache`, a four-entry chunk cache plus current-section cache used by LOS rays;
- `mobs/path.rs` has a per-search last-chunk cache, reusable A* buffers, and the logical server's shared static
  `PathTypeCache`;
- `horizon-client-render/src/chunk.rs` has lazily built, per-column `WORLD_SURFACE` and `MOTION_BLOCKING`
  heightmaps whose stale columns are rescanned after writes.

Do not put a generic “AI chunk snapshot” in front of these synchronous queries. It would duplicate storage, weaken
their query-specific fast paths, and create a new consistency contract. A bounded immutable navigation snapshot is
justified only if the optional asynchronous flow-field experiment reaches its benchmark gate.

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
  column's top marks only that column stale; the next reader rescans it.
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

Flow fields are much less established. The public SwarmFlyers project is a relevant 26.x server mod, but its
published history says it removed flow-field pathfinding in favor of waypoints and boid steering. That is evidence
to benchmark the workload before adding a permanent engine API, not evidence that flow fields are the default
Minecraft solution. Carpet PvP is a concrete counterexample: its fake-player combat bots switch from budgeted
per-bot A* to a shared field when several bots pursue one target. It demonstrates that cohort detection plus a
fallback can work, but remains a specialized combat system rather than a general mob-navigation standard.
Baritone's chunk cache, Carpet PvP's crossover, and SwarmFlyers' boids are useful comparisons, not code to copy.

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

fn level_heights(
    &self,
    level: LevelRef,
    columns: &[[i32; 2]],
    heightmap: Heightmap,
) -> Result<Vec<Option<i32>>, HeightQueryError>;
```

Ergonomic Rust handle:

```rust
let ys = level.heights(host, &[[x, z]], Heightmap::MotionBlockingNoLeaves)?;
```

Generated Lua:

```lua
local ys = level:heights({{x = x, y = z}}, "motion_blocking_no_leaves")
local ground_y = ys and ys[1]
```

The generated vector convention uses `{x, y}` for a two-component value; the documentation must call out that its
second component is world Z. A later API-version cleanup may introduce a named `ColumnPos`, but this card should not
add a parallel coordinate type only for one call.

Rules:

- at most 256 columns from Lua and 65,536 through the existing native bulk backend;
- preserves input order and repeats;
- `None` per unloaded column; never loads a chunk;
- one heavy Lua read (100 units), irrespective of one or 256 columns;
- uses `Chunk`'s cached heightmaps and their existing per-column write invalidation.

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
| Delegate level heights to cached chunk maps | XS | previous | The new handle call uses `loaded_column_heights`; no new cache or column scan is introduced. |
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

## #60: volumetric navigation and shared flow fields

### What is covered

The “3D pathfinding” half is already covered for the movement types vanilla models. Flying, swimming, and
amphibious evaluators expand in three dimensions; walking evaluates steps, drops, collision clearance, doors,
fluids, hazards, and maluses; wall climbers retain their direct-climb fallback. `move_to` selects the mob's own
navigation. It is incorrect to replace this with one option bag containing `can_climb` and `can_swim`: those are
properties of the entity's navigation and node evaluator, not per-call toggles.

The existing pathfinder already bounds visited nodes from follow range, can return its best partial result, reuses
allocation buffers, caches static path types, and responds to relevant block updates.

### Real gap

There is no shared reverse-cost field for a large group with the same target. That can be valuable, but only under
all of these conditions:

- enough mobs share a target to amortize one field build;
- they share a movement profile and clearance;
- the region is bounded and loaded;
- approximate shared steering is acceptable;
- block churn does not invalidate the field faster than it is reused.

The issue supplies no rewritten-tree profile proving those conditions. Its “under 0.2 ms” claim is not an
acceptance criterion: radius, dimensionality, neighbor count, clearance, and hardware are unspecified.

### Proposed API and location

Do not add `horizon.find_path`. Keep:

```rust
cx.move_to(target, speed);
mob.move_to(host, target, speed);
```

```lua
e.ctx:move_to(target.x, target.y, target.z, speed)
```

For the first flow-field experiment, add no public Lua API. Build an engine benchmark and a native prototype behind
an opt-in registration used by one native `EntityPart`. If it passes the gate, expose an action rather than a
persistent script-owned field:

```rust
pub struct SharedMove {
    pub key: Identifier,
    pub radius: u8,
    pub speed: f64,
    pub mode: SharedMoveMode,
}

pub enum SharedMoveMode {
    Toward,
    Away,
}

impl GoalContext<'_> {
    pub fn move_shared(
        &mut self,
        target: [f64; 3],
        options: SharedMove,
    ) -> SharedMoveStatus;
}
```

Possible later Lua action:

```lua
e.ctx:move_shared(target.x, target.y, target.z, {
  key = "parasite:brood",
  radius = 24,
  speed = 1.0,
  mode = "toward",
})
```

`key` is a sharing namespace, not a handle. The engine combines it with level, quantized target cell, movement
profile, clearance, and radius. Lua cannot create, retain, or leak a field object. The action counts as a goal write
(10 units), while field construction runs outside Lua and outside the Lua wall-clock charge.

The first supported movement profile should be chosen by the benchmark. Do not call a 2D ground cost map
“volumetric”. A flying field uses a 3D grid and entity clearance; a ground field uses walk evaluator transitions
and is not the same data structure.

Likely code placement after the gate:

- engine data and deterministic reverse search: `horizon-client/src/mobs/shared_navigation.rs`;
- immutable terrain capture beside `mobs/path.rs`, reusing its resolved `PathType` classification;
- authoritative scheduling and cache ownership: the server mob loop in
  `game/creatures.rs` and `game/mobs/creatures/`;
- platform API types/methods: `horizon-mod-vocab/src/entity/goals.rs`;
- Lua action only after the native experiment: `event-horizon-lua/src/goal_actions.rs` and generated type docs.

### Data structures and invalidation

Prototype a bounded field:

- dense local cell index within a cube/column window;
- `u16` integration cost (saturating infinity) plus one `u8` predecessor/steering code per reachable cell;
- reverse Dijkstra for weighted path maluses, not BFS unless every accepted edge is proven equal-cost;
- fixed neighbor order and coordinate order for deterministic ties;
- a compact movement-profile key containing evaluator kind, body dimensions bucket, door/float flags, and relevant
  malus fingerprint.

Only the asynchronous experiment needs a terrain snapshot. Capture resident `Arc<Chunk>` section data after the
tick's writes are settled; copy-on-write block edits then leave the worker's view immutable. Record the world
revision and the touched section keys. A completed field is installed only if:

1. the world epoch and level still match;
2. the target/share key still has waiters;
3. none of its source sections changed since capture.

The simplest first prototype may reject on any world-revision change. If that discards too much useful work, add
per-section generation counters as an M infrastructure card. Do not add them preemptively for #58/#59.

Cache fields by the complete key above. Use a deterministic LRU, an 8 MiB per-level default cap, and a 20-tick idle
expiry for the experiment. A block write marks fields touching that section stale; a target cell or movement-profile
change selects a different key. Never patch a field in place while mobs sample it: publish an immutable `Arc<Field>`.

### Threading and determinism

Capture requests at a fixed server-tick phase after block writes and before the next mob decisions. Workers may
compute reverse Dijkstra, but completion timing must not decide gameplay:

- assign a monotonically increasing request sequence;
- publish results only at a fixed tick boundary;
- consume ready results in request-sequence order;
- define a fixed activation delay (for example, earliest next tick) and keep using the previous valid field until
  then;
- on stale, missing, over-budget, or partial fields, fall back to the mob's ordinary navigation.

No worker calls mod hooks or mutates a mob. Positional path-type hooks are resolved while capturing on the server
thread, or make the profile ineligible for asynchronous fields. A field never consumes a mob or level RNG stream.
These rules keep a given tick/input history deterministic even when worker scheduling differs.

Vanilla parity harnesses remain unchanged because no vanilla mob opts in. Add Rust behavior tests for field
construction/invalidation and a performance benchmark; a parity harness is inappropriate for the Horizon-only
sharing algorithm. Existing `mob_ai` parity still covers the fallback navigation.

### Cost gate

Before an API:

1. Record rewritten-tree p50/p95 pathfinding time for 1, 10, 50, 100, and 250 same-profile mobs chasing one target
   in a loaded, obstructed region.
2. Compare ordinary A*, shared-field build plus sampling, and a waypoint/boid baseline.
3. Include block churn and moving targets; report field reuse, stale-discard, fallback, memory, and worst-tick
   counts.
4. Require a material p95 server-tick win at the intended swarm size with no regression below the crossover.
5. Require paths/steering to respect clearance and forbidden path types. “O(1) sample” alone is not correctness.

If waypoints plus local obstacle avoidance win, close the flow-field experiment. That outcome is consistent with
the current public SwarmFlyers history.

### Cards

| Card | Size | Depends on | Done when |
|---|---:|---|---|
| Same-target swarm benchmark | S | none | Ordinary A*, waypoint/boid, and reverse-field costs and crossover are recorded on fixed fixtures. |
| Bounded synchronous field prototype | M | benchmark workload | One movement profile builds deterministic costs/steering with clearance and strict cell/memory caps; no public API. |
| Immutable section capture | M | prototype shows a win | Workers read only captured `Arc<Chunk>` data; stale results never install. |
| Per-section generations | M | global revision discards too often | Writes invalidate only fields that captured the changed sections. |
| Server-tick scheduler and deterministic publication | M | immutable capture | Fixed request and activation order; ordinary navigation is the fallback. |
| Native `GoalContext::move_shared` | S | scheduler and proven win | One native entity part shares fields without persistent handles. |
| Lua `GoalCtx:move_shared` action | S | native API used successfully | Bounded declaration/action conversion, 10-unit action cost, and no Lua-owned field lifecycle. |
| Additional movement profile | M each | first profile | Ground, flying, or swimming semantics are implemented and benchmarked separately. |

Recommended order: benchmark, synchronous prototype, then stop unless the result justifies the rest.

### Open questions for the owner

- Is the concrete workload ground parasites, flying parasites, swimmers, or several profiles?
- How many mobs actually share one target at p50/p95, and how quickly does that target move?
- Is exact vanilla path selection required, or is visibly different but safe swarm steering acceptable behind the
  mod's opt-in?
- Should repulsion mean “find paths away from this target” or only local boid separation? They are different
  systems.
- What is the acceptable fallback when chunks are unloaded, a positional path-type hook is active, or the field is
  stale?
- Is waypoint/boid steering acceptable if it outperforms a field and produces better motion?

### Proposed replacement issue text

> **AI performance: benchmark opt-in shared navigation for same-target swarms**
>
> Horizon already implements vanilla ground, wall-climber, water, flying, and amphibious navigation and exposes
> `move_to` to native and Lua goals. Do not add `horizon.find_path` or per-call movement capability flags.
>
> First benchmark ordinary A*, waypoint/boid steering, and one bounded reverse-cost field for a concrete same-target
> swarm workload. Include moving targets, block churn, memory, stale results, and p95 tick cost. If a field wins,
> prototype one movement profile behind an opt-in native entity part, with immutable loaded-section capture,
> deterministic tick-boundary publication, strict memory/cell caps, and ordinary navigation fallback. Add a Lua
> `GoalCtx:move_shared` action only after the native path is proven. Vanilla mobs remain unchanged.

## Recommended cross-issue order

1. #58's XS contract test/example; otherwise consider #58 covered.
2. #59's `LevelRef::heights` API and consuming-mod sample.
3. Profile the real mod after those two changes.
4. Add the native random-position wrapper only if the standoff goal moves to native Rust.
5. Run #60's swarm benchmark.
6. Build shared navigation infrastructure only if the benchmark clears its gate.

This order reuses current vanilla-equivalent primitives first, keeps Lua's hot path bounded, and avoids building a
snapshot/cache system for workloads the current tree already handles.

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

Mod practice:

- [SmartBrainLib](https://github.com/Tslat/SmartBrainLib) and its
  [entity/sensor guide](https://github.com/Tslat/SmartBrainLib/wiki/Making-an-Entity-With-SmartBrainLib):
  sensors populate memories; behaviors consume them. Its
  [`MoveToWalkTarget`](https://github.com/Tslat/SmartBrainLib/blob/deb015003801ee6bc4de02b0e936e5abd124f93d/common/src/main/java/net/tslat/smartbrainlib/api/core/behaviour/custom/move/MoveToWalkTarget.java)
  delegates to Minecraft navigation.
- [Baritone features and pathing method](https://github.com/cabaletta/baritone/blob/master/FEATURES.md) and
  [A* implementation](https://github.com/cabaletta/baritone/blob/1.19.4/src/main/java/baritone/pathing/calc/AStarPathFinder.java):
  simplified chunk caching, bounded/segmented A*, and loaded-boundary handling.
- [Carpet PvP](https://github.com/AndrewCTF/Carpet-PvP/) and its
  [bot documentation](https://github.com/AndrewCTF/Carpet-PvP/blob/main/docs/Bots.md): a specialized Minecraft
  implementation that switches same-target cohorts from budgeted individual A* to a shared flow field.
- [SwarmFlyers](https://github.com/anobss/SwarmFlyers) and its
  [published version history](https://modrinth.com/mod/swarm-flyers): a relevant server-side boid project whose
  public description says flow-field pathfinding was replaced by waypoints.
