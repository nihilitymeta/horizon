# Packaging: one Mods identity (migration)

**Decision (2026-12-06):** drop the separate Lua mod identity. Players see one Mods
list. A Lua mod is a Horizon mod package, not a second universe under `lua-mods/`
with `.hlua` and its own menu rows.

Direction overview: [DIRECTION.md](DIRECTION.md). Runtime facts for the current `.hmod`
host: [lua-modding.md](lua-modding.md).

## End state

| Today (separate identity) | Target |
|---|---|
| Install dir `lua-mods/` | Same install dir as other mods (`horizon-mods/`) |
| Archive `.hlua` | `.hmod` (zip) |
| Manifest `lua-mod.toml` | `horizon-mod.toml` with a Lua declaration (exact keys TBD in implementation) |
| Enable / powers in `lua-mods/enabled.toml` | Same enable path as other mods (`horizon-mods.txt` / Mods screen toggles); powers granted in that shared UI |
| Mods screen: installed rows, then Lua rows from `LuaProvider` | One list; no “Lua after the others” append |
| Dev: `--lua-mod PATH` | Prefer `--dev-mod PATH` (or one alias during transition) |
| Content namespace `lua_<id>` | Prefer the mod’s own id as namespace (match content mods) |
| Samples under `docs/event-horizon/lua-samples/` as `lua-mod.toml` folders | Same samples as `horizon-mod.toml` folders with `[lua]` |

What stays:

- The **Lua host** as a built-in (`event_horizon_lua`): it still sandboxes, budgets,
  and runs scripts. It stops being a second storefront.
- `/luareload` and folder-based reload for **dev** packages.
- Sandbox, powers, and time/memory limits (mechanism can move; the safety idea stays).

What goes (after migration):

- Player-facing talk of “Lua mods” as a different kind of install.
- `.hlua` as a shipping format.
- A dedicated Lua block on the Mods screen fed only by `horizon_hooks::mod_entries`.
- Teaching authors `lua-mod.toml` as the long-term manifest.

## Why this shape

- Parasite and modkit already aimed at `horizon-mod.toml` / `--dev-mod`; the separate
  `.hlua` path was for menu clarity, not a better package model.
- One list cuts player confusion and removes a permanent fork UI surface.
- Content the host already republishes can sit in the same package the game selected.

## Implementation phases

Do not invent a third format while migrating. Each phase should leave the game
bootable; prefer a short dual-read window over a big bang.

### Phase A — Package contract (engine)

1. Define how a `.hmod` opts into Lua (proposed sketch, to confirm in code):
   - `horizon-mod.toml` fields shared with content mods (`id`, `version`, `side`, …).
   - A Lua section or capability that names entry scripts (today’s `entries` /
     `main.luau`) and requested `powers`.
   - `assets/`, `data/`, `lang/` as today for content mods; drop the forced `lua_`
     namespace prefix unless something still requires it.
2. Teach `event-horizon-lua` to discover selected Horizon packages that declare Lua,
   not only `lua-mods/` scans.
3. Wire enable/disable through the normal mod selection path so the Mods screen’s
   existing toggles apply.

### Phase B — Mods UI

1. Stop appending separate Lua rows after installed mods
   (`mods_screen.rs` + `LuaProvider` as the only listing path).
2. Surface Lua-only concerns (powers, refusals, settings) on the **same** panel used
   for other mods, or on the shared settings path — not a parallel row type forever.
3. Keep refusal reasons visible (bad package, missing dependency, denied power).

### Phase C — Remove the old storefront (EVE-57)

1. Stop documenting `.hlua` / `lua-mods/` as the install story.
2. Dual-read `lua-mods/` only if needed for one release, then delete discover of that
   tree (or keep as a deprecated alias that loads into the same selection).
3. Retire or shrink `horizon_hooks::mod_entries` once nothing needs a Lua-only
   provider.
4. Convert `docs/event-horizon/lua-samples/` and e2e fixtures to the new package shape.

Status: the player UI no longer lists legacy `lua-mods/` / `.hlua` packages. They remain
a compatibility read path only; the normal `.hmod` / `horizon-mod.toml` shape is the
install story, and samples and e2e fixtures use it.

### Phase D — Parasite

1. Port feature branches off `@modkit` onto Event Horizon’s `horizon.*` API **and**
   the shared `.hmod` manifest (not `lua-mod.toml`).
2. Engine verbs only when that port is blocked.

## Open points to settle in the first packaging PR

These are implementation choices, not product questions (product is decided):

1. Exact `horizon-mod.toml` keys for scripts and powers (`[lua]`, capability name, …).
2. Whether powers live only in the manifest + shared grants UI, or also in a file next
   to `horizon-mods.txt`.
3. How long to dual-read `lua-mods/` for existing test folders.
4. Namespace: keep `lua_<id>` during dual-read or switch immediately to `id`.

## Out of scope for packaging

- Binding more hooks “while we’re here.”
- Rewriting sandbox/budgets unless the new load path requires it.
- Implementing speculative `design-*.md` UIs.

## Success check

- A player installs one `.hmod`, toggles it on the normal Mods screen, and Lua runs.
- No second install folder or archive extension in author or player docs.
- Parasite (feature branch) loads as that kind of package without modkit.
