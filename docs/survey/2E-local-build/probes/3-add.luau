-- The second of two calls: checks what 3-waiting.luau prepared, adds it with one parent write and reads it back.
-- Nothing here may wait: `whole` measures the checks, the write and the read back together.
-- Two contents are equal only when they are the same one, and a content is a copy that later edits to the mesh it
-- came from don't reach. So "the same content that was counted" needs no second count.
local kept = shared.Trial2E
local out = {}
local function problem()
	if kept == nil then
		return "nothing was prepared"
	end
	local model, second = kept.model, kept.model:FindFirstChild("Second")
	if workspace:FindFirstChild(model.Name) then
		return "the name is taken"
	end
	if #model:GetDescendants() ~= 2 or not model:FindFirstChild("First") or not second then
		return "the prepared parts have changed"
	end
	if second.MeshContent ~= kept.mesh or second.TextureContent ~= kept.color or second.Size ~= kept.size then
		return "the prepared mesh, color or size has changed"
	end
	return nil
end
out.whole = timed(function()
	out.refused = problem()
	if out.refused then
		return
	end
	local own
	if not ChangeHistoryService:IsRecordingInProgress() then
		own = ChangeHistoryService:TryBeginRecording("BetterStudio build")
		if own == nil then
			out.refused = "no undo recording"
			return
		end
	end
	out.own_recording = own ~= nil
	kept.model.Parent = workspace
	kept.added = true
	local second = workspace[kept.model.Name].Second
	out.read_back = {
		counted_mesh = second.MeshContent == kept.mesh,
		counted_triangles = kept.triangles,
		color = second.TextureContent == kept.color,
		size = v3(second.Size),
		solid = hit(second.Position + Vector3.new(0, 500, 0), Vector3.new(0, -1000, 0), second) ~= false,
	}
	if own then
		ChangeHistoryService:FinishRecording(own, Enum.FinishRecordingOperation.Commit)
	end
end)
return json(out)
