# Taking a new upstream version into Event Horizon

Event Horizon is a fork of the upstream project (`upstream/horizon`). It keeps its own crates
(the `event-horizon*` crates, listed in `tools/layers.json`) and makes a small number of edits to
files that upstream owns. A sync brings upstream's newer commits into a branch of this fork, keeps
those edits, regenerates what is generated from the mod API, and runs the checks.

Run the steps in order. Each command below exists in this tree; the script or crate it names is
the authority if the text and the code disagree.

## 1. What is pinned, and how to find it

No file records the upstream commit the fork is built on. The pin is the upstream commit that the
branch last merged, and git can give it back:

```sh
git fetch --no-tags --filter=blob:none <upstream URL> +refs/heads/main:refs/sync/upstream-main
git merge-base HEAD refs/sync/upstream-main
```

The upstream URL is the default in `tools/merge_base.py` (`HORIZON_UPSTREAM_URL` overrides it). The
second command prints the newest upstream commit that the branch contains. Before a sync it is the
pin; after a sync it is the new pin.

`tools/merge_base.py` defines a sync the same way: a merge in the branch whose second parent is a
commit of upstream main that the merge base does not have. The newest such parent is the sync's
upstream commit, and `sync_provenance` checks that it is an ancestor of upstream main. Full history
is required for that check, so `git rev-parse --is-shallow-repository` must print `false`.

A native mod names the revision it builds against in the `[native]` section of its
`horizon-mod.toml`: `game`, `horizon` and the exact `mixins` commit
([native-mod-source-revisions.md](../mod-api/native-mod-source-revisions.md)). That names the mod's
target, not the branch's pin.

## 2. Before you merge

1. Start from a clean tree on the branch you sync into. Make the sync on a branch of its own:
   `git switch -c sync-<name> <target branch>`.
2. List the fork's edits to files that upstream owns, so the merge can carry them over:
   ```sh
   git diff --name-only <pin> HEAD | grep -v '^crates/event-horizon'
   ```
   Each file in that list is a place where upstream's new version can conflict with the fork's
   edit. Keep the list; the sync's commit message and its PR body name them.
3. Read the fork's commits on those files: `git log --oneline <pin>..HEAD -- <file>`.

## 3. Merge upstream

```sh
python3 tools/fork_sync.py setup                       # once per clone: the `merge=ours` driver and .gitattributes block
git merge --no-ff --no-commit refs/sync/upstream-main
python3 tools/fork_sync.py resolve                     # keep our owned files, drop what the fork pruned
```

`--no-commit` matters: upstream adds files in folders the fork pruned, and those merge without a conflict, so
`resolve` has to run before the commit. Finish with `git commit` (the merge's first parent is the fork and its
second parent is upstream, which `tools/merge_base.py` needs).

**Fork-owned files** are listed in [tools/fork_owned.txt](../../tools/fork_owned.txt), one line each:

- `ours <file>`: a file the fork rewrote (see the list in `tools/fork_owned.txt`).
  The merge keeps our version and does not look at upstream's. When upstream changes one of them in a way the fork
  wants, copy that by hand.
- `prune <pattern>`: a path the fork removed (the roadmap, the modding book, upstream's release and CI-runner docs,
  design notes, ledgers, and so on). `resolve` removes it again if upstream changed it or added it.

Keep the list current. In the change that rewrites an upstream file, add an `ours` line; in the one that removes a
path, add a `prune` line; then run `python3 tools/fork_sync.py setup` and commit `.gitattributes` with it.
`python3 tools/fork_sync.py check` (also run by the Python tests) fails when the `.gitattributes` block or the list is
stale, and `python3 tools/fork_sync.py drift` lists upstream paths the fork lacks and no `prune` line names, which is
how a deletion nobody recorded shows up.

For each conflict that is left:

- **Upstream moved code the fork edited** (a large hunk whose side from the fork is the old code):
  take upstream's side, then port the fork's edit into the new place. Compare the fork's edit with
  its base, `git diff <base> <fork commit> -- <file>`, and apply it to upstream's copy by hand.
  Expect compile errors where the fork's enum matches miss upstream's new variants, and where
  upstream's new tests build structs without the fork's fields.
- **Upstream changed a line the fork also changed, in place**: keep both where the fork's change is
  still needed, and drop the fork's line only if upstream made the same change.
- **Language and JSON files that both sides changed**: this tree has no union scripts. Merge them by
  hand, then run the checks in section 6.

After the conflicts, run both of these and commit what they change:

- `python3 tools/fork_sync.py links --fix` unlinks relative links that now point at pruned pages.
- `python3 tools/fork_sync.py refs --fix` rewrites what upstream's new text says about itself: a link to its repository,
  site or chat becomes plain text, and an issue reference to its repository becomes `upstream/horizon#123`. Only the README names
  upstream. What it cannot rewrite it prints: the address of a service the code still calls, a test fixture. Rewrite it
  by hand, or list the file in `tools/fork_owned.txt` as `keep <path> # why` (the existing `keep` lines are the
  inventory of upstream hosts the code still names, to be replaced as the launcher is rebranded).

Record each conflict's disposition in `docs/event-horizon/sync-reports/<name>.md`, one line per file, as
`docs/event-horizon/sync-reports/c09.md` does: what upstream changed, what the fork kept, and what was left out and why.

After the merge, find the upstream changes it did not carry into the fork:

```sh
python3 tools/sync/dropped_upstream.py <merge commit> --markdown
```

The tool lists candidates, one row per upstream commit, and it can over-report when the fork
rewrote or moved code. Sort each commit by hand (`git show <commit>`, `git grep` at the merge) into
carried, rightly left out by the fork, or lost. Re-apply the lost ones. Its header says it compares
per file and by line, so a change that only removes or reorders lines can be missed.

## 4. Regenerate the Lua bindings

The Lua host's bindings are generated from the mod API. Regenerate them after any sync, and after any
change to a hook declaration.

1. **Export the surface.** `surface.json` is the mod API's export of the tree. Write it outside the
   tree, because it is not committed:
   ```sh
   cargo run -p horizon-mod-api-gen --bin horizon-stage -- surface . <scratch dir>/surface.json
   ```
   `horizon-stage surface ROOT OUT` reads the source tree at `ROOT` and writes only the export.
2. **If a hook was declared or changed**, fill the placeholder bodies first
   ([adding-a-hook.md](../mod-api/adding-a-hook.md)):
   ```sh
   cargo run -p xtask -- mod-api
   ```
3. **Get the hooks trait.** The trait is `mod_api_generated.rs`, written by the build script of
   `horizon-mod-vocab` into Cargo's `OUT_DIR`:
   ```sh
   cargo build -p horizon-mod-vocab
   find target -path '*/horizon-mod-vocab-*/out/mod_api_generated.rs'
   ```
   Use the file from the build you just made. If the search prints more than one path, use the most
   recently modified one.
4. **Generate.**
   ```sh
   cargo run -p event-horizon-lua-gen --release -- --surface <scratch dir>/surface.json --hooks-trait <path from step 3> --out crates/event-horizon-lua/src/generated --types crates/event-horizon-lua-convert/src/generated_types.rs
   ```
   Without `--lua-types`, the generator also writes `horizon.d.luau` and `.luaurc.example` to
   `crates/event-horizon-lua/lua-types`. Pass `--lua-types DIR` to choose another folder.
   The generated files are `hooks.rs`, `hooks_impl.rs`, `handles.rs`, `powers.rs` and their coverage
   files (`hooks_coverage.txt`, `handles_coverage.txt`) under `crates/event-horizon-lua/src/generated`,
   plus `generated_types.rs`.
5. **Check that nothing is stale.** Run the same command with `--check` added. Exit 0 means every file
   matches what would be written; exit 1 names a file that differs; exit 2 is bad input or arguments.
   Regenerate and commit the files when it exits 1.

## 5. Contract hashes

Every record of `surface.json` has a `hash`: the first 128 bits, as 32 hex digits, of the SHA-256 of
the record's contract. The contract leaves out `id`, `hash`, `doc`, `wasm_reason`, `paths`, and a few
wasm and fit-test fields; the rule is in the header of
[crates/horizon-mod-surface/src/lib.rs](../../crates/horizon-mod-surface/src/lib.rs) (`# Hashes`).
A record whose hash changed has a changed contract. The generated `handles_coverage.txt` header names
the surface hash it was made from, so a stale file is visible.

To see what changed in the mod API since the pin:

1. Export the surface at the pin, in a separate worktree:
   ```sh
   git worktree add <scratch dir>/pin <pin>
   cargo run -p horizon-mod-api-gen --bin horizon-stage -- surface <scratch dir>/pin <scratch dir>/old.json
   ```
2. Compare it with the new export:
   ```sh
   cargo run -p horizon-mod-api-gen --bin horizon-stage -- surface-diff <scratch dir>/old.json <scratch dir>/surface.json --notes crates/horizon-mod-vocab/changes --base-notes <scratch dir>/pin/crates/horizon-mod-vocab/changes --gate
   ```
   The diff prints breaking changes first. `--notes` attaches the change notes that are new on the
   branch; `--gate` exits 1 when a breaking change has no note. A new note that names an id that did not
   change also makes it exit 1. Exit 2 means an input could not be read.
3. Remove the worktree when done: `git worktree remove <scratch dir>/pin`.

`tools/check_mod_api_wire.py` checks the other side of the same contract: the `Wire` declarations in
the generator's templates. It reads source only and needs no build.

## 6. Checks

Run these before the sync is pushed, and again after any fix. Each one proves a different thing.

| Command | What it proves |
|---|---|
| `python3 tools/pr_ready.py --base <target branch>` | rustfmt, clippy with warnings denied, the tests of the crates the branch touches, the Python tests and the public-tree check. Add `--quick` to skip the vanilla harnesses; `--harnesses` runs the harnesses the branch affects, which need the game data in `.local/`. |
| `python3 tools/check_layers.py --base <target branch>` | each crate depends only on the layers its own layer may use (`tools/layers.json`), and no exception was added since the base. |
| `python3 tools/check_addresses.py --base <target branch>` | every built-in outside address is where `docs/layers.md` says it may be (`tools/addresses.json`), and the list did not grow. |
| `python3 tools/check_public_tree.py --range <target branch>..HEAD` | no game jar, class, asset, decompiled source or `.local` file is in the commits being added. Run without arguments to check the tree as it is. |
| `python3 tools/check_mod_api_wire.py` | every `Wire` declaration in the API generator's templates is one the rule allows. |
| `python3 tools/check_mod_vocabulary_state.py` | every process-global declaration in `horizon-mod-vocab` has a written reason. A stale ownership page fails it; `--write-doc` regenerates the page. |
| `python3 -m unittest discover -s tests -t .` | the Python unit tests. `pr_ready.py` runs them too. |

Read the failures before you change anything. A check that fails on a line the sync did not touch
is a finding about the branch as it was, and the sync report should say so.

## 7. Finish the merge

1. Run the Lua generation in section 4 with `--check` and confirm exit 0, and `python3 tools/fork_sync.py check --require-driver`
   and `python3 tools/fork_sync.py links` and confirm exit 0.
2. Write the merge commit message with the new pin (`git rev-parse refs/sync/upstream-main`), the
   files in the list from section 2, and the link to `docs/event-horizon/sync-reports/<name>.md`.
3. Put the `dropped_upstream.py --markdown` table and the surface diff (section 5) in the PR body.
4. Land the sync branch with a merge commit, not a squash or a rebase. The upstream parent must stay in
   the history, because `tools/merge_base.py` reads it to find the sync on the next run.

## Edits to upstream-owned files

Our changes to files upstream owns are kept as small and additive as possible, so a sync conflicts
little. Each one is listed here with why it is there; a sync that touches one of these files checks
the matching line first.

- `tests/test_ci_concurrency.py`: the fork keeps only the offline YAML helper used by the remaining
  tooling tests. Keep this version on sync; pruning it breaks imports in `tests/test_prebuilt_game.py`.
- `tools/pr_ready.py`, `tests/test_pr_ready.py`, `tests/__init__.py`: use `origin/main` and the Rust pin,
  discover tests as `tests.*` while supporting sibling helpers, and report skipped parity checks locally.
- `tests/test_check_layers.py`, `tests/test_pr_ready.py`: isolate scratch Cargo fixtures from
  compiler flags that rely on configuration found only in the checkout.
- `docs/README.md` is the author index. [Engine reference](../engine/README.md) links to shared
  subsystems. Preserve the locations read by Rust, Cargo and tooling (notably `docs/api/`,
  `docs/modding/examples/`, `docs/parity/`, `docs/hosting.md` and the generated command lists).
  The separate Lua examples repository is not an input to an engine build or test.
- `docs/forking.md`: a banner explains that the upstream feature-gate recipe is not an Event
  Horizon build mode; the Mods page has its own `mod-ui` gate.
- `crates/horizon-addresses/src/lib.rs`, `crates/horizon-mod-registry/tests/submit.rs` and
  `crates/horizon-mod-package/src/index/native.rs`: native mod base commits are checked against
  `main` in the Event Horizon repository. Keep the registry fixture aligned with the default branch.
- `docs/event-horizon/tracking.md`: the fork uses Linear for development. Keep
  public issues linked to EVE tickets; archived sync reports can retain old names.
- `crates/horizon-mod-vocab/src/host/living.rs`: `LivingBackend::entity_living`, one declaration after
  the trait opens. It gives the `EntityRef::living` handle its backend, so a Lua mod can reach a living
  handle from an entity (`spawn_mob` returns one).
- `crates/horizon-client/src/game/modding/native_living_refs.rs`: `Game::entity_living`, a forwarder to
  `living`, which implements `entity_living` for the game.

- `crates/horizon-client-input/src/keybinds.rs`: `EVENT_HORIZON_MAPPINGS` (our `key.devTools`, F8) chained after the
  registered crate mappings in `non_vanilla_from`; `show_dev_tools_key` and `listed` (Key Binds lists it only when the
  developer tools exist). Upstream's `HORIZON_MAPPINGS` is only a fallback when no crate registered mappings, so our key
  cannot live in it. `actions.rs` keeps `Fullbright` before `DevTools`, and its order test chains our table.
- `crates/horizon-client-render/src/options_ui/layout.rs`: the Key Binds rows skip a mapping `keybinds::listed` hides
  (`key.devTools` without the developer tools): one `filter`.
- `crates/horizon-client/src/game/native_hooks/client_input_reads.rs`: the owner title of `key.devTools` (one `chain`).
- The dev-tools lines in the client network code (`network/remote/connection.rs`, `apply_packet.rs`, `tick.rs`): a call each
  (`dev_tools_world_closed`, the `observe_wire` payload arm, `dev_tools_client_tick`). They moved there in the 2026-11-28 sync.
- `launcher/src/backend.rs`: `stage_update` sends an Event Horizon tag (`game_sources::digest_check`) to
  `stage_event_horizon` before upstream's releases-list path, and `offered_event_horizon_stage` checks such a stage
  again at hand-off. Upstream installs only what its signed releases list names, and Event Horizon's releases are on
  no Horizon list; ours are pinned at the SHA-256 GitHub gives for the asset instead. Added in the 2026-12-10 sync.
- `launcher/src/update_handoff.rs`: `install` checks an Event Horizon stage with `offered_event_horizon_stage` (one `if`).
- `launcher/src/rust_toolchain.rs` (`DIST` and the component checksums), `tools/ci/rust-version` and
  `tests/test_native_dylib_probe.py` (reads the pin instead of `1.99.1`): the Rust pin of `docs/event-horizon/building.md`.
  If upstream moves `tools/ci/rust-version`, keep ours until the table is refreshed with it.
- Docs and tooling the fork edited without owning (re-applied by a sync if upstream touches the same lines): the
  relative links `tools/fork_sync.py links --fix` unlinked in about 38 upstream docs; `.claude/skills/vanilla-parity/SKILL.md` (Discord wording); `tools/ci/test_scope.py`, `tools/ci/rust_changes.py`,
  `tests/test_ci_rust_changes.py`, `tests/test_frame_identity.py` and `tools/test_frame_identity_parity.py` (the
  removed ATM table); `crates/horizon-port-pack/src/{classify,inventory,lib}.rs` (`Known::none` instead of the ATM10
  table); `.gitattributes` (the fork-owned block, and the `paper-ledger` merge line removed).

Everything else on the Lua side (`crates/event-horizon-lua/`, `event-horizon-lua-gen/`,
`event-horizon-lua-convert/`) is ours and not listed. The loot hooks' `tags` field and the
`horizon.tag_contains` read need no edit to upstream code: the Lua crate reads the `tags` their events
already carry.
