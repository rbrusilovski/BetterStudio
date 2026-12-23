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
local function buildU(name, kind, at, fidelity)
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
	local part = AssetService:CreateMeshPartAsync(meshContent, { CollisionFidelity = fidelity or Enum.CollisionFidelity.PreciseConvexDecomposition })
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
	-- Copies are destroyed: in a playtest the player's side has little memory for them and then answers nil.
	if ok and back and back ~= part.MeshContent.Object then
		back:Destroy()
	end
	-- The U is 4 tall and centred: its gap's floor is at -1, its uprights' tops at +2.
	local function y(x)
		local h = hit(part.Position + Vector3.new(x, 10, 0), Vector3.new(0, -20, 0), part)
		return h and math.round((h.position[2] - part.Position.Y) * 1000) / 1000
	end
	r.gap_y, r.upright_y = y(0), y(2.5)
	local function pixel(content)
		local okImage, img = pcall(function()
			return AssetService:CreateEditableImageAsync(content)
		end)
		local px = okImage and img and img:ReadPixelsBuffer(Vector2.zero, Vector2.one)
		if px and img ~= content.Object then
			img:Destroy()
		end
		return content.SourceType.Name .. " " .. (px and `{buffer.readu8(px, 0)},{buffer.readu8(px, 1)},{buffer.readu8(px, 2)}` or (okImage and "nil" or tostring(img)))
	end
	r.texture_pixel = r.texture ~= "None" and pixel(part.TextureContent) or nil
	local sa = part:FindFirstChildOfClass("SurfaceAppearance")
	r.surface = sa ~= nil
	if sa then
		for _, m in MAPS do
			r[m] = pixel((sa :: any)[m .. "Content"])
		end
	end
	return r
end

local KINDS = { "editable", "content", "color", "both" }
-- The "color" kind again with each other collision, behind the pictures' camera.
local OTHER_COLLISION = { "Hull", "Default", "Box" }
-- With `hold`, the model stays outside the place, in shared.TrialHeld, for addHeld to add in another call.
local function buildAll(name, y, hold)
	local old = workspace:FindFirstChild(name)
	if old then
		old:Destroy()
	end
	local model = Instance.new("Model")
	model.Name = name
	for i, kind in KINDS do
		buildU(kind, kind, Vector3.new((i - 2.5) * 8, y, -20)).Parent = model
	end
	for i, fidelity in OTHER_COLLISION do
		buildU(fidelity, "color", Vector3.new((i - 2) * 8, y, 90), Enum.CollisionFidelity[fidelity]).Parent = model
	end
	if hold then
		shared.TrialHeld = model
	else
		model.Parent = workspace
	end
	return json({ built = name })
end
local function addHeld()
	local info = timed(function()
		shared.TrialHeld.Parent = workspace
	end)
	shared.TrialHeld = nil
	return json(info)
end
local function lookAll(name)
	local model = workspace:FindFirstChild(name)
	local r = { running = RunService:IsRunning(), client = RunService:IsClient(), server = RunService:IsServer() }
	for _, list in { KINDS, OTHER_COLLISION } do
		for _, part in list do
			r[part] = lookU(model and model:FindFirstChild(part))
		end
	end
	return json(r)
end
