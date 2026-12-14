<p align="center">
  <img src="docs/media/readme/banner.jpg" alt="Artist's concept of a galaxy with a brilliant quasar at its centre: a pink and blue disc of gas and dust around a blinding core, with a narrow jet of light shooting out of it" width="100%">
</p>

<h1 align="center">Event Horizon</h1>

<p align="center">
  <b>A Lua modding fork of Horizon for Minecraft: Java Edition 26.3.</b><br>
  <a href="https://github.com/nihilitymeta/horizon/releases">Downloads</a> ·
  <a href="docs/event-horizon/lua-modding.md">Lua API</a> ·
  <a href="docs/event-horizon/building.md">Build from source</a>
</p>

<p align="center">
  <sub>Banner: artist's concept of a distant galaxy with an active quasar at its centre. Artwork: NASA, ESA, Joseph Olmsted (STScI),
  via <a href="https://unsplash.com/photos/black-hole-with-swirling-accretion-disk-TZIorZKAXYo">NASA Hubble Space Telescope on Unsplash</a>
  (<a href="https://unsplash.com/license">Unsplash License</a>). NASA does not endorse this project.</sub>
</p>

<h2 align="center">What you can build</h2>

Event Horizon’s built-in Luau API lets you change how the game plays without rebuilding the engine.

- **Gameplay mechanics.** Register items and blocks, change loot drops, and add commands with
  [sandboxed Lua scripts](docs/event-horizon/lua-modding.md).
- **Custom screens.** Build an inventory panel or an in-game code editor. [Define the layout](docs/event-horizon/design-ui-screens.md)
  in JSON or XML, then use Lua to populate lists, handle clicks and save edits.
- **Mob behaviour.** [Give mobs new goals](docs/event-horizon/lua-modding.md#mob-goals-entity_part)
  and use terrain height and line of sight to decide where they should move.
- **Live development.** [Inspect a mob’s goals, senses and path](docs/event-horizon/dev-tools.md),
  try Lua in the console, and reload scripts or screens while the game is running.

<h2 align="center">Development</h2>

```sh
cargo eh          # the Event Horizon game and horizon-ctl, `fast` profile
cargo eh-check    # check them without linking
```

[Project direction](docs/event-horizon/DIRECTION.md) · [Rust or Lua](docs/event-horizon/rust-or-lua.md) ·
[Contributing](CONTRIBUTING.md) · [All documentation](docs/README.md)

<h2 align="center">Upstream</h2>

Event Horizon is an independent fork of [Horizon](https://github.com/horizon-rust/horizon),
founded by [Ludovic Marie](https://lu4ovic.com) and built by the Horizon Team and
[its contributors](https://github.com/horizon-rust/horizon/graphs/contributors).

<sub>Event Horizon is released under the [GNU LGPL, version 3 or later](LICENSE), like upstream, for the project's original work. Code merged before upstream's move from MIT stays available under the [MIT licence](LICENSES/MIT.txt). Dependencies keep their own licences, see the [notices](THIRD_PARTY_NOTICES.md).</sub>

<sub>NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT. Minecraft is a trademark of Mojang Synergies AB; its code and assets belong to Mojang and Microsoft under the [Minecraft EULA](https://www.minecraft.net/en-us/eula).</sub>
