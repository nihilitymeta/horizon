-- Organ box: a two-slot menu whose items the server moves (card #103). Clicks move nothing by themselves; this
-- handler is the whole rule set: take, drop, shift-click either way.
local BOX = 2 -- the declared menu's slots (data/organ_box/horizon/menu/box.json)
local level_of = {} -- uuid -> LevelRef of the player who opened the box

local function find_player(uuid)
	local level = level_of[uuid]
	for _, p in ipairs(level and level:online_players() or {}) do
		if p:uuid() == uuid then
			return p
		end
	end
end

local function first_empty(menu, from, to)
	for i = from, to do
		if menu:peek_slot(i) == nil then
			return i
		end
	end
end

horizon.command({ usage = "organ_box" })
horizon.on("run_mod_command", function(event)
	local player = event.source.player
	if player == nil or event.command.literals[1] ~= "organ_box" then
		return
	end
	local ok, res = pcall(function()
		return player:open_mod_menu("organ_box:box", "Organ box", {}, nil, "close_first")
	end)
	if ok then
		level_of[player:uuid()] = player:level()
	end
	event.feedback(ok and ("menu window " .. tostring(res)) or ("refused: " .. tostring(res)))
	event.ran = true
end)

horizon.on("menu_clicked", function(event)
	local player = find_player(event.uuid)
	local menu = player and player:container_menu()
	if menu == nil or menu:container_id() ~= event.window or event.slot < 0 then
		return
	end
	local slot = event.slot
	local here = menu:peek_slot(slot)
	if event.mode == 1 then -- shift-click: box -> inventory, inventory -> box
		if here == nil then
			return
		end
		local to
		if slot < BOX then
			to = first_empty(menu, BOX, menu:slot_count() - 1)
		else
			to = first_empty(menu, 0, BOX - 1)
		end
		if to ~= nil and menu:set_slot(to, here) then
			menu:set_slot(slot, nil)
		end
	elseif event.mode == 0 then -- pick up / drop (whole stacks)
		local held = menu:peek_carried()
		if held == nil and here ~= nil then
			if menu:set_carried(here) then
				menu:set_slot(slot, nil)
			end
		elseif held ~= nil and here == nil then
			if menu:set_slot(slot, held) then
				menu:set_carried(nil)
			end
		end
	end
end)
