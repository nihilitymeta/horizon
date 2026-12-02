-- Parasite slice: a per-leech `infection` level, kept as a synced attachment.
--
-- entity_join_level remembers which network ids are leeches (the event carries the kind, not an
-- EntityRef). level_tick_post has the LevelRef, so every leech is found there by id: it gets
-- infection {level = 0} when it has none, and queued mob effects are applied there too, so no
-- LevelRef is kept across turns.

local LEECH = "parasite_slice:leech"
local KEY = "parasite_slice:infection"
local ORGAN = "parasite_slice:organ"
local MAX_LEVEL = 100

-- Hobble: infection shrinks the leech's right leg (the entity type's part_scales: 1.0 - 0.08 per level, at
-- least 0.3) and its walking speed follows the same factor. The numbers repeat the JSON on purpose: Lua
-- sets the speed, the renderer draws the leg. BASE_SPEED is the entity type's movement_speed.
local SPEED_ATTRIBUTE = "minecraft:movement_speed"
local BASE_SPEED = 0.35
local function leg_factor(level)
	return math.clamp(1.0 - 0.08 * level, 0.3, 1.0)
end

local leech_ids = {}        -- network id -> true
local leech_levels = {}     -- network id -> last infection level written; read by loot_drops after the leech dies
local pending_effects = {}  -- { id, effect, amplifier, new } queued by mob_effect_added_detail
local pending_readback = {} -- network id -> { written, age }: a level written by an effect, to read back on a later tick
local tick_count = 0

-- An organ: a clone of rotten flesh. Its drops come from the loot_drops hook below.
horizon.item({ id = ORGAN, template = "minecraft:rotten_flesh" })

local function delta_for(effect)
	if effect == "minecraft:strength" then
		return 1
	elseif effect == "minecraft:weakness" then
		return -1
	end
	return nil
end

horizon.on("entity_join_level", function(event)
	if event.kind == LEECH then
		leech_ids[event.entity] = true
	end
end)

horizon.on("entity_leave_level", function(event)
	if leech_ids[event.entity] then
		leech_ids[event.entity] = nil
		pending_readback[event.entity] = nil
	end
end)

horizon.on("mob_effect_added_detail", function(event)
	if event.entity == nil or not leech_ids[event.entity] then
		return
	end
	horizon.log("parasite_slice: leech " .. tostring(event.entity) .. " got effect " .. tostring(event.effect)
		.. " amplifier " .. tostring(event.amplifier) .. " new " .. tostring(event.new))
	if delta_for(event.effect) ~= nil then
		table.insert(pending_effects, {
			id = event.entity,
			effect = event.effect,
			amplifier = event.amplifier,
		})
	end
end)

horizon.on("level_tick_post", function(event)
	tick_count = tick_count + 1
	if next(leech_ids) == nil then
		return
	end

	-- Find the leeches in this level by network id.
	local found = {}
	local all = event.level:all_entities() or {}
	local seen = {}
	for _, e in ipairs(all) do
		local id = e:id()
		seen[#seen + 1] = tostring(id)
		if leech_ids[id] then
			found[id] = e
		end
	end
	if tick_count % 40 == 0 then
		horizon.log("parasite_slice: scan tick " .. tostring(tick_count) .. " entities " .. tostring(#all)
			.. " leech ids " .. tostring(next(leech_ids) and "yes" or "no") .. " found " .. tostring(next(found) and "yes" or "no"))
	end

	-- Initialise new leeches to level 0.
	for id, e in pairs(found) do
		if horizon.attachment_get(e, KEY) == nil then
			horizon.attachment_set(e, KEY, { level = 0 }, { sync = true })
			leech_levels[id] = 0
			horizon.log("parasite_slice: leech " .. tostring(id) .. " infection initialised to 0 at tick " .. tostring(tick_count))
		end
	end

	-- Read back values written on an earlier tick.
	for id, rb in pairs(pending_readback) do
		local e = found[id]
		if e ~= nil then
			local v = horizon.attachment_get(e, KEY)
			local level = v and v.level
			horizon.log("parasite_slice: readback leech " .. tostring(id) .. " infection level " .. tostring(level)
				.. " (written " .. tostring(rb.written) .. ") at tick " .. tostring(tick_count))
			pending_readback[id] = nil
		else
			rb.age = rb.age + 1
			if rb.age >= 40 then
				pending_readback[id] = nil
			end
		end
	end

	-- Apply the queued effects. An effect whose leech is not in this level yet stays queued for a
	-- while (at most 40 ticks), then is dropped with a log line.
	local still_queued = {}
	for _, fx in ipairs(pending_effects) do
		local e = found[fx.id]
		fx.age = (fx.age or 0) + 1
		if e == nil then
			if fx.age < 40 then
				table.insert(still_queued, fx)
			else
				horizon.log("parasite_slice: effect " .. tostring(fx.effect) .. " for leech " .. tostring(fx.id) .. " dropped: not found in " .. tostring(#all) .. " entities ")
			end
		else
			local cur = horizon.attachment_get(e, KEY)
			local old = (cur and cur.level) or 0
			local new = math.clamp(old + delta_for(fx.effect), 0, MAX_LEVEL)
			horizon.attachment_set(e, KEY, { level = new }, { sync = true })
			leech_levels[fx.id] = new
			local ok, living = pcall(function() return e:living() end)
			if ok and living ~= nil then
				local speed = BASE_SPEED * leg_factor(new)
				local set = living:set_attribute_base(SPEED_ATTRIBUTE, speed)
				horizon.log("parasite_slice: leech " .. tostring(fx.id) .. " speed set to " .. tostring(speed)
					.. " (returned " .. tostring(set) .. ")")
			end
			horizon.log("parasite_slice: leech " .. tostring(fx.id) .. " " .. tostring(fx.effect)
				.. " amplifier " .. tostring(fx.amplifier) .. ": infection level " .. tostring(old) .. " -> " .. tostring(new))
			pending_readback[fx.id] = { written = new, age = 0 }
		end
	end
	pending_effects = still_queued
end)

-- Drops. loot_drops has the dying entity in event.context.entity ({id, type}), so the drop is
-- answered here and not by living_death_post + spawn_item: spawn_item needs a LevelRef and a
-- position, which the death event does not carry, and this hook already gives the position as
-- context.origin. The organ is a whole new stack, with the level in its custom_data component.
horizon.on("loot_drops", function(event)
	local entity = event.context.entity
	if entity == nil or entity.type ~= LEECH then
		return
	end
	local level = leech_levels[entity.id] or 0
	leech_levels[entity.id] = nil
	horizon.log("parasite_slice: leech " .. tostring(entity.id) .. " died with infection level " .. tostring(level)
		.. "; dropping " .. ORGAN)

	local drops = {}
	for _, stack in ipairs(event.drops) do
		table.insert(drops, stack)
	end
	table.insert(drops, {
		id = ORGAN,
		count = 1,
		nbt = { ["minecraft:custom_data"] = { ["parasite_slice:infection"] = { level = level } } },
	})
	event.drops = drops
end)

-- The status screen: `/parasite_status` opens it on the player who typed the command. It is a screen file of
-- this package (data/parasite_slice/horizon/screen/status.json); opening one needs the `players` power.
horizon.command({ usage = "parasite_status" })

horizon.on("run_mod_command", function(event)
	if event.command.literals[1] ~= "parasite_status" then
		return
	end
	local player = event.source.player
	if player ~= nil then
		local opened = player:open_screen("parasite_slice:status")
		event.feedback(opened and "status screen opened" or "the status screen could not open")
	end
	event.ran = true
end)

-- A press of the status screen's buttons comes back as ui_screen_action. The server has already checked that
-- this is the screen it opened for the player and that the screen has that button.
horizon.on("ui_screen_action", function(event)
	horizon.log("parasite_slice: " .. tostring(event.screen) .. " button " .. tostring(event.button) .. " pressed")
	if event.screen == "parasite_slice:status" and event.button == "close" then
		event.player:close_screen()
	end
end)

-- `/parasite_infect <n>` sets the infection level on the player who typed it, as a synced attachment of the player:
-- the status screen's label and bar read that value (`bind`), and follow it live while the screen is open.
horizon.command({ usage = "parasite_infect <n:integer>" })

horizon.on("run_mod_command", function(event)
	if event.command.literals[1] ~= "parasite_infect" then
		return
	end
	local player = event.source.player
	if player ~= nil then
		local level = math.clamp(event.command.args.n or 0, 0, MAX_LEVEL)
		horizon.attachment_set(player, KEY, { level = level }, { sync = true })
		event.feedback("infection level " .. tostring(level))
	end
	event.ran = true
end)

-- The rename screen: `/parasite_name` opens a text field. Enter sends what was typed back as ui_screen_text, which
-- the server has already checked against the field (this screen, this field, at most 12 characters, no control
-- characters); the text is still the player's own input, so a real mod validates it as it needs.
horizon.command({ usage = "parasite_name" })

horizon.on("run_mod_command", function(event)
	if event.command.literals[1] ~= "parasite_name" then
		return
	end
	local player = event.source.player
	if player ~= nil then
		player:open_screen("parasite_slice:rename")
	end
	event.ran = true
end)

horizon.on("ui_screen_text", function(event)
	horizon.log("parasite_slice: " .. tostring(event.screen) .. " field " .. tostring(event.field) .. " text [" .. tostring(event.text) .. "]")
	if event.screen == "parasite_slice:rename" and event.field == "name" and #event.text > 0 then
		horizon.attachment_set(event.player, "parasite_slice:name", { value = event.text }, { sync = true })
		event.player:close_screen()
	end
end)
