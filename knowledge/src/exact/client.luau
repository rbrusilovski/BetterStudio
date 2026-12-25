local Players = game:GetService("Players")
local RunService = game:GetService("RunService")
local TweenService = game:GetService("TweenService")
local UserInputService = game:GetService("UserInputService")
local SoundService = game:GetService("SoundService")
local Lighting = game:GetService("Lighting")

local player = Players.LocalPlayer
local character: Model = player.Character or player.CharacterAdded:Wait()
local humanoid: Humanoid? = character:FindFirstChildOfClass("Humanoid")
if humanoid then
	humanoid.WalkSpeed = 20
	humanoid:ChangeState(Enum.HumanoidStateType.Jumping)
	humanoid.StateChanged:Connect(print)
	local animator: Animator? = humanoid:FindFirstChildOfClass("Animator")
	if animator then
		local wave = Instance.new("Animation")
		wave.AnimationId = "rbxassetid://1"
		local track = animator:LoadAnimation(wave)
		track.Looped = true
		track:Play()
		track:AdjustSpeed(2)
	end
end

local gui = Instance.new("ScreenGui")
gui.ResetOnSpawn = false
gui.Parent = player:FindFirstChildOfClass("PlayerGui")

local button = Instance.new("TextButton")
button.Text = "Open"
button.TextColor3 = Color3.new(1, 1, 1)
button.Size = UDim2.fromOffset(200, 50)
button.Position = UDim2.fromScale(0.5, 0.5)
button.AnchorPoint = Vector2.new(0.5, 0.5)
button.BackgroundTransparency = 0.2
button.LayoutOrder = 3
button.Parent = gui

local corner = Instance.new("UICorner")
corner.CornerRadius = UDim.new(0, 8)
corner.Parent = button

local info = TweenInfo.new(0.5, Enum.EasingStyle.Quad, Enum.EasingDirection.Out)
local tween = TweenService:Create(button, info, { Rotation = 10 })
button.Activated:Connect(function()
	tween:Play()
	tween.Completed:Wait()
end)
button.MouseEnter:Connect(function()
	button.ZIndex = 2
end)

local sound = Instance.new("Sound")
sound.SoundId = "rbxassetid://1"
sound.Volume = 0.5
sound.Parent = SoundService
sound:Play()

UserInputService.InputBegan:Connect(function(input, processed)
	if not processed and input.KeyCode == Enum.KeyCode.E then
		print(input.UserInputType, input.Position)
	end
end)

local camera = workspace.CurrentCamera
camera.CameraType = Enum.CameraType.Scriptable
camera.FieldOfView = 80
RunService.RenderStepped:Connect(function(step)
	camera.CFrame = camera.CFrame:Lerp(CFrame.lookAt(Vector3.new(0, 10, 10), Vector3.zero), step)
end)
Lighting.ClockTime = 14
