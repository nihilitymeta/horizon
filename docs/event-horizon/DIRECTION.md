# Event Horizon direction

This is the steering doc for Lua modding on this fork. If another Event Horizon doc
disagrees with this one about process or product shape, this one wins.

*Last set: 2026-12-06.*

## What we are building

Event Horizon is Horizon plus a first-class **Lua (Luau) modding host**. The proof that
the host is good enough is not binder coverage or design notes. It is that
[horizon-parasite-mod](https://github.com/nihilitymeta/horizon-parasite-mod) can ship real
behaviour on it.

Treat parasite **feature branches** (`basic-senses`, `smart-wandering`,
`animal-ecology-rework`, and whatever replaces them) as the latest demand signal.
`main` there may lag; that is how that project works. Do not invent engine API from
guesswork about a future merge.

## What is obsolete

**horizon-modkit is not the authoring path anymore.** Classes, helpers and shapes that
used to live in modkit were reworked into Event Horizon's own Lua surface
(`horizon.on`, handles, parts, powers). New work must not depend on `@modkit`,
`depends = ["horizon_modkit …"]`, or modkit docs as the source of truth.

Old parasite branches and the modkit repo may still say otherwise. That is migration
debt, not the current design.

**A separate Lua install identity is also obsolete as a product goal.** Shipping via
`lua-mods/`, `.hlua`, and Lua-only Mods screen rows was a temporary shape. The current
shape is one Mods list and `.hmod` packages — see [packaging.md](packaging.md) and
[lua-modding.md](lua-modding.md). The old shapes remain a compatibility read path only.

## Product shape (decided)

1. **One player-facing mods story.** Lua is how some mods run, not a second kind of
   install. Same Mods UI, same `.hmod` family, same enable toggles. Migration:
   [packaging.md](packaging.md).
2. **Drop `.hlua` and `lua-mods/` as the long-term storefront.** Dev folders and reload
   can remain; players should not learn a parallel archive or folder.
3. **Rust provides verbs. Lua composes them.** Hot paths (swarm AI, rendering, new
   registries) stay in Rust. Rules, numbers, and occasional decisions stay in Lua.
   Detail: [rust-or-lua.md](rust-or-lua.md).
4. **API grows from a blocked mod slice**, not from coverage tables, audits, or
   “generate the next verb.”

## How work is chosen

Ask, in order:

1. Does a parasite branch (or another real mod) fail without this?
2. Is the smallest fix a Lua change, a modkit-free rewrite of mod code, an Event Horizon
   host verb, or a Rust goal/part named from Lua?
3. Does it deepen fork edits in upstream-owned tick/AI files? Prefer an Event Horizon
   local verb or built-in goal when that avoids sync tax.

If (1) is no, do not build it. File nothing “for later completeness.”

## What agents and contributors must not do

These patterns produced binder factories and design piles. They are forbidden in new
docs and new work:

- **“Never rewrite.”** Rewrites are allowed when they remove a parallel system, cut
  fork surface, or make the parasite path simpler. Do not rewrite for the feeling of
  progress; do rewrite when the current shape fights the direction above. Converging
  Lua into `.hmod` / one Mods UI is an allowed rewrite.
- **“Never audit.”** Targeted audits are fine (security before others run untrusted
  mods; one concrete failure). Open-ended coverage or security sweeps that mint issue
  trees are not a backlog generator.
- **“Generate the next verb” / “bind everything before authors ask.”** Codegen exists to
  keep bindings honest after a needed `mod_api` change. It is not a roadmap. Coverage
  percentages are not goals.
  - **Binder / hook freeze (`EVE-59`):** Growth of emitted hooks and new hostcall
    families is **frozen** unless a filed "blocked by missing verb" issue from the
    parasite port (`EVE-9`) cites a concrete script file path. Skipped hot-path entries
    in `hooks_coverage.txt` ("needs measurement") stay skipped and are not a work queue.
- **“Optimize Lua goals for swarms.”** Lua goals (`horizon.entity_part` `goals = {...}`)
  are for a **small number** of decision or behavior picks per mob, not per-tick swarm
  loops across crowds. Dense mobs blow the shared goal budget even when handlers are
  nearly empty (`EVE-27`, measured at ~114 clumped cows). Crowds and swarms belong in
  **Rust goals** registered or named from Lua; do **not** open PRs optimizing the Lua
  goal path for 100-mob swarms unless a parasite branch is blocked *and* Rust goals are
  insufficient (`EVE-58`).
- **Design epics without a parasite owner asking.** Proposal notes may exist; they are
  not commitments and must not drive PRs by themselves.
- **New docs or features that teach a separate Lua storefront** (new `.hlua`-only tools,
  new Lua-only menu identity) once packaging work has started.

Short agent rules: [AGENTS.md](AGENTS.md).

## Docs: what stays, what changes

| Doc | Role |
|---|---|
| [DIRECTION.md](DIRECTION.md) (this file) | Process and product direction |
| [AGENTS.md](AGENTS.md) | Short rules for agents on this fork, including which binary to build (`event-horizon`, not `horizon-client`) |
| [packaging.md](packaging.md) | Decided one-Mods identity + migration phases |
| [lua-modding.md](lua-modding.md) | Runtime reference for **current** code (pre-migration facts) |
| [rust-or-lua.md](rust-or-lua.md) | Where a feature goes (Lua vs Rust) |
| [lua-samples/](lua-samples/) | Engine samples/tests only — not the real mod |
| [sync.md](sync.md) | How to take upstream; ops, not product |
| [dev-tools.md](dev-tools.md) | Dev commands and reload |
| `design-*.md` | Proposals only; not the roadmap |

**Author-facing Lua docs and examples** (when written or moved) follow the spirit of the
[tModLoader Example Mod / wiki](https://github.com/tModLoader/tModLoader/wiki): one
concept per page, short, with copy-paste code that runs, and “how to see it in game.”
Prefer that style over agent process essays. Put polished guides where mod authors
look; do not grow speculative design notes instead.

## Near-term workstreams

Ordered so each unlocks the next without guessing the parasite lead’s design:

1. **Docs and process** — DIRECTION + AGENTS; forbid binder/audit culture; mark modkit
   obsolete; design notes as proposals.
2. **Packaging migration** — Implement [packaging.md](packaging.md): `.hmod` + one Mods
   UI; retire `.hlua` / `lua-mods/` as the player story (phased dual-read ok).
3. **Parasite off modkit** — Port active parasite branches to Event Horizon’s `horizon.*`
   API **and** the shared `.hmod` manifest, with no `@modkit`.
4. **Demand-driven host verbs** — From the ported branch: one blocked behaviour → one
   smallest verb or Rust goal. Prefer replace/name native goals over heavy per-tick Lua
   when swarms show up.
5. **Shrink fork surface** — Prefer Event Horizon crates and built-in packages over
   edits in upstream-owned gameplay files when both can solve the need.

## Success check

Direction is working when:

- a parasite branch runs on Event Horizon without modkit, as a normal `.hmod`;
- players use one Mods list (no separate Lua install identity);
- new PRs cite a concrete blocked script or playtest, not a coverage gap;
- agent-written docs do not reintroduce the forbidden patterns above.
