-- Builds the BetterStudio test rigs, test-rigs/2 (roadmap 2A): a character, a machine, a rig for each
-- fault rig.inspect names but one, and something that isn't a rig. They are in
-- Workspace.BetterStudioTestRigs. The one without a rig is bone_misplaced: Studio refuses to put a bone
-- anywhere but in a part or another bone (test-rigs/1 stopped at that).
--
-- Run it once in a copy of the fixture place or in a new place, never in a real game: pasted into the
-- Command Bar, or through Studio's MCP server (execute_luau with datamodel "Edit"). What rig.inspect
-- must say of each rig is in the *.expected.json files beside this one: change them together, with a
-- new VERSION.

local VERSION = "test-rigs/2"
local Workspace = game:GetService("Workspace")

if Workspace:FindFirstChild("BetterStudioTestRigs") then
	error("the test rigs are here already: delete Workspace.BetterStudioTestRigs first")
end

local function make(class: string, name: string, parent: Instance?): any
	local instance = Instance.new(class)
	instance.Name = name
	instance.Parent = parent
	return instance
end

local all = make("Folder", "BetterStudioTestRigs", nil)
make("StringValue", "Version", all).Value = VERSION

local function part(model: Instance, name: string, x: number, y: number, z: number): any
	local new = make("Part", name, nil)
	new.Size = Vector3.new(1, 1, 1)
	new.CFrame = CFrame.new(x, y, z)
	new.CanCollide = false
	new.Anchored = false
	new.Parent = model
	return new
end

-- A Motor6D between two parts where they are, turning about the middle of the second. It is in the part
-- it moves, as in Roblox's own characters.
local function motor(name: string, part0: any, part1: any): any
	local new = make("Motor6D", name, nil)
	new.C0 = part0.CFrame:Inverse() * part1.CFrame
	new.Part0 = part0
	new.Part1 = part1
	new.Enabled = true
	new.Parent = part1
	return new
end

local function constraint(name: string, part0: any, part1: any): any
	local from = make("Attachment", name .. "RigAttachment", part0)
	from.CFrame = part0.CFrame:Inverse() * part1.CFrame
	local new = make("AnimationConstraint", name, nil)
	new.Attachment0 = from
	new.Attachment1 = make("Attachment", name .. "RigAttachment", part1)
	new.Enabled = true
	new.Parent = part1
	return new
end

local function weld(name: string, part0: any, part1: any): any
	local new = make("WeldConstraint", name, nil)
	new.Part0 = part0
	new.Part1 = part1
	new.Enabled = true
	new.Parent = part0
	return new
end

-- The character: a standard R15 body.
local BODY = {
	{ "LowerTorso", "Root", "HumanoidRootPart", 0, 0 },
	{ "UpperTorso", "Waist", "LowerTorso", 0, 1 },
	{ "Head", "Neck", "UpperTorso", 0, 2 },
	{ "LeftUpperArm", "LeftShoulder", "UpperTorso", -1, 1 },
	{ "LeftLowerArm", "LeftElbow", "LeftUpperArm", -1, 0 },
	{ "LeftHand", "LeftWrist", "LeftLowerArm", -1, -1 },
	{ "RightUpperArm", "RightShoulder", "UpperTorso", 1, 1 },
	{ "RightLowerArm", "RightElbow", "RightUpperArm", 1, 0 },
	{ "RightHand", "RightWrist", "RightLowerArm", 1, -1 },
	{ "LeftUpperLeg", "LeftHip", "LowerTorso", -0.5, -1 },
	{ "LeftLowerLeg", "LeftKnee", "LeftUpperLeg", -0.5, -2 },
	{ "LeftFoot", "LeftAnkle", "LeftLowerLeg", -0.5, -3 },
	{ "RightUpperLeg", "RightHip", "LowerTorso", 0.5, -1 },
	{ "RightLowerLeg", "RightKnee", "RightUpperLeg", 0.5, -2 },
	{ "RightFoot", "RightAnkle", "RightLowerLeg", 0.5, -3 },
}

local function character(name: string, parent: Instance, x: number): any
	local model = make("Model", name, parent)
	local root = part(model, "HumanoidRootPart", x, 5, 0)
	root.Anchored = true
	root.Transparency = 1
	model.PrimaryPart = root
	for _, row in BODY do
		local to = part(model, row[1] :: string, x + (row[4] :: number), 5 + (row[5] :: number), 0)
		motor(row[2] :: string, model:FindFirstChild(row[3] :: string), to)
	end
	local humanoid = make("Humanoid", "Humanoid", model)
	humanoid.RigType = Enum.HumanoidRigType.R15
	make("Animator", "Animator", humanoid)
	return model
end

-- With a tail of bones, and a hat, which its own weld holds.
local runner = character("Läufer One", all, 0)
local tail = make("Bone", "Tail1", runner:FindFirstChild("LowerTorso"))
local tip = make("Bone", "Tail 2", tail)
tip.CFrame = CFrame.new(0, 0, 1)
local hat = make("Accessory", "Hat", runner)
local handle = part(hat, "Handle", 0, 8, 0)
weld("AccessoryWeld", handle, runner:FindFirstChild("Head"))

-- The machine: a crane on an anchored base. Two parts and two joints share a name's start, a dot and
-- letters outside English are in the names, and a plate is only welded on.
local crane = make("Model", "クレーン v1.2", all)
local base = part(crane, "Base", 10, 1, 0)
base.Anchored = true
crane.PrimaryPart = base
local table_ = part(crane, "Dreh.Tisch", 10, 2, 0)
local boom = part(crane, "Boom Arm", 10, 3, 0)
local hook = part(crane, "Haken Ö", 10, 3, 3)
local plate = part(crane, "Plate", 10, 4, 0)
weld("PlateWeld", plate, boom)
constraint("Turn", base, table_)
constraint("Lift", table_, boom)
motor("Swing", boom, hook)
make("Animator", "Animator", make("AnimationController", "AnimationController", crane))

-- Not a rig: two parts and a weld.
local crate = make("Model", "Crate", all)
weld("Weld", part(crate, "Box", 14, 1, 0), part(crate, "Lid", 14, 2, 0))

-- One rig for each of those faults: an anchored base, an arm and a hand, with that one thing done to it.
local broken = make("Folder", "Broken", all)
local at = 20

local function arm(name: string): (any, any, any, any)
	at += 3
	local model = make("Model", name, broken)
	local first = part(model, "Base", at, 1, 0)
	first.Anchored = true
	model.PrimaryPart = first
	local second = part(model, "Arm", at, 2, 0)
	local third = part(model, "Hand", at, 3, 0)
	motor("Shoulder", first, second)
	motor("Wrist", second, third)
	return model, first, second, third
end

local _, _, _, hand = arm("missing_part")
hand.Wrist.Part0 = nil

_, _, _, hand = arm("joined_to_itself")
hand.Wrist.Part0 = hand

_, _, _, hand = arm("part_outside")
motor("Grip", hand, crate:FindFirstChild("Box")).Parent = hand

_, _, _, hand = arm("disabled")
hand.Wrist.Enabled = false

local model, first, second
_, _, second, hand = arm("duplicate_joint")
motor("Wrist2", second, hand)

model, first, _, hand = arm("two_parents")
local strut = part(model, "Strut", at + 1, 2, 0)
motor("Side", first, strut)
motor("SideWrist", strut, hand)

model, _, second, hand = arm("loop")
local claw = part(model, "Claw", at + 1, 3, 0)
motor("Grab", hand, claw)
motor("Back", claw, second)

_, first, _, hand = arm("welded_together")
weld("Brace", first, hand)

_, _, second = arm("both_anchored")
second.Anchored = true

_, _, _, hand = arm("same_name")
hand.Name = "Arm"

_, _, _, hand = arm("not_connected")
hand.Wrist:Destroy()

local wrong = character("wrong_parts", broken, at + 6)
wrong.LeftLowerArm.LeftElbow.Part1 = wrong.RightLowerArm

local turned = character("root_has_parent", broken, at + 12)
local rootJoint = turned.LowerTorso.Root
rootJoint.Part0 = turned.LowerTorso
rootJoint.Part1 = turned.HumanoidRootPart

-- The elbow's joint is gone, and a ball socket still holds the arm, as in Roblox's newer characters.
local socketed = character("missing_joint", broken, at + 18)
local lower = socketed.LeftLowerArm
lower.LeftElbow:Destroy()
local socket = make("BallSocketConstraint", "LeftElbowBallSocket", nil)
socket.Attachment0 = make("Attachment", "LeftElbowRigAttachment", socketed.LeftUpperArm)
socket.Attachment1 = make("Attachment", "LeftElbowRigAttachment", lower)
socket.Enabled = true
socket.Parent = lower

character("wrong_rig_type", broken, at + 24).Humanoid.RigType = Enum.HumanoidRigType.R6

all.Parent = Workspace
return "built " .. VERSION
