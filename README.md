<p align="center">
  <img src="docs/media/readme/banner.jpg" alt="Artist's concept of a galaxy with a brilliant quasar at its centre: a pink and blue disc of gas and dust around a blinding core, with a narrow jet of light shooting out of it" width="100%">
</p>

<h1 align="center">Event Horizon</h1>

<p align="center">
  <b>Minecraft: Java Edition 26.3 in Rust, with a Lua modding host built in.</b><br>
  Play on existing worlds and servers. Script new behaviour in sandboxed Luau.
</p>

<p align="center">
  <sub>Banner: artist's concept of a distant galaxy with an active quasar at its centre. Artwork: NASA, ESA, Joseph Olmsted (STScI),
  via <a href="https://unsplash.com/photos/black-hole-with-swirling-accretion-disk-TZIorZKAXYo">NASA Hubble Space Telescope on Unsplash</a>
  (<a href="https://unsplash.com/license">Unsplash License</a>). NASA does not endorse this project.</sub>
</p>

<h2 align="center">What it is</h2>

Event Horizon is a fork of [Horizon](https://github.com/horizon-rust/horizon), a from-scratch rewrite of Minecraft:
Java Edition 26.3 in Rust (wgpu) where vanilla is the specification. Event Horizon keeps all of that and adds:

- **Lua mods.** Mods are sandboxed Luau scripts shipped as `.hmod` packages. A script reaches the game only through the
  `horizon` table and the handles the game gives it: it cannot touch files, start processes or read the environment.
  See [Lua mods](docs/event-horizon/lua-modding.md).
- **One Mods list.** A Lua mod is a Horizon mod package, not a second kind of install: same Mods screen, same enable
  toggles ([packaging](docs/event-horizon/packaging.md)).
- **Developer tools.** A built-in mod with in-game windows and chat commands to inspect entities, their goals, senses and
  paths, chart a number over time, and run Lua in a console. Start the game with `HORIZON_DEV_TOOLS=1` or `--dev-tools`
  ([developer tools](docs/event-horizon/dev-tools.md)).

The rule for what goes into the Lua host is that a real mod is blocked without it. Rust provides verbs, Lua composes
them ([direction](docs/event-horizon/DIRECTION.md), [Rust or Lua](docs/event-horizon/rust-or-lua.md)). The mod that
proves the host is [horizon-parasite-mod](https://github.com/nihilitymeta/horizon-parasite-mod).

<h2 align="center">Get it</h2>

Builds are published as [GitHub releases](https://github.com/nihilitymeta/horizon/releases) of this repository for
Windows x64 and Linux x86_64. A release is made only when an `eh-v*` tag is pushed or the release workflow is started by
hand; nothing is scheduled ([releases](docs/event-horizon/releases.md)).

**You need your own copy of Minecraft: Java Edition.** Event Horizon ships no Minecraft files. It prepares its resources
from the game you bought, so install version 26.3 and start it once.

<h2 align="center">Build it</h2>

```sh
cargo eh          # the Event Horizon game and horizon-ctl, `fast` profile
cargo eh-check    # check them without linking
```

Build `event-horizon`, not the platform's `horizon-game`: only the former has the Lua host and the developer tools.
[Building Event Horizon](docs/event-horizon/building.md) covers the other programs, profiles and the run command, and
[Build from source](docs/native-client.md#run-from-a-checkout) covers preparing resources from your own Minecraft.

<h2 align="center">Documentation</h2>

| | |
|---|---|
| [docs/event-horizon/](docs/event-horizon/DIRECTION.md) | This fork: direction, Lua mods, developer tools, building, releases, syncing with upstream |
| [AGENTS.md](AGENTS.md) | Rules for coding agents (also `CLAUDE.md`) |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to work on the code, check it and land it |
| [docs/README.md](docs/README.md) | Index of the engine, platform and server docs |

<h2 align="center">Upstream</h2>

Horizon was founded by [Ludovic Marie](https://lu4ovic.com) and is built by the Horizon Team and
[its contributors](https://github.com/horizon-rust/horizon/graphs/contributors); most of this repository is their work.
Event Horizon follows upstream by merging it ([how a sync is done](docs/event-horizon/sync.md)) and keeps its own
changes small, additive and listed. Upstream's launcher site, servers and community are theirs, not this fork's: Event Horizon is not affiliated with them
and this README is the only place that names upstream.

<sub>Event Horizon is released under the [GNU LGPL, version 3 or later](LICENSE), like upstream, for the project's original work. Code merged before upstream's move from MIT stays available under the [MIT licence](LICENSES/MIT.txt). Dependencies keep their own licences, see the [notices](THIRD_PARTY_NOTICES.md).</sub>

<sub>NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT. Minecraft is a trademark of Mojang Synergies AB; its code and assets belong to Mojang and Microsoft under the [Minecraft EULA](https://www.minecraft.net/en-us/eula).</sub>
