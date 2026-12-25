--!strict
-- A chest that does what request.txt asks for, made to try the checks in README.md before the paid run. The agent
-- isn't given it. Its prompt keeps Roblox's defaults, so the lid can hide it from a camera above, as in many chests. Run it with execute_luau (Edit) in a copy of the fixture place that is thrown away afterwards.
local marker = workspace:FindFirstChild("BetterStudioFixture")
assert(marker and game.PlaceId == 0, "only in a copy of the fixture place")
assert(not workspace:FindFirstChild("TreasureChest"), "there is a chest already")

local chest = Instance.new("Model")
chest.Name = "TreasureChest"

local function part(name: string, size: Vector3, position: Vector3): Part
	local p = Instance.new("Part")
	p.Name = name
	p.Anchored = true
	p.Size = size
	p.Position = position
	p.Material = Enum.Material.Wood
	p.Color = Color3.fromRGB(120, 72, 32)
	p.Parent = chest
	return p
end

local base = part("Base", Vector3.new(4, 2, 3), Vector3.new(14, 1, -34))
part("Lid", Vector3.new(4, 1, 3), Vector3.new(14, 2.5, -34))
chest.PrimaryPart = base

local prompt = Instance.new("ProximityPrompt")
prompt.ActionText = "Open"
prompt.ObjectText = "Treasure chest"
prompt.HoldDuration = 0.5
prompt.MaxActivationDistance = 10
prompt.Parent = base

local server = Instance.new("Script")
server.Name = "Server"
server.Source = [==[
--!strict
local Players = game:GetService("Players")
local TweenService = game:GetService("TweenService")

local chest = script.Parent
local lid = chest:WaitForChild("Lid") :: BasePart
local prompt = chest:WaitForChild("Base"):WaitForChild("ProximityPrompt") :: ProximityPrompt
local shut = lid.CFrame
local hinge = shut * CFrame.new(0, -0.5, 1.5)
local open = hinge * CFrame.Angles(math.rad(80), 0, 0) * hinge:ToObjectSpace(shut)
local slow = TweenInfo.new(0.5)
local paidAt: { [Player]: number } = {}
local turn = 0

local function join(player: Player)
	if player:FindFirstChild("leaderstats") then
		return
	end
	local stats = Instance.new("Folder")
	stats.Name = "leaderstats"
	local coins = Instance.new("IntValue")
	coins.Name = "Coins"
	coins.Parent = stats
	stats.Parent = player
end
Players.PlayerAdded:Connect(join)
for _, player in Players:GetPlayers() do
	join(player)
end
Players.PlayerRemoving:Connect(function(player: Player)
	paidAt[player] = nil
end)

prompt.Triggered:Connect(function(player: Player)
	local character = player.Character
	local last = paidAt[player]
	if not character or (character:GetPivot().Position - shut.Position).Magnitude > 14 then
		return
	end
	if last and os.clock() - last < 20 then
		return
	end
	paidAt[player] = os.clock();
	((player :: any).leaderstats.Coins :: IntValue).Value += 25
	turn += 1
	local mine = turn
	TweenService:Create(lid, slow, { CFrame = open }):Play()
	task.wait(3)
	if turn == mine then
		TweenService:Create(lid, slow, { CFrame = shut }):Play()
	end
end)
]==]
server.Parent = chest
chest.Parent = workspace
return "built"
