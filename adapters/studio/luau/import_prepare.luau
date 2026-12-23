-- One prepare call (decision 0018 rule 1). It may wait, and never changes the place: everything it
-- makes has no parent, and is kept in `shared` under the run's key until the add call. params.step
-- says which part of the work this call does.
local AssetService = game:GetService("AssetService")
local EncodingService = game:GetService("EncodingService")

-- Clearing only drops memory: a model in the place isn't touched. A run whose add is still unknown
-- is kept, because its mark is what settles it (rule 4).
if params.step == "begin" then
	local keep = {}
	for _, key in params.keep do
		keep[key] = true
	end
	for key in pairs(runs) do
		if not keep[key] then
			runs[key] = nil
		end
	end
	local there = workspace:FindFirstChild(params.name)
	if there then
		return refuse("name_taken", there.ClassName)
	end
	runs[params.key] = { place = game, state = "preparing", shapes = {}, pictures = {}, made = {} }
	return answer({ ok = true })
end
if run == nil or run.state ~= "preparing" then
	return refuse("run_lost")
end

-- A copy in the place's own memory: only that reaches a playtest.
local function hold(object)
	local result, content = AssetService:CreateDataModelContentAsync(Content.fromObject(object))
	if result ~= Enum.CreateContentResult.Success then
		error("Studio couldn't hold it: " .. result.Name)
	end
	return content
end

local bytes = DATA ~= "" and EncodingService:Base64Decode(buffer.fromstring(DATA))
local at = 0

local function list(count, width, value)
	local out = table.create(count)
	for i = 1, count do
		out[i] = value(at)
		at += width
	end
	return out
end

local function vector3(o)
	return Vector3.new(buffer.readf32(bytes, o), buffer.readf32(bytes, o + 4), buffer.readf32(bytes, o + 8))
end

local function vector2(o)
	return Vector2.new(buffer.readf32(bytes, o), buffer.readf32(bytes, o + 4))
end

-- One mesh from DATA, as import/plan.rs packs it.
local function mesh()
	local vertices, triangles, hasUvs =
		buffer.readu32(bytes, at), buffer.readu32(bytes, at + 4), buffer.readu32(bytes, at + 8) == 1
	at += 12
	local made = AssetService:CreateEditableMesh()
	if made == nil then
		error("Studio had no room for another mesh")
	end
	local points = made:BatchAdd(Enum.MeshAttribute.Vertex, list(vertices, 12, vector3))
	local normals = made:BatchAdd(Enum.MeshAttribute.Normal, list(vertices, 12, vector3))
	local uvs = hasUvs and made:BatchAdd(Enum.MeshAttribute.UV, list(vertices, 8, vector2))
	for _ = 1, triangles do
		local a = buffer.readu16(bytes, at) + 1
		local b = buffer.readu16(bytes, at + 2) + 1
		local c = buffer.readu16(bytes, at + 4) + 1
		at += 6
		local face = made:AddTriangle(points[a], points[b], points[c])
		made:SetFaceNormals(face, { normals[a], normals[b], normals[c] })
		if uvs then
			made:SetFaceUVs(face, { uvs[a], uvs[b], uvs[c] })
		end
	end
	return made
end

local function count(content)
	local copy = AssetService:CreateEditableMeshAsync(content)
	local faces = #copy:GetFaces()
	copy:Destroy()
	return faces
end

local function image(width, height)
	local size = Vector2.new(width, height)
	local made = AssetService:CreateEditableImage({ Size = size })
	if made == nil then
		error("Studio had no room for another picture")
	end
	local pixels = buffer.create(width * height * 4)
	buffer.copy(pixels, 0, bytes, at, width * height * 4)
	at += width * height * 4
	made:WritePixelsBuffer(Vector2.zero, size, pixels)
	return made
end

local function frame(c)
	return CFrame.new(c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9], c[10], c[11], c[12])
end

local MAPS = { color = "ColorMap", normal = "NormalMap", roughness = "RoughnessMap", metalness = "MetalnessMap" }

-- One instance with no parent in the place, and what the add call checks it against.
local function make(node)
	local made
	local kept = { parent = node.parent, name = node.name, class = node.part and "MeshPart" or "Model" }
	if node.part then
		local p = node.part
		local content = run.shapes[p.shape + 1]
		made = AssetService:CreateMeshPartAsync(content, { CollisionFidelity = Enum.CollisionFidelity[params.collision] })
		made.CFrame = frame(p.frame)
		made.PivotOffset = CFrame.new(p.offset[1], p.offset[2], p.offset[3])
		made.Color = Color3.fromRGB(p.color[1], p.color[2], p.color[3])
		made.Material = Enum.Material.SmoothPlastic
		made.Transparency = p.transparency
		made.DoubleSided = p.double_sided
		made.Anchored = true
		kept.mesh = content
		kept.size = made.Size
		if params.all_maps and next(p.maps) then
			local maps = {}
			for map, picture in pairs(p.maps) do
				maps[MAPS[map]] = Content.fromObject(run.pictures[picture + 1])
			end
			local look = AssetService:CreateSurfaceAppearanceAsync(maps)
			look.Parent = made
			kept.look = look
			kept.maps = {}
			for _, map in pairs(MAPS) do
				kept.maps[map .. "Content"] = look[map .. "Content"]
			end
		elseif p.maps.color then
			kept.color = run.pictures[p.maps.color + 1]
			made.TextureContent = kept.color
		end
		kept.frame = made.CFrame
	else
		made = Instance.new("Model")
		made.WorldPivot = frame(node.pivot)
	end
	made.Name = node.name
	kept.instance = made
	if node.parent then
		made.Parent = run.made[node.parent + 1].instance
	else
		made:SetAttribute("BetterStudioImport", params.key)
		made:SetAttribute("BetterStudioFile", params.sha256)
	end
	return kept
end

local done = {}
local working = 0
local okStep, problem = pcall(function()
	if params.step == "meshes" then
		for i = 1, params.count do
			working = i - 1
			local live = mesh()
			local content = hold(live)
			live:Destroy()
			table.insert(run.shapes, content)
			done[i] = count(content)
		end
	elseif params.step == "pictures" then
		for i, size in params.sizes do
			working = i - 1
			local live = image(size[1], size[2])
			if params.all_maps then
				table.insert(run.pictures, live)
			else
				table.insert(run.pictures, hold(live))
				live:Destroy()
			end
			done[i] = true
		end
	elseif params.step == "parts" then
		-- Precise collision can take seconds a part, so this stops in time and says how far it got.
		for i, node in params.nodes do
			working = i - 1
			local kept = make(node)
			table.insert(run.made, kept)
			done[i] = kept.size and { kept.size.X, kept.size.Y, kept.size.Z } or {}
			if os.clock() - started > params.seconds then
				break
			end
		end
	elseif params.step == "end" then
		run.state = "prepared"
	end
end)
if runs[params.key] ~= run then
	return refuse("run_lost")
end
if not okStep then
	return answer({ failed = { at = working, error = clean(problem) } })
end
return answer({ ok = true, done = done })
