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
(`horizon.on`, handles, parts, powers, packages under `lua-mods/`). New work must not
depend on `@modkit`, `depends = ["horizon_modkit …"]`, or modkit docs as the source of
truth.

Old parasite branches and the modkit repo may still say otherwise. That is migration
debt, not the current design.

## Product shape we steer toward

1. **One player-facing mods story.** Players should not need a second “Lua mods”
   universe to understand the game. Long term: Lua mods show up in the same Mods UI as
   other mods, without a parallel consumer format unless something concrete still
   needs it.
2. **`.hlua` is not sacred.** It existed so a separate Lua menu would not look like
   broken `.hmod`s. If Lua stops having its own menu identity, prefer converging on the
   shared package story. Keep folders / `--lua-mod` for development either way.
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
  progress; do rewrite when the current shape fights the direction above.
- **“Never audit.”** Targeted audits are fine (security before others run untrusted
  mods; one concrete failure). Open-ended coverage or security sweeps that mint issue
  trees are not a backlog generator.
- **“Generate the next verb” / “bind everything before authors ask.”** Codegen exists to
  keep bindings honest after a needed `mod_api` change. It is not a roadmap. Coverage
  percentages are not goals.
- **Design epics without a parasite owner asking.** Proposal notes may exist; they are
  not commitments and must not drive PRs by themselves.

Short agent rules: [AGENTS.md](AGENTS.md).

## Docs: what stays, what changes

| Doc | Role |
|---|---|
| [DIRECTION.md](DIRECTION.md) (this file) | Process and product direction |
| [AGENTS.md](AGENTS.md) | Short rules for agents on this fork |
| [lua-modding.md](lua-modding.md) | Package/runtime reference (facts from code) |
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

1. **Docs and process (this change)** — DIRECTION + AGENTS replace “never rewrite /
   never audit / generate verbs” culture; mark modkit obsolete; treat design notes as
   proposals.
2. **Packaging decision** — Confirm whether Lua keeps `.hlua` + a distinct menu row, or
   converges into the shared Mods UI / package story. Implement only after that call;
   do not invent a third format while deciding.
3. **Parasite off modkit** — Port active parasite branches to Event Horizon’s Lua API
   (`lua-mod.toml` / current `horizon.*` surface) with no `@modkit`. Engine work is
   whatever that port still cannot express.
4. **Demand-driven host verbs** — From the ported branch: one blocked behaviour → one
   smallest verb or Rust goal. Prefer replace/name native goals over heavy per-tick Lua
   when swarms show up.
5. **Shrink fork surface** — Prefer Event Horizon crates and built-in packages over
   edits in upstream-owned gameplay files when both can solve the need.

## Success check

Direction is working when:

- a parasite branch runs on Event Horizon without modkit;
- new PRs cite a concrete blocked script or playtest, not a coverage gap;
- agent-written docs do not reintroduce the forbidden patterns above;
- players are not taught two unrelated “kinds of mod” without a reason that still holds.
