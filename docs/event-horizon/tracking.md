# Tracking work

Linear is the development backlog. Use GitHub Issues for public bug reports
and modding requests that need discussion before becoming tracked work.
If a GitHub issue is accepted into the backlog, link both tickets and use Linear
for state, priority and implementation details.

| Resource | Use |
|---|---|
| [EVE backlog](https://linear.app/eventhorizonlua/team/EVE/all) | Claimable work, blockers, priorities and implementation notes |
| [GitHub Issues](https://github.com/nihilitymeta/horizon/issues) | Public reports and requests; check the linked Linear ticket before starting |
| [Event Horizon](https://github.com/nihilitymeta/horizon/tree/main) | Engine code, on `main`. The former `engine-work` branch was renamed; archived reports still use the old name. |
| [Parasite](https://github.com/nihilitymeta/horizon-parasite-mod/branches) | The actual mod, on its feature branches. `main` is intentionally empty. |
| [Lua examples](https://github.com/nihilitymeta/horizon-lua-examples) | Standalone learning mods and the Event Horizon Example Mod |

Claim work from Linear, not by picking the largest technical document. Include
the `EVE-` ID in the branch, commit or pull request title. A public GitHub issue
without an EVE link may still need triage.

## Claiming items and working in parallel

1. **Check status and blockers before claiming:**
   - Pick an unassigned or ready `Todo` ticket in **`Event Horizon Roadmap`** (`EVE`, or unblocked `Backlog` items when asked) with no unresolved `blockedBy` relations.
   - Never claim issues in **`Event Horizon Proposals`** (design-session workspace until promoted to `Event Horizon Roadmap` as `Todo`), or issues marked parked/canceled on the ticket itself.
   - Check `EVE-59` ([DIRECTION.md](DIRECTION.md)): tickets adding new emitted hooks or hostcall families still require a filed blocker citing a concrete script path (from the real mod or an owner-directed feature test in `horizon-lua-examples`).
2. **Claim atomically before editing code:**
   - Set the issue status to **`In Progress`** and assign it (or post a short claim comment naming your worktree/branch and agent handle when sharing an account) so two agents never pick up the same `EVE-` ID.
   - Create an isolated branch and `git worktree` named with the ticket ID (for example `git worktree add ../horizon-eve-115 -b eve-115-nano-editor`).
3. **Build against shared contracts, not sibling PRs:**
   - Decoupled issues (such as the `EVE-114` wetware tracks) define an **Expected Contract** and an independent **Done when** check. Build strictly against the contract and verify with unit tests, `horizon-ctl`, or mocks/fallbacks without waiting for sibling tickets to merge or editing files owned by a sibling issue.
   - Isolate every game/launcher run (`mktemp -d` for `HORIZON_HOME`, `--game-dir`, `--offscreen`, per [AGENTS.md](../../AGENTS.md)) so concurrent agents never collide on state, ports, or screens.
   - Keep edits to upstream-owned files minimal and recorded in [sync.md](sync.md#edits-to-upstream-owned-files) to avoid merge conflicts across parallel branches.
4. **Hand off cleanly** (code work; a docs-only change or a design session needs no PR, so commit and push the branch; its issue stays in Proposals, `In Progress` while the design is worked, until it is promoted to the Roadmap):
   - Run `python3 tools/pr_ready.py --base origin/main` in your worktree, then push the branch and open a pull
     request (`gh pr create`) with the check block. **A PR is the handoff**: it is easier to review than a bare
     commit or an unlinked branch. Move the Linear issue to **`In Review`** (or **`Done`** once merged) and
     attach the PR plus the observed check output.

## Migrated GitHub backlog

These GitHub issues now point to Linear. When Linear says an issue is parked,
do not start it without new demand from a real mod or the owner.

| GitHub | Linear | Scope |
|---|---|---|
| [#39](https://github.com/nihilitymeta/horizon/issues/39) | [EVE-145](https://linear.app/eventhorizonlua/issue/EVE-145) | Injury-driven mob behavior (replaces EVE-21, archived), in Proposals |
| [#60](https://github.com/nihilitymeta/horizon/issues/60) | [EVE-160](https://linear.app/eventhorizonlua/issue/EVE-160) | Shared flow fields and 3D volumes (phase 4), in Proposals. Replaces EVE-24 (canceled). Other #60 tracks: [EVE-161](https://linear.app/eventhorizonlua/issue/EVE-161), [EVE-162](https://linear.app/eventhorizonlua/issue/EVE-162), [EVE-163](https://linear.app/eventhorizonlua/issue/EVE-163); design in [EVE-159](https://linear.app/eventhorizonlua/issue/EVE-159) (trait sets, slices EVE-164 to EVE-169) |
| [#63](https://github.com/nihilitymeta/horizon/issues/63) | [EVE-25](https://linear.app/eventhorizonlua/issue/EVE-25) | Mod-to-mod events |
| [#89](https://github.com/nihilitymeta/horizon/issues/89) | [EVE-7](https://linear.app/eventhorizonlua/issue/EVE-7) | Hit zones and per-limb hitboxes, in a design session (Proposals) |
| [#107](https://github.com/nihilitymeta/horizon/issues/107) | [EVE-5](https://linear.app/eventhorizonlua/issue/EVE-5) | AI spatial-query tracker, design session done 2026-12-15 (Proposals) |
| [#125](https://github.com/nihilitymeta/horizon/issues/125) | [EVE-51](https://linear.app/eventhorizonlua/issue/EVE-51) | Hit-part entity data |
| [#126](https://github.com/nihilitymeta/horizon/issues/126) | [EVE-52](https://linear.app/eventhorizonlua/issue/EVE-52) | Hit-zone segment resolution |
| [#175](https://github.com/nihilitymeta/horizon/issues/175) | [EVE-104](https://linear.app/eventhorizonlua/issue/EVE-104) | Fix rustfmt checks |
| [#176](https://github.com/nihilitymeta/horizon/issues/176) | [EVE-105](https://linear.app/eventhorizonlua/issue/EVE-105) | Check launcher assets against the release workflow |
| [#177](https://github.com/nihilitymeta/horizon/issues/177) | [EVE-107](https://linear.app/eventhorizonlua/issue/EVE-107) | Fix the declared-screen Clippy warning |
| [#178](https://github.com/nihilitymeta/horizon/issues/178) | [EVE-106](https://linear.app/eventhorizonlua/issue/EVE-106) | Refresh the mod registry lockfile |
| [#183](https://github.com/nihilitymeta/horizon/issues/183) | [EVE-110](https://linear.app/eventhorizonlua/issue/EVE-110) | Preserve executable permissions in Linux release archives |

GitHub #69 maps to EVE-26 and #105 maps to EVE-19. Both are closed as not
planned. Their explanations on GitHub retain the conditions for reconsidering them.

GitHub #70, #104, #106, #108 and #124 map to EVE-27, EVE-42, EVE-20, EVE-6 and EVE-50, which
were canceled on 2026-12-15 (not planned). EVE-27 keeps its measurements in its description.
GitHub #58 and #59 map to EVE-22 and EVE-23, also canceled on 2026-12-15: existing API covers them
(`design-ai-spatial-queries.md`).