# Lua sample mods

Five small Event Horizon Lua mods, each a folder with its `lua-mod.toml` and `main.luau`.
They are checked with `event-horizon-lua-check check <folder>`.

To install one, copy its folder to `lua-mods/<id>/` in the game folder, where `<id>` is the
`id` in its `lua-mod.toml` (for example `lua-mods/loot_hook_sample/`).

- `loot-hook/`: uses the `container_loot_filled` hook (listen, answer field `drops`). For the
  vanilla table `minecraft:chests/simple_dungeon` it keeps the rolled drops and adds one diamond.
- `asset-settings/`: declares one toggle setting, `loud`, read with `horizon.setting`. The command
  `greet` (run through `run_mod_command`) answers in capitals when it is on. It also ships
  `lang/en_us.json`, published under the mod's namespace.
- `loot-function/`: uses `loot_table_load` to add the function `loot_function_sample:double` to the modifier
  list of every entry in `minecraft:chests/simple_dungeon`, and `loot_function` to double the count of that
  stack (capped at 64).
- `loot-drops/`: uses `loot_drops` to add one `minecraft:bone` to the drops of a zombie that a player killed.
- `parasite-slice/`: a vertical slice of the parasite mod, checked in a real game. A `leech` mob
  (zombie clone with its own texture), a synced per-mob attachment `parasite_slice:infection` that
  strength and weakness effects raise and lower, and an `organ` item that drops when a leech dies and
  carries the infection level in its `custom_data`. Attachment names must be namespaced
  (`parasite_slice:infection`, not `infection`). A mod cannot read an item entity's stack from Lua,
  and an event gives a mob's network id but no `EntityRef`, so the mod remembers ids and scans
  `all_entities()` (fine for a proof, not for many mobs).

Checked with two players (a LAN host and a second client, both with the mod): a value set with
`attachment_set(..., { sync = true })` on the server is readable by `attachment_get` in a client turn of
the other process, which wrote nothing itself. On a client `level:all_entities()` returns nothing (the
engine allows it on the server only); use `level:entities_in(min, max)` there.
