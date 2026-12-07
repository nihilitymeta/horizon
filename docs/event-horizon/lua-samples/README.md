# Lua sample mods

Seven small Event Horizon Lua mods, each a folder with its `horizon-mod.toml` and `main.luau`.
They are **engine samples and checks**, not the real game mod. The real mod is
[horizon-parasite-mod](https://github.com/nihilitymeta/horizon-parasite-mod) (use its
feature branches as the latest versions). Direction:
[../DIRECTION.md](../DIRECTION.md).

They are checked with `event-horizon-lua-check check <folder>` (no game binary). To run
them in a real Event Horizon game, build `-p event-horizon` — not `-p horizon-client`
(see [AGENTS.md](../AGENTS.md#build--check-read-this-before-compiling-the-game)).

To install one, copy its folder to `horizon-mods/<id>/` in the game folder, where `<id>` is the
`id` in its `horizon-mod.toml` (for example `horizon-mods/loot_hook_sample/`), and enable it in
the Mods screen (or add `mod.<id>:true` to `horizon-mods.txt`).

- `loot-hook/`: uses the `container_loot_filled` hook (listen, answer field `drops`). For the
  vanilla table `minecraft:chests/simple_dungeon` it keeps the rolled drops and adds one diamond.
- `asset-settings/`: declares one toggle setting, `loud`, read with `horizon.setting`. The command
  `greet` (run through `run_mod_command`) answers in capitals when it is on. It also ships
  `assets/asset_settings_sample/lang/en_us.json`, published under the mod's namespace.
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

The `leech`'s entity type also carries `part_scales`: its right arm grows (1.0 to 3.0) and its left arm shrinks (1.0 to 0.4) with `parasite_slice:infection`'s `level`, drawn from the synced value on every client. Visual only.

The infection level also slows the `leech`: `main.luau` sets its `movement_speed` from the same factor that shrinks its `right_leg` (`0.35 * clamp(1 - 0.08 * level, 0.3, 1)`), through `LivingRef::set_attribute_base`. See `design-limp-hobble.md` for the measurement.

Known and accepted in the sample (checked in a real game on 2026-12-01):

- `leech_big` (zombie template, 40 max health, speed 0.35, no texture, no `fire_immune`) summons and reports
  those attributes, beside a `leech` at 8 max health. Only `leech` carries the infection logic and the
  texture; `leech_big` is a plain stat variant. Without `fire_immune` it burns in daylight like a zombie
  (its health was 35 of 40 four seconds after the summon at noon).
- `fire_immune: true` stops a zombie clone burning, but a zombie clone that wears a helmet still gets the
  zombie's sun-protection behaviour (`SunProtectionWear`) in daylight. Not changed: no helmeted leech is in
  the slice.

- `organ-box/`: a menu with two slots whose items the server moves (card #103). `data/` declares the menu type
  (`organ_box:box`, 2 slots) and a screen for it; `main.luau` opens it with `/organ_box` and does everything a click
  does in a `menu_clicked` handler: take and drop a stack with the cursor, and shift-click between the box and the
  inventory. It needs the `players` and `inventory` powers (the owner grants them in the Mods
screen, stored in `horizon-mods.txt`).

- `vertical-sight/`: the reads a tactical mob needs (#58, #59): `LevelRef:heights` for a ring of columns in one call,
  `LevelRef:clip` to each column top and `LivingRef:has_line_of_sight`, with the policy (dy, pitch, what counts as high
  ground) in Lua. The command `vertical_sight` prints the scores.
