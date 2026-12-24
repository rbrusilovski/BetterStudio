-- A stand-in for the few parts of Roblox that build-test-rigs.luau and rig.inspect's template
-- (adapters/studio/luau/inspect_rig.luau) use, so both can run in the plain `luau` program (roadmap
-- 2A). It is no proof of what Studio does. It has only what those two scripts need. Making a class or
-- using a property it doesn't know is an error, as in Studio. Two rules are its own: reading a property
-- nobody has set is an error, because it knows no defaults, so the build script sets what the template
-- reads (one that names another instance, in LINKS below, is nil instead); and IsA answers false for
-- a class that CLASSES doesn't name for that instance.
--
-- What it knows is stated in the written text of Roblox's open documentation, never taken from the
-- reference's `inherits` field, an API list or Studio (decision 0016, rows 1 and 3a). Keep it that way:
-- add a class only with the page whose text says what is said here. One rule is a finding of our own
-- instead (row 14): Studio stops a script that puts a Bone in a Folder, and says that only a part or
-- another bone can hold one. Seen on 2026-12-23 in Studio 0.751.0.7511598 on macOS, building
-- test-rigs/1.
--   Part is a kind of BasePart: "Part".
--   A BallSocketConstraint is a Constraint: "Mechanical constraints".
--   An AnimationConstraint is a Constraint: "Mover constraints".
--   A Motor6D is a joint with a JointInstance's Part0 and Part1 ("Motor6D"), and JointInstance is the
--   base class for joints, with C0 and Enabled ("JointInstance").
--   A Bone has an Attachment's CFrame: "Bone".
--   Name, Parent and the methods of instances: "Instance", and for IsA and ClassName "Object".
--   GetService: "ServiceProvider". The other properties are on the page of the class itself, or of
--   BasePart or Constraint. The services, datatypes, enum and version() have pages of their own.
-- Based on "Mechanical constraints" (https://create.roblox.com/docs/physics/mechanical-constraints),
-- "Mover constraints" (https://create.roblox.com/docs/physics/mover-constraints), and "Accessory",
-- "AnimationConstraint", "AnimationController", "Animator", "Attachment", "BallSocketConstraint",
-- "BasePart", "Bone", "Constraint", "DataModel", "Folder", "HttpService", "Humanoid", "Instance",
-- "JointInstance", "Model", "Motor6D", "Object", "Part", "RunService", "ServiceProvider", "StringValue",
-- "WeldConstraint" and "Workspace" (https://create.roblox.com/docs/reference/engine/classes/<name>),
-- "CFrame", "Instance" and "Vector3" (https://create.roblox.com/docs/reference/engine/datatypes/<name>),
-- "HumanoidRigType" (https://create.roblox.com/docs/reference/engine/enums/HumanoidRigType) and "Roblox
-- globals" (https://create.roblox.com/docs/reference/engine/globals/RobloxGlobals) by Roblox
-- Corporation, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Changed by BetterStudio. Not
-- endorsed by Roblox.

-- What each class also answers to in IsA, if the scripts ask, and the properties they use.
local CLASSES: { [string]: { is: string?, has: { string } } } = {
	DataModel = { has = { "PlaceId" } },
	Workspace = { has = {} },
	Folder = { has = {} },
	StringValue = { has = { "Value" } },
	Model = { has = { "PrimaryPart" } },
	Accessory = { has = {} },
	Part = { is = "BasePart", has = { "Anchored", "CanCollide", "Transparency", "Size", "CFrame" } },
	Attachment = { has = { "CFrame" } },
	Bone = { has = { "CFrame" } },
	Motor6D = { is = "JointInstance", has = { "Part0", "Part1", "C0", "Enabled" } },
	WeldConstraint = { has = { "Part0", "Part1", "Enabled" } },
	AnimationConstraint = { is = "Constraint", has = { "Attachment0", "Attachment1", "Enabled" } },
	BallSocketConstraint = { is = "Constraint", has = { "Attachment0", "Attachment1", "Enabled" } },
	Humanoid = { has = { "RigType" } },
	AnimationController = { has = {} },
	Animator = { has = {} },
}
-- These name another instance, or none.
local LINKS = { "Parent", "PrimaryPart", "Part0", "Part1", "Attachment0", "Attachment1" }

local function has(class: string, property: string): boolean
	return property == "Name"
		or property == "Parent"
		or table.find(CLASSES[class].has, property) ~= nil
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
	local own = inner[self].class
	return own == class or CLASSES[own].is == class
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
	if has(me.class, key) then
		return if table.find(LINKS, key) then nil else error(`nobody has set {key} of {me.class}`, 2)
	end
	local child = methods.FindFirstChild(self, key)
	return child or error(`{key} is not a valid member of {me.class} "{self.Name}"`, 2)
end
meta.__newindex = function(self, key, value)
	local me = inner[self]
	if not has(me.class, key) then
		error(`{key} is not a valid member of {me.class} "{self.Name}"`, 2)
	end
	if key == "Parent" then
		if me.class == "Bone" and value and not (value:IsA("BasePart") or value:IsA("Bone")) then
			error(`only a part or a bone can hold a Bone, not the {value.ClassName} "{value.Name}"`, 2)
		end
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
	inner[self] = { class = class, set = {}, children = {} }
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
game.PlaceId = 0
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
services.Workspace.Name = "Workspace"
services.Workspace.Parent = game
function methods.GetService(_, name)
	return assert(services[name], name)
end
local function version()
	return "0.751.0.7511598"
end
