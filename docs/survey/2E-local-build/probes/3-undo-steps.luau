-- Undoes up to N steps, saying what each one changed, then redoes them all. NAME is the model watched.
local function look()
	local m = workspace:FindFirstChild(NAME)
	local can, step = ChangeHistoryService:GetCanUndo()
	return {
		model = m ~= nil,
		first = m ~= nil and m:FindFirstChild("First") ~= nil,
		second = m ~= nil and m:FindFirstChild("Second") ~= nil,
		transparency = workspace.FixtureLab.RoundTrip.Transparency,
		next_undo = can and step or false,
	}
end
local out = { look() }
local undone = 0
for i = 1, N do
	if not ChangeHistoryService:GetCanUndo() then
		break
	end
	ChangeHistoryService:Undo()
	undone += 1
	table.insert(out, look())
end
for _ = 1, undone do
	ChangeHistoryService:Redo()
end
table.insert(out, look())
return json(out)
