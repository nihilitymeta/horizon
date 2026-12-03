-- Vertical sight: the three reads a tactical mob needs, with the policy (what counts as high ground, what pitch is
-- too steep) kept in Lua. One batched heights read for a ring of columns, one ray per column, and the entity line
-- of sight to the nearest other living thing. Distance, pitch and "is it above me" are plain arithmetic.
local RING = 8
local RADIUS = 6

horizon.command({ usage = "vertical_sight" })
horizon.on("run_mod_command", function(event)
	local player = event.source.player
	if player == nil or event.command.literals[1] ~= "vertical_sight" then
		return
	end
	local level = player:level()
	local me = player:entity()
	local eye = me:eye_position()
	if level == nil or eye == nil then
		return
	end

	local cols = {}
	for i = 0, RING - 1 do
		local a = i * 2 * math.pi / RING
		-- a column is {x, y}: the second number is the world Z
		table.insert(cols, {
			x = math.floor(eye.x + RADIUS * math.cos(a)),
			y = math.floor(eye.z + RADIUS * math.sin(a)),
		})
	end
	local heights = level:heights(cols, "motion_blocking")
	if heights == nil then
		event.feedback("heights unavailable")
		event.ran = true
		return
	end

	local lines = {}
	for i, col in ipairs(cols) do
		local h = heights[i]
		if not h.available then
			table.insert(lines, ("col %d,%d: not loaded"):format(col.x, col.y))
		else
			local top = { x = col.x + 0.5, y = h.y + 1.0, z = col.y + 0.5 }
			local hit = level:clip(eye, top, "collider", "none")
			local dy = top.y - eye.y
			local flat = math.sqrt((top.x - eye.x) ^ 2 + (top.z - eye.z) ^ 2)
			local pitch = math.deg(math.atan2(dy, flat))
			table.insert(
				lines,
				("col %d,%d: top y=%d dy=%+.1f pitch=%+.0f visible=%s"):format(
					col.x,
					col.y,
					h.y,
					dy,
					pitch,
					tostring(hit ~= nil and hit.miss)
				)
			)
		end
	end

	-- Entity line of sight (vanilla's: collision shapes, so glass blocks it) to the nearest other living entity.
	local near = level:entities_in(
		{ x = eye.x - 16, y = eye.y - 8, z = eye.z - 16 },
		{ x = eye.x + 16, y = eye.y + 8, z = eye.z + 16 }
	)
	local seen = "none near"
	for _, other in ipairs(near or {}) do
		if other:uuid() ~= me:uuid() and other:living() ~= nil then
			seen = tostring(player:entity():living():has_line_of_sight(other))
			break
		end
	end
	table.insert(lines, "line of sight to nearest living: " .. seen)
	event.feedback(table.concat(lines, "\n"))
	event.ran = true
end)
