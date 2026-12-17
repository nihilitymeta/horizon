# Event Horizon direction

**Give our developers a Lua API they can use to make mods, and build modern game
features they can control through that API.** A mod author should be able to change
a screen, tune an encounter or choose how a group moves without rebuilding the game.

This page decides product direction and process when other docs disagree.
[Start here](docs/event-horizon/README.md) for working examples and [Lua modding](docs/event-horizon/lua-modding.md) for the current API.

## What we are building

- **One mod system.** Sandboxed Luau runs in the game. Ship `.hmod` packages in one Mods
  list. Use folders and `--dev-mod` for iteration. `@modkit` is obsolete; `.hlua` and
  `lua-mods/` are legacy compatibility paths, not new distribution targets.
- **UI from sketches.** Use Figma, Penpot or a screenshot to communicate layout,
  visual hierarchy and interactions. [Build the screen](docs/event-horizon/screens.md) with existing widgets
  and Lua. Judge it in the game at different sizes. Matching the intent matters more
  than matching pixels. Design-file import and conversion are out of scope.
- **Modern mob movement.** Keep vanilla behaviour as the default. Build on the existing
  Rust navigation profiles, section graphs and herd steering for opt-in movement.
  Test shared flow fields for crowds heading to the same destination. Compare sparse
  voxel octrees with the existing graph for flying or swimming through large open
  spaces. These are candidate implementations, not Lua APIs. See [Design document: AI spatial queries and navigation after the rewrite](https://linear.app/eventhorizonlua/document/design-document-ai-spatial-queries-and-navigation-after-the-rewrite-8e0e9a36bc4e) (Linear).

## Rust or Lua

Lua describes **what** the mod wants. Rust owns **how** the game performs it within
its time and memory limits. Data files describe content and layouts.

| Example | Mod author | Rust |
|---|---|---|
| Inventory panel | Declare widgets, supply values, validate the chosen action | Layout, rendering, input, network and permission checks |
| A brood converging on a target | Choose a target and movement policy when circumstances change | Share searches, invalidate stale routes after edits and steer each mob |

Don't expose an octree or ask scripts to visit every voxel. Don't require new Rust
for a different arrangement of existing widgets. Lua goals suit occasional decisions;
crowds exhaust the shared script budget even with nearly empty handlers (EVE-27,
EVE-58). See [Rust or Lua](docs/event-horizon/rust-or-lua.md) for measurements.

## How work is chosen

1. Start with a failing mod script, a concrete owner-requested playtest, or a reproducible
   problem building, using or maintaining the fork. Name the result someone should see.
   [Parasite](https://github.com/nihilitymeta/horizon-parasite-mod) feature branches are
   the source of truth for the actual mod. Its `main` is intentionally empty for now.
   Other real mods count too. The [examples](https://github.com/nihilitymeta/horizon-lua-examples)
   are for learning, not the Parasite codebase.
2. Try existing data and Lua first. If they fall short, show the smallest Lua example
   an author should be able to write. Prefer an Event Horizon built-in or local crate.
   Change shared code only where the engine must participate.
3. **Binder freeze (EVE-59):** a new emitted hook or hostcall family still requires a
   filed “blocked by missing verb” issue citing a concrete script path — either from
   the parasite port (EVE-9) or from an owner-directed feature test in
   [horizon-lua-examples](https://github.com/nihilitymeta/horizon-lua-examples). A
   playtest alone does not lift this restriction. Regenerate bindings only after a needed
   `mod_api` change. Coverage gaps are not a work queue.
5. Track the work in Linear. Follow the [tracking guide](docs/event-horizon/tracking.md) for the
   active branch and the public GitHub issue links. A GitHub issue on its own
   does not mean work is current.
6. Demonstrate the result. For UI, show the rendered screen and an interaction. For
   navigation, compare arrival, tick cost and memory with the baseline on the same
   world, including a route blocked mid-run. For an API change, include a runnable
   example and how to see it in game.

## Keeping the fork maintainable

Use the shared engine as the vanilla baseline. An inherited feature, workflow or
design note is not a commitment to extend it. Keep engine references available for
specialists and put the fork's author workflow first. Before removing anything,
check its callers, tests and build flags. Preserve vanilla parity tests. Prefer a
small integration point over renaming or deleting shared code at every sync.

Rewrites and focused audits are justified by a concrete problem. Avoid speculative
API expansion, issue trees from coverage reports and design documents without an
owner. Record shared edits and intentional removals in the [sync process](docs/event-horizon/sync.md).
