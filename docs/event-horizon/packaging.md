# Packaging a Lua mod

Players install one `.hmod` and manage it in **Mods**. The game supplies the Luau runtime.
Use the same package contents while developing and when shipping.

## Develop from a folder

Start with a copy of [Loot Drops Sample](https://github.com/nihilitymeta/horizon-lua-examples/tree/main/loot-drops). Its
[manifest](lua-modding.md#the-manifest) selects the server side and names
the entry script under `[lua]`. Keep both files together:

```text
loot_drops_sample/
  horizon-mod.toml
  main.luau
```

Pass `--dev-mod PATH` with the folder path to Event Horizon. A dev folder overrides
an installed package of the same ID. Use `/luareload` for script edits. See
[developer tools](dev-tools.md) for reload limits.

## Ship and test the archive

1. Check the folder with `event-horizon-lua-check check PATH`. See the
   [first mod walkthrough](README.md#try-one-change) for the Cargo command.
2. Zip the **contents** of the folder. Name the archive `loot_drops_sample.hmod`
   for this example. `horizon-mod.toml` must be at the archive root, not inside
   `loot_drops_sample/`. Include any declared scripts, `assets/` and `data/`.
3. Put the archive in the test game's `horizon-mods/`. Remove any installed folder
   with the same ID and launch without `--dev-mod` so you're testing the archive.
4. Enable it in Mods and grant the requested powers you intend to allow.
   The sample's permissions are its `[lua]` manifest. Restart to apply changes
   to the mod selection and grants. Verify the behaviour in game.
   Installed archives aren't hot-reloaded.

See [Lua modding](lua-modding.md#the-package) for the full package contract,
permissions, limits and refusal messages.

## Migrating older mods

Treat `lua-mods/` and `.hlua` as compatibility inputs only. Move from `lua-mod.toml`
to `horizon-mod.toml` with a `[lua]` section; changing the file extension alone
doesn't convert the manifest. Replace `@modkit` dependencies with the built-in
`horizon` API. Use the shared Mods screen for enablement and grants.
