-- Question: can Studio hold positions and sizes to 0.001 studs?
local out = { position = {}, size = {}, vertices = {} }
local folder = Instance.new("Folder")
folder.Parent = workspace

local function box(size)
	local s = newShape()
	addBox(s, -size / 2, size / 2)
	return buildMesh(s.p, s.n, s.uv, s.t)
end
local function part(mesh)
	local p = AssetService:CreateMeshPartAsync(Content.fromObject(mesh), { CollisionFidelity = Enum.CollisionFidelity.Box })
	p.Anchored = true
	p.Parent = folder
	return p
end

-- Position: the worst error over 200 values near each distance from the origin, upright and turned.
local one = part(box(Vector3.one))
for _, far in { 0, 100, 1000, 2000, 4000, 8000, 10000, 16000, 20000, 50000 } do
	local worst, worstTurned = 0, 0
	for i = 1, 200 do
		local want = far + i * 0.001237
		one.CFrame = CFrame.new(want, want / 2, -want)
		worst = math.max(worst, math.abs(one.CFrame.X - want), math.abs(one.CFrame.Z + want))
		one.CFrame = CFrame.new(want, 0, 0) * CFrame.Angles(0.3, 0.7, 1.1)
		worstTurned = math.max(worstTurned, math.abs(one.CFrame.X - want))
	end
	table.insert(out.position, { far = far, worst = worst, worst_turned = worstTurned })
end

-- Size: what the mesh and the part say for a box of each size, and after setting Size.
for _, want in { 0, 0.0001, 0.0005, 0.001, 0.0015, 0.01, 0.0333, 0.05, 0.2, 1.2345, 99.9994, 1000.0004, 2047.999, 2048, 2049, 5000 } do
	local mesh = box(Vector3.new(want, 1, 1))
	local row = { want = want, mesh = mesh:GetSize().X }
	local ok, p = pcall(part, mesh)
	if ok then
		row.part, row.mesh_size = p.Size.X, p.MeshSize.X
		p.Size = Vector3.new(want, 1, 1)
		row.after_set = p.Size.X
	else
		row.error = tostring(p)
	end
	table.insert(out.size, row)
end

-- Vertices: worst error over 3,000 points, straight back and through DataModel content.
for _, spread in { 1, 10, 100, 1000 } do
	local rng = Random.new(7)
	local mesh = AssetService:CreateEditableMesh()
	local want = {}
	for i = 1, 3000 do
		want[i] = Vector3.new(rng:NextNumber(-spread, spread), rng:NextNumber(-spread, spread), rng:NextNumber(-spread, spread))
	end
	local ids = mesh:BatchAdd(Enum.MeshAttribute.Vertex, want)
	for i = 1, 3000, 3 do
		mesh:AddTriangle(ids[i], ids[i + 1], ids[i + 2])
	end
	local function worst(m)
		local w = 0
		for i, v in m:GetVertices() do
			local d = m:GetPosition(v) - want[i]
			w = math.max(w, math.abs(d.X), math.abs(d.Y), math.abs(d.Z))
		end
		return w
	end
	local row = { spread = spread, direct = worst(mesh) }
	local result, content = AssetService:CreateDataModelContentAsync(Content.fromObject(mesh))
	row.result = result.Name
	local back = AssetService:CreateEditableMeshAsync(content)
	row.count = #back:GetVertices()
	row.through_content = worst(back)
	table.insert(out.vertices, row)
end
folder:Destroy()
return json(out)
