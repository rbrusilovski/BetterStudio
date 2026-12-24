-- Looks for what a person brought into the place by hand (roadmap 2E). It may wait, and changes
-- nothing in the place. Every mesh that Roblox holds has an asset ID, so what is new is the parts
-- whose mesh has an ID that wasn't in the place before. A model whose name ends in params.tag is the
-- import that is looked for, if it is in no other model.
--
-- Without params.known it answers with the asset IDs of all the meshes there are now, and leaves
-- params.mark in Studio's memory, which goes when the place is closed. With params.known, which are
-- those IDs, it answers with the parts whose ID isn't one of them, a page at a time from params.from.
-- Each page has every model that holds one, and every model with the tag, whatever it holds.
-- `shape` lets the reader see that something changed between two pages.
local AssetService = game:GetService("AssetService")

local marks = shared.BetterStudioByHand
if type(marks) ~= "table" then
	marks = {}
	shared.BetterStudioByHand = marks
end

-- The meshes of a Rig Builder character have the last kind of address (seen in Studio 0.751.0.7511598).
local function asset_id(text)
	text = string.lower(tostring(text))
	return string.match(text, "^rbxassetid://(%d+)$")
		or string.match(text, "roblox%.com/asset/?%?id=(%d+)$")
		or string.match(text, "^https?://assetdelivery%.roblox%.com/v1/asset/?%?id=(%d+)$")
end

-- Every mesh part and model, wherever it is in the place. Studio keeps some services of its own from
-- being read. Nobody imports into those, but the usual three have to be read.
local usual = { workspace, game:GetService("ServerStorage"), game:GetService("ReplicatedStorage") }
local mesh_parts, all_models = {}, {}
for _, service in game:GetChildren() do
	local ok, why = pcall(function()
		for _, instance in service:GetDescendants() do
			if instance:IsA("MeshPart") then
				table.insert(mesh_parts, instance)
			elseif instance:IsA("Model") then
				table.insert(all_models, instance)
			end
		end
	end)
	if not ok and table.find(usual, service) then
		error(why, 0)
	end
end

if params.known == nil then
	local ids, seen = {}, {}
	for _, part in mesh_parts do
		local id = asset_id(part.MeshId)
		if id and not seen[id] then
			seen[id] = true
			table.insert(ids, id)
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

-- Only at the end: the file of another import can have this tag in its own name.
local function has_tag(model)
	return string.sub(model.Name, -#params.tag) == params.tag
end

-- The outermost model with the tag that `instance` is or is in, or else the outermost model, and the
-- names between the two. That model's own name says nothing: it is the file's. Last, the outermost
-- model that the one with the tag is in, if any.
local function outermost(instance)
	local top, between, tagged, names, inside = nil, {}, false, {}, nil
	local at = instance
	while at and at ~= game and at.Parent ~= game do
		if at:IsA("Model") then
			if has_tag(at) or not tagged then
				top, between, tagged, inside = at, table.clone(names), has_tag(at), nil
			else
				inside = at
			end
		end
		if at ~= instance then
			table.insert(names, clean(at.Name))
		end
		at = at.Parent
	end
	return top, between, inside
end

local parts, tops, places = {}, {}, {}
local function place_of(top)
	if top and not places[top] then
		table.insert(tops, top)
		places[top] = #tops
	end
	return top and places[top]
end
local shape = 5381
local function shaped(text)
	for _, letter in { string.byte(text, 1, 300) } do
		shape = (shape * 33 + letter) % 4294967296
	end
end
for _, part in mesh_parts do
	local id = asset_id(part.MeshId)
	if id and not known[id] then
		local top, names = outermost(part)
		table.insert(parts, { instance = part, id = id, top = place_of(top), above = names })
		shaped(id .. "/" .. part:GetFullName())
	end
end
for _, model in all_models do
	if has_tag(model) then
		place_of(outermost(model))
		shaped(model:GetFullName())
	end
end

-- Each model, with its parts whose mesh has no asset ID (they didn't get to Roblox, or were built
-- here), and how many have one that was in the place before.
local models = {}
for i, top in tops do
	local without, first, old = 0, {}, 0
	for _, instance in top:GetDescendants() do
		local id = instance:IsA("MeshPart") and asset_id(instance.MeshId)
		if id == nil then
			without += 1
			if #first < 20 then
				table.insert(first, clean(instance.Name))
			end
		elseif id and known[id] then
			old += 1
		end
	end
	local _, _, inside = outermost(top)
	models[i] = {
		name = clean(top.Name),
		path = clean(top:GetFullName()),
		has_tag = has_tag(top),
		inside = inside and clean(inside:GetFullName()),
		without_id = without,
		first_without_id = first,
		not_new = old,
	}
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
		anchored = part.Anchored,
		pictures = pictures(part),
	})
	if os.clock() - started > params.seconds then
		break
	end
end
return answer({ total = #parts, shape = shape, models = models, parts = page })
