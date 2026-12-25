local Players = game:GetService("Players")
local DataStoreService = game:GetService("DataStoreService")
local CollectionService = game:GetService("CollectionService")
local MarketplaceService = game:GetService("MarketplaceService")
local PathfindingService = game:GetService("PathfindingService")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerStorage = game:GetService("ServerStorage")
local HttpService = game:GetService("HttpService")

local store = DataStoreService:GetDataStore("Coins")
local remote = Instance.new("RemoteEvent")
remote.Name = "Buy"
remote.Parent = ReplicatedStorage

Players.PlayerAdded:Connect(function(player)
	local stats = Instance.new("Folder")
	stats.Name = "leaderstats"
	stats.Parent = player
	local coins = Instance.new("IntValue")
	coins.Value = store:GetAsync(tostring(player.UserId)) or 0
	coins.Parent = stats
	player.CharacterAdded:Connect(function(character)
		character:SetAttribute("Ready", true)
		character:PivotTo(CFrame.new(0, 10, 0) * CFrame.Angles(0, math.rad(90), 0))
	end)
end)

Players.PlayerRemoving:Connect(function(player)
	store:SetAsync(tostring(player.UserId), 1)
end)

remote.OnServerEvent:Connect(function(player)
	remote:FireClient(player, HttpService:GenerateGUID(false))
	remote:FireAllClients(#Players:GetPlayers())
end)

local part = Instance.new("Part")
part.Size = Vector3.new(4, 1, 4)
part.Position = Vector3.zero + Vector3.yAxis * 5
part.Color = Color3.fromRGB(255, 0, 0)
part.Material = Enum.Material.Neon
part.Shape = Enum.PartType.Block
part.Anchored = true
part.CanCollide = false
part.Parent = workspace
part.Touched:Connect(function(hit)
	local owner = Players:GetPlayerFromCharacter(hit.Parent)
	if owner then
		MarketplaceService:PromptProductPurchase(owner, 1)
	end
end)

local params = RaycastParams.new()
params.FilterType = Enum.RaycastFilterType.Exclude
params.FilterDescendantsInstances = { part }
local result = workspace:Raycast(part.Position, Vector3.new(0, -50, 0), params)
if result then
	print(result.Position, result.Normal, result.Instance:GetFullName())
end

local path = PathfindingService:CreatePath({ AgentRadius = 2 })
path:ComputeAsync(part.Position, Vector3.new(30, 0, 30))
if path.Status == Enum.PathStatus.Success then
	for _, waypoint: PathWaypoint in path:GetWaypoints() do
		print(waypoint.Position)
	end
end

for _, lamp in CollectionService:GetTagged("Lamp") do
	if lamp:IsA("BasePart") then
		lamp.Transparency = 0.5
	end
end

local copy = ServerStorage:FindFirstChild("Door")
if copy and copy:IsA("Model") then
	local door: Model = copy:Clone()
	door:ScaleTo(2)
	door.Parent = workspace
	task.delay(5, door.Destroy, door)
end
