-- betterstudio:capture v1 (roadmap 2A). Run by studio.capture through execute_luau, in the data
-- model the 3D view shows, one step per call:
--   look  waits until Studio has drawn the view, and says where the camera is
--   aim   moves the camera to where the picture is to be taken from
--   done  says where the camera is after the picture, and puts it back if aim moved it
-- It changes only the view's own camera, and only until it is put back. PARAMS is data.
--
-- Where the person's camera was is kept here, in Studio, so that a camera BetterStudio moved goes
-- back whatever becomes of BetterStudio: by done, else by itself when the run's time is up, else by
-- the next capture. A capture is known by its token, and a closed one can't move the camera again,
-- however late its aim comes.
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

-- Both are tried, since which of them the next chunk still sees is Studio's business. aim checks that
-- one of them is there before it moves anything.
local KEY = "BetterStudioCapture1"
local kept = _G[KEY] or shared[KEY] or { closed = {} }
_G[KEY] = kept
shared[KEY] = kept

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

-- Closes the capture that moved the camera, and says whether the camera is as it was. Unless
-- `always`, one that something else has moved since stays where it is now: that is the person's or
-- the game's own doing. Either way the game's camera scripts get it back.
local function putBack(moved, always)
	local camera, was = moved.camera, moved.was
	local ok = pcall(function()
		local toItsPlace = always or isAt(camera, moved.aimed)
		if toItsPlace then
			camera.CFrame = CFrame.new(table.unpack(was.cframe))
			camera.Focus = CFrame.new(table.unpack(was.focus))
		end
		if toItsPlace or camera.CameraType == Enum.CameraType.Scriptable then
			camera.CameraType = (Enum.CameraType :: any)[was.camera_type]
		end
		assert(not toItsPlace or isAt(camera, was.cframe))
	end)
	if ok then
		kept.moved = nil
		kept.closed[moved.token] = true
	end
	return ok
end

if params.step == "done" then
	-- Read before it is put back: this is where the picture was taken from.
	local camera = workspace.CurrentCamera
	if camera then
		out.camera = stateOf(camera)
	end
	if params.token then
		local moved = kept.moved
		if moved and moved.token == params.token then
			out.is_back = putBack(moved, true)
		else
			kept.closed[params.token] = true
			out.is_back = true
		end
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
		out.earlier = if putBack(kept.moved, false) then "put_back" else "not_back"
	elseif kept.wentBack then
		out.earlier = "by_itself"
	end
	kept.wentBack = nil
	kept.next = params.token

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
elseif params.step == "aim" then
	local left = (params.ends_ms - DateTime.now().UnixTimestampMillis) / 1000
	if kept.next ~= params.token then
		out.refused = "not_kept"
	elseif kept.moved or kept.closed[params.token] or left <= 0 then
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
	local ok, why = pcall(function()
		-- The camera's own scripts run during a playtest and would move it on, unless it is
		-- Scriptable. In Edit, Studio moves it only when the person does.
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
		while kept.moved == moved do
			if os.clock() >= ends then
				if putBack(moved, false) then
					kept.wentBack = true
				end
				return
			end
			task.wait(0.1)
		end
	end)
end
return HttpService:JSONEncode(out)
