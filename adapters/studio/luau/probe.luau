-- betterstudio:probe v1 (decision 0007 rule 12). Run by studio.probe through execute_luau in the
-- Edit data model, only when a studio_id is named. It reads and changes nothing, but Studio
-- still adds one "Assistant" undo waypoint per execute_luau call. Takes no parameters.
local HttpService = game:GetService("HttpService")
local out = { template = "probe/1" }
local okVersion, build = pcall(version)
if okVersion then
	out.build = build
end
out.place_name = game.Name
local okEdit, isEdit = pcall(function()
	return game:GetService("RunService"):IsEdit()
end)
if okEdit then
	out.is_edit = isEdit
end
local marker = workspace:FindFirstChild("BetterStudioFixture")
if marker and marker:IsA("StringValue") then
	out.fixture_marker = marker.Value
end
return HttpService:JSONEncode(out)
