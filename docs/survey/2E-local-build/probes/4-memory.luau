-- Question: how many small meshes can be held at once? 500 is only where this stops counting.
local held = {}
while #held < 500 do
	local mesh = AssetService:CreateEditableMesh()
	if mesh == nil then
		break
	end
	mesh:AddVertex(Vector3.zero)
	table.insert(held, mesh)
end
local n = #held
for _, mesh in held do
	mesh:Destroy()
end
return json({ held = n, stopped_counting = n == 500 })
