-- Looks for what a person brought into the place by hand (roadmap 2E). It may wait, and changes
-- nothing in the place. Every mesh that Roblox holds has an asset ID, so what arrived is the parts
-- whose mesh has an ID that wasn't in the place before.
--
-- Without params.known it answers with the asset IDs of all the meshes there are now, and leaves
-- params.mark in Studio's memory, which goes when the place is closed. With params.known, which are
-- those IDs, it answers with the parts whose ID isn't one of them, a page at a time from params.from.
-- `shape` lets the reader see that something changed between two pages.
local AssetService = game:GetService("AssetService")

local marks = shared.BetterStudioByHand
if type(marks) ~= "table" then
	marks = {}
	shared.BetterStudioByHand = marks
end

local function asset_id(text)
	text = string.lower(tostring(text))
	return string.match(text, "^rbxassetid://(%d+)$") or string.match(text, "roblox%.com/asset/?%?id=(%d+)$")
end

local services = { workspace, game:GetService("ServerStorage"), game:GetService("ReplicatedStorage") }

if params.known == nil then
	local ids, seen = {}, {}
	for _, service in services do
		for _, instance in service:GetDescendants() do
			local id = instance:IsA("MeshPart") and asset_id(instance.MeshId)
			if id and not seen[id] then
				seen[id] = true
				table.insert(ids, id)
			end
		end
	end
	if #ids > params.most then
		return refuse("too_many_meshes")
	end
	marks[params.mark] = game
	return answer({ place = clean(game.Name), ids = ids })
end

if marks[params.mark] ~= game then
	return refuse("place_closed")
end

local known = {}
for _, id in params.known do
	known[id] = true
end

-- The outermost model a part is in, and the names between the two. That model's own name says nothing:
-- it is the file's.
local function outermost(part)
	local top, above, names, between = nil, part.Parent, {}, {}
	while above and not table.find(services, above) do
		if above:IsA("Model") then
			top, between = above, table.clone(names)
		end
		table.insert(names, clean(above.Name))
		above = above.Parent
	end
	return top, between
end

local parts, tops, places = {}, {}, {}
local shape = 5381
for _, service in services do
	for _, instance in service:GetDescendants() do
		local id = instance:IsA("MeshPart") and asset_id(instance.MeshId)
		if id and not known[id] then
			local top, names = outermost(instance)
			if top and not places[top] then
				table.insert(tops, top)
				places[top] = #tops
			end
			table.insert(parts, { instance = instance, id = id, top = top and places[top], above = names })
			for _, letter in { string.byte(id .. "/" .. instance:GetFullName(), 1, 300) } do
				shape = (shape * 33 + letter) % 4294967296
			end
		end
	end
end

-- Each model, with its parts whose mesh has no asset ID: they didn't get to Roblox, or were built here.
local models = {}
for i, top in tops do
	local without, first = 0, {}
	for _, instance in top:GetDescendants() do
		if instance:IsA("MeshPart") and not asset_id(instance.MeshId) then
			without += 1
			if #first < 20 then
				table.insert(first, clean(instance.Name))
			end
		end
	end
	models[i] = { path = clean(top:GetFullName()), without_id = without, first_without_id = first }
end

-- The asset IDs of a part's color, normal, roughness and metalness pictures, or "" for none.
local function pictures(part)
	local found = { asset_id(part.TextureID) or "", "", "", "" }
	for _, child in part:GetChildren() do
		if child:IsA("SurfaceAppearance") then
			for i, map in { child.ColorMap, child.NormalMap, child.RoughnessMap, child.MetalnessMap } do
				found[i] = asset_id(map) or found[i]
			end
		end
	end
	return found
end

-- Studio doesn't let everything be read that is on Roblox, so there may be no count.
local counted = {}
local function triangles(part, id)
	if counted[id] == nil then
		local ok, count = pcall(function()
			local copy = AssetService:CreateEditableMeshAsync(part.MeshContent)
			local faces = #copy:GetFaces()
			copy:Destroy()
			return faces
		end)
		counted[id] = ok and count or false
	end
	return counted[id] or nil
end

local page = {}
for index = params.from + 1, math.min(#parts, params.from + params.page) do
	local found = parts[index]
	local part = found.instance
	table.insert(page, {
		name = clean(part.Name),
		path = clean(part:GetFullName()),
		above = found.above,
		model = found.top,
		size = { part.Size.X, part.Size.Y, part.Size.Z },
		mesh_id = found.id,
		triangles = triangles(part, found.id),
		pictures = pictures(part),
	})
	if os.clock() - started > params.seconds then
		break
	end
end
return answer({ total = #parts, shape = shape, models = models, parts = page })
