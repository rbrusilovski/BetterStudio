-- A stand-in for the few parts of Roblox that build-test-rigs.luau and rig.inspect's template
-- (adapters/studio/luau/inspect_rig.luau) use, so both can run in the plain `luau` program (roadmap
-- 2A). It is written from Roblox's documentation: a property or class it doesn't know is an error, as in
-- Studio, but what it knows is only as right as that reading. It is no proof of what Studio does.

-- Each class with the one it inherits from, and its properties with their defaults ("nil" for none).
local CLASSES: { [string]: any } = {
	Instance = { nil, { Name = "Instance", Parent = "nil" } },
	DataModel = { "Instance", { PlaceId = 0 } },
	Folder = { "Instance", {} },
	StringValue = { "Instance", { Value = "" } },
	PVInstance = { "Instance", {} },
	Model = { "PVInstance", { PrimaryPart = "nil" } },
	WorldRoot = { "Model", {} },
	Workspace = { "WorldRoot", {} },
	Tool = { "Model", {} },
	Accoutrement = { "Instance", {} },
	Accessory = { "Accoutrement", {} },
	BasePart = {
		"PVInstance",
		{ Anchored = false, CanCollide = true, Transparency = 0, Size = "nil", CFrame = "nil" },
	},
	Part = { "BasePart", {} },
	Attachment = { "Instance", { CFrame = "nil" } },
	Bone = { "Attachment", {} },
	JointInstance = {
		"Instance",
		{ Part0 = "nil", Part1 = "nil", C0 = "nil", C1 = "nil", Enabled = true },
	},
	Weld = { "JointInstance", {} },
	Snap = { "JointInstance", {} },
	ManualWeld = { "JointInstance", {} },
	Motor = { "JointInstance", {} },
	Motor6D = { "Motor", {} },
	WeldConstraint = { "Instance", { Part0 = "nil", Part1 = "nil", Enabled = true } },
	Constraint = { "Instance", { Attachment0 = "nil", Attachment1 = "nil", Enabled = true } },
	AnimationConstraint = { "Constraint", {} },
	BallSocketConstraint = { "Constraint", {} },
	RigidConstraint = { "Constraint", {} },
	Humanoid = { "Instance", { RigType = "nil" } },
	AnimationController = { "Instance", {} },
	Animator = { "Instance", {} },
}

local function inherits(class: string?, wanted: string): boolean
	while class do
		if class == wanted then
			return true
		end
		class = CLASSES[class][1]
	end
	return false
end

local function default(class: string?, property: string): any
	while class do
		local value = CLASSES[class][2][property]
		if value ~= nil then
			return value
		end
		class = CLASSES[class][1]
	end
	return nil
end

local game: any
local inner: any = setmetatable({}, { __mode = "k" })
local methods: any = {}
local meta: any = {}

function methods.GetChildren(self)
	return table.clone(inner[self].children)
end
function methods.GetDescendants(self)
	local out = {}
	local function down(node)
		for _, child in inner[node].children do
			table.insert(out, child)
			down(child)
		end
	end
	down(self)
	return out
end
function methods.IsA(self, class)
	return inherits(inner[self].class, class)
end
function methods.FindFirstChild(self, name)
	for _, child in inner[self].children do
		if child.Name == name then
			return child
		end
	end
	return nil
end
function methods.FindFirstAncestorWhichIsA(self, class)
	local up = self.Parent
	while up and not up:IsA(class) do
		up = up.Parent
	end
	return up
end
function methods.IsDescendantOf(self, other)
	local up = self.Parent
	while up and up ~= other do
		up = up.Parent
	end
	return up ~= nil
end
function methods.GetFullName(self)
	local up = self.Parent
	if not up or up == game then
		return self.Name
	end
	return up:GetFullName() .. "." .. self.Name
end
function methods.Destroy(self)
	self.Parent = nil
end

meta.__index = function(self, key)
	local me = inner[self]
	if key == "ClassName" then
		return me.class
	elseif methods[key] then
		return methods[key]
	elseif me.set[key] ~= nil then
		return me.set[key]
	end
	local value = default(me.class, key)
	if value ~= nil then
		return if value == "nil" then nil else value
	end
	local child = methods.FindFirstChild(self, key)
	return child or error(`{key} is not a valid member of {me.class} "{self.Name}"`, 2)
end
meta.__newindex = function(self, key, value)
	local me = inner[self]
	if default(me.class, key) == nil then
		error(`{key} is not a valid member of {me.class} "{self.Name}"`, 2)
	end
	if key == "Parent" then
		local old = me.set.Parent
		if old then
			local siblings = inner[old].children
			table.remove(siblings, table.find(siblings, self))
		end
		if value then
			table.insert(inner[value].children, self)
		end
	end
	me.set[key] = value
end

local function new(class: string): any
	assert(CLASSES[class], `Unable to create an Instance of type "{class}"`)
	local self = setmetatable({}, meta)
	inner[self] = { class = class, set = { Name = class }, children = {} }
	return self
end
local Instance = { new = new }

-- Positions only: no test rig is turned.
local Vector3 = {
	new = function(x, y, z)
		return { X = x, Y = y, Z = z }
	end,
}
local CFrame: any = {}
CFrame.__index = CFrame
CFrame.new = function(x, y, z)
	return setmetatable({ X = x, Y = y, Z = z }, CFrame)
end
CFrame.__mul = function(a, b)
	return CFrame.new(a.X + b.X, a.Y + b.Y, a.Z + b.Z)
end
function CFrame.Inverse(self)
	return CFrame.new(-self.X, -self.Y, -self.Z)
end

local Enum = { HumanoidRigType = { R6 = { Name = "R6" }, R15 = { Name = "R15" } } }

-- JSON with sorted keys, so that a reading is the same each time.
local function encode(value: any): string
	if type(value) == "string" then
		assert(utf8.len(value), "not UTF-8")
		local escaped = string.gsub(value, '[%c"\\]', function(c)
			return string.format("\\u%04x", string.byte(c))
		end)
		return '"' .. escaped .. '"'
	elseif type(value) ~= "table" then
		return tostring(value)
	elseif #value > 0 or next(value) == nil then
		local items = {}
		for _, item in value do
			table.insert(items, encode(item))
		end
		return "[" .. table.concat(items, ",") .. "]"
	end
	local keys = {}
	for key in value do
		table.insert(keys, key)
	end
	table.sort(keys)
	for i, key in keys do
		keys[i] = encode(key) .. ":" .. encode(value[key])
	end
	return "{" .. table.concat(keys, ",") .. "}"
end

game = new("DataModel")
game.Name = "fixture-run-a.rbxlx"
local services = {
	Workspace = new("Workspace"),
	HttpService = {
		JSONEncode = function(_, value)
			return encode(value)
		end,
		-- The runner has put the parameters there as a table already.
		JSONDecode = function(_, value)
			return value
		end,
	},
	RunService = {
		IsEdit = function()
			return true
		end,
	},
}
services.Workspace.Parent = game
function methods.GetService(_, name)
	return assert(services[name], name)
end
local function version()
	return "0.751.0.7511598"
end
