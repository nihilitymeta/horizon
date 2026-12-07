# Agents on Event Horizon

Read [DIRECTION.md](DIRECTION.md) first. This page is the short rules **and** how to
build/check on this fork.

## Build & check (read this before compiling the game)

Event Horizon’s game executable is **not** upstream’s `horizon-client` /
`horizon-game` binary. Those omit the Lua host. Building them for Lua work is a
wasted compile.

| Goal | Use |
|---|---|
| Check a Lua mod (usual case) | `cargo run -p event-horizon-lua-check -- check path/to/mod` — headless host load + lint; no game binary |
| Host / convert / gen unit tests | `cargo test -p event-horizon-lua --lib` (and `-p event-horizon-lua-convert`, `-p event-horizon-lua-gen`, `-p event-horizon-lua-check` as needed) |
| Run the Event Horizon game | `cargo build --profile fast -p event-horizon -p horizon-client-lib` → `target/fast/event-horizon` (and `horizon-ctl` from `horizon-client-lib`). The build also writes `target/fast/horizon-native-mods/event_horizon_lua/` |
| Drive that game with ctl | `horizon-ctl … launch --game target/fast/event-horizon …` (ctl’s default sibling name is still `horizon-client`; pass `--game`) |
| Dev tools in-game | same `event-horizon` binary with `--dev-tools` or `HORIZON_DEV_TOOLS=1` — see [dev-tools.md](dev-tools.md) |

**Do not** for Lua / Event Horizon work:

- `cargo build -p horizon-client` or `-p horizon-game` “to test Lua”
- Treat root [AGENTS.md](../../AGENTS.md) “compile `horizon-client`” / `horizon-ctl` recipes as the Event Horizon path — those are upstream platform defaults

Releases ship the `event-horizon` package **renamed** to `horizon-client` for the
launcher ([releases.md](releases.md)). Locally the Cargo bin name is `event-horizon`.

## Do

- Work from a **blocked need** in [horizon-parasite-mod](https://github.com/nihilitymeta/horizon-parasite-mod)
  feature branches (or another real mod), not from coverage files or design proposals alone.
- Prefer the smallest change: Lua in the mod → Event Horizon host verb → Rust goal/part
  named from Lua. See [rust-or-lua.md](rust-or-lua.md).
- Keep player-facing Lua docs short and example-driven (tModLoader wiki / Example Mod
  style: one concept, running code, how to see it in game).
- After a needed `mod_api` change, regenerate bindings as in [sync.md](sync.md). Regeneration
  follows the change; it does not choose the change.
- Mark what you post with `🤖 Agent:` per the root [AGENTS.md](../../AGENTS.md).

## Do not

- Depend on **horizon-modkit** (`@modkit`, modkit docs as truth). That path is obsolete;
  Event Horizon's Lua host is the authoring surface.
- Add features or docs that **entrench a separate Lua storefront** (`.hlua` / `lua-mods/`
  as the long-term player story). Target is one Mods list and `.hmod`; see
  [packaging.md](packaging.md).
- Treat engine `lua-samples/` as the real mod. They are samples/tests.
- Write process docs that say **never rewrite**, **never audit**, or **generate / bind the
  next verb** ahead of a real ask. Those patterns are forbidden; see DIRECTION.
- Expand emitted hooks or add new hostcall families (**binder freeze**, `EVE-59`) unless a
  filed "blocked by missing verb" issue from the parasite port (`EVE-9`) cites a script
  path; skipped hot-path lines in `hooks_coverage.txt` are not a work queue.
- Open PRs to "optimize Lua goals for swarms" (`EVE-58`, `EVE-27`). Keep Lua goals for a
  small number of decision/behavior picks per mob; move crowd/swarm ticks into Rust goals
  registered or named from Lua.
- Open issue trees from open-ended audits or “hook coverage” drives.
- Grow `design-*.md` into a roadmap, or implement a design note without a parasite (or
  owner) ask.
- Edit upstream-owned hot paths when an Event Horizon-local verb or built-in package
  would do.

## When unsure

Take the reading that finishes the blocked slice, say which reading you took in the PR,
and point at the parasite file or playtest that needed it.
