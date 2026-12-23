-- Question: can the add trust a mesh that was counted earlier? Contents compare as equal only when they are the same
-- one, and must not change when the mesh they were made from does.
local function toContent(object)
	local result, content = AssetService:CreateDataModelContentAsync(Content.fromObject(object))
	assert(result == Enum.CreateContentResult.Success, result.Name)
	return content
end
local shape = newShape()
addBox(shape, -Vector3.one, Vector3.one)
local mesh = buildMesh(shape.p, shape.n, shape.uv, shape.t)
local content, twin = toContent(mesh), toContent(mesh)
local function make(c)
	return AssetService:CreateMeshPartAsync(c, { CollisionFidelity = Enum.CollisionFidelity.Box })
end
local part, other = make(content), make(twin)
local out = { same_content_equal = part.MeshContent == content, identical_copy_equal = other.MeshContent == content }

local function firstVertex(c)
	local m = AssetService:CreateEditableMeshAsync(c)
	local v = v3(m:GetPosition(m:GetVertices()[1]))
	m:Destroy()
	return v
end
out.vertex_before = firstVertex(part.MeshContent)
local copy = AssetService:CreateEditableMeshAsync(content)
local worst = 0
for i, f in mesh:GetFaces() do
	local g = copy:GetFaces()[i]
	for k, id in mesh:GetFaceNormals(f) do
		worst = math.max(worst, (mesh:GetNormal(id) - copy:GetNormal(copy:GetFaceNormals(g)[k])).Magnitude)
	end
end
out.worst_normal_change = worst
copy:Destroy()
mesh:SetPosition(mesh:GetVertices()[1], Vector3.one * -9)
out.vertex_after_changing_the_original = firstVertex(part.MeshContent)

local ok, err = pcall(function()
	(part :: any).MeshContent = twin
end)
out.set_MeshContent = ok and "set" or tostring(err)
local applied, why = pcall(function()
	part:ApplyMesh(other)
end)
out.ApplyMesh = applied and "applied" or tostring(why)
out.still_equal_after_ApplyMesh = part.MeshContent == content
return json(out)
