# Developing for Event Horizon

[Direction](DIRECTION.md) · [Lua API](lua-modding.md#the-lua-api) · [UI](screens.md) · [Build](building.md) · [All guides](../README.md)

| Repository | What to work on |
|---|---|
| **Event Horizon** (this repository, `main`) | The game, Luau host, developer tools and engine features. |
| [Lua examples](https://github.com/nihilitymeta/horizon-lua-examples) | Standalone mods to copy and experiment with. |
| [Parasite](https://github.com/nihilitymeta/horizon-parasite-mod/branches) | Actual mod development. Check out the feature branch for your task; `main` is intentionally empty for now. |

The two mod repositories require organization access. The game supplies `horizon`;
you don't need a separate Lua installation, native mod SDK or launcher build.

## Try one change

Follow the [first edit walkthrough](https://github.com/nihilitymeta/horizon-lua-examples#make-your-first-edit)
or start with your own [manifest](lua-modding.md#the-manifest). From the engine checkout,
check a mod folder without starting the game (replace the path with yours):

```sh
cargo run --locked --profile fast -p event-horizon-lua-check -- check ../horizon-lua-examples/loot-drops
```

Use `--dev-mod PATH` for [in-game development](dev-tools.md), then [package a `.hmod`](packaging.md).

## Pick your area

| Task | Start here |
|---|---|
| Turn a sketch into a screen | [Screens](screens.md): hand-author the layout, drive it from Lua and test it in the game. |
| Give mobs tactical decisions | [Vertical sight](https://github.com/nihilitymeta/horizon-lua-examples/tree/main/vertical-sight) shows height and visibility queries. Keep scoring in Lua; avoid a script loop over every mob every tick. |
| Work on group movement | [Navigation](../../crates/horizon-navigation/src/lib.rs) holds profiles, section graphs, corridors and steering. [Herd behaviour](../../crates/horizon-client/src/mobs/herd.rs) shows game integration. [Planner research](research/design-ai-spatial-queries.md) includes ideas beyond today's API. |
| Change the Lua host | [Lua runtime](../../crates/event-horizon-lua/src/), [headless checker](../../crates/event-horizon-lua-check/), [Rust or Lua](rust-or-lua.md). Start with the script or playtest that fails. |
| Build the game | `cargo eh-check` checks it; `cargo eh` builds it. [Building](building.md) covers resources and running. [Game entry](../../crates/event-horizon/src/main.rs) registers Lua and the optional [developer tools](../../crates/event-horizon-dev-tools/). |

## Reading the rest of the repository

The `horizon-*` crates are shared engine and platform code. A crate being present doesn't mean
the game starts it. `horizon-official` is a different executable. The `horizon-extras` feature
currently also controls access to Mods, so disabling it wholesale is not a way to trim the game.
The launcher is a separate workspace. Release archives call the **Event Horizon** game `horizon-client`.

[Direction](DIRECTION.md) sets priorities. [Tracking](tracking.md) maps issue numbers
and names the active branches. [Contributing](../../CONTRIBUTING.md) covers local checks.
Use the [engine index](../engine/README.md) for a specific subsystem and [sync](sync.md) when maintaining the fork.
