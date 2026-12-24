-- The little of Roblox that luau/capture.luau uses, made up for template_tests.rs: one camera, a
-- clock that only moves when a chunk waits or a test says so, and threads that outlive their chunk.
-- The tests set `studio`; `pass(seconds)` lets time go by.
studio = { draws = true, counts = true, threads = true, edit = true }

local Vector3Type = {}
Vector3Type.__index = function(v, key)
	if key == "Magnitude" then
		return math.sqrt(v.X ^ 2 + v.Y ^ 2 + v.Z ^ 2)
	elseif key == "Unit" then
		return Vector3.new(v.X / v.Magnitude, v.Y / v.Magnitude, v.Z / v.Magnitude)
	end
	return nil
end
Vector3Type.__sub = function(a, b)
	return Vector3.new(a.X - b.X, a.Y - b.Y, a.Z - b.Z)
end
Vector3 = {}
function Vector3.new(x, y, z)
	return setmetatable({ X = x, Y = y, Z = z }, Vector3Type)
end
Vector3.yAxis = Vector3.new(0, 1, 0)
Vector3.zAxis = Vector3.new(0, 0, 1)

local function cross(a, b)
	return Vector3.new(a.Y * b.Z - a.Z * b.Y, a.Z * b.X - a.X * b.Z, a.X * b.Y - a.Y * b.X)
end

local CFrameType = {}
CFrameType.__index = CFrameType
function CFrameType:GetComponents()
	return table.unpack(self, 1, 12)
end
CFrame = {}
function CFrame.new(x, y, z, ...)
	if type(x) == "table" then
		x, y, z = x.X, x.Y, x.Z
	end
	local turn = { ... }
	if #turn == 0 then
		turn = { 1, 0, 0, 0, 1, 0, 0, 0, 1 }
	end
	local made = setmetatable({ x, y, z, table.unpack(turn) }, CFrameType)
	made.Position = Vector3.new(x, y, z)
	made.LookVector = Vector3.new(-turn[3], -turn[6], -turn[9])
	return made
end
function CFrame.lookAt(from, to, up)
	local back = (from - to).Unit
	local right = cross(up, back).Unit
	local top = cross(back, right)
	-- stylua: ignore
	return CFrame.new(from.X, from.Y, from.Z,
		right.X, top.X, back.X, right.Y, top.Y, back.Y, right.Z, top.Z, back.Z)
end

Enum = { CameraType = {}, StrokeSizingMode = { FixedSize = "FixedSize" } }
for _, name in { "Fixed", "Custom", "Scriptable" } do
	Enum.CameraType[name] = { Name = name }
end

-- The camera refuses to move while `studio.stuck`, says nothing of it while `studio.deaf`, and
-- refuses once to have `studio.stumbles` set. `studio.changed` is a game's handler that runs at once.
local real = {
	CFrame = CFrame.new(8, 12, 40),
	Focus = CFrame.new(8, 12, 38),
	CameraType = Enum.CameraType.Fixed,
	FieldOfView = 70,
	ViewportSize = { X = 1280, Y = 720 },
	IsA = function(_, name)
		return name == "Camera"
	end,
}
camera = setmetatable({}, {
	__index = real,
	__newindex = function(_, key, value)
		if studio.stuck then
			error("the camera can't be moved")
		elseif studio.deaf then
			return
		elseif studio.stumbles == key then
			studio.stumbles = nil
			error("that can't be set now")
		end
		real[key] = value
		if studio.changed then
			studio.changed()
		end
	end,
})
workspace = { CurrentCamera = camera }

function typeof(value)
	return if value == camera then "Instance" else type(value)
end

local clock = 1000
local listeners = {}
local waiting = {}

local function wake()
	for thread, at in table.clone(waiting) do
		if at <= clock then
			waiting[thread] = nil
			assert(coroutine.resume(thread))
		end
	end
end

function pass(seconds)
	local ends = clock + seconds
	while clock < ends do
		clock += 0.05
		if studio.draws then
			for listener in table.clone(listeners) do
				listener()
			end
		end
		wake()
	end
end

local spawned = {}
task = {}
function task.wait(seconds)
	if spawned[coroutine.running()] then
		waiting[coroutine.running()] = clock + (seconds or 0)
		coroutine.yield()
	else
		pass(0.05)
	end
end
function task.spawn(work)
	local thread = coroutine.create(work)
	spawned[thread] = true
	-- Without threads, the thread ends with its chunk: it gets no further than its first wait.
	assert(coroutine.resume(thread))
	if not studio.threads then
		waiting[thread] = nil
	end
end

os = {
	clock = function()
		return clock
	end,
}
DateTime = {
	now = function()
		return { UnixTimestampMillis = clock * 1000 }
	end,
}
version = function()
	return "0.751.0.7511598"
end
shared = {}

-- Instances, as far as the mark needs them. CoreGui refuses what a script does while `studio.locked`.
local InstanceType = {}
local function made()
	return setmetatable({}, {
		__index = function(self, key)
			return InstanceType[key] or rawget(self, "_" .. key)
		end,
		__newindex = function(self, key, value)
			if key == "Parent" then
				assert(not (studio.locked and value and value.ClassName == "CoreGui"), "CoreGui is locked")
				local old = rawget(self, "_Parent")
				if old then
					table.remove(old.children, table.find(old.children, self))
				end
				if value then
					table.insert(value.children, self)
				end
			end
			rawset(self, "_" .. key, value)
		end,
	})
end
Instance = {}
function Instance.new(class)
	local new = made()
	new.ClassName = class
	new.Enabled = true
	rawset(new, "children", {})
	rawset(new, "attributes", {})
	return new
end
function InstanceType:FindFirstChild(name)
	for _, child in self.children do
		if child.Name == name then
			return child
		end
	end
	return nil
end
function InstanceType:GetChildren()
	return table.clone(self.children)
end
function InstanceType:SetAttribute(name, value)
	self.attributes[name] = value
end
function InstanceType:GetAttribute(name)
	return self.attributes[name]
end
function InstanceType:Clone()
	local new = Instance.new(self.ClassName)
	for _, key in { "Size", "Position", "BackgroundColor3", "BorderSizePixel" } do
		new[key] = self["_" .. key] or self[key]
	end
	return new
end
function InstanceType:Destroy()
	self.Parent = nil
end
UDim2 = {
	new = function(xScale, x, yScale, y)
		return { xScale, x, yScale, y }
	end,
	fromOffset = function(x, y)
		return { 0, x, 0, y }
	end,
}
Color3 = {
	fromRGB = function(r, g, b)
		return { r, g, b }
	end,
}
local GUI_OBJECTS =
	{ "Frame", "ScrollingFrame", "TextLabel", "TextButton", "TextBox", "ImageLabel", "ViewportFrame" }
local PARENT_CLASSES = {
	LayerCollector = { "ScreenGui", "SurfaceGui", "BillboardGui" },
	UILayout = { "UIListLayout" },
	UIConstraint = { "UISizeConstraint" },
	UIBase = { "UIStroke", "UIShadow", "UIScale", "UICorner", "UIListLayout", "UISizeConstraint", "UINew" },
}
function InstanceType:IsA(class)
	return self.ClassName == class
		or class == "GuiObject" and table.find(GUI_OBJECTS, self.ClassName) ~= nil
		or PARENT_CLASSES[class] ~= nil and table.find(PARENT_CLASSES[class], self.ClassName) ~= nil
end
CoreGui = Instance.new("CoreGui")
PlayerGui = Instance.new("PlayerGui")
-- Puts something of `class` in `parent`, where it is on the view of 1280 by 720.
function shows(parent, class, x, y, width, height, also)
	local new = Instance.new(class)
	new.Visible = true
	new.BackgroundTransparency = 0
	new.BorderSizePixel = 0
	new.TextBounds = { X = 0, Y = 0 }
	new.AbsoluteRotation = 0
	new.Text = ""
	new.AbsolutePosition = { X = x, Y = y - 58 }
	new.AbsoluteSize = { X = width, Y = height }
	for key, value in also or {} do
		new[key] = value
	end
	new.Parent = parent
	return new
end
-- Something in `parent` that isn't an object itself, such as an outline. By itself it draws.
function has(parent, class, also)
	local new = Instance.new(class)
	local none, one = { Scale = 0, Offset = 0 }, { X = { Scale = 0, Offset = 0 }, Y = { Scale = 0, Offset = 0 } }
	new.Visible, new.Transparency, new.Scale, new.Thickness = true, 0, 1, 0
	new.StrokeSizingMode = "FixedSize"
	new.BorderOffset, new.BlurRadius, new.Offset, new.Spread = none, none, one, one
	for key, value in also or {} do
		new[key] = value
	end
	new.Parent = parent
end

-- What Studio says it draws: `studio.drawn` for the game's own interface, and what is in CoreGui unless
-- `studio.coreOff`. `studio.lags` is how many reads it is behind.
local said = {}
local Stats = setmetatable({}, {
	__index = function(_, key)
		assert(key == "UI2DTriangleCount" and not studio.uncounted, "that can't be read")
		local count = if type(studio.drawn) == "function" then studio.drawn() else studio.drawn or 0
		if not studio.coreOff then
			for _, gui in CoreGui.children do
				count += 2 * #gui.children
			end
		end
		table.insert(said, count)
		return said[math.max(#said - (studio.lags or 0), 1)]
	end,
})

local services = {
	Stats = Stats,
	CoreGui = CoreGui,
	HttpService = {
		JSONDecode = function(_, text)
			return json_decode(text)
		end,
		JSONEncode = function(_, value)
			return json_encode(value)
		end,
	},
	GuiService = {
		GetGuiInset = function()
			return { X = 0, Y = 58 }
		end,
	},
	Players = { LocalPlayer = { PlayerGui = PlayerGui } },
	RunService = {
		IsEdit = function()
			return studio.edit
		end,
		PreRender = {
			Connect = function(_, listener)
				assert(studio.counts, "PreRender can't be used here")
				listeners[listener] = true
				return {
					Disconnect = function()
						listeners[listener] = nil
					end,
				}
			end,
		},
	},
}
game = {
	Name = "place.rbxl",
	PlaceId = 0,
	GetService = function(_, name)
		return services[name]
	end,
}
