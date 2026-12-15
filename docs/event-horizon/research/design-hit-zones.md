# Design: hit zones and per-limb hitboxes for mod mobs

> **Proposal only.** Not the roadmap. Do not implement from this note alone — see
> [DIRECTION.md](../DIRECTION.md).

Goal ([#89](https://github.com/nihilitymeta/horizon/issues/89)): each limb of a mod mob has its own hitbox,
set by hand by the mod (owner decision, 2026-12-01: not derived from the limb's scale), and where a hit lands
(head, chest, arm, leg) changes what it does: a head hit hurts more or dazes, a leg hit slows or makes the mob
limp, a chest hit is the plain case. Rule from [rust-or-lua.md](../rust-or-lua.md): Rust provides the verbs, Lua
composes them. This note is the design and the split into cards; nothing in it is built yet.

## Decision

| Question | Answer |
|---|---|
| Are a mod mob's limbs entities, as the dragon's parts are? | **No.** A limb box is geometry of one entity: no entity id, no packet, no residency, no save. The dragon stays bespoke. |
| Who decides which zone a hit landed in? | **The server**, from the attacker's eye and look (melee) or the projectile's path (projectiles). A client never names a zone. |
| Where do the boxes come from? | The entity type's data file: `hit_parts` (part name to box and zone) and `hit_zones` (zone to damage multiplier). Fixed boxes in the mob's own frame, turned with its body (and the head with its head). Not the animated skeleton. |
| What does Rust provide? | The resolver (which part a ray or path meets), the per-zone damage multiplier, the zone in a new `living_zone_hit` hook, and the F3+B debug drawing. |
| What does Lua compose? | What each zone does beyond the multiplier: slow, limp, daze, drops, sounds. Two missing verbs are cards here (a mob effect, a named attribute modifier). |
| Do limb boxes replace the body box? | **Not at first.** The vanilla body box stays for movement, pathing, picking and the broad phase; limbs only choose the zone inside it. "Limbs only" is card 11, now wanted and the default for a type with parts (Decisions, 1). |
| Cost | Nothing per tick. Per hit on a mob whose type has parts: one rotation and at most 16 slab tests. |

## The need

The parasite mod wants hits to matter by place: a leech shot in the leg should limp
([design-limp-hobble.md](design-limp-hobble.md) already turns a leg value into walking speed), a blow to the head
should hurt more or daze. Today a mod mob is one box, so every hit is the same hit.

## What exists (checked in the tree at `e4c2bac`, 2026-12-05)

### The ender dragon's parts

The only multipart entity is the dragon, and it is bespoke:

- Eight parts (head, neck, body, tail1-3, wing1-2), each a `DragonPart` holding its position, previous position,
  an attachment lifetime and a UUID (`crates/horizon-client/src/game/mobs/dragon/residency.rs:10`;
  `dragon.rs:523`). Their sizes are a constant table (`PART_SIZES`, `dragon.rs:677`) and each part box is an
  axis-aligned box at the part's position (`part_box`, `dragon.rs:776`). The positions are recomputed every tick
  from the yaw and the flight history (`place_dragon_parts`, `dragon.rs:2979`).
- Ids: the dragon takes its own id and reserves the next eight for its parts
  (`assign_dragon_and_crystal_ids`, `dragon.rs:1533`: `next_entity += 8`), as vanilla's constructor does.
  Retiring the dragon forgets the attachments of all nine ids (`discard_resident_dragon`, `residency.rs:46`).
- How a client learns part ids: nothing is sent per part. A client that knows the dragon's id computes part `i`
  as `dragon.id + 1 + i` (`remote_dragon_part_hit`, `dragon.rs:5233`), as vanilla's client does when it builds
  the dragon from its add-entity packet. This works only because both sides hard-code the dragon class.
- How a client's attack on a part is routed: the client's crosshair pick offers the part's id
  (`remote_vehicles.rs:135` for uses, `:293` for attacks), and sends the vanilla `Attack { id }` packet
  (`crates/horizon-protocol/src/packets/play.rs:1085`; `Interact` with a location is `play.rs:1435`). On the
  server, `guest_attack` (`game/network/lan_actions/interaction.rs:520`) finds the part's box
  (`guest_target_box`, `:207`, through `tracked_special_box`, `residency.rs:99`), checks border and reach,
  turns the guest towards the part's centre (`look_at_entity`, `:100`) and runs the swapped-in player's
  `attack()` (`:702`), which picks the part again (`dragon_hit`, `dragon.rs:2156`) and hurts it
  (`attack_dragon`, `game/items/special_attacks.rs:25`; `hit_special`, `dragon.rs:1724`).
- Damage routing: `EnderDragon.hurt(part, ...)` scales damage on every part but the head and neck to
  `damage / 4 + min(damage, 1)` (`dragon.rs:878`, also `reaches_base_check`, `:848`) before the living-entity
  hurt. The port treats the neck like the head (`dragon.rs:6`), as 26.3 does: `EnderDragon.hurt` scales only
  when `part != this.head && part != this.neck` (checked in the decompiled 26.3 source, 2026-12-05).
- Projectiles target parts through reserved local ids (`SPECIAL = u32::MAX - 4096`, `dragon.rs:118`;
  `special_targets`, `:1691`), which `projectile_targets` appends to the mob boxes
  (`game/mobs/creatures/projectile_targets.rs:136`).
- Explosions hit the body and each part separately (`explosion_hits`, `dragon.rs:1051`).
- F3+B draws the dragon's 16 x 8 box and each part's box (`debug_gizmos`, `game/interface/debug_keys.rs:1024`,
  parts at `:1297`, colour `gizmos::DRAGON_PART`).

Lesson: about 8 000 lines carry the dragon, and most of them are about it being a fight, not about parts. The
part-specific cost is ids, residency, commands and selectors (`administration/commands/selector_bounds.rs:33`),
attachments, and a pick and projectile path of its own. A generic seam that copied that shape would copy that
cost for every mod mob.

### How a hit finds a mob today

- **Melee, the player.** `attack()` (`game/entities/melee.rs:179`) takes the nearest mob along the view
  (`mob_hit`, `game.rs:6331`; `mob_hit_within`, `:6339`), a slab test of the eye ray against each mob's box
  (`ray_box`, `game.rs:2168`), and runs `attack_mob` (`melee.rs:245`), which computes the damage
  (`melee_damage_with_admission`: strength scale, smash bonus, critical multiplier, enchantments) and hurts the
  mob through `hurt_by_player` (`melee.rs:272`; `game/items/mace.rs:302`). The eye and look come from `aim()`
  (`game.rs:2297`).
- **Melee, a guest or the window's own player.** Single player runs on a server thread and the window is its
  client, so every player attack arrives as `Attack { id }` and runs `guest_attack`. For a mob it skips the
  re-pick and calls `g.attack_mob(index)` directly (`interaction.rs:662`) with the guest swapped into `Game`, so
  the guest's last reported yaw and pitch are what `aim()` reads. The packet carries no hit point.
- **Projectiles.** Each tick an arrow clips its path against blocks, then against every target box near its path
  (`step_move_and_hit`, `crates/horizon-client/src/arrows.rs:996`), with vanilla's growing margin
  (`entity_hit`, `:1083`), and returns `Hit::Entity { who, at }` (`:1058`; the type at
  `crates/horizon-client/src/projectiles.rs:426`) with the point where the path met the box. The game routes it
  in `projectile_hit` (`game/mobs/creatures/mod.rs:5349`); damage to a mob goes through
  `damage_projectile_with_weapon` (`game/mobs/creatures/death_weapon.rs:53`, called at `mod.rs:5580` and
  `:5642`). A mob's target box is `Mob::bounds()` (`projectile_targets.rs:141`;
  `crates/horizon-client/src/mobs.rs:3938`).
- **Everything else** (explosions, fire, fall, magic, thorns, a sweep's other targets, mob melee) has no ray or
  path into the victim.

### Damage hooks

- Native mods hear `living_incoming_damage` (change or cancel the hit's `DamageContainer`) and
  `living_damage_post` (`crates/horizon-mod-vocab/src/hooks/notes.rs:1524`). Their source is `HurtSource`
  (`crates/horizon-mod-vocab/src/entity/health.rs:191`): type, causing, direct, position. No hit point, no part.
- **Lua hears neither.** They are not in the hooks a Lua mod may use (`EMITTED`,
  `crates/event-horizon-lua/src/generated/hooks.rs:5740`; not in `OnHook` in
  `crates/event-horizon-lua/lua-types/horizon.d.luau`). Lua has `attack_entity`, `critical_hit`,
  `projectile_impact` (which carries `at`), `entity_damaged_detail` (armor stands only) and `living_speed`.
- The hook surface keeps published signatures: `entity_damaged_detail` exists as a separate hook "because
  `living_damage_post` keeps its published signature" (`hooks/entity_damaged_detail.rs:10`). Adding a zone to
  `HurtSource` would break that; a new hook does not.
- Hooks fire after a hit, not inside it, when they need a host: the dragon queues phase changes a hit asked for
  because "there is no hook host inside a hit" (`dragon.rs:502`).
- Lua write verbs on a living entity: `set_attribute_base`, `set_health`, `heal`, `EntityRef:hurt`,
  `play_sound` (`horizon.d.luau:4467` onwards). **There is no verb to give a mob effect and none to add an
  attribute modifier** (the modifier verbs exist only on an unspawned mob,
  `crates/horizon-mod-vocab/src/entity/unspawned_mob.rs:73`).

### How a mod mob is defined

- `data/<mod>/horizon/entity_type/<name>.json`, a copy of one of seven templates, parsed with
  `deny_unknown_fields` (`crates/horizon-mod-package/src/content/entity_type.rs:10`). A new key needs a field
  there, a line in the content row writer (`crates/horizon-client/src/mod_content/entity_sounds.rs:54` is how
  `part_scales` is passed on) and a parse into `MobType` (`mobs.rs:291`, `:607`).
- The mob keeps its template's model and size ([lua-modding.md](../lua-modding.md), "Declaring a mob"), so a
  zombie-template leech has the zombie's parts: `head`, `body`, `right_arm`, `left_arm`, `right_leg`,
  `left_leg`. New bodies are [#106](https://github.com/nihilitymeta/horizon/issues/106)'s subject.
- `part_scales` already names model parts and scales them from a synced attachment value: on the client, each
  tick (`refresh_part_scales`, `game/modding/part_scales.rs:35`), applied last in the pose
  (`apply_part_scales`, `mobs/anim.rs:898`). Visual only; the server never computes it.
- The model's pose (limb swing, head turn) is computed by the client's renderer (`mobs/anim.rs`). The server
  knows the mob's position, `body_yaw`, `head_yaw` and `head_pitch` (`mobs.rs:1573`-`1578`) and its size
  (`dims`, `mobs/living.rs:422`, which an `entity_size` answer can change), not its limb poses. Vanilla's
  server does not either: `setupAnim` is client code.
- OptiFine CEM (`crates/horizon-optifine/src/cem/`, `crates/horizon-client/src/mobs/cem.rs`) names and reshapes
  model parts, but it is a client resource pack: a player's pack must never change where the server thinks a
  hit landed.

### Who can join

- A mod that adds an entity type is side `both`, and a client without it is refused
  ([lua-modding.md](../lua-modding.md):103). Event Horizon's executable refuses vanilla Java clients outright
  (`crates/event-horizon/src/main.rs:21`, `require_horizon_clients`).
- So a vanilla client never sees a mod mob. The design still adds no packet and uses only vanilla's `Attack` and
  `Interact`, so it holds for any client that speaks protocol 777, and it changes nothing about vanilla mobs.

## How others do it

Fetched on 2026-12-05 unless marked inferred.

| System | Shape | What we take |
|---|---|---|
| Vanilla `EnderDragonPart` (as ported, above) | Parts are entities with ids `parent + 1 + i`; the client builds them itself; damage scaled per part by the parent. | Parent-side scaling is the right place for a multiplier. Part entities only work for a class both sides hard-code. |
| Forge `PartEntity` (Forge 1.18.2 javadoc; Forge forum thread "[1.17.1] Multipart Entity interaction") | `isMultipartEntity()` and `getParts()` on the parent; the mod's `recreateFromPacket` sets part ids from the packet's id, as the dragon does; the parts are not in the level's entity storage, and the forum thread reports `getEntities` not returning them. The mod must be on both sides. NeoForge keeping the class is inferred, not checked. | The id trick needs custom client code per class. We have a data-driven type, so we do without ids. |
| First Aid (ichttt; the source of RLCraft's locational damage; GitHub source and RLCraft wiki) | Players only. Fixed slot boxes as fractions of the player's box (legs 0.15-0.4 of the height, chest 0.4-0.75, head 0.75-1.0 while sneaking, `PlayerSizeHelper`); a projectile's step (`position` to `position + motion`) is clipped against the boxes inflated by 0.01, 0.1, 0.2, 0.3 in turn, nearest entry wins; melee from mobs uses a distribution, else random. Debuffs: legs slowness, arms mining fatigue or weakness, head nausea (wiki). | Fixed boxes are enough for players to feel locational damage. Boxes relative to the entity's size scale for free. Clip the projectile's own step, with vanilla's margin. |
| Star Citizen (RSI comm-link "Healing Your Spacemen") | Ten limbs, each with its own health and states (Normal, Hurt, Damaged, Ruined); a damaged leg drops the player to a crawl; a ruined arm cannot aim two-handed weapons. | Per-limb health and states are rules on top of zones: in our split, Lua with attachments. |
| Counter-Strike (Counter-Strike wiki, "Hitbox") | One multiplier per zone: head 400%, chest and arms 100%, stomach 125%, legs 75%. | The per-zone multiplier is the whole of what the engine must own. |

## Proposed design

### Parts are geometry of one entity

A mod mob with `hit_parts` is still one entity: one id, one body box, one health, one save. Its parts exist only
while a hit is being resolved, computed from the type's data and the mob's position, rotations and size. This
avoids everything the dragon's parts cost (ids, residency, attachments per part, selector and command cases, a
second pick path) and needs nothing from the client beyond the data it already has.

### Data format

Two keys on a living entity type, both optional:

```json
{ "template": "minecraft:zombie",
  "hit_parts": {
    "head":      { "box": [-0.25, 1.5,  -0.25,  0.25, 2.0,  0.25 ], "zone": "head", "follows": "head", "pivot": [0, 1.5, 0] },
    "body":      { "box": [-0.25, 0.75, -0.125, 0.25, 1.5,  0.125], "zone": "chest" },
    "right_arm": { "box": [-0.5,  0.75, -0.125, -0.25, 1.5, 0.125], "zone": "arm" },
    "left_arm":  { "box": [ 0.25, 0.75, -0.125, 0.5,  1.5,  0.125], "zone": "arm" },
    "right_leg": { "box": [-0.25, 0.0,  -0.125, 0.0,  0.75, 0.125], "zone": "leg" },
    "left_leg":  { "box": [ 0.0,  0.0,  -0.125, 0.25, 0.75, 0.125], "zone": "leg" }
  },
  "hit_zones": {
    "head": { "damage": 1.5 },
    "arm":  { "damage": 0.8 },
    "leg":  { "damage": 0.75 }
  },
  "default_zone": "chest" }
```

| Key | Meaning |
|---|---|
| `hit_parts` | Part name (`[a-z0-9_]`, 1 to 32 characters, at most 16 parts, the same caps as `part_scales`) to a part. The name should be the model part's, so `part_scales`, the debug view and Lua agree on it, but a name the model lacks is allowed (a "weak spot"). |
| `box` | `[x0, y0, z0, x1, y1, z1]` in blocks, `x0 < x1` and so on, in the mob's own frame at its type's base size: origin at the feet's centre, `+y` up, `+z` the way the mob faces, `+x` the mob's left. (A mob with yaw 0 faces south, `+z`; its left is east, `+x`.) Each value within ±8. |
| `zone` | The part's zone: `[a-z0-9_]`, 1 to 32 characters. `head`, `chest`, `arm` and `leg` are the documented ones; a mod may add its own (`tail`, `weak_spot`). At most 8 distinct zones per type. |
| `follows` | `body` (default): the box turns with `body_yaw`. `head`: it turns with `head_yaw` and `head_pitch` about `pivot` (required then, same frame and units). |
| `hit_zones` | Zone to `{ "damage": m }`, `0 <= m <= 10`, default 1. A zone named by a part but missing here has multiplier 1. A zone here that no part names is refused. |
| `default_zone` | The zone a hit gets when it has a ray or path but meets no part box (see the miss rule). Default `chest`. It need not have a part. |

Validation lives in `horizon-mod-package` with the other entity-type checks and refuses the mod with a message
that names the file and the part. Only a living type may set these keys (as `part_scales`).

Sizes: the boxes are scaled by the mob's current size over its type's base size (`dims` width ratio on `x` and
`z`, height ratio on `y`), so a baby, the `minecraft:scale` attribute and an `entity_size` answer all carry the
parts with them. First Aid gets the same effect by giving boxes as fractions of the body box.

Boxes may stick out of the body box, but while the body box is the broad phase (below) the part outside it can't
be hit; the loader logs a warning when a box sticks out by more than 0.1 block at base size.

### Fixed boxes, not the animated skeleton

The server has no limb poses: the renderer computes them per frame on each client, as vanilla's `setupAnim`
does. Posed boxes would mean running model animation on the server for every mob that can be hit, and the
client's and server's poses would disagree anyway (interpolation, client-only animation state). Fixed boxes in
the body frame, with the head turning, are what the owner asked for (boxes by hand) and what First Aid ships.
A walking leg swinging out of its box is a visual mismatch of a few pixels.

Limb scaling: by default a part box does not follow `part_scales` (owner decision: boxes by hand). An optional
`"scale_with": "<part_scales entry>"` (card 10) scales the box about its `pivot` by the same
`clamp(base + per_unit * value, min, max)`, read on the server from the attachment itself, so a grown arm keeps
its own, larger box.

### Detection

One resolver, a pure function in the client library next to the mob types (`crates/horizon-client/src/mobs/`):

```text
resolve(parts, pose, from, to) -> Option<ZoneHit { part, zone, point }>
pose = (position, body_yaw, head_yaw, head_pitch, size ratio)
```

It moves the segment into the mob's frame (one rotation by `-body_yaw` about the feet, and for `head` parts a
second one about the pivot), and slab-tests each part box. The part whose box the segment enters first wins.

- **Melee (a player).** In `attack_mob`, after the mob is chosen: the segment is the attacker's eye along `aim()`
  out to the attack reach. On the server this is the guest swapped in, with the yaw and pitch of its last
  movement packet. The client's attack packet probably reaches the server before that tick's rotation (inferred
  from vanilla's client loop, not checked), so a fast flick can be a tick behind; the miss rule absorbs it.
  Vanilla does no lag compensation, and neither does this.
- **Projectiles.** In `damage_projectile_with_weapon` and the arrow and thrown paths that hurt a mob: the
  segment is the projectile's step from its previous position through `at` and on along its velocity, as First
  Aid clips the projectile's own step. Every shooter counts: a skeleton's arrow can hit a leg too.
- **No zone** (`zone = nil`, multiplier 1): explosions, fire, lava, fall, magic and effects, thorns, a sweep's
  other targets, `/damage`, `EntityRef:hurt` from a mod, and mob melee (a mob has no aimed ray; vanilla's
  `Mob.doHurtTarget` tests reach, not a line).
- **Miss rule.** A segment that meets the body box but no part box (a gap between the legs, a tick of rotation
  lag, the projectile margin) takes the part whose box is nearest the segment, if it is within 0.3 block (the
  largest projectile margin); otherwise `default_zone`. Decision 3 keeps this rule; the owner expects to rebalance it later.
- **Server authority.** Only the server resolves. A client never sends a zone, so a modified client cannot
  claim head hits, and nothing new reaches the anticheat.

Cost: the broad phase is what exists (the pick and the projectile's target list test the body box). The narrow
phase runs only for a hit that already landed on a mob whose type has parts: two sines and cosines, at most 16
slab tests, no allocation. The parts are not stored or updated per tick, so a thousand idle leeches cost
nothing.

### Routing

The zone's multiplier scales the hit's whole outgoing amount, after the critical multiplier and enchantment
bonus (melee) or the arrow's damage (projectiles), and before `hurtServer`. That is where vanilla scales the
dragon's part hits (`EnderDragon.hurt`, before `reallyHurt`), and it means:

- armor, Resistance, protection and the invulnerability cooldown work on the zoned amount, as on a critical hit;
- native `living_incoming_damage` listeners see the zoned amount and can still change it;
- a vanilla mob is untouched: no parts, no multiply, not even a branch beyond `kind.hit_parts.is_empty()`.

### Collision and targeting

The body box keeps its jobs: block collision, pathing, pushing, the crosshair pick, the projectile target list,
explosions' exposure, F3+B. Limbs only choose the zone inside it. This answers the issue's first open question
with "add to it" for the first cards, because replacing it touches movement and pathing, which run on one box in
vanilla and in `mobs/nav.rs`.

A later opt-in, `"hit_mode": "limbs"` (card 11), makes the parts the only thing a hit can land on: the client's
pick (`mob_hit_within`) and the projectile narrow phase skip a body-box hit that misses every part (an arrow
flies on between the legs), and the server refuses an attack whose ray meets no part. Movement and pathing still
use the body box. Both sides have the type's data, so no packet is needed. It is a separate card because it
changes the pick, the projectile path and the guest attack check, and because it is an owner choice.

### Lua surface

A new hook, listen-only, server side, declared in `horizon-mod-vocab` and generated for Lua and native mods:

```luau
horizon.on("living_zone_hit", function(event)
	-- event.entity: LivingRef (the mob hit), event.kind, event.part, event.zone,
	-- event.multiplier, event.amount (after the multiplier, before armor), event.landed,
	-- event.damage_type, event.causing, event.direct (network ids, 0 for none), event.at {x, y, z}
	if event.zone == "leg" and event.landed then
		local v = horizon.attachment_get(event.entity:entity(), "parasite_slice:injury") or { leg = 0 }
		horizon.attachment_set(event.entity:entity(), "parasite_slice:injury", { leg = v.leg + 1 }, { sync = true })
	end
end)
```

- Fired once per hit that has a zone, after the hit is over (as the dragon settles phases after a hit), so the
  handler holds a live `LivingRef` and may write in the same turn. The parasite sample today queues work from
  id-only events and finds the mob again in `level_tick_post` ([parasite slice](https://github.com/nihilitymeta/horizon-lua-examples/blob/main/parasite-slice/main.luau)); a
  handle in the event avoids that.
- A new hook rather than a zone in `HurtSource`: published signatures stay as they are.
- What Lua composes per zone, with the verbs it needs:

| Effect | How | Verb exists? |
|---|---|---|
| More or less damage | The data's multiplier. | Rust, this design. |
| Limp or slow after a leg hit | Raise a synced attachment value; the limp rule sets speed from it ([design-limp-hobble.md](design-limp-hobble.md), slice 2); `part_scales` can shrink the leg. | Yes (`attachment_set`, `set_attribute_base`). A named modifier is better (card 8). |
| Daze after a head hit | Slowness, Nausea or Weakness for a few seconds. | **No**: card 7 (an allowed `/effect give` command works meanwhile, `[command_allow]` in [lua-modding.md](../lua-modding.md)). |
| Head-shot drops | Remember the last zone in an attachment; `loot_drops` reads it. | Yes. |
| A sound or particles on a head hit | `EntityRef:play_sound`, level sounds. | Yes. |
| Per-limb health (Star Citizen style) | Attachment fields per part, states and thresholds in Lua. | Yes. |

Changing the multiplier from Lua per hit (a pre-hit answer) is card 13 (Decisions, 5), opt-in per type.

### Saves

Nothing new is saved. The parts and multipliers are type data, read from the mod each start. What a zone hit
leaves behind lives where it already persists: attachments (saved with the entity, synced when the mod asks),
effects and attribute modifiers (the mob's own save). Card 8 checks a modifier survives a save and reload, which
is the limp note's open question for the base value.

### Multiplayer and sync

- The type's data is in the mod, and the mod is on both sides (side `both`), so a client has the parts for its
  debug view and, later, its pick, with no packet.
- Zone effects reach clients through what they change: health, effects, attributes, synced attachments,
  `part_scales`. The zone itself is not sent; a mod that wants a client to show it plays a sound or sets an
  attachment.
- LAN guests, the window's own player (on the server thread) and dedicated servers all reach `attack_mob` and the
  projectile paths on the server, so one implementation serves all three.

### Debug view

F3+B (vanilla's hitbox toggle; `debug_gizmos`, `debug_keys.rs:1024`) also draws each mob's parts as boxes turned
with the mob, from the same resolver code, coloured by zone (head, chest, arm, leg, other: new constants in
`crates/horizon-client/src/gizmos.rs`, drawn as twelve `line`s per box). Only types with `hit_parts` draw
anything new. This is how a mod author fits boxes by hand: edit the JSON, restart (`/luareload` reads scripts
only and does not republish data files, `crates/event-horizon-lua/src/reload.rs:13`) and look.

### Off by default and vanilla compatibility

- A type without `hit_parts` behaves exactly as now. Vanilla mobs cannot have parts: the keys exist only in mod
  entity-type files, and a mod cannot put files in `minecraft:` (rust-or-lua.md).
- No packet, no new entity, no change to `Attack` or `Interact`; the server decides.
- Parity harnesses see no change: no vanilla code path changes when no type has parts.

### Not in this design

- **Zones on players** (mobs or players hitting a player): changes vanilla combat, and a player's body is not a
  mod type. Decision 2 asks for it (card 12).
- **Porting the dragon onto this.** Its parts are vanilla entities with ids a vanilla client relies on; they stay.
- **Animated (posed) boxes.** See above.

## Cards

In order. Sizes: XS under an hour, S a day, M a few days.

1. **Hit parts in the entity type data**
   - **Task:** Add `hit_parts`, `hit_zones` and `default_zone` to `EntityType` (`horizon-mod-package`) with the
     validation above, pass them through the content row (`mod_content/entity_sounds.rs`), and parse them into
     `MobType` as a precomputed `HitParts` (boxes as `f64`, zones interned, multiplier per part).
   - **Done when:** package tests accept the zombie example and refuse each bad case (17 parts, an unknown
     zone in `hit_zones`, a box with `x0 >= x1`, a value past ±8, `follows: head` without `pivot`, the keys on a
     thrown type); a built content root's `MobType` for the example carries six parts; `lua-modding.md`'s key
     table has the rows.
   - **Size:** S. **Depends on:** none.
2. **Zone resolver**
   - **Task:** A pure function in `crates/horizon-client/src/mobs/` that resolves a segment against a mob's
     parts (body and head frames, size ratio, the miss rule), returning part, zone and point.
   - **Done when:** unit tests with hand-computed expectations: a ray at yaw 0, 90 and 225 hits the expected
     part; a head turned 90 degrees moves the head box; a baby's parts are half height; a ray between the legs
     takes the nearer leg within 0.3 and `default_zone` beyond it.
   - **Size:** S. **Depends on:** 1.
3. **F3+B draws hit parts**
   - **Task:** In `debug_gizmos`, draw each mob's parts, turned, coloured by zone, from the resolver's transform.
   - **Done when:** a real-game screenshot of a zombie-template mob with the example parts shows the boxes on the
     model while it walks and turns its head, on a host and a second player's client.
   - **Size:** S. **Depends on:** 1, 2.
4. **Melee hits take their zone's multiplier**
   - **Task:** In `attack_mob`, resolve the zone from the attacker's `aim()` for a mob whose type has parts, and
     scale the amount before `hurt_by_player`. Keep the zone for card 6.
   - **Done when:** in a real game, a full-charge hit on the example mob's head takes 1.5 times the health of a
     chest hit with the same weapon, from the host's window and from a LAN guest; a plain zombie takes what it
     took before; the existing melee and parity tests pass.
   - **Size:** M. **Depends on:** 2.
5. **Projectile hits take their zone's multiplier**
   - **Task:** Resolve the zone from the projectile's step for arrows, tridents and thrown types that hurt a mob
     with parts, and scale the shot's damage.
   - **Done when:** in a real game, an arrow into the example mob's leg and one into its head deal damage in the
     data's ratio (0.75 to 1.5), whoever shot them.
   - **Size:** S. **Depends on:** 2 (and 4 for the shared scaling helper).
6. **`living_zone_hit` hook**
   - **Task:** Declare the hook in `horizon-mod-vocab` with the payload above (`LivingRef` handle), regenerate
     the Lua bindings ([sync.md](../sync.md) section 4), fire it after each zoned hit from cards 4 and 5.
   - **Done when:** a Lua test mod logs `zone`, `part`, `amount` and `landed` for a melee and an arrow hit in a
     real game, and writes an attachment from the handler in the same turn; `lua-modding.md` documents it.
   - **Size:** S. **Depends on:** 4, 5.
7. **Lua verb: give a living entity a mob effect**
   - **Task:** `LivingRef:add_effect(id, ticks, amplifier)` through the seam procedure in
     [rust-or-lua.md](../rust-or-lua.md), behind the `world` power, with a per-turn cap.
   - **Done when:** a Lua mod gives a mob Slowness II for 60 ticks and the mob moves slower in a real game; an
     unknown effect id and a non-finite duration are refused.
   - **Size:** S. **Depends on:** none.
8. **Lua verb: named attribute modifier**
   - **Task:** `LivingRef:set_attribute_modifier(attribute, id, amount, operation)` and
     `remove_attribute_modifier(attribute, id)`, so a slow stacks on the base instead of overwriting it.
   - **Done when:** in a real game a modifier of -0.5 `add_multiplied_total` on `minecraft:movement_speed` halves
     the mob's `attribute_value`, survives a save and reload, and removing it restores the value.
   - **Size:** S. **Depends on:** none.
9. **Parasite sample: zones end to end**
   - **Task:** Give the leech `hit_parts`; in `main.luau`, a leg hit raises its infection's leg value (the limp
     rule), a head hit dazes it (card 7), a kill by a head hit drops an extra organ.
   - **Done when:** checked in a real game with a second player: a leech hit twice in the leg covers less ground
     in 5 s than a control, a head hit slows it for 3 s, a head-shot kill drops the extra organ; the result is
     written into this note.
   - **Size:** S. **Depends on:** 4, 5, 6, 7, 8.
10. **Scaled limbs: a box follows its limb's `part_scales`**
    - **Task:** `scale_with` on a part: the server reads the attachment value a `part_scales` entry names and
      scales the box about its pivot.
    - **Done when:** a resolver test and a real-game F3+B screenshot show a leech's grown arm with a larger box
      that a hit outside the old box now meets.
      A part scaled to 0 (card 15) has no box: the resolver and its miss rule skip it, covered by a resolver test.
    - **Size:** S. **Depends on:** 2, 3.
11. **`hit_mode: "limbs"`: only the parts can be hit** (the default for a type with parts)
    - **Task:** For types that ask for it, the client pick, the projectile narrow phase and the server's attack
      check require a part, not only the body box.
    - **Done when:** in a real game, an arrow shot between the example mob's legs flies on, the crosshair does
      not select the mob through the gap, and a guest's attack aimed there is refused by the server.
    - **Size:** M. **Depends on:** 4, 5.

Cards 1 to 6 are the seam (about M + 4 S); 7 and 8 are general Lua verbs that other features want too; 9 proves
it; 10 and 11 are wanted (decisions 1 and 4); 12 to 14 come from decisions 2, 5 and 7. 15 to 18 come from decisions 8 to 14 (2026-12-14).

## Cards added by the decisions

12. **Zones for hits on players**
    - **Task:** Player hitboxes as fractions of the player's box (legs, chest, head; the head lower while
      sneaking), resolved by the card 2 resolver, behind a server setting that is off by default.
    - **Done when:** with the setting on, an arrow into a player's head and one into a leg deal damage in the
      configured ratio, from a guest and from the host; with it off nothing changes.
    - **Size:** M. **Depends on:** 2, 4, 5.
13. **Pre-hit multiplier from Lua (`zone_hook`)**
    - **Task:** A type may set `zone_hook: true`; its zoned hits then run one Lua turn before mitigation that may
      answer a multiplier (clamped 0 to 10), with the per-turn budget of other hooks.
    - **Done when:** a Lua mod that answers 0 for a leg hit makes that hit deal nothing; a type without the key
      runs no Lua per hit.
    - **Size:** S. **Depends on:** 4, 5, 6.
14. **Zones for vanilla types**
    - **Task:** `horizon.entity_part("minecraft:zombie", { hit_parts = ... })` gives a vanilla type zones, behind
      a server setting; a vanilla type no mod names is untouched.
    - **Done when:** with the setting on, a head shot on a plain zombie takes the data's multiplier; with it off, or
      with no mod, a zombie takes what it took before.
    - **Size:** S. **Depends on:** 1, 4, 5.

## Cards added by the 2026-12-14 decisions

Owner goals for this session: limbs that can be severed and change the mob's behaviour, limbs that grow or shrink
with the mob's condition, and accurate targeting of body parts for hitting, injecting and disinfecting. Cards 15
to 18 close the gaps decisions 8 to 14 name. Their sizes and contracts are not settled yet; each needs an Expected
Contract and an independent "Done when" before promotion.

15. **Hide a part completely**
    - **Task:** Let a `part_scales` entry reach scale 0. At 0 the part is hidden: not drawn (nor anything worn or
      held on it) and not hittable.
    - **Contract:**
      - Package: `min` may be 0 (today at least 0.1). A `min` below 0 or above `max` is refused with the file and
        part named; `max` stays at most 4. `PartScale::scale(value)` is still `clamp(base + per_unit * value, min,
        max)`, so with `min: 0` a value that drives the result to 0 or below gives exactly 0.0.
      - Client: a part at scale exactly 0.0 draws nothing on both the GPU-posed and the CPU skin paths, equipment
        layers included, and no NaN reaches the shader. The existing pose scale may already be enough; if a
        degenerate matrix gives NaN lighting, skip the part's draw instead.
      - Hit box (so cards 10 and 15 agree): a part at scale 0 has no box. The resolver and its miss rule skip it,
        so a hit through the old box lands on the body or on `default_zone`. Server and client read the same
        synced value.
      - Lua: no new verb. A synced attachment field drives it, for example `{ "attachment":
        "parasite_slice:injury", "field": "right_arm_lost", "base": 1.0, "per_unit": -1.0, "min": 0.0, "max": 4.0 }`
        hides the arm when the field is 1.
    - **Done when:** package tests accept `min: 0` and refuse `min: -0.1` and `min` above `max` with the part named,
      and `lua-modding.md`'s key table says "`min` is at least 0, and a scale of 0 hides the part"; a unit test shows
      `scale()` returns exactly 0.0 for base 1, per_unit -1, value 1, min 0; an offscreen render of a zombie-template
      mob with `right_arm` at 0 differs from the control only where the arm was, shows no arm pixels, logs no NaN,
      and hides armor on that arm too; in a real game with a second player, a Lua test mod sets the attachment at
      runtime and the arm vanishes on the host and on the second client and returns when the value goes back to 0.
    - **Size:** S. **Depends on:** nothing to build (the box side is card 10).
16. **Detached limb entity** (umbrella for 16a to 16e; decisions 11 to 14)
    - **Task:** Spawn a limb entity from a severed part. Split below.
    - **Size:** see the split. **Depends on:** 15.
    - **16a. Spike: draw one named model part alone.** XS or S. Done when a render test draws a zombie-template
      `right_arm` alone, with the zombie texture, at a `part_scales` size of 2.0. Depends on: none.
    - **16b. The limb template.** M. Physics (gravity, bounce, friction, rest), despawn timer, per-level cap, save
      and load, sync to clients. Done when: unit tests for rest on the ground, the timer, the cap (the 65th limb
      removes the oldest) and a save and reload round trip; in a real game a limb is visible on a second player's
      client. Depends on: 16a (build against a stub model meanwhile).
    - **16c. Lua verb to spawn a limb from a mob.** S. Spawns at the hit part's box (cards 1 and 2) with the mob's
      current part scale and texture, optional velocity, behind the `world` power with a per-turn cap. Binder
      freeze: owner-directed; the caller is the parasite sample or an example in `horizon-lua-examples`. Depends
      on: 16b, 15, 2.
    - **16d. Pickup item form.** S or M. A limb picked up becomes an item that remembers its source part. Depends
      on: 16b.
    - **16e. `limb_model` override key.** S. In the entity type data (`horizon-mod-package`). Depends on: 16b.
    - Shared contract: `LimbData { source_type, part, scale, texture, model_override, spawned_tick }`.
17. **`living_zone_interact` hook**
    - **Task:** When a player uses an item on a mob whose type has `hit_parts`, resolve which part was clicked and
      tell Lua, so a syringe or disinfectant item can act on one limb. A new hook because
      `entity_interact_specific` (entity id, kind, stack, click point, cancel) and `item_interact_mob` (hand, entity
      id, kind, stack) already exist but name neither the player nor the zone.
    - **Contract:**
      - Hook `living_zone_interact`, server side, claimable like `entity_interact_specific` (`contract = "cancel"`).
        Payload: `entity: LivingRef`, `kind`, `player` (the using player's network id), `hand`, `stack`, `part`,
        `zone`, `location` (the clicked point, measured from the entity's position, as in
        `entity_interact_specific`), `cancelled` (answer). A claim swings the hand and ends the click: the item is
        not consumed and later handlers do not run.
      - Order: after `entity_interact_specific`, before `native_interact_entity` and `item_interact_mob`.
      - Resolution: card 2's resolver on the segment from the player's eye to the clicked point, extended by the
        miss-rule gap constant. A miss takes the nearest part within that gap, else `default_zone`.
      - Cost: it fires, and the resolver runs, only for a mob whose type has parts. Any other mob pays one empty
        check.
    - **Done when:** a unit test with a fixture mob and a stub resolver gives `part = "head"` for a click at the head
      box, with player, hand and stack filled in; a listener that claims keeps the item and stops later handlers,
      one that does not lets the click carry on (pattern: `interaction_target_box_tests.rs`); a type without parts
      neither fires the hook nor calls the resolver (counter test); in a real game with a Lua test mod, from the
      host window and a LAN guest, a custom item used on the leech's leg and on its head logs the right part, zone,
      player and hand; `lua-modding.md` documents the hook and the Lua types are regenerated
      ([sync.md](../sync.md) section 4).
    - **Size:** S. **Depends on:** 2 (build against a stub resolver and a fixture `HitParts`).
18. **Goal enable/disable verb**
    - **Task:** Switch a mob's goals on or off from Lua by limb state (a mob without an arm stops attacking). Size
      to be set once the goal-inspection slice of [design-custom-behaviour.md](design-custom-behaviour.md) is
      designed.
    - **Size:** to be set. **Depends on:** EVE-145's design.

## Promoted cards (2026-12-14)

Cards 1 to 17 are Linear issues in Event Horizon Roadmap, children of [EVE-7](https://linear.app/eventhorizonlua/issue/EVE-7).
Todo means startable now against fixtures; Backlog waits on earlier cards or on the spike.

| Card | Issue | Status |
|---|---|---|
| 1 hit parts data | EVE-51 | Todo |
| 2 resolver | EVE-52 | Todo |
| 3 F3+B drawing | EVE-126 | Todo |
| 4 melee multiplier | EVE-127 | Todo |
| 5 projectile multiplier | EVE-128 | Todo |
| 6 `living_zone_hit` hook | EVE-129 | Todo |
| 7 `add_effect` verb | EVE-130 | Todo |
| 8 attribute modifier verbs | EVE-131 | Todo |
| 9 parasite sample | EVE-144 | Backlog |
| 10 `scale_with` | EVE-132 | Todo |
| 11 `hit_mode: limbs` | EVE-133 | Backlog |
| 12 zones for players | EVE-134 | Backlog |
| 13 `zone_hook` | EVE-135 | Backlog |
| 14 zones for vanilla types | EVE-136 | Backlog |
| 15 hide a part | EVE-137 | Todo |
| 16a spike | EVE-138 | Todo |
| 16b limb template | EVE-139 | Backlog |
| 16c spawn verb | EVE-140 | Backlog |
| 16d pickup item | EVE-141 | Backlog |
| 16e `limb_model` | EVE-142 | Backlog |
| 17 `living_zone_interact` | EVE-143 | Todo |
| 18 goal enable/disable | not yet: waits on EVE-145's design | |

## Decisions

The owner answered decisions 1 to 7 on 2026-12-06 and 8 to 14 on 2026-12-14.

| # | Question | Answer |
|---|---|---|
| 1 | Replace or add? | **Build `hit_mode: "limbs"` (card 11), and make it the default for a type that declares parts.** A type without parts keeps the body box. |
| 2 | Players too? | **Yes**: zones also for mobs and players hitting players (card 12). It changes vanilla combat, so it sits behind a server setting that is off by default. |
| 3 | Gaps | The nearest part within 0.3 block, else `default_zone`. The owner expects to rebalance this later, so the number is a constant in one place. |
| 4 | Scaled limbs | **A box follows its limb's `part_scales`** (card 10 is wanted, not optional). |
| 5 | Lua changes the multiplier? | **Yes, opt-in per type (card 13).** See "What Java mods do" below. |
| 6 | Units | Boxes are in blocks at scale 1 (the model's rest size), and every box scales arbitrarily with the mob's size and with its limb's scale: there is no fixed cap on a scaled box, only a sanity check on what a mod writes (the earlier plus or minus 8). |
| 7 | Vanilla mobs | **Yes**: a mod may give zones to a vanilla type (card 14), behind a server setting. |
| 8 | Severing: how far does the engine go? (2026-12-14) | **A detached limb entity**, besides hiding the part and removing its box (cards 15, 16). Per-limb health and state stay in Lua attachments. |
| 9 | Injecting and disinfecting a body area (2026-12-14) | **Zones for item use**, not only attacks: the resolver runs on item use and a new hook `living_zone_interact` carries the zone (card 17). |
| 10 | Behaviour when limbs change (2026-12-14) | **Goal enable/disable from Lua**, by limb state (card 18). It overlaps injury-driven mob behaviour (EVE-145, which replaces EVE-21), so that design comes first. |
| 11 | Where does a limb's model come from? (2026-12-14) | **Auto, with an optional override.** The engine draws the severed part of the source mob's model with its texture and `part_scales` size; a type may set `limb_model` for a hand-made gib or stump cap. A spike (16a) confirms one named part can be drawn alone. |
| 12 | What is a limb in the engine? (2026-12-14) | **One built-in non-living limb template** (gravity, bounce, friction, despawn timer), spawned by Lua with source type, part, size and velocity. |
| 13 | Pickup and reattach (2026-12-14) | **A pickup item that remembers its source part.** Reattaching is composed in Lua with `living_zone_interact` (card 17); no engine reattach verb. |
| 14 | Lifetime and cost (2026-12-14) | **Despawn after 6000 ticks by default** (per type; 0 means never) and **a per-level cap** (default 64) that removes the oldest first. Saved with the world. |

Prior art behind decisions 11 to 14: Unity and Unreal projects hide the cut bone and spawn a prepared gib prop at
its position. The Minecraft mods found (a client-side cosmetic gib mod, a Bedrock addon where losing an arm changes
the mob's attack) have no server-side limb entity, so a saved, pickable limb is new here.

Open questions from decisions 8 to 14:

- Detached limb: can it be damaged, burned or pushed? Does the stump on the body get a cap? (Settled: model,
  entity kind, pickup and reattach, lifetime; decisions 11 to 14.)
- A part's name must be the same in `hit_parts` and in the model, because the limb is drawn from the model part of
  that name.
- Goal control: by goal name or by a group the mod declares? Does a disabled goal keep its state?
- A severed limb's hit box goes with the hide (proposed), not when the dropped entity spawns.

### What Java mods do about a per-hit multiplier

Checked 2026-12-06 against the NeoForge 26.x and Fabric API 26.x javadocs.
- NeoForge fires `LivingIncomingDamageEvent` in `LivingEntity.hurt`, after invulnerability checks and before any
  mitigation. A handler may cancel it or call `setAmount`, so the amount a mod answers is the one the rest of the
  damage sequence (armor, enchantments, effects) then works on. `LivingDamageEvent.Pre` comes later and carries the
  same container for finer changes.
- Fabric API's `ServerLivingEntityEvents.ALLOW_DAMAGE` runs at the same point but can only cancel; to change the
  amount a Fabric mod uses a mixin on `LivingEntity.hurt` (or a library over it).
- Neither knows where on the body a hit landed. A locational-damage mod computes it inside the handler from the
  attacker or projectile and the target's box (First Aid does, above).

What we take: the pre-mitigation point and a mutable amount, as NeoForge has it. Here the engine already knows the
zone, so the hook receives it. To keep Lua off the hot path, the data's multiplier stays the default and costs
nothing; a type that sets `zone_hook: true` also gets one Lua turn per zoned hit, before armor, whose answer is a
multiplier clamped to 0 to 10. Hits are far rarer than ticks, and a type that does not opt in pays nothing.
