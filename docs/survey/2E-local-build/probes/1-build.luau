-- Question: does the local build work in Edit (no playtest), with every collision kind and texture map?
local out = { version = version(), edit = RunService:IsEdit(), running = RunService:IsRunning(), steps = {} }
local old = workspace:FindFirstChild("Probe2E")
if old then
	old:Destroy()
end
local folder = Instance.new("Folder")
folder.Name = "Probe2E"

-- A U shape: two uprights on a base. Its gap is open only for a concave collision shape.
local shape = newShape()
addBox(shape, Vector3.new(-3, 0, -1), Vector3.new(3, 1, 1))
addBox(shape, Vector3.new(-3, 1, -1), Vector3.new(-2, 4, 1))
addBox(shape, Vector3.new(2, 1, -1), Vector3.new(3, 4, 1))

local mesh
out.steps.create_mesh, mesh = timed(function()
	return buildMesh(shape.p, shape.n, shape.uv, shape.t)
end)
out.mesh = { vertices = #mesh:GetVertices(), faces = #mesh:GetFaces(), size = v3(mesh:GetSize()), center = v3(mesh:GetCenter()) }

local base = Vector3.new(0, 50, 60)
out.collision = {}
for i, kind in { "Default", "Box", "Hull", "PreciseConvexDecomposition" } do
	local info, part = timed(function()
		return AssetService:CreateMeshPartAsync(Content.fromObject(mesh), { CollisionFidelity = Enum.CollisionFidelity[kind] })
	end)
	if part then
		part.Name = kind
		part.Anchored = true
		part.CFrame = CFrame.new(base + Vector3.new(((i - 1) % 2) * 8, math.floor((i - 1) / 2) * 5, 0))
		part.Parent = folder
	end
	out.collision[kind] = info
end
folder.Parent = workspace

for _, part in folder:GetChildren() do
	local info = out.collision[part.Name]
	local p = part.Position
	info.size = v3(part.Size)
	info.mesh_size = v3(part.MeshSize)
	info.fidelity = part.CollisionFidelity.Name
	info.content = part.MeshContent.SourceType.Name
	info.mesh_id = part.MeshId
	-- Down the gap: a concave shape is hit at the base's top (y -1), a box or hull at the top (y +2).
	local gap = hit(p + Vector3.new(0, 10, 0), Vector3.new(0, -20, 0), part)
	info.gap_hit_y = gap and math.round((gap.position[2] - p.Y) * 1000) / 1000
	local upright = hit(p + Vector3.new(2.5, 10, 0), Vector3.new(0, -20, 0), part)
	info.upright_hit_y = upright and math.round((upright.position[2] - p.Y) * 1000) / 1000
	info.no_collide_hit = hit(p + Vector3.new(5, 10, 0), Vector3.new(0, -20, 0), part)
end

-- A pyramid tells Box from Hull (hit 1.5 studs off its axis: 1 up a slope, or 4 on a box's top), and shows where
-- the mesh lands when its middle isn't its origin.
out.pyramid = {}
for _, offset in { Vector3.zero, Vector3.new(0, -2, 0), Vector3.new(10, 0, 0) } do
	for _, kind in { "Default", "Box", "Hull" } do
		local m = AssetService:CreateEditableMesh()
		local v = m:BatchAdd(Enum.MeshAttribute.Vertex, {
			offset + Vector3.new(-2, 0, -2), offset + Vector3.new(2, 0, -2), offset + Vector3.new(2, 0, 2),
			offset + Vector3.new(-2, 0, 2), offset + Vector3.new(0, 4, 0),
		})
		for _, t in { { 1, 2, 3 }, { 1, 3, 4 }, { 2, 1, 5 }, { 3, 2, 5 }, { 4, 3, 5 }, { 1, 4, 5 } } do
			m:AddTriangle(v[t[1]], v[t[2]], v[t[3]])
		end
		local part = AssetService:CreateMeshPartAsync(Content.fromObject(m), { CollisionFidelity = Enum.CollisionFidelity[kind] })
		part.Anchored = true
		part.Position = Vector3.new(0, 300, 0)
		part.Parent = folder
		folder.Parent = workspace
		local function height()
			local h = hit(Vector3.new(offset.X + 1.5, 320, 0), Vector3.new(0, -40, 0), part)
			return h and math.round((h.position[2] - 300 - offset.Y) * 1000) / 1000
		end
		local row = { offset = v3(offset), asked = kind, reads = part.CollisionFidelity.Name, height = height() }
		row.position, row.middle = v3(part.Position), v3(part.ExtentsCFrame.Position)
		if kind == "Default" then
			-- Changing the property on a finished part.
			part.CollisionFidelity = Enum.CollisionFidelity.Box
			task.wait(0.5)
			row.after_setting_box = { reads = part.CollisionFidelity.Name, height = height() }
		end
		table.insert(out.pyramid, row)
		part:Destroy()
	end
end

local maps = buildPlates(folder, base, out)

-- Does each map also take DataModel content, which would free the EditableImage?
out.map_from_content = {}
for _, name in { "ColorMap", "NormalMap", "RoughnessMap", "MetalnessMap", "EmissiveMask" } do
	local img = maps[name]
	local result, c = AssetService:CreateDataModelContentAsync(Content.fromObject(img))
	local ok, err = pcall(function()
		return AssetService:CreateSurfaceAppearanceAsync({ [name] = c })
	end)
	out.map_from_content[name] = result.Name .. ": " .. (ok and "taken" or tostring(err))
end
return json(out)
