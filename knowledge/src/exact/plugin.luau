local ChangeHistoryService = game:GetService("ChangeHistoryService")
local Selection = game:GetService("Selection")

local toolbar = plugin:CreateToolbar("Tools")
local button = toolbar:CreateButton("Mark", "Marks what is selected", "")
local info = DockWidgetPluginGuiInfo.new(Enum.InitialDockState.Left, false)
local widget = plugin:CreateDockWidgetPluginGuiAsync("Marks", info)
widget.Title = "Marks"

button.Click:Connect(function()
	local recording = ChangeHistoryService:TryBeginRecording("Mark")
	for _, item in Selection:Get() do
		if item:IsA("BasePart") then
			item.Locked = true
			item:AddTag("Marked")
		end
	end
	if recording then
		ChangeHistoryService:FinishRecording(recording, Enum.FinishRecordingOperation.Commit)
	end
	widget.Enabled = not widget.Enabled
	button:SetActive(widget.Enabled)
	plugin:SetSetting("Marked", os.time())
end)

Selection.SelectionChanged:Connect(function()
	Selection:Set({})
end)
plugin.Unloading:Connect(function()
	widget:Destroy()
end)
