-- Question: can another edit land while a build waits, and what does that do to its undo step?
-- MODE is set by run.mjs: "early" parents the first part before the wait, "late" changes nothing until every
-- wait is over, "prepare" stops there and leaves the model outside the place for a second call to add
-- (3-add.luau). DATA is a mesh whose collision takes a while.
local EncodingService = game:GetService("EncodingService")
local b = EncodingService:Base64Decode(buffer.fromstring(DATA))
local nv, nt = buffer.readu32(b, 0), buffer.readu32(b, 4)
local p, tris, o = {}, {}, 8
for i = 1, nv do
	p[i] = Vector3.new(buffer.readf32(b, o), buffer.readf32(b, o + 4), buffer.readf32(b, o + 8))
	o += 32
end
for i = 1, nt do
	tris[i] = { buffer.readu32(b, o) + 1, buffer.readu32(b, o + 4) + 1, buffer.readu32(b, o + 8) + 1 }
	o += 12
end
local watched = workspace.FixtureLab.RoundTrip
local function look()
	return { t = os.clock(), transparency = watched.Transparency, recording = ChangeHistoryService:IsRecordingInProgress() }
end
local out = { mode = MODE, start = look() }
local mesh = buildMesh(p, nil, nil, tris)
local model = Instance.new("Model")
model.Name = "Waiting_" .. MODE
local first = Instance.new("Part")
first.Name = "First"
first.Parent = model
if MODE == "early" then
	model.Parent = workspace
end
-- Held the way 0018 chooses: mesh and color as DataModel content.
local function toContent(object)
	local result, content = AssetService:CreateDataModelContentAsync(Content.fromObject(object))
	assert(result == Enum.CreateContentResult.Success, result.Name)
	return content
end
local meshContent, color, part
out.make_content, meshContent = timed(function()
	return toContent(mesh)
end)
out.make_color, color = timed(function()
	return toContent(image(16, function()
		return 220, 40, 40
	end))
end)
out.wait, part = timed(function()
	return AssetService:CreateMeshPartAsync(meshContent, { CollisionFidelity = Enum.CollisionFidelity.PreciseConvexDecomposition })
end)
part.Name = "Second"
part.Anchored = true
part.TextureContent = color
part.Position = Vector3.new(0, 80, 0)
part.Parent = model
if MODE == "prepare" then
	-- Counting makes Luau wait, so it happens here, before anything is in the place.
	local back
	out.count, back = timed(function()
		return AssetService:CreateEditableMeshAsync(part.MeshContent)
	end)
	out.triangles = { sent = nt, counted = #back:GetFaces() }
	back:Destroy()
	shared.Trial2E = { model = model, first = first, second = part, mesh = meshContent, color = color, size = part.Size, triangles = out.triangles.counted }
end
out.after_wait = look()
if MODE == "late" then
	-- From here on nothing waits.
	local own
	if not ChangeHistoryService:IsRecordingInProgress() then
		own = ChangeHistoryService:TryBeginRecording("BetterStudio build")
		out.own_recording = own ~= nil
	end
	model.Parent = workspace
	if own then
		ChangeHistoryService:FinishRecording(own, Enum.FinishRecordingOperation.Commit)
	end
end
return json(out)
