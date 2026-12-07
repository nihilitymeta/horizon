# Agents on Event Horizon

Read [DIRECTION.md](DIRECTION.md) first. This page is only the short rules.

## Build

- The fork's game is `event-horizon`, not `horizon-game` (the platform's `horizon-client`) or
  `horizon-official`. `cargo eh` builds the game and `horizon-ctl`; `cargo eh-check` checks them.
  [building.md](building.md) has the other programs, profiles and the run command.
- Run `target/fast/event-horizon` through `horizon-ctl --game` instead of copying it under another
  name. Its build script writes the built-in packages into `target/fast/horizon-native-mods/`.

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
