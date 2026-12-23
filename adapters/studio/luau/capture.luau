-- betterstudio:capture v1 (roadmap 2A). Run by studio.capture through execute_luau, in the data
-- model the 3D view shows, one step per call:
--   aim   moves the camera to where the picture is to be taken from, and says where it was
--   look  waits until Studio has drawn the view, and says where the camera is
--   done  says where the camera is after the picture, and puts it back if aim moved it
-- It changes only the view's own camera, and only until it is put back. PARAMS is data.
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

local camera = workspace.CurrentCamera
if not camera then
	out.refused = "no_camera"
	return HttpService:JSONEncode(out)
end

local function state()
	return {
		cframe = { camera.CFrame:GetComponents() },
		focus = { camera.Focus:GetComponents() },
		camera_type = camera.CameraType.Name,
		field_of_view = camera.FieldOfView,
	}
end

-- The camera's own scripts run during a playtest and would move it on, unless it is Scriptable. In
-- Edit, Studio moves it only when the person does.
local function putBack(was)
	camera.CFrame = CFrame.new(table.unpack(was.cframe))
	camera.Focus = CFrame.new(table.unpack(was.focus))
	camera.CameraType = (Enum.CameraType :: any)[was.camera_type]
end

local function isAt(numbers)
	local at = CFrame.new(table.unpack(numbers))
	local near = 0.001 + at.Position.Magnitude * 0.000001
	return (camera.CFrame.Position - at.Position).Magnitude <= near
		and (camera.CFrame.LookVector - at.LookVector).Magnitude <= 0.001
end

if params.step == "aim" then
	local was = state()
	local position = Vector3.new(table.unpack(params.position))
	local lookAt = Vector3.new(table.unpack(params.look_at))
	-- Straight up or down, "up" can't be the world's.
	local steep = math.abs((lookAt - position).Unit.Y) > 0.9999
	local goal = CFrame.lookAt(position, lookAt, if steep then Vector3.zAxis else Vector3.yAxis)
	local moved, why = pcall(function()
		if not out.is_edit then
			camera.CameraType = Enum.CameraType.Scriptable
		end
		camera.CFrame = goal
		camera.Focus = CFrame.new(lookAt)
	end)
	if not moved then
		pcall(putBack, was)
		out.refused = "cant_aim"
		out.error = tostring(why)
		return HttpService:JSONEncode(out)
	end
	out.was = was
	out.camera = state()
	-- If BetterStudio is killed before it can say done, the camera goes back by itself. Ends as soon
	-- as anything else moves the camera: done, or the person.
	local aimed = out.camera.cframe
	task.spawn(function()
		local ends = os.clock() + params.hold_seconds
		while os.clock() < ends do
			task.wait(0.1)
			if not isAt(aimed) then
				return
			end
		end
		putBack(was)
	end)
elseif params.step == "look" then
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
	out.camera = state()
	out.viewport = { camera.ViewportSize.X, camera.ViewportSize.Y }
elseif params.step == "done" then
	out.camera = state()
	if params.was and (not params.only_if_at or isAt(params.only_if_at)) then
		putBack(params.was)
		out.is_back = isAt(params.was.cframe)
	end
end
return HttpService:JSONEncode(out)
