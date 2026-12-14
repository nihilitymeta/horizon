# Building Event Horizon

Event Horizon is the `event-horizon` executable: the platform's game with the Lua host and the
developer tools compiled in. Build that, not the platform's or upstream Horizon's executables.

## The toolchain

The Rust release is pinned in `rust-toolchain.toml` (1.100.1 at the time of writing). rustup fetches it on the first
`cargo` call, in `launcher/` too. The same release is pinned in three more places, and they move together:

1. `.github/workflows/event-horizon-release.yml` (`toolchain:`).
2. `tools/ci/rust-version`, which the launcher's native-mod toolchain and `cargo-horizon-mod` read.
3. `launcher/src/rust_toolchain.rs`: `DIST` (the date folder on static.rust-lang.org that holds the release) and a
   SHA-256 and byte size for each of `rustc`, `cargo`, `rust-std` and (Windows) `rust-mingw` on the five host targets.
   Take them from `https://static.rust-lang.org/dist/channel-rust-<version>.toml`, whose `date` is the folder.

`tests/test_rust_pin.py` fails when the first three disagree.

## The programs

| Need | Cargo package | Binary / output |
|---|---|---|
| The Event Horizon game | `-p event-horizon` | `event-horizon` |
| Drive a running game, MCP and checks | `-p horizon-client-lib --bin horizon-ctl` | `horizon-ctl` |
| Make, check and pack mods | `-p cargo-horizon-mod` | `cargo-horizon-mod` |
| Check a Lua mod headless | `-p event-horizon-lua-check` | `event-horizon-lua-check` |
| Prepare resources from your own Minecraft | `-p horizon-prepare` | `horizon-prepare` |
| A dedicated server | `-p horizon-server` | `horizon-server` |

`horizon-game` builds the platform's `horizon-client`, and `horizon-official` builds upstream
Horizon's official executable, with its online extras. Neither contains Event Horizon's built-in
Lua host or developer tools. The `horizon-client` package is a library and has no binary target:
`cargo build -p horizon-client` does not build a game.

There is no "vanilla Event Horizon" build target. `event-horizon` always builds Event Horizon's
game; the other targets remain for engine and parity maintenance. `horizon-official` is not a
vanilla game: it registers Horizon's own services. The old `cargo dev` alias was removed because
it built the non-Lua platform target.

Event Horizon sets its own features: `audio`, `controllers` and `mod-ui`. The separate `mod-ui`
feature keeps the Mods page without enabling the `horizon-extras` bundle, so the default game no
longer links Horizon's friends code. Do not copy the upstream `--no-default-features` recipe here:
it omits `mod-ui` too. Upstream targets keep both features by default.

The release archive renames `event-horizon` to `horizon-client`, which is why a release folder
contains a `horizon-client` that is the Event Horizon game. Do not copy or rename local builds to
match: run `event-horizon` directly, or pass its path to `horizon-ctl --game`.

## Build what the task needs

The short form is `cargo eh` (an alias in `.cargo/config.toml`):

```sh
cargo eh
```

That is exactly:

```sh
cargo build --locked --profile fast -p event-horizon -p horizon-client-lib \
  --bin event-horizon --bin horizon-ctl
```

Build the other programs only when the task uses them:

```sh
cargo build --locked --profile fast -p cargo-horizon-mod
cargo build --locked --profile fast -p event-horizon-lua-check
cargo build --locked --profile fast -p horizon-prepare
```

While editing, `cargo check` is the cheap answer: it checks without linking. `cargo eh-check` checks
the game and `horizon-ctl`; for a smaller change, name just the crate you touched:

```sh
cargo check -p event-horizon-lua
cargo check -p event-horizon-dev-tools
```

Profiles:

- `dev` (the default of a bare `cargo build` or `cargo test`) is for tests. It is unoptimized and
  leaves the largest target folders.
- `fast` inherits `release`, turns LTO off and uses more codegen units. Use it to run the game
  while developing. It builds and links much faster than `release`; its binaries can be larger.
- `release` is what the release workflow builds for players. Use it locally only to reproduce a release problem.

Do not run `cargo build --workspace`, `cargo build --release --workspace`, or a bare `cargo build`
as a generic "build". A workspace build also compiles the upstream-only executable and probes the
script does not need. A bare build uses `default-members` (the Event Horizon programs) and the
unoptimized `dev` profile; `cargo eh` gives the `fast` profile and the normal tool set.

On a machine with little memory, limit the jobs: `cargo eh -j4`, and `-j2` for the `horizon-client`
tests, whose build can be killed (SIGKILL) at the default job count. Run `rustup show active-toolchain`
from the checkout to verify the pin. Updating `stable` does not change the repository pin.

## Run it without copying binaries

`event-horizon`'s build script writes the Lua host's and developer tools' packages into
`target/<profile>/horizon-native-mods/`. They must sit beside the executable, so keep them with
`target/fast/event-horizon` and let `horizon-ctl` name that executable:

```sh
target/fast/horizon-ctl --socket /tmp/eh.sock launch \
  --game "$PWD/target/fast/event-horizon" \
  --resources "$PWD/.local/horizon-client/26.3" \
  --world Dev --creative --offscreen --wait
```

Use the scratch homes and game folder the root [AGENTS.md](../../AGENTS.md) requires
(`HORIZON_HOME`, `HORIZON_LAUNCHER_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `--game-dir`, and the
other isolation variables). Never run the game or launcher against real player data.

`tools/lua_host_e2e.py` follows the same rule: its default is `target/fast/event-horizon`; a release
folder's `horizon-client` is accepted when it has the release's `THIRD_PARTY_NOTICES.md`. Use
`--game` for any other layout.

## Keep the disk small

- Build into one persistent `target/` per checkout. Avoid per-task `CARGO_TARGET_DIR`s and do not
  make `horizon-client-<hash>` copies of the game; `horizon-ctl --game` runs the binary where it
  was built.
- `cargo clean` is not the answer: it removes the cache that makes the next build cheap. Delete
  old release/artifact folders and, when space is short, the debug profile's `incremental/`
  folders (a speed cache only).
- Clippy, `cargo check` and the `dev`-profile tests of `horizon-client` add up: one session left
  `target/debug` at about 51 GB, 33 GB of it `incremental/`. A full disk shows up as `rustc`
  panicking with "No space left on device" and leaving a `rustc-ice-*.txt` in the checkout root.
  Delete that file; never commit it.
- Do not commit build output, prepared resources, or copies of Mojang's files.

## Releases

`.github/workflows/event-horizon-release.yml` builds the release programs with `--release --locked`
on GitHub-hosted runners and publishes the archives. Its contents are described in
[releases.md](releases.md). A local release build is only for reproducing a release problem:

```sh
cargo build --release --locked -p event-horizon -p horizon-client-lib \
  --bin event-horizon --bin horizon-ctl
cargo build --release --locked -p cargo-horizon-mod
```
