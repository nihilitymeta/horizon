# Contributing to Event Horizon

Event Horizon is a fork of Horizon: Minecraft: Java Edition 26.3 rewritten in
Rust, plus a Luau modding host and developer tools. [Start with a sample mod](docs/event-horizon/README.md)
or read [project direction](docs/event-horizon/DIRECTION.md) before changing the engine.

This repository holds the game, the launcher, and the tools, tests and docs that build, check and release them. Work is
tracked in Linear (team `EVE`). Agents follow [AGENTS.md](AGENTS.md); this page is the same rules for people.

## Build it

- **Prerequisites:** Rust via rustup (the checkout pins the version), Python 3.11+, JDK 25, git 2.38 or newer, and on
  Linux the ALSA and udev headers (`libasound2-dev libudev-dev`).
- **Resources:** the game never downloads Minecraft. It prepares its resources from your own copy of 26.3
  ([Build from source](docs/native-client.md#run-from-a-checkout)).
- **Commands:**

  ```sh
  cargo run --release -p horizon-prepare -- --prepare --server-jar ~/Downloads/server.jar
  cargo eh
  ```

  `cargo eh` builds the Event Horizon game and `horizon-ctl`. Build `event-horizon`, not `horizon-game`; the other programs,
  profiles and the run command are in [docs/event-horizon/building.md](docs/event-horizon/building.md).
- **Launcher:** its own Cargo workspace in `launcher/` (`cd launcher && cargo run`).

## What to work on

Ask, in order ([DIRECTION.md](docs/event-horizon/DIRECTION.md#how-work-is-chosen)):

1. Which mod is blocked, what owner-requested playtest should work, or what maintenance problem can you reproduce?
2. Is the smallest fix a Lua change, an Event Horizon host verb, or a Rust goal or part named from Lua
   ([Rust or Lua](docs/event-horizon/rust-or-lua.md))?
3. Does it deepen edits in upstream-owned files? Prefer an Event Horizon-local verb or built-in package: every such edit is
   paid for again at each [upstream sync](docs/event-horizon/sync.md).

For new emitted hooks and hostcall families, the [binder freeze](docs/event-horizon/DIRECTION.md#how-work-is-chosen)
still applies. Mod authors use Luau, not Java.

## Vanilla first, then better

Wherever vanilla has a feature, vanilla is the specification, down to the order of random calls. "Parity" means this game
gives the same results as the pinned 26.3 client and server for the same inputs, checked by a **harness**: a
`tools/test_*_parity.py` script that runs a small Java oracle against the real game and a Rust probe against this
code, and compares their outputs.

- **Read the vanilla code before writing ours.** `python3 tools/rea_vanilla.py method net.minecraft.world.level.block.DispenserBlock dispenseFrom`
  queries the pinned bytecode. Say in the PR which vanilla classes and methods you followed.
- **One version: 26.3.** Don't move the game to a newer Minecraft version.
- **Ports of vanilla behaviour come with a harness**, new or extended ([parity workflow](docs/parity-workflow.md)). Where
  vanilla has nothing to compare (our own features, performance work, refactors), one Rust test of the changed behaviour, or
  numbers before and after, is enough.
- **Three layers: engine, platform, Horizon.** Vanilla code never depends on the platform or Horizon; the platform never
  depends on Horizon; Horizon uses only the platform. [docs/layers.md](docs/layers.md) says where a new feature goes.
  Check locally with `python3 tools/check_layers.py --base origin/main`.
- **Everything players run is Rust.** Python and Java are for dev tools and harness drivers in `tools/`.
- **No game files in the repo.** Never commit game files, decompiled source or prepared resources (`.local/`):
  `tools/check_public_tree.py` rejects them (`git config core.hooksPath .githooks` runs it before every commit).

### When it doesn't have to be 1:1

Parity is about what players and the vanilla game see, not about copying vanilla's internals. Performance work
doesn't have to keep vanilla's internal order or exact random calls, as long as vanilla clients and servers still work with
it, farms, redstone, mobs and drops still behave as players know them, and vanilla's slow paths aren't copied for their own
sake. The PR names the vanilla behaviour it no longer reproduces exactly, why that is acceptable, and how it was checked. A
change players could notice goes behind a setting.

## Pull requests

- **Open a PR for review.** Push your branch and run `gh pr create`; don't leave finished work only as a local
  commit or an unlinked branch. A PR puts the diff, checks and discussion in one place. A docs-only change or a
  design session needs no PR.
- **One change per PR**, under about 3000 lines of code (not counting Markdown, test files, `#[cfg(test)]` modules or
  lines moved unchanged). Split bigger work into pieces that each make sense alone.
- **Name the Linear issue** (`EVE-123`) in the branch or title, and say in the description what changed and why.
- **Run the self-check** and paste the block it prints into the PR. CI is off on this fork, so this is the check:

  ```sh
  python3 tools/pr_ready.py --base origin/main
  ```

  It looks at what your branch changes and runs rustfmt, clippy with warnings denied, the tests of the crates you touched,
  generated files, `Cargo.lock` and the Python tests. It runs the vanilla harnesses only when you change a harness, oracle,
  probe or the runner; `--harnesses` runs the ones your change can affect (needs the vanilla data in `.local/`).
  `python3 tools/check_changed.py` is the quick version while you work.
- **Prove an in-game change on the PR's own head commit:** what was wrong, what you did in the game to check it (a
  `horizon-ctl` run, a screenshot, a Lua mod's output), and what happened. Tooling, docs, tests and refactors that change
  nothing in the game don't need it.
- **Changes to upstream-owned files** are listed in [docs/event-horizon/sync.md](docs/event-horizon/sync.md#edits-to-upstream-owned-files)
  with the reason, in the same PR.
- **Fork-owned files** (the ones we rewrote or removed) are listed in `tools/fork_owned.txt`. Add yours to it in the same PR
  and run `python3 tools/fork_sync.py setup`; the Python tests fail when the list and `.gitattributes` disagree.
- **Releases** are made by hand: `gh workflow run "event horizon release" -f tag=eh-v<version>`.
- **Sync PRs** land as a merge commit, never a squash or a rebase: `tools/merge_base.py` finds the sync through the upstream
  parent. Don't rebase or force-push a branch someone else has pushed to either; merge into it.

### Large pull requests

When a change can't be split below 3000 lines, write the spec in its Linear issue first: what changes, the files it touches,
what players and other code will see, and the tests or harnesses that prove it. Link it from the PR and keep the PR inside it.

### Translations

Event Horizon's own work is in English. Add and change text in `en_us.json` (game) and in the English sentence of `tr("…")`
(launcher) only. Don't add a translation, machine-written or not, and don't edit another language's file; a string a language
lacks shows in English. The existing translation files are upstream's and stay as they are.

## Licence

Event Horizon is under the GNU Lesser General Public License, version 3 or any later version ([LICENSE](LICENSE)). The
LGPL adds permissions to the GNU GPL version 3, whose text is in [LICENSES/GPL-3.0.txt](LICENSES/GPL-3.0.txt). What you
contribute is under the same licence. Code merged into upstream before its move from MIT stays available under the MIT
licence ([LICENSES/MIT.txt](LICENSES/MIT.txt)).

Code taken from another project must be under a licence the LGPL-3.0 accepts, such as MIT, BSD, ISC, zlib, Apache-2.0,
MPL-2.0, LGPL-3.0 or LGPL-2.1-or-later. It keeps its copyright line and licence notice, and gets an entry in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Code under the GPL or the AGPL can't go in: it would put the whole
project under that licence. Upscalers and latency tools: AMD FSR (MIT) may go in the repository; NVIDIA's DLSS, Reflex and
anything else under an NVIDIA licence may not.
