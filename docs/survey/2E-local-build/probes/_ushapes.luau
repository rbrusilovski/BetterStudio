-- Put after _common.luau by run.mjs. Two ways to hold the same local build, and a look at what is left of it.
local MAPS = { "ColorMap", "NormalMap", "RoughnessMap", "MetalnessMap" }

local function uMesh()
	local s = newShape()
	addBox(s, Vector3.new(-3, -2, -1), Vector3.new(3, -1, 1))
	addBox(s, Vector3.new(-3, -1, -1), Vector3.new(-2, 2, 1))
	addBox(s, Vector3.new(2, -1, -1), Vector3.new(3, 2, 1))
	return buildMesh(s.p, s.n, s.uv, s.t)
end

-- kind "editable" links the EditableMesh itself. "content" turns the mesh into DataModel content first. Both use a
-- SurfaceAppearance of EditableImages, because it refuses DataModel content (probe 1). "color" is "content" with only
-- a color texture, as DataModel content in MeshPart.TextureContent. "both" is "color" with the SurfaceAppearance too.
local function buildU(name, kind, at)
	local meshContent = Content.fromObject(uMesh())
	if kind ~= "editable" then
		local result, made = AssetService:CreateDataModelContentAsync(meshContent)
		assert(result == Enum.CreateContentResult.Success, result.Name)
		meshContent = made
	end
	local colors = {
		ColorMap = { 220, 40, 40 },
		NormalMap = { 128, 128, 255 },
		RoughnessMap = { 60, 60, 60 },
		MetalnessMap = { 200, 200, 200 },
	}
	local part = AssetService:CreateMeshPartAsync(meshContent, { CollisionFidelity = Enum.CollisionFidelity.PreciseConvexDecomposition })
	if kind == "color" or kind == "both" then
		local result, made = AssetService:CreateDataModelContentAsync(Content.fromObject(image(16, function() return 220, 40, 40 end)))
		assert(result == Enum.CreateContentResult.Success, result.Name)
		part.TextureContent = made
	end
	if kind ~= "color" then
		local content = {}
		for map, c in colors do
			content[map] = Content.fromObject(image(16, function() return c[1], c[2], c[3] end))
		end
		AssetService:CreateSurfaceAppearanceAsync(content).Parent = part
	end
	part.Name = name
	part.Anchored = true
	part.Position = at
	return part
end

local function lookU(part)
	if part == nil then
		return "missing"
	end
	local r = {
		class = part.ClassName,
		size = v3(part.Size),
		position = v3(part.Position),
		fidelity = part.CollisionFidelity.Name,
		mesh = part.MeshContent.SourceType.Name,
		texture = part.TextureContent.SourceType.Name,
	}
	local ok, back = pcall(function()
		return AssetService:CreateEditableMeshAsync(part.MeshContent)
	end)
	r.triangles = ok and back and #back:GetFaces() or (ok and "nil" or tostring(back))
	-- The U is 4 tall and centred: its gap's floor is at -1, its uprights' tops at +2.
	local function y(x)
		local h = hit(part.Position + Vector3.new(x, 10, 0), Vector3.new(0, -20, 0), part)
		return h and math.round((h.position[2] - part.Position.Y) * 1000) / 1000
	end
	r.gap_y, r.upright_y = y(0), y(2.5)
	local sa = part:FindFirstChildOfClass("SurfaceAppearance")
	r.surface = sa ~= nil
	if sa then
		for _, m in MAPS do
			local c = (sa :: any)[m .. "Content"]
			local okImage, img = pcall(function()
				return AssetService:CreateEditableImageAsync(c)
			end)
			local px = okImage and img and img:ReadPixelsBuffer(Vector2.zero, Vector2.one)
			r[m] = c.SourceType.Name .. " " .. (px and `{buffer.readu8(px, 0)},{buffer.readu8(px, 1)},{buffer.readu8(px, 2)}` or (okImage and "nil" or tostring(img)))
		end
	end
	return r
end

local KINDS = { "editable", "content", "color", "both" }
local function buildAll(name, y)
	local old = workspace:FindFirstChild(name)
	if old then
		old:Destroy()
	end
	local model = Instance.new("Model")
	model.Name = name
	for i, kind in KINDS do
		buildU(kind, kind, Vector3.new((i - 2.5) * 8, y, -20)).Parent = model
	end
	model.Parent = workspace
	return json({ built = name })
end
local function lookAll(name)
	local model = workspace:FindFirstChild(name)
	local r = { running = RunService:IsRunning(), client = RunService:IsClient(), server = RunService:IsServer() }
	for _, kind in KINDS do
		r[kind] = lookU(model and model:FindFirstChild(kind))
	end
	return json(r)
end
