# Event Horizon releases

Event Horizon's builds are published as GitHub releases of this repository, for Windows x64 and Linux x86_64. They are
built by the `event horizon release` workflow (`.github/workflows/event-horizon-release.yml`) on GitHub-hosted runners.
Nothing is built on a schedule: a release exists only when a version tag is pushed or the workflow is started by hand.
For a local build of the same programs, see [building.md](building.md).

## What a release holds

Each platform has one archive, `event-horizon-windows-x64.zip` or `event-horizon-linux-x86_64.tar.gz`. It holds:

| Program | What it is |
|---|---|
| `horizon-launcher` | the launcher |
| `horizon-client` | the game (built from the `event-horizon` package) |
| `horizon-ctl` | drives a running game, for in-game checks |
| `cargo-horizon-mod` | makes, checks and packs mods |
| `THIRD_PARTY_NOTICES.md` | licences of the bundled libraries |
| `horizon-native-mods/event_horizon_lua/` | the Lua host's package, which the game loads from beside its executable |
| `horizon-native-mods/event_horizon_dev_tools/` | the developer tools' package; the game needs it to start with `--dev-tools` |

Linux also has `event-horizon-linux-x86_64.flatpak`, the same programs as a Flatpak bundle (see [Flatpak](#flatpak)).

The release also has `SHA256SUMS`, with the SHA-256 of each archive and of the Flatpak bundle. The launcher checks a downloaded archive against
the SHA-256 that GitHub lists for it, and refuses an archive that has none or whose digest does not match.

A release holds only programs. Game data (the exporters and the data they prepare) is built from Minecraft's own files,
which cannot be built on GitHub's runners, so it comes from a separate source.

## Cut a release

The version is the tag. Its form is `eh-v` followed by the version, for example `eh-v0.1.0`.

- **Push a tag** on the commit to release:

  ```sh
  git tag eh-v0.1.0 <commit>
  git push origin eh-v0.1.0
  ```

- **Run it by hand**: on the Actions tab, open `event horizon release`, choose Run workflow, and enter the tag in the
  `tag` field. The tag must start with `eh-v`; the run refuses anything else.

The release is created at the commit the run builds, under the tag given. A build takes a while, since it compiles the
whole workspace; its progress is on the run's page.

Nothing is scheduled. The workflow has no cron trigger, so no release appears unless one of the two above starts it.

## Platforms

Linux archives are built on `ubuntu-24.04`, not `ubuntu-latest`: the programs link the runner's glibc, so they run only
on systems at least as new as that one. To add a platform, add a row to the build matrix; a Linux row needs the apt
packages the workflow installs.

## Flatpak

The `flatpak` job of the workflow repackages the Linux archive as `event-horizon-linux-x86_64.flatpak`, app id
`io.github.nihilitymeta.EventHorizon`, on the freedesktop 25.08 runtime. Nothing is compiled for it. Its files are in
`packaging/linux/flatpak/`: the manifest, the menu entries, the AppStream metadata, and `build.sh`, which the workflow
runs and so can you:

```sh
packaging/linux/flatpak/build.sh event-horizon-linux-x86_64.tar.gz eh-v0.1.0 out
flatpak install --user out/event-horizon-linux-x86_64.flatpak
flatpak run io.github.nihilitymeta.EventHorizon
```

The bundle is made for Debian 13 (trixie) and newer: Debian 13's `flatpak` is 1.16, and the manifest uses only options
Flatpak 1.14 (the workflow's runner) and 1.16 both have. On Debian, `sudo apt install flatpak`, then sign in again so
the menu entry shows. The programs were built on `ubuntu-24.04`, glibc 2.39, and the runtime's glibc (2.42) is newer, so
they load; `build.sh` fails the build if a library or glibc symbol version is missing from the runtime.

`build.sh` needs `flatpak` and `flatpak-builder` and the runtime and SDK (add `FLATPAK_BUILDER_ARGS=--install-deps-from=flathub`
to have it install them). Installing the bundle fetches the runtime from Flathub.

The bundle holds `horizon-launcher`, `horizon-client`, `horizon-ctl` and `horizon-native-mods/`, together in
`/app/lib/event-horizon`, and the three programs are on the sandbox's `PATH` (for example
`flatpak run --command=horizon-ctl io.github.nihilitymeta.EventHorizon`). It leaves out `cargo-horizon-mod`, which needs
a Rust toolchain the sandbox doesn't have; use the archive for it.

What the sandbox allows: Wayland, with X11 as the fallback; the GPU (`--device=dri`); sound (PulseAudio or PipeWire's
PulseAudio socket); the network. No folder of the home is open. The launcher keeps its instances, worlds, downloaded game
and Java in `~/.var/app/io.github.nihilitymeta.EventHorizon`, and file choosers go through the desktop portal. A folder
the launcher should also read, or a game controller, needs an override from the player, for example
`flatpak override --user --filesystem=~/Games io.github.nihilitymeta.EventHorizon` or `--device=all`.

The launcher runs with `HORIZON_LAUNCHER_NO_SELF_UPDATE=1`: it can't replace files in `/app`, so a new launcher is a new
bundle from the release. The game it downloads from the release into its data folder still updates itself as usual.

The job needs the `kernel.apparmor_restrict_unprivileged_userns` setting off on the runner (its first step does that):
`ubuntu-24.04` otherwise blocks the user namespaces the Flatpak sandbox is built in. During this first release of the
Flatpak, a failed `flatpak` job does not hold back the Windows and Linux archives: `publish` still runs, without the
bundle. Re-run the failed job to see what needs fixing; once a bundle has shipped, make the job required again.

## Microsoft sign-in

The launcher needs an app registration for Microsoft sign-in. It is read from the repository variable
`HORIZON_MSA_CLIENT_ID` when the launcher is built. If the variable is unset, the build still succeeds, the workflow
prints a warning, and the launcher can't sign in.
