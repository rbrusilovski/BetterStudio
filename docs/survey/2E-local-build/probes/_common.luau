-- Put in front of every probe by run.mjs. Refuses anything but an unpublished fixture-run-* copy.
-- Nothing here or in the probes calls an upload, asset or Open Cloud method.
local HttpService = game:GetService("HttpService")
local AssetService = game:GetService("AssetService")
local RunService = game:GetService("RunService")
local ChangeHistoryService = game:GetService("ChangeHistoryService")

local marker = workspace:FindFirstChild("BetterStudioFixture")
if game.PlaceId ~= 0 or marker == nil or not string.find(marker.Value, "^fixture%-place/") then
	error("not an unpublished fixture place: nothing was run")
end
if RunService:IsEdit() and not string.find(game.Name, "^fixture%-run%-") then
	error("not a fixture-run-* copy: nothing was run")
end

local function json(v)
	return HttpService:JSONEncode(v)
end

local function v3(v)
	return { v.X, v.Y, v.Z }
end

-- Builds an EditableMesh from flat arrays with one normal and one UV per vertex.
-- positions/normals: {Vector3}, uvs: {Vector2}, tris: {{a, b, c}} (1-based).
local function buildMesh(positions, normals, uvs, tris)
	local mesh = AssetService:CreateEditableMesh()
	assert(mesh, "CreateEditableMesh returned nil")
	local vids = mesh:BatchAdd(Enum.MeshAttribute.Vertex, positions)
	local nids = normals and mesh:BatchAdd(Enum.MeshAttribute.Normal, normals)
	local uids = uvs and mesh:BatchAdd(Enum.MeshAttribute.UV, uvs)
	for _, t in tris do
		local f = mesh:AddTriangle(vids[t[1]], vids[t[2]], vids[t[3]])
		if nids then
			mesh:SetFaceNormals(f, { nids[t[1]], nids[t[2]], nids[t[3]] })
		end
		if uids then
			mesh:SetFaceUVs(f, { uids[t[1]], uids[t[2]], uids[t[3]] })
		end
	end
	return mesh
end

-- Appends an axis-aligned box from lo to hi, with flat normals and a full UV square per face.
local function addBox(out, lo, hi)
	local faces = {
		{ Vector3.xAxis, Vector3.yAxis, Vector3.zAxis },
		{ -Vector3.xAxis, Vector3.zAxis, Vector3.yAxis },
		{ Vector3.yAxis, Vector3.zAxis, Vector3.xAxis },
		{ -Vector3.yAxis, Vector3.xAxis, Vector3.zAxis },
		{ Vector3.zAxis, Vector3.xAxis, Vector3.yAxis },
		{ -Vector3.zAxis, Vector3.yAxis, Vector3.xAxis },
	}
	local c, h = (lo + hi) / 2, (hi - lo) / 2
	for _, f in faces do
		local n, u, v = f[1], f[2], f[3]
		local base = #out.p
		for _, s in { { -1, -1 }, { 1, -1 }, { 1, 1 }, { -1, 1 } } do
			table.insert(out.p, c + (n + u * s[1] + v * s[2]) * h)
			table.insert(out.n, n)
			table.insert(out.uv, Vector2.new((s[1] + 1) / 2, (1 - s[2]) / 2))
		end
		table.insert(out.t, { base + 1, base + 2, base + 3 })
		table.insert(out.t, { base + 1, base + 3, base + 4 })
	end
end

local function newShape()
	return { p = {}, n = {}, uv = {}, t = {} }
end

-- A solid size x size image from a function (x, y) -> r, g, b (0-255).
local function image(size, pixel)
	local img = AssetService:CreateEditableImage({ Size = Vector2.new(size, size) })
	assert(img, "CreateEditableImage returned nil")
	local b = buffer.create(size * size * 4)
	for y = 0, size - 1 do
		for x = 0, size - 1 do
			local r, g, bl = pixel(x, y)
			local o = (y * size + x) * 4
			buffer.writeu8(b, o, r)
			buffer.writeu8(b, o + 1, g)
			buffer.writeu8(b, o + 2, bl)
			buffer.writeu8(b, o + 3, 255)
		end
	end
	img:WritePixelsBuffer(Vector2.zero, Vector2.new(size, size), b)
	return img
end

-- Runs fn and says how long it took and whether other Luau got to run meanwhile (it waited).
local function timed(fn)
	local ranOther = false
	local beats = 0
	local conn = RunService.Heartbeat:Connect(function()
		beats += 1
	end)
	task.defer(function()
		ranOther = true
	end)
	local t0 = os.clock()
	local r = table.pack(pcall(fn))
	local ms = (os.clock() - t0) * 1000
	conn:Disconnect()
	local info = { ok = r[1], ms = math.round(ms * 100) / 100, waited = ranOther, heartbeats = beats }
	if not r[1] then
		info.error = tostring(r[2])
		return info, nil, nil
	end
	return info, r[2], r[3]
end

local function hit(origin, direction, target)
	local params = RaycastParams.new()
	params.FilterType = Enum.RaycastFilterType.Include
	params.FilterDescendantsInstances = { target }
	local r = workspace:Raycast(origin, direction, params)
	return r and { position = v3(r.Position), normal = v3(r.Normal) } or false
end
