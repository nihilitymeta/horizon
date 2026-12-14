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
4. **Hand off cleanly:**
   - Run `python3 tools/pr_ready.py --base origin/main` in your worktree, then push the branch and open a pull
     request (`gh pr create`) with the check block. **A PR is the handoff**: it is easier to review than a bare
     commit or an unlinked branch. Move the Linear issue to **`In Review`** (or **`Done`** once merged) and
     attach the PR plus the observed check output.

## Migrated GitHub backlog

These GitHub issues now point to Linear. When Linear says an issue is parked,
do not start it without new demand from a real mod or the owner.

| GitHub | Linear | Scope |
|---|---|---|
| [#39](https://github.com/nihilitymeta/horizon/issues/39) | [EVE-21](https://linear.app/eventhorizonlua/issue/EVE-21) | Custom mob behavior |
| [#60](https://github.com/nihilitymeta/horizon/issues/60) | [EVE-24](https://linear.app/eventhorizonlua/issue/EVE-24) | 3D navigation and shared flow fields |
| [#63](https://github.com/nihilitymeta/horizon/issues/63) | [EVE-25](https://linear.app/eventhorizonlua/issue/EVE-25) | Mod-to-mod events |
| [#70](https://github.com/nihilitymeta/horizon/issues/70) | [EVE-27](https://linear.app/eventhorizonlua/issue/EVE-27) | Lua goal performance in crowds, parked; measurements retained |
| [#89](https://github.com/nihilitymeta/horizon/issues/89) | [EVE-7](https://linear.app/eventhorizonlua/issue/EVE-7) | Hit zones and per-limb hitboxes, parked |
| [#104](https://github.com/nihilitymeta/horizon/issues/104) | [EVE-42](https://linear.app/eventhorizonlua/issue/EVE-42) | Lua-backed inventory storage, parked |
| [#106](https://github.com/nihilitymeta/horizon/issues/106) | [EVE-20](https://linear.app/eventhorizonlua/issue/EVE-20) | Custom models, size and behavior primitives |
| [#107](https://github.com/nihilitymeta/horizon/issues/107) | [EVE-5](https://linear.app/eventhorizonlua/issue/EVE-5) | AI spatial-query tracker, parked |
| [#108](https://github.com/nihilitymeta/horizon/issues/108) | [EVE-6](https://linear.app/eventhorizonlua/issue/EVE-6) | Lua-goal tracker, parked |
| [#124](https://github.com/nihilitymeta/horizon/issues/124) | [EVE-50](https://linear.app/eventhorizonlua/issue/EVE-50) | Remaining selective and target-goal replacement controls; the boolean `replace_goals` exists |
| [#125](https://github.com/nihilitymeta/horizon/issues/125) | [EVE-51](https://linear.app/eventhorizonlua/issue/EVE-51) | Hit-part entity data |
| [#126](https://github.com/nihilitymeta/horizon/issues/126) | [EVE-52](https://linear.app/eventhorizonlua/issue/EVE-52) | Hit-zone segment resolution |
| [#175](https://github.com/nihilitymeta/horizon/issues/175) | [EVE-104](https://linear.app/eventhorizonlua/issue/EVE-104) | Fix rustfmt checks |
| [#176](https://github.com/nihilitymeta/horizon/issues/176) | [EVE-105](https://linear.app/eventhorizonlua/issue/EVE-105) | Check launcher assets against the release workflow |
| [#177](https://github.com/nihilitymeta/horizon/issues/177) | [EVE-107](https://linear.app/eventhorizonlua/issue/EVE-107) | Fix the declared-screen Clippy warning |
| [#178](https://github.com/nihilitymeta/horizon/issues/178) | [EVE-106](https://linear.app/eventhorizonlua/issue/EVE-106) | Refresh the mod registry lockfile |
| [#183](https://github.com/nihilitymeta/horizon/issues/183) | [EVE-110](https://linear.app/eventhorizonlua/issue/EVE-110) | Preserve executable permissions in Linux release archives |

GitHub #69 maps to EVE-26 and #105 maps to EVE-19. Both are closed as not
planned. Their explanations on GitHub retain the conditions for reconsidering them.