# Event Horizon

Minecraft: Java Edition 26.3 in Rust (wgpu), forked from Horizon, plus a Luau modding host and developer tools.
Vanilla is the spec; internal perf changes stay vanilla-compatible ([CONTRIBUTING.md](CONTRIBUTING.md#when-it-doesnt-have-to-be-11)).

**Read first for Lua or fork-process work:** [docs/event-horizon/DIRECTION.md](docs/event-horizon/DIRECTION.md), then
[docs/event-horizon/AGENTS.md](docs/event-horizon/AGENTS.md). If another doc disagrees with DIRECTION about process or
product shape, DIRECTION wins. Crates, file map and `Game` layout: [docs/architecture.md](docs/architecture.md).

## Rules

- **Work from a concrete need:** a blocked mod, owner-requested playtest or reproducible maintenance problem.
  Smallest feature fix first: data or Lua in the mod, then an Event Horizon host verb, then a
  Rust goal or part named from Lua ([docs/event-horizon/rust-or-lua.md](docs/event-horizon/rust-or-lua.md)). Never build
  "for later completeness".
- **Binder freeze (`EVE-59`):** no new emitted hooks or hostcall families unless a filed "blocked by missing verb" issue
  from the parasite port (`EVE-9`) or an owner-directed feature test in `horizon-lua-examples` names a script path.
  Regenerate bindings only after a needed `mod_api` change ([docs/event-horizon/sync.md](docs/event-horizon/sync.md#4-regenerate-the-lua-bindings)).
- **Build the fork's game with `cargo eh`** ([docs/event-horizon/building.md](docs/event-horizon/building.md)), never the
  platform's `horizon-game` or upstream's `horizon-official`. Do not run `cargo build --workspace`; a bare
  `cargo build` uses the unoptimized `dev` profile and the default-members, not the usual fast build.
- **Do not depend on horizon-modkit** (`@modkit`). It is obsolete. There is no Java modding here. Modpack porting
  (`crates/horizon-port-pack` and its launcher pages) is supported and stays, but it carries no modpack data: the
  ATM10 table is gone, and nothing may name a specific modpack.
- **The Rust release is pinned** in `rust-toolchain.toml` (rustup picks it up in `launcher/` too) and matches the release
  workflow, `tools/ci/rust-version` and the launcher's checksum table. Move them together, never one alone
  ([docs/event-horizon/building.md](docs/event-horizon/building.md)).
- **CI is off.** No workflow runs on a push or PR; `tools/pr_ready.py` is the check, so run it. A release is made by hand:
  `gh workflow run "event horizon release" -f tag=eh-v<version>` ([docs/event-horizon/releases.md](docs/event-horizon/releases.md)).
- **Only the README names upstream.** No link, issue number (`upstream/horizon#123` at most) or host of upstream's
  repository, site or chat anywhere else. `python3 tools/fork_sync.py refs` finds them; the `keep` lines in
  `tools/fork_owned.txt` are the few files that still name an address the code calls.
- **Fork-owned files stay recorded.** When you rewrite an upstream file or remove a path, add an `ours` or `prune` line to
  `tools/fork_owned.txt` and run `python3 tools/fork_sync.py setup` in the same change
  ([docs/event-horizon/sync.md](docs/event-horizon/sync.md#3-merge-upstream)). `fork_sync.py check` is part of the Python tests.
- **Keep upstream-owned files untouched** when an Event Horizon-local verb or built-in package would do. Every edit to an
  upstream file is listed in [docs/event-horizon/sync.md](docs/event-horizon/sync.md#edits-to-upstream-owned-files); add yours there.
- **Never commit Mojang files** (game jars, assets, decompiled source, `.local/`). `tools/check_public_tree.py` checks it
  (`git config core.hooksPath .githooks`).
- **Isolate every game or launcher run.** Never write to `~/.local/share/{applications,horizon,horizon-launcher}` or
  `~/.local/bin`. Put fresh `mktemp -d` dirs in `HORIZON_HOME`, `HORIZON_LAUNCHER_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`,
  set `HORIZON_LAUNCHER_NO_SELF_UPDATE=1` and `HORIZON_NO_AUDIO=1`, and pass `--game-dir <scratch>`. For launcher runs also
  point `HORIZON_LAUNCHER_TRASH`, `HORIZON_LAUNCHER_CLIPBOARD` and `HORIZON_LAUNCHER_DESKTOP` into the scratch home.
- **Don't take the person's screen.** Agent runs use `--offscreen` or a `--control` window; `--show` only when asked to look.
- **Layers ([docs/layers.md](docs/layers.md)):** engine uses engine; platform uses engine and platform; Horizon uses platform
  and Horizon only, never engine (`tools/check_layers.py`). Built-in addresses go in `horizon-addresses`.
- **Everything players run is Rust.** Python and Java only for dev tools and harnesses in `tools/`. Lua is for mods.
- **No hardcoded user-facing strings:** `tr("...")` / `trf(...)` from `crate::i18n` in `launcher/`, `Text::tr` / `lang::get`
  in the game. **English only:** write and edit
  `en_us.json` (game) and the English sentence in `tr("…")` (launcher). Don't translate, and don't touch another
  language's file or `tools/lang_review/`; a string a language lacks shows in English.
- **Controllers:** draw controls with registering helpers (`ui::button`, `settings_shell::foot_button`), never paint-only
  `graphics_style::button` or `screen_draw::button`; register the whole screen.
- **HDR passes** follow [docs/hdr-passes.md](docs/hdr-passes.md).
- **Tracking and pull requests.** Work is tracked in Linear, team `EVE` (ids like `EVE-47`); name the issue in the branch,
  commit or PR title. **Hand code work off as a pull request, not only a local commit or a pushed branch** — PRs are easier to
  review. Push the branch, open one with `gh pr create`, and move the Linear issue to `In Review`. **A docs-only
  change, a design session or a design note needs no PR:** commit and push the branch. A design issue stays on the
  `Event Horizon Proposals` board (`In Progress` while the design is worked) and moves to the Roadmap board only when
  implementation is ready. Every commit an agent
  writes ends with a `Co-Authored-By:` line for that agent, for example
  `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`. Write only as the account you were given.
- **Never delete parity harnesses or tests that pin vanilla behaviour.**

## Workflow

- **Locate before reading:** [docs/architecture.md](docs/architecture.md) and `python3 tools/port_ledger.py where Class.method`;
  read only changed functions and callers.
- **Compile cheaply:** `cargo check -p <crate>` while editing (`cargo eh-check` for the game); run fmt, clippy and tests once at
  the end through `tools/pr_ready.py`.
- **Don't poll:** background long commands or wait once; no `sleep` or `until grep` loops on builds or harnesses.
- **Unsure?** Take the reading that finishes the blocked slice, say which in the PR, and don't stop or reverse mid-task.

## Tests

- Test observable behaviour, not docs, comments or source text (except machine-consumed contracts).
- Use independent expected values or a vanilla oracle; never derive answers from the code under test.
- One test per changed behaviour; none for refactors or file moves. No harness where vanilla has no comparator.
- Test outcomes, not stub calls; mock only to isolate behaviour. Skip trivial constants, derives and getters.
- Put new `#[ignore = "daily"]` tests in a focused `tools/ci/ignored-tests/<area>.txt`, not the shared lists.

## Build and test

```sh
cargo eh                                   # the game and horizon-ctl (profile `fast`)
cargo eh-check                             # check them
cargo check -p <crate>                     # while editing
python3 tools/pr_ready.py --base origin/main   # fmt, clippy -D warnings, touched crates' tests; paste block in the PR
python3 tools/pr_ready.py --base origin/main --harnesses   # also the affected vanilla harnesses (need `.local/`)
python3 tools/check_layers.py --base origin/main
```

- Check a Lua mod headless with `event-horizon-lua-check`; run the game under `horizon-ctl --game target/fast/event-horizon`
  ([docs/horizon-ctl-commands.md](docs/horizon-ctl-commands.md)): `launch --world W --creative --offscreen --wait`, then
  `state|keys|turn|command|screenshot|quit`.
- Harnesses and the game need prepared `.local/` data ([docs/parity-workflow.md](docs/parity-workflow.md)); probes build to
  `.local/parity-target/`, never `target/`.
- Linux deps: `libasound2-dev libudev-dev`.

## Vanilla reference

- Start parity work from `python3 tools/port_ledger.py issue N` (`where Class.method`, `what file:line`); see
  [.claude/skills/vanilla-parity/SKILL.md](.claude/skills/vanilla-parity/SKILL.md) and [docs/port-ledger.md](docs/port-ledger.md).
- Decompiled sources: `.local/minecraft/26.3/sources/{client,server}/` (`python3 tools/lab.py decompile`).
- Bytecode queries: `python3 tools/rea_vanilla.py method net.minecraft.world.level.block.DispenserBlock dispenseFrom`.
- Mirror vanilla `Math` with `horizon_core::jmath` and RNG with `horizon_core::random`, in vanilla draw order.

## Docs

[Event Horizon](docs/event-horizon/README.md) · [Contributing](CONTRIBUTING.md) · [Engine reference](docs/engine/README.md) · [All guides](docs/README.md)
