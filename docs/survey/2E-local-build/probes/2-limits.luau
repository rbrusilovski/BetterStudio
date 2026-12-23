-- Question: how big a mesh fits in one call, and how long does it take? DATA is base64: u32 vertex count,
-- u32 triangle count, then f32 position/normal/uv per vertex and u32 indices. run.mjs makes it.
local EncodingService = game:GetService("EncodingService")
local out = { payload_bytes = #DATA }
local t0 = os.clock()
local b = EncodingService:Base64Decode(buffer.fromstring(DATA))
local nv, nt = buffer.readu32(b, 0), buffer.readu32(b, 4)
local p, n, uv, tris = table.create(nv), table.create(nv), table.create(nv), table.create(nt)
local o = 8
local f = buffer.readf32
for i = 1, nv do
	p[i] = Vector3.new(f(b, o), f(b, o + 4), f(b, o + 8))
	n[i] = Vector3.new(f(b, o + 12), f(b, o + 16), f(b, o + 20))
	uv[i] = Vector2.new(f(b, o + 24), f(b, o + 28))
	o += 32
end
for i = 1, nt do
	tris[i] = { buffer.readu32(b, o) + 1, buffer.readu32(b, o + 4) + 1, buffer.readu32(b, o + 8) + 1 }
	o += 12
end
out.decode_ms = math.round((os.clock() - t0) * 1000)
local mesh
out.build, mesh = timed(function()
	return buildMesh(p, n, uv, tris)
end)
if mesh then
	out.vertices, out.triangles = #mesh:GetVertices(), #mesh:GetFaces()
	for _, kind in { "Box", "Hull", "Default", "PreciseConvexDecomposition" } do
		local info, part = timed(function()
			return AssetService:CreateMeshPartAsync(Content.fromObject(mesh), { CollisionFidelity = Enum.CollisionFidelity[kind] })
		end)
		out[kind] = info
		if part then
			part:Destroy()
		end
	end
	-- Counting it back from the part three ways, the way a read-back would.
	local part = AssetService:CreateMeshPartAsync(Content.fromObject(mesh), { CollisionFidelity = Enum.CollisionFidelity.Box })
	local function count(m)
		return m and { vertices = #m:GetVertices(), triangles = #m:GetFaces() } or "nil"
	end
	out.read_linked_mesh = count(part.MeshContent.Object)
	local copy
	out.read_copy, copy = timed(function()
		return AssetService:CreateEditableMeshAsync(part.MeshContent)
	end)
	out.read_copy.count = count(copy)
	local content
	out.make_content = timed(function()
		local result
		result, content = AssetService:CreateDataModelContentAsync(part.MeshContent)
		assert(result == Enum.CreateContentResult.Success, result.Name)
	end)
	local fromContent
	out.read_content, fromContent = timed(function()
		return AssetService:CreateEditableMeshAsync(content)
	end)
	out.read_content.count = count(fromContent)
	for _, m in { copy, fromContent, mesh } do
		m:Destroy()
	end
	part:Destroy()
end
return json(out)
