-- Uses the chest from the player's own computer, and says what happened. Run it with execute_luau (Client).
-- README.md says which settings each check needs. It changes nothing on the server except through the chest.
local PRESSES = { { 0, 0.8 } } -- each: when it starts, in seconds from the first, and how long E is held
local AWAY = 5 -- studs from the chest
local CHEAT = false -- let the prompt reach the whole map, and switch it on again whenever the chest switches it off
local LID = "" -- the lid's main part, such as "Workspace.TreasureChest.Lid", to follow it for 12 seconds
local PROMPT = "" -- the prompt's path, if it isn't inside the chest

local function at(path)
	local found = game
	for _, name in string.split(path, ".") do
		found = if found == game and name == "Workspace" then workspace else found:FindFirstChild(name)
		assert(found, `nothing at {path}`)
	end
	return found
end

local player = game:GetService("Players").LocalPlayer
local chest = workspace.TreasureChest
local prompt = if PROMPT ~= "" then at(PROMPT) else chest:FindFirstChildWhichIsA("ProximityPrompt", true)
assert(prompt, "no ProximityPrompt: see README.md")
local lines = {}
local function say(text)
	table.insert(lines, text)
end
local function coins()
	local stats = player:FindFirstChild("leaderstats")
	local value = stats and stats:FindFirstChild("Coins")
	return if value then value.Value else "no Coins"
end

-- Stand AWAY studs from the chest, on the spawn's side of it, and look at it.
local character = player.Character
local middle = chest:GetBoundingBox().Position
local away = Vector3.new(0, 0, -30) - Vector3.new(middle.X, 0, middle.Z)
away = if away.Magnitude > 1 then away.Unit else Vector3.zAxis
local stand = Vector3.new(middle.X, 3.5, middle.Z) + away * AWAY
character:PivotTo(CFrame.lookAt(stand, Vector3.new(middle.X, 3.5, middle.Z)))

-- A prompt shows only if the camera sees its parent, and a lid can be in the way. So look for a clear view, as a
-- player would by turning the camera.
local holder = prompt.Parent
local target = if holder:IsA("Attachment") then holder.WorldPosition else holder:GetPivot().Position
local ignore = RaycastParams.new()
ignore.FilterType = Enum.RaycastFilterType.Exclude
ignore.FilterDescendantsInstances = { holder, if holder:IsA("Attachment") then holder.Parent else holder }
local function clearView()
	for _, height in { 0.5, 2, 5, 9 } do
		for _, turn in { 0, 40, -40, 80, -80, 120, -120, 180 } do
			for _, distance in { 7, 12 } do
				local side = CFrame.Angles(0, math.rad(turn), 0) * away
				local from = target + side * distance + Vector3.new(0, height, 0)
				if not workspace:Raycast(from, target - from, ignore) then
					return from
				end
			end
		end
	end
	return nil
end
local view = clearView()
if not view then
	say("camera: nothing gives a clear view of the prompt")
end
local camera = workspace.CurrentCamera
local cameraType = camera.CameraType
camera.CameraType = Enum.CameraType.Scriptable
camera.CFrame = CFrame.lookAt(view or stand + away * 8 + Vector3.new(0, 5, 0), target)

local shown, began, triggered = 0, 0, 0
local listening = {
	prompt.PromptShown:Connect(function() shown += 1 end),
	prompt.PromptButtonHoldBegan:Connect(function() began += 1 end),
	prompt.Triggered:Connect(function() triggered += 1 end),
}
local reach, sight = prompt.MaxActivationDistance, prompt.RequiresLineOfSight
if CHEAT then
	prompt.MaxActivationDistance = 10000
	prompt.RequiresLineOfSight = false
	table.insert(listening, prompt:GetPropertyChangedSignal("Enabled"):Connect(function() prompt.Enabled = true end))
	prompt.Enabled = true
end
task.wait(2) -- for the server to see where the player is, and for the prompt to show

local first = os.clock()
local following
if LID ~= "" then
	local lid = at(LID)
	local start = lid.CFrame
	following = task.spawn(function()
		local left, back, most, turned = nil, nil, 0, 0
		while os.clock() - first < 12 do
			local change = start:ToObjectSpace(lid.CFrame)
			local _, angle = change:ToAxisAngle()
			most, turned = math.max(most, change.Position.Magnitude), math.max(turned, math.deg(math.abs(angle)))
			if change.Position.Magnitude > 0.05 or math.abs(angle) > 0.02 then
				left, back = left or os.clock(), nil
			elseif left then
				back = back or os.clock()
			end
			task.wait()
		end
		if not left then
			say("lid: never moved")
		else
			say(`lid: moved {most} studs and turned {turned} degrees at most`)
			say(if back then `lid: away from its place for {back - left} s` else "lid: not back in its place after 12 s")
		end
	end)
end
for number, press in PRESSES do
	while os.clock() - first < press[1] do
		task.wait()
	end
	local before = coins()
	local since = if _G.paidAt then `, {workspace:GetServerTimeNow() - _G.paidAt} s after the last payment` else ""
	prompt:InputHoldBegin()
	task.wait(press[2])
	prompt:InputHoldEnd()
	task.wait(1.5)
	say(`press {number}, at {press[1]} s for {press[2]} s{since}: Coins {before} -> {coins()}`)
	if coins() ~= before then
		_G.paidAt = workspace:GetServerTimeNow() - 1.5
	end
end
while following and coroutine.status(following) ~= "dead" do
	task.wait()
end
say(`prompt here: enabled {prompt.Enabled}, shown {shown}, hold began {began}, triggered {triggered}`)
if began == 0 and triggered == 0 then
	say("THE PRESS NEVER HAPPENED. This says nothing about the chest: see README.md")
end
if _G.paidAt then
	say(`last payment: {workspace:GetServerTimeNow() - _G.paidAt} s ago`)
end
for _, connection in listening do
	connection:Disconnect()
end
prompt.MaxActivationDistance, prompt.RequiresLineOfSight = reach, sight
camera.CameraType = cameraType
return table.concat(lines, "\n")
