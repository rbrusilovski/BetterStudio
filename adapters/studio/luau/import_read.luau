-- Reads a local model back (decision 0018 rule 6). It may wait, and changes nothing. It answers
-- with the run's state and the models found; and for one model with some of its instances, parents
-- first, starting at params.from: what each one is, and for a part also its triangles and some
-- pixels of its pictures. With params.rays it answers only which of those parts a ray hits: the
-- adapter knows which part is which, and so where each should be hit, only after the first read.
-- `shape_of_tree` lets it see that the model changed between two calls.
local AssetService = game:GetService("AssetService")

-- The model: the very one this run added, else the one that carries the run's key, else, only when
-- no run is asked about, the one with the name.
local found = {}
if params.key then
	if run and run.model and run.model:IsDescendantOf(game) then
		found = { run.model }
	else
		for _, service in { workspace, game:GetService("ServerStorage"), game:GetService("ReplicatedStorage") } do
			for _, instance in service:GetDescendants() do
				if instance:IsA("Model") and instance:GetAttribute("BetterStudioImport") == params.key then
					table.insert(found, instance)
				end
			end
		end
	end
else
	for _, child in workspace:GetChildren() do
		if child.Name == params.name then
			table.insert(found, child)
		end
	end
end
local out = {
	run = run and run.state or "gone",
	found = #found,
	names = 0,
}
for _, child in workspace:GetChildren() do
	if child.Name == params.name then
		out.names += 1
	end
end
local model = found[1]
if model == nil then
	return answer(out)
end
out.path = clean(model:GetFullName())
out.key = clean(model:GetAttribute("BetterStudioImport") or "")
out.file = clean(model:GetAttribute("BetterStudioFile") or "")

local instances, places = { model }, { [model] = 0 }
local tree = 5381
local i = 1
while i <= #instances and #instances <= params.most do
	local instance = instances[i]
	for _, letter in { string.byte(instance.Name .. "/" .. instance.ClassName, 1, 300) } do
		tree = (tree * 33 + letter) % 4294967296
	end
	tree = (tree * 33 + (instance == model and 0 or places[instance.Parent])) % 4294967296
	for _, child in instance:GetChildren() do
		places[child] = #instances
		table.insert(instances, child)
	end
	i += 1
end
out.total = #instances
out.shape_of_tree = tree

local function v3(v)
	return { v.X, v.Y, v.Z }
end

-- Contents that are the same one are looked at once. They can't be table keys.
local function once(look)
	local seen = {}
	return function(content)
		for _, known in seen do
			if known[1] == content then
				return known[2], known[3]
			end
		end
		local ok, value = pcall(look, content)
		if not ok then
			value = nil
		end
		table.insert(seen, { content, value, not ok })
		return value, not ok
	end
end

local triangles = once(function(content)
	local copy = AssetService:CreateEditableMeshAsync(content)
	local count = #copy:GetFaces()
	copy:Destroy()
	return count
end)

-- 8 by 8 pixels spread over a picture, as hex, after its size.
local pixels = once(function(content)
	local copy = AssetService:CreateEditableImageAsync(content)
	local size = copy.Size
	local all = copy:ReadPixelsBuffer(Vector2.zero, size)
	copy:Destroy()
	local text = {}
	for row = 0, 7 do
		for column = 0, 7 do
			local x = math.floor((column + 0.5) * size.X / 8)
			local y = math.floor((row + 0.5) * size.Y / 8)
			table.insert(text, string.format("%08x", bit32.byteswap(buffer.readu32(all, (y * size.X + x) * 4))))
		end
	end
	return { size.X, size.Y, table.concat(text) }
end)

-- Whether a ray hits the part itself, past the parts in it that are in front of it: each of them can
-- be hit, so there can be as many steps as the model has parts, or more for one with hollows.
local function hits(part, ray)
	local filter = RaycastParams.new()
	filter.FilterType = Enum.RaycastFilterType.Include
	filter.FilterDescendantsInstances = { part }
	local from = Vector3.new(ray[1], ray[2], ray[3])
	local way = Vector3.new(ray[4], ray[5], ray[6])
	for _ = 1, 10 * params.most do
		local hit = workspace:Raycast(from, way, filter)
		if hit == nil then
			return false
		elseif hit.Instance == part then
			return true
		end
		local step = way.Unit * 0.001
		way -= (hit.Position - from) + step
		from = hit.Position + step
	end
	return false
end

local function picture(content)
	if content.SourceType == Enum.ContentSourceType.None then
		return nil
	end
	return (pixels(content)) or false
end

local function named(instance)
	return {
		name = clean(instance.Name),
		class = instance.ClassName,
		parent = instance ~= model and places[instance.Parent] or nil,
	}
end

local function describe(instance)
	local d = named(instance)
	if instance:IsA("Model") then
		d.pivot = { instance:GetPivot():GetComponents() }
	end
	if instance:IsA("MeshPart") then
		d.frame = { instance.CFrame:GetComponents() }
		d.offset = { instance.PivotOffset:GetComponents() }
		d.size = v3(instance.Size)
		d.empty = instance.MeshContent.SourceType == Enum.ContentSourceType.None
		d.collision = instance.CollisionFidelity.Name
		d.collides = instance.CanCollide
		d.anchored = instance.Anchored
		d.material = instance.Material.Name
		d.color = {
			math.round(instance.Color.R * 255),
			math.round(instance.Color.G * 255),
			math.round(instance.Color.B * 255),
		}
		d.transparency = instance.Transparency
		d.double_sided = instance.DoubleSided
		d.triangles = not d.empty and triangles(instance.MeshContent) or nil
		d.maps = { color = picture(instance.TextureContent) }
	elseif instance:IsA("SurfaceAppearance") then
		d.maps = {
			color = picture(instance.ColorMapContent),
			normal = picture(instance.NormalMapContent),
			roughness = picture(instance.RoughnessMapContent),
			metalness = picture(instance.MetalnessMapContent),
		}
	end
	return d
end

if params.rays then
	out.solid = {}
	for i, ray in params.rays do
		local part = instances[ray.index + 1]
		out.solid[i] = part ~= nil and part:IsA("BasePart") and hits(part, ray.ray)
		if os.clock() - started > params.seconds then
			break
		end
	end
	return answer(out)
end

out.instances = {}
for index = params.from + 1, math.min(#instances, params.from + params.page) do
	local instance = instances[index]
	local okRead, d = pcall(describe, instance)
	if not okRead then
		local why = clean(d)
		d = named(instance)
		d.unreadable = why
	end
	table.insert(out.instances, d)
	if os.clock() - started > params.seconds then
		break
	end
end
return answer(out)
