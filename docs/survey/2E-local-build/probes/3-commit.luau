-- The second of two calls: adds the model that 3-waiting.luau prepared. It never waits.
local model = shared.Trial2E
shared.Trial2E = nil
if model == nil then
	return json({ refused = "nothing was prepared" })
end
local info = timed(function()
	assert(workspace:FindFirstChild(model.Name) == nil, "the name is taken")
	model.Parent = workspace
end)
return json({ add = info, recording = ChangeHistoryService:IsRecordingInProgress(), triangles = #model.Second.MeshContent.Object:GetFaces() })
