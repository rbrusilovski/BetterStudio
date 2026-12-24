-- betterstudio:capture v1 (roadmap 2A). Run by studio.capture through execute_luau, in the data
-- model the 3D view shows, one step per call:
--   look  waits until Studio has drawn the view, and says where the camera is
--   aim   moves the camera to where the picture is to be taken from
--   done  says where the camera is after the picture, and puts it back if aim moved it
-- It changes only the view's own camera, and only until it is put back. PARAMS is data.
--
-- A look with `mark` also draws a small mark on the view, for the picture that comes next. Studio
-- leaves what is in CoreGui out of a picture of a shown view and draws it on a hidden one, so the
-- picture itself then says which it is. done takes the mark away and says whether it was still whole.
-- If done never comes, Studio takes it away by itself after MARK_SECONDS, or the next look does. It
-- isn't in the place: CoreGui is never saved.
--
-- Where the person's camera was is kept here, in Studio, so that a camera BetterStudio moved goes
-- back whatever becomes of BetterStudio: by done, else by itself when the run's time is up, else by
-- the next capture. A capture is known by its token, and a closed one can't move the camera again,
-- however late its aim comes. What isn't kept any more is never guessed: done then says that the
-- camera may not be back.
local HttpService = game:GetService("HttpService")
local RunService = game:GetService("RunService")
local PARAMS = __BETTERSTUDIO_PARAMS__
local params = HttpService:JSONDecode(PARAMS)

local out = {
	template = "capture/1",
	step = params.step,
	place_name = game.Name,
	place_id = game.PlaceId,
	is_edit = RunService:IsEdit(),
}
local okVersion, build = pcall(version)
if okVersion then
	out.build = build
end

-- What is kept: `captures`, each token's state (`open`: it never moved the camera; `moved`; `closed`:
-- the camera is as it was; `left_there`: it is where something else has moved it since; `lost`: what
-- it did isn't known), `moved`, the camera that is away now, and `cameHome`, what Studio did with it when a run's time was up.
local KEY = "BetterStudioCapture1"

local function isPlain(value)
	return type(value) == "table" and getmetatable(value) == nil and not table.isfrozen(value)
end

local function areNumbers(value, count)
	if not isPlain(value) or #value ~= count then
		return false
	end
	for _, number in value do
		if type(number) ~= "number" then
			return false
		end
	end
	return true
end

-- Whether `value` says of a moved camera what is needed to put it back.
local function isMove(value)
	return isPlain(value)
		and type(value.token) == "string"
		and typeof(value.camera) == "Instance"
		and value.camera:IsA("Camera")
		and areNumbers(value.aimed, 12)
		and isPlain(value.was)
		and areNumbers(value.was.cframe, 12)
		and areNumbers(value.was.focus, 12)
		and type(value.was.camera_type) == "string"
end

-- Whether `value` is what this template keeps. Should a playtest's own scripts share these tables,
-- nothing of theirs may run here (hence no metatables), and what they broke counts as not kept.
-- Setting the camera can run a handler of theirs in the middle of a step, so after that nothing kept
-- is used until it has been checked again.
local function isSound(value)
	return isPlain(value)
		and isPlain(value.captures)
		and (value.moved == nil or isMove(value.moved))
end

-- Both are tried, since which of them the next chunk still sees is Studio's business. aim checks that
-- one of them is there before it moves anything.
local kept
for _, place in { _G, shared } do
	local found = rawget(place, KEY)
	if kept == nil and isSound(found) then
		kept = found
	end
end

local function keepAnew()
	kept = { captures = {} }
	rawset(_G, KEY, kept)
	rawset(shared, KEY, kept)
end

if kept then
	rawset(_G, KEY, kept)
	rawset(shared, KEY, kept)
else
	keepAnew()
end

local function stateOf(camera)
	return {
		cframe = { camera.CFrame:GetComponents() },
		focus = { camera.Focus:GetComponents() },
		camera_type = camera.CameraType.Name,
		field_of_view = camera.FieldOfView,
	}
end

local function isAt(camera, numbers)
	local at = CFrame.new(table.unpack(numbers))
	local near = 0.001 + at.Position.Magnitude * 0.000001
	return (camera.CFrame.Position - at.Position).Magnitude <= near
		and (camera.CFrame.LookVector - at.LookVector).Magnitude <= 0.001
end

-- Closes the capture that moved the camera, and says what became of the camera: `put_back`,
-- `left_there` or, if it can't be moved, `not_back`. Unless `always`, one that something else has
-- moved since stays where it is now: that is the person's or the game's own doing. Either way the
-- game's camera scripts get it back.
local function putBack(moved, always)
	if not isMove(moved) then
		return "not_back"
	end
	-- All that is needed is copied before the camera is set.
	local camera, token = moved.camera, moved.token
	local home = table.clone(moved.was.cframe)
	local focus = CFrame.new(table.unpack(moved.was.focus))
	local cameraType = moved.was.camera_type
	local toItsPlace = always or isAt(camera, moved.aimed)
	local ok = pcall(function()
		if toItsPlace then
			camera.CFrame = CFrame.new(table.unpack(home))
			camera.Focus = focus
		end
		if toItsPlace or camera.CameraType == Enum.CameraType.Scriptable then
			camera.CameraType = (Enum.CameraType :: any)[cameraType]
		end
		assert(not toItsPlace or isAt(camera, home))
	end)
	if not ok then
		return "not_back"
	end
	if isSound(kept) then
		kept.moved = nil
		kept.captures[token] = if toItsPlace then "closed" else "left_there"
	end
	return if toItsPlace then "put_back" else "left_there"
end

local MARK = "BetterStudioCaptureMark"
-- Longer than a picture takes (up to about 0.7 s), and short for a mark that was left behind.
local MARK_SECONDS = 10

local function takeMarks()
	pcall(function()
		local CoreGui = game:GetService("CoreGui")
		-- More than one only if two daemons capture at once. Never without end.
		for _ = 1, 10 do
			local mark = CoreGui:FindFirstChild(MARK)
			if not mark then
				return
			end
			mark:Destroy()
		end
	end)
end

-- How many triangles Studio says it draws for 2D interface. Nil if it can't be read.
local function triangles()
	local ok, count = pcall(function()
		return game:GetService("Stats").UI2DTriangleCount
	end)
	return if ok then count else nil
end

-- A square is two triangles.
local TRIANGLES = 2
local COUNT_SECONDS = 0.5

-- Whether that count comes to be `count` and is so twice running. Not waited for longer than
-- COUNT_SECONDS.
local function countComesTo(count)
	local ends = os.clock() + COUNT_SECONDS
	local times = 0
	while os.clock() < ends do
		task.wait()
		times = if triangles() == count then times + 1 else 0
		if times == 2 then
			return true
		end
	end
	return false
end

-- Draws `rows` of colours twice, at the bottom left and the top left, in case something covers one.
-- Those corners are there also if Studio draws less of the view than it says. Fails if CoreGui can't
-- be used. `more` squares are drawn under those, where nobody sees them: they are only counted.
local function putMark(token, rows, more)
	local mark = Instance.new("ScreenGui")
	mark.Name = MARK
	mark:SetAttribute("Token", token)
	mark.DisplayOrder = 2147483647
	mark.IgnoreGuiInset = true
	mark.Archivable = false
	local side, margin = 24, 20
	for _, corner in { "bottom left", "top left" } do
		for down, row in rows do
			for along, colour in row do
				local square = Instance.new("Frame")
				square.Size = UDim2.fromOffset(side, side)
				local x = margin + (along - 1) * side
				square.Position = if corner == "bottom left"
					then UDim2.new(0, x, 1, -margin - (#rows - down + 1) * side)
					else UDim2.new(0, x, 0, margin + (down - 1) * side)
				square.BorderSizePixel = 0
				square.BackgroundColor3 = Color3.fromRGB(table.unpack(colour))
				square.Parent = mark
			end
		end
	end
	local squares = mark:GetChildren()
	for i = 1, more do
		local under = squares[(i - 1) % #squares + 1]:Clone()
		under.ZIndex = 0
		under.Parent = mark
	end
	mark:SetAttribute("Squares", #squares + more)
	local CoreGui = game:GetService("CoreGui")
	mark.Parent = CoreGui
	task.spawn(function()
		task.wait(MARK_SECONDS)
		mark:Destroy()
	end)
end

-- How many squares the mark that this capture drew has, if it is still there as it was drawn.
local function markedSquares(token)
	local ok, squares = pcall(function()
		local CoreGui = game:GetService("CoreGui")
		local mark = CoreGui:FindFirstChild(MARK)
		local drawn = mark:GetAttribute("Squares")
		assert(mark:GetAttribute("Token") == token and mark.Enabled and #mark:GetChildren() == drawn)
		return drawn
	end)
	return if ok then squares else nil
end

-- With Roblox's own interface switched off (Cmd+Shift+G in a playtest) Studio draws nothing of
-- CoreGui, and then a picture without the mark says nothing. So in a playtest Studio's own count must
-- rise by exactly the mark's squares as they come, and fall by as many as they go. How many there are
-- is different each time, so that a game that draws something at that moment doesn't look the same.
local MOST_MORE = 100

-- How much of the view the playtest's own 2D interface may cover, from 0 to 1: rather too much than
-- too little. With Roblox's own interface switched off, Studio draws no mark, and then only this tells
-- whether a menu could be hiding that the view behind it is empty. Nil if it can't be read.
local ACROSS, DOWN = 40, 24
local MOST_DRAWN = 20000

-- What changes how its parent looks or lies, and draws nothing outside it. Layouts and constraints
-- too.
local HARMLESS = { "UICorner", "UIDragDetector", "UIFlexItem", "UIGradient", "UIPadding" }
-- The most that a UIScale may enlarge outlines and shadows, whose sizes don't say it.
local MOST_SCALE = 4

-- At least as far as `distance` reaches, where its scale is of an object whose longer side is `side`.
local function far(distance, side)
	return 2 * math.abs(distance.Scale) * side + MOST_SCALE * math.abs(distance.Offset)
end

-- How far `effect`, something in an object whose longer side is `side`, draws out of it. Nil if it
-- draws nothing. Fails for what isn't known, as everything here does: then nobody can say.
local function effectReach(effect, side)
	if effect:IsA("UIStroke") then
		if not effect.Enabled or effect.Transparency >= 1 then
			return nil
		end
		local fixed = effect.StrokeSizingMode == Enum.StrokeSizingMode.FixedSize
		local thick = effect.Thickness * (if fixed then MOST_SCALE else 2 * side)
		return thick + far(effect.BorderOffset, side)
	elseif effect:IsA("UIShadow") then
		if not effect.Enabled or effect.Transparency >= 1 then
			return nil
		end
		local reach = far(effect.BlurRadius, side)
		for _, distance in { effect.Offset, effect.Spread } do
			reach += math.max(far(distance.X, side), far(distance.Y, side))
		end
		return reach
	elseif effect:IsA("UIScale") then
		assert(effect.Scale <= MOST_SCALE, "too large")
	elseif effect:IsA("Path2D") then
		assert(not effect.Visible, "a path can go anywhere")
	elseif effect:IsA("UIBase") then
		local known = effect:IsA("UILayout") or effect:IsA("UIConstraint")
		assert(known or table.find(HARMLESS, effect.ClassName), "not known")
	end
	return nil
end

-- How far `object` draws out of itself, or nil if it draws nothing.
local function reachOf(object)
	local size = object.AbsoluteSize
	local reach = nil
	if object.BackgroundTransparency < 1 then
		reach = object.BorderSizePixel
	end
	if object:IsA("TextLabel") or object:IsA("TextButton") or object:IsA("TextBox") then
		if object:IsA("TextBox") or object.Text ~= "" then
			local text = object.TextBounds
			reach = math.max(reach or 0, text.X - size.X, text.Y - size.Y)
		end
	elseif not (object:IsA("Frame") or object:IsA("ScrollingFrame")) then
		reach = reach or 0
	end
	-- Text can be larger than a small object, and its outline goes by the text.
	local side = math.max(size.X, size.Y, 100)
	for _, child in object:GetChildren() do
		if not child:IsA("GuiObject") then
			local further = effectReach(child, side)
			reach = if further then math.max(reach or 0, 0) + further else reach
		end
	end
	return reach
end

local function coveredShare(view)
	local inset = game:GetService("GuiService"):GetGuiInset()
	local cells, covered, seen = {}, 0, 0
	local function cover(object, reach)
		local at, size = object.AbsolutePosition, object.AbsoluteSize
		local x, y, width, height = at.X + inset.X, at.Y + inset.Y, size.X, size.Y
		if object.AbsoluteRotation ~= 0 then
			-- The square it can't reach out of, however it is turned.
			local across = math.sqrt(width ^ 2 + height ^ 2)
			x, y = x + (width - across) / 2, y + (height - across) / 2
			width, height = across, across
		end
		x, y, width, height = x - reach, y - reach, width + 2 * reach, height + 2 * reach
		-- Each cell that it touches.
		local left = math.max(math.floor(x / view.X * ACROSS), 0)
		local right = math.min(math.ceil((x + width) / view.X * ACROSS), ACROSS) - 1
		local top = math.max(math.floor(y / view.Y * DOWN), 0)
		local bottom = math.min(math.ceil((y + height) / view.Y * DOWN), DOWN) - 1
		for row = top, bottom do
			for column = left, right do
				local cell = row * ACROSS + column
				if not cells[cell] then
					cells[cell] = true
					covered += 1
				end
			end
		end
	end
	local function walk(parent)
		for _, child in parent:GetChildren() do
			if child:IsA("GuiObject") then
				seen += 1
				assert(seen <= MOST_DRAWN, "too much to read")
				if not child.Visible then
					continue
				end
				local reach = reachOf(child)
				if reach then
					cover(child, reach)
				end
			elseif child:IsA("LayerCollector") then
				if not child.Enabled then
					continue
				end
				-- A BillboardGui or SurfaceGui. On a Mac Studio left an AlwaysOnTop BillboardGui out of every
				-- picture, but nobody has tried the other kinds on a hidden view.
				assert(child:IsA("ScreenGui") or #child:GetChildren() == 0, "in the 3D world")
			elseif not parent:IsA("GuiObject") then
				effectReach(child, 0)
			end
			walk(child)
		end
	end
	walk(game:GetService("Players").LocalPlayer.PlayerGui)
	return covered / (ACROSS * DOWN)
end

-- Only in a playtest: that is where Roblox's own interface was seen to be switched off.
local function readCovered(camera)
	if not out.is_edit and camera then
		local ok, share = pcall(coveredShare, camera.ViewportSize)
		out.covered = if ok then share else nil
	end
end

if params.step == "done" then
	local without
	if params.mark then
		local squares = markedSquares(params.mark)
		out.marked = squares ~= nil
		local count = triangles()
		if squares and count and not out.is_edit then
			without = count - squares * TRIANGLES
		end
	end
	takeMarks()
	-- Read before it is put back: this is where the picture was taken from.
	local camera = workspace.CurrentCamera
	if camera then
		out.camera = stateOf(camera)
	end
	if params.mark then
		readCovered(camera)
	end
	if params.token then
		local moved = kept.moved
		if moved and moved.token == params.token then
			out.is_back = putBack(moved, true) == "put_back"
		else
			local state = kept.captures[params.token]
			out.is_back = state == "open" or state == "closed"
			kept.captures[params.token] = if out.is_back then "closed" else "lost"
		end
	end
	if without then
		out.counted = countComesTo(without)
	end
	return HttpService:JSONEncode(out)
end

local camera = workspace.CurrentCamera
if not camera then
	out.refused = "no_camera"
	return HttpService:JSONEncode(out)
end

if params.step == "look" then
	if kept.moved and kept.moved.token ~= params.token then
		-- An earlier capture was cut off and never put the camera back.
		out.earlier = putBack(kept.moved, false)
		if not isSound(kept) then
			keepAnew()
		end
	elseif kept.cameHome == "put_back" then
		out.earlier = "by_itself"
	elseif kept.cameHome == "left_there" then
		out.earlier = "left_there"
	end
	kept.cameHome = nil
	-- Not when it looks again after aim: a capture that is forgotten by then has moved the camera.
	if not params.again and kept.captures[params.token] == nil then
		kept.captures[params.token] = "open"
	end

	takeMarks()
	if params.mark then
		-- Before the frames are counted, so that Studio has drawn it by the time of the picture.
		local count = if out.is_edit then nil else triangles()
		local more = if count then math.random(1, MOST_MORE) else 0
		local ok, why = pcall(putMark, params.mark, params.rows, more)
		if not ok then
			takeMarks()
			out.no_mark = tostring(why)
		elseif count then
			out.counted = countComesTo(count + (2 * 8 + more) * TRIANGLES)
		end
	end

	local frames = 0
	local counts, counting = pcall(function()
		return RunService.PreRender:Connect(function()
			frames += 1
		end)
	end)
	local ends = os.clock() + 1
	while (not counts or frames < 3) and os.clock() < ends do
		task.wait()
	end
	if counts then
		counting:Disconnect()
		out.frames = frames
	end
	out.camera = stateOf(camera)
	out.viewport = { camera.ViewportSize.X, camera.ViewportSize.Y }
	if params.mark then
		readCovered(camera)
	end
elseif params.step == "aim" then
	local left = (params.ends_ms - DateTime.now().UnixTimestampMillis) / 1000
	local state = kept.captures[params.token]
	if state == nil then
		out.refused = "not_kept"
	elseif kept.moved or state ~= "open" or left <= 0 then
		out.refused = "too_late"
	end
	if out.refused then
		return HttpService:JSONEncode(out)
	end
	local position = Vector3.new(table.unpack(params.position))
	local lookAt = Vector3.new(table.unpack(params.look_at))
	-- Straight up or down, "up" can't be the world's.
	local steep = math.abs((lookAt - position).Unit.Y) > 0.9999
	local goal = CFrame.lookAt(position, lookAt, if steep then Vector3.zAxis else Vector3.yAxis)
	local moved = {
		token = params.token,
		camera = camera,
		was = stateOf(camera),
		aimed = { goal:GetComponents() },
	}
	kept.moved = moved
	kept.captures[params.token] = "moved"
	local ok, why = pcall(function()
		-- The camera's own scripts run during a playtest and would move it on, unless it is
		-- Scriptable. Studio 0.751 sets that back at once, so BetterStudio doesn't ask for this now
		-- (`camera_in_playtest`). In Edit, Studio moves it only when the person does.
		if not out.is_edit then
			camera.CameraType = Enum.CameraType.Scriptable
		end
		camera.CFrame = goal
		camera.Focus = CFrame.new(lookAt)
	end)
	if not ok then
		putBack(moved, true)
		out.refused = "cant_aim"
		out.error = tostring(why)
		return HttpService:JSONEncode(out)
	end
	out.camera = stateOf(camera)
	-- If BetterStudio is killed before it can say done, the camera goes back by itself by the time the
	-- run would have ended.
	local ends = os.clock() + math.min(left, 60)
	task.spawn(function()
		while isSound(kept) and rawequal(kept.moved, moved) do
			if os.clock() >= ends then
				local became = putBack(moved, false)
				if became ~= "not_back" and isSound(kept) then
					kept.cameHome = became
				end
				return
			end
			task.wait(0.1)
		end
	end)
end
return HttpService:JSONEncode(out)
