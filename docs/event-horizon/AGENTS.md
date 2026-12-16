# Agents on Event Horizon

Read [DIRECTION.md](DIRECTION.md) first. [Tracking](tracking.md) says where work
belongs and which branches are active. This page is only the short rules.

## Build

- The fork's game is `event-horizon`, not `horizon-game` (the platform's `horizon-client`) or
  `horizon-official`. `cargo eh` builds the game and `horizon-ctl`; `cargo eh-check` checks them.
  [building.md](building.md) has the other programs, profiles and the run command.
- Run `target/fast/event-horizon` through `horizon-ctl --game` instead of copying it under another
  name. Its build script writes the built-in packages into `target/fast/horizon-native-mods/`.

## Do

- Start with a blocked mod, an owner-requested playtest or a reproducible maintenance problem.
- Claim one unblocked Linear ticket (`In Progress` + `git worktree` named with `EVE-<id>`) before editing, and build against its contract when working in parallel; see [tracking.md](tracking.md#claiming-items-and-working-in-parallel).
- Prefer the smallest change: Lua in the mod → Event Horizon host verb → Rust goal/part
  named from Lua. See [rust-or-lua.md](rust-or-lua.md).
- Keep player-facing Lua docs short and example-driven (tModLoader wiki / Example Mod
  style: one concept, running code, how to see it in game).
- After a needed `mod_api` change, regenerate bindings as in [sync.md](sync.md). Regeneration
  follows the change; it does not choose the change.
- Follow the root [AGENTS.md](../../AGENTS.md) for checks, tracking and commit attribution. Hand code work off as a
  pull request: push the branch and open it with `gh pr create` rather than leaving a local commit; PRs are
  easier to review. A docs-only change or a design session needs no PR; its issue stays in Proposals until implementation is ready.

## Do not

- Depend on **horizon-modkit** (`@modkit`, modkit docs as truth). That path is obsolete;
  Event Horizon's Lua host is the authoring surface.
- Add features or docs that **entrench a separate Lua storefront** (`.hlua` / `lua-mods/`
  as the long-term player story). Target is one Mods list and `.hmod`; see
  [packaging.md](packaging.md).
- Treat [examples](https://github.com/nihilitymeta/horizon-lua-examples) as a replacement for
  the real mod when working on Parasite behaviour; use the relevant
  [Parasite feature branch](https://github.com/nihilitymeta/horizon-parasite-mod/branches).
  (Owner-directed feature tests in `horizon-lua-examples` can still surface valid engine
  blockers.)
- Write process docs that say **never rewrite**, **never audit**, or **generate / bind the
  next verb** ahead of a real ask. Those patterns are forbidden; see DIRECTION.
- Expand emitted hooks or add new hostcall families (**binder freeze**, `EVE-59`) unless a
  filed "blocked by missing verb" issue from the parasite port (`EVE-9`) or an
  owner-directed feature test in `horizon-lua-examples` cites a script path; skipped
  hot-path lines in `hooks_coverage.txt` are not a work queue.
- Open PRs to "optimize Lua goals for swarms" (`EVE-58`, `EVE-27`). Keep Lua goals for a
  small number of decision/behavior picks per mob; move crowd/swarm ticks into Rust goals
  registered or named from Lua.
- Open issue trees from open-ended audits or “hook coverage” drives.
- Grow `research/` into a roadmap, or implement a design note without a parasite (or
  owner) ask.
- Edit upstream-owned hot paths when an Event Horizon-local verb or built-in package
  would do.

## When unsure

State your interpretation in the PR and point to the script, playtest or failing workflow.
