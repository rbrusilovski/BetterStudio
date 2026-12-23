-- The one add call (decision 0018 rules 1 and 4, and 0007 rule 10). It never waits, so nothing else
-- in Studio runs between its checks and the change, which is one parent write in one undo step.
-- Nothing here counts triangles: the prepare calls did, and a part that holds the very same content
-- holds them.
local ChangeHistoryService = game:GetService("ChangeHistoryService")
if run == nil or run.state ~= "prepared" then
	return refuse(run and run.state == "added" and "already_added" or "run_lost")
end

local model = run.made[1] and run.made[1].instance
local function changed()
	if #run.made ~= params.instances then
		return "it has " .. #run.made .. " instances"
	end
	local looks = 0
	for i, kept in run.made do
		local made = kept.instance
		local parent = kept.parent and run.made[kept.parent + 1].instance or nil
		if made.Parent ~= parent or made.Name ~= kept.name or made.ClassName ~= kept.class then
			return "instance " .. i .. " was moved, renamed or swapped"
		end
		if kept.mesh then
			if made.MeshContent ~= kept.mesh or made.Size ~= kept.size or made.CFrame ~= kept.frame then
				return "part " .. i .. " has another mesh, size or position"
			end
			local plain = kept.color == nil and made.TextureContent.SourceType == Enum.ContentSourceType.None
			if not plain and made.TextureContent ~= kept.color then
				return "part " .. i .. " has another picture"
			end
			if kept.look then
				looks += 1
				if kept.look.Parent ~= made then
					return "part " .. i .. " lost its texture maps"
				end
				for map, content in kept.maps do
					if kept.look[map] ~= content then
						return "part " .. i .. " has other texture maps"
					end
				end
			end
		end
	end
	if #model:GetDescendants() ~= #run.made - 1 + looks then
		return "something was put in it"
	end
	return nil
end

local okCheck, why = pcall(changed)
if not okCheck or why ~= nil then
	return refuse("prepared_changed", why)
end
local there = workspace:FindFirstChild(params.name)
if there then
	return refuse("name_taken", there.ClassName)
end

-- As in set_properties: Studio's own per-call recording is the undo step when it is open.
local recording = nil
if not ChangeHistoryService:IsRecordingInProgress() then
	recording = ChangeHistoryService:TryBeginRecording("BetterStudio import")
	if recording == nil then
		return refuse("recording_unavailable")
	end
end
local okAdd, err = pcall(function()
	model.Parent = workspace
end)
local added = model.Parent == workspace
if added then
	run.state = "added"
	run.model = model
	run.made, run.shapes, run.pictures = nil, nil, nil
end
if recording then
	local ending = added and Enum.FinishRecordingOperation.Commit or Enum.FinishRecordingOperation.Cancel
	ChangeHistoryService:FinishRecording(recording, ending)
end
if not added then
	return refuse("not_added", err)
end
return answer({ added = true, instances = #model:GetDescendants() + 1 })
