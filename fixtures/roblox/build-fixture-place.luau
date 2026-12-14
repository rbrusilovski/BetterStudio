--!strict
-- Builds the BetterStudio fixture place, fixture-place/1 (roadmap 0.6).
--
-- Run it once in a NEW Baseplate place, never in a real game: through Studio's MCP server (execute_luau with
-- datamodel "Edit") or pasted into the Command Bar. Then save with File > Save to File As... as
-- fixtures/roblox/fixture-place.rbxlx (XML). The place's contents are listed in fixtures/roblox/README.md and
-- checked against fixture-place.manifest.json: change all three together, with a new FIXTURE_VERSION.

local FIXTURE_VERSION = "fixture-place/1"

local Workspace = game:GetService("Workspace")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")
local ServerStorage = game:GetService("ServerStorage")

if Workspace:FindFirstChild("BetterStudioFixture") then
	error("fixture already built")
end
if Workspace:FindFirstChild("FixtureLab") then
	error("a partly built fixture is here: start again in a new Baseplate place")
end

-- Script sources. Each is a long string, so this file is the one source for the place's code.

local DOOR_CONFIG_SOURCE = [==[
--!strict
-- Door settings shared by the fixture door's server script and its tests (BetterStudio fixture-place/1).
return table.freeze({
	LiftStuds = 8,
	OpenSeconds = 3,
	MaxUseDistance = 12,
})
]==]

local DOOR_LOGIC_SOURCE = [==[
--!strict
-- The fixture door's rules as pure functions, so ServerStorage.UnitTest can test them without a playtest
-- (BetterStudio fixture-place/1).
local FixtureDoorLogic = {}

-- The door's open position: closed, raised by liftStuds along world Y, with the same rotation.
function FixtureDoorLogic.openCFrame(closed: CFrame, liftStuds: number): CFrame
	if liftStuds <= 0 then
		error(`liftStuds must be positive, got {liftStuds}`)
	end
	return closed + Vector3.new(0, liftStuds, 0)
end

-- Whether a player standing at playerPosition may use the door. No position (no character) never may.
function FixtureDoorLogic.canUse(doorPosition: Vector3, playerPosition: Vector3?, maxDistance: number): boolean
	if playerPosition == nil then
		return false
	end
	return (playerPosition - doorPosition).Magnitude <= maxDistance
end

return FixtureDoorLogic
]==]

local DOOR_SCRIPT_SOURCE = [==[
--!strict
-- The fixture door, on the server (BetterStudio fixture-place/1). A player within reach presses E: the door rises
-- for a few seconds and OpenCount goes up by one. The server checks the distance itself instead of trusting the
-- prompt, and ignores presses while the door is open.
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local ServerScriptService = game:GetService("ServerScriptService")
local Workspace = game:GetService("Workspace")

local DoorConfig = require(ReplicatedStorage:WaitForChild("FixtureShared"):WaitForChild("DoorConfig"))
local FixtureDoorLogic = require(ServerScriptService:WaitForChild("FixtureDoorLogic"))

local door = Workspace:WaitForChild("FixtureLab"):WaitForChild("Door") :: BasePart
local prompt = door:WaitForChild("Prompt") :: ProximityPrompt
local openCount = door:WaitForChild("OpenCount") :: IntValue
local closed = door.CFrame
local isOpen = false

local function rootPosition(player: Player): Vector3?
	local character = player.Character
	if not character then
		return nil
	end
	local root = character:FindFirstChild("HumanoidRootPart")
	if root and root:IsA("BasePart") then
		return root.Position
	end
	return nil
end

prompt.Triggered:Connect(function(player: Player)
	if isOpen then
		return
	end
	if not FixtureDoorLogic.canUse(closed.Position, rootPosition(player), DoorConfig.MaxUseDistance) then
		return
	end
	isOpen = true
	prompt.Enabled = false
	door.CFrame = FixtureDoorLogic.openCFrame(closed, DoorConfig.LiftStuds)
	openCount.Value += 1
	task.wait(DoorConfig.OpenSeconds)
	door.CFrame = closed
	prompt.Enabled = true
	isOpen = false
end)
]==]

local UNIT_TEST_RUNNER_SOURCE = [==[
--!strict
-- Disabled on purpose, so tests run only when asked (BetterStudio fixture-place/1). During a playtest, run this on
-- the server, for example through Studio's MCP execute_luau with datamodel "Server":
--   return require(game:GetService("ServerStorage").UnitTest.RunUnitTest)(nil, 5)
-- or enable this script before pressing Play.
local ServerStorage = game:GetService("ServerStorage")
local RunUnitTest = require(ServerStorage:WaitForChild("UnitTest"):WaitForChild("RunUnitTest"))
RunUnitTest()
]==]

local RUN_UNIT_TEST_SOURCE = [==[
--!strict
-- A small unit-test runner for the fixture place (BetterStudio fixture-place/1). It follows the layout and output
-- of Roblox's rbx-unit-test guide, but is written for this repo. During a playtest, on the server:
--   return require(game:GetService("ServerStorage").UnitTest.RunUnitTest)(nil, 5)
-- Each ModuleScript in Cases returns function(t) and calls t.test(name, fn), using t.expect inside fn.
-- filter: run only case modules whose name contains it. timeout: seconds per test (default 5).

export type Expect = {
	equal: (actual: any, expected: any) -> (),
	near: (actual: number, expected: number, tolerance: number?) -> (),
	truthy: (value: any) -> (),
	falsy: (value: any) -> (),
	throws: (fn: () -> ()) -> (),
}
export type Context = {
	test: (name: string, fn: () -> ()) -> (),
	expect: Expect,
}
export type Result = { run: number, passed: number, failed: number }

type Case = { name: string, fn: () -> () }

local Cases = script.Parent:WaitForChild("Cases")

local function show(value: any): string
	return if type(value) == "string" then string.format("%q", value) else tostring(value)
end

local expect: Expect = {
	equal = function(actual: any, expected: any)
		if actual ~= expected then
			error(`expected {show(expected)}, got {show(actual)}`, 2)
		end
	end,
	near = function(actual: number, expected: number, tolerance: number?)
		local limit = tolerance or 1e-5
		-- Written this way round so NaN fails: every comparison with NaN is false.
		if not (math.abs(actual - expected) <= limit) then
			error(`expected {expected} within {limit}, got {actual}`, 2)
		end
	end,
	truthy = function(value: any)
		if not value then
			error(`expected a truthy value, got {show(value)}`, 2)
		end
	end,
	falsy = function(value: any)
		if value then
			error(`expected a falsy value, got {show(value)}`, 2)
		end
	end,
	throws = function(fn: () -> ())
		if pcall(fn) then
			error("expected an error, but none was raised", 2)
		end
	end,
}

-- Runs fn in its own thread. Returns "pass", "fail" (with the error message) or "timeout".
local function runCase(fn: () -> (), timeout: number): (string, string?)
	local outcome: string? = nil
	local message: string? = nil
	local thread = task.spawn(function()
		local ok, err = pcall(fn)
		message = if ok then nil else tostring(err)
		outcome = if ok then "pass" else "fail"
	end)
	local started = os.clock()
	while outcome == nil and os.clock() - started < timeout do
		task.wait()
	end
	if outcome == nil then
		task.cancel(thread)
		return "timeout", nil
	end
	return outcome, message
end

return function(filter: string?, timeout: number?): Result
	local limit = timeout or 5
	local result: Result = { run = 0, passed = 0, failed = 0 }
	local modules: { ModuleScript } = {}
	for _, child in Cases:GetChildren() do
		if child:IsA("ModuleScript") and (filter == nil or string.find(child.Name, filter, 1, true) ~= nil) then
			table.insert(modules, child)
		end
	end
	table.sort(modules, function(a, b)
		return a.Name < b.Name
	end)

	for _, module in modules do
		local cases: { Case } = {}
		local context: Context = {
			test = function(name: string, fn: () -> ())
				table.insert(cases, { name = name, fn = fn })
			end,
			expect = expect,
		}
		local loaded, loadError = pcall(function()
			-- Case modules are found at run time, so this require can't be resolved statically.
			local define = (require :: any)(module)
			define(context)
		end)
		if not loaded then
			result.run += 1
			result.failed += 1
			warn(`[FAIL] {module.Name} > (loading) | {loadError}`)
			continue
		end
		for _, case in cases do
			result.run += 1
			local outcome, message = runCase(case.fn, limit)
			if outcome == "pass" then
				result.passed += 1
				print(`[PASS] {module.Name} > {case.name}`)
			elseif outcome == "timeout" then
				result.failed += 1
				warn(`[TIMEOUT] {module.Name} > {case.name} | over {limit} s`)
			else
				result.failed += 1
				warn(`[FAIL] {module.Name} > {case.name} | {message}`)
			end
		end
	end

	print(`[SUMMARY] {result.run} run, {result.passed} passed, {result.failed} failed`)
	return result
end
]==]

local DOOR_LOGIC_TEST_SOURCE = [==[
--!strict
-- Unit tests for ServerScriptService.FixtureDoorLogic (BetterStudio fixture-place/1). Keep exactly five: the
-- manifest's expected summary line counts them.
local ServerScriptService = game:GetService("ServerScriptService")
local RunUnitTest = require(script.Parent.Parent.RunUnitTest)
local FixtureDoorLogic = require(ServerScriptService:WaitForChild("FixtureDoorLogic"))

return function(t: RunUnitTest.Context)
	local expect = t.expect

	t.test("openCFrame lifts the door and keeps its rotation", function()
		local closed = CFrame.new(0, 4, -44) * CFrame.Angles(0, math.rad(90), 0)
		local opened = FixtureDoorLogic.openCFrame(closed, 8)
		expect.near(opened.Position.X, 0)
		expect.near(opened.Position.Y, 12)
		expect.near(opened.Position.Z, -44)
		expect.near(opened.LookVector.X, closed.LookVector.X)
		expect.near(opened.LookVector.Y, closed.LookVector.Y)
		expect.near(opened.LookVector.Z, closed.LookVector.Z)
	end)

	t.test("openCFrame rejects a non-positive lift", function()
		expect.throws(function()
			FixtureDoorLogic.openCFrame(CFrame.new(), 0)
		end)
		expect.throws(function()
			FixtureDoorLogic.openCFrame(CFrame.new(), -1)
		end)
	end)

	t.test("canUse allows the boundary distance", function()
		expect.truthy(FixtureDoorLogic.canUse(Vector3.new(0, 4, -44), Vector3.new(0, 4, -32), 12))
	end)

	t.test("canUse refuses just outside the distance", function()
		expect.falsy(FixtureDoorLogic.canUse(Vector3.new(0, 4, -44), Vector3.new(0, 4, -31.9), 12))
	end)

	t.test("canUse refuses a missing player position", function()
		expect.falsy(FixtureDoorLogic.canUse(Vector3.new(0, 4, -44), nil, 12))
	end)
end
]==]

-- Builders

local function folder(name: string, parent: Instance): Folder
	local f = Instance.new("Folder")
	f.Name = name
	f.Parent = parent
	return f
end

local function model(name: string, parent: Instance): Model
	local m = Instance.new("Model")
	m.Name = name
	m.Parent = parent
	return m
end

local function part(name: string, parent: Instance, size: Vector3, cframe: CFrame): Part
	local p = Instance.new("Part")
	p.Name = name
	p.Anchored = true
	p.Size = size
	p.CFrame = cframe
	p.Parent = parent
	return p
end

local function moduleScript(name: string, parent: Instance, source: string): ModuleScript
	local m = Instance.new("ModuleScript")
	m.Name = name
	m.Source = source
	m.Parent = parent
	return m
end

local function serverScript(name: string, parent: Instance, source: string, enabled: boolean): Script
	local s = Instance.new("Script")
	s.Name = name
	s.Source = source
	s.Enabled = enabled
	s.Parent = parent
	return s
end

-- Other spawn points would compete with FixtureSpawn.
for _, child in Workspace:GetChildren() do
	if child:IsA("SpawnLocation") then
		child.Enabled = false
	end
end

local lab = folder("FixtureLab", Workspace)

-- RoundTrip: the part 0.2's round-trip test writes to and restores.
local roundTrip = part("RoundTrip", lab, Vector3.new(4, 1, 4), CFrame.new(0, 0.5, -20))
roundTrip.Color = Color3.new(1, 1, 1)
roundTrip.Material = Enum.Material.Plastic
roundTrip.Transparency = 0
roundTrip.Reflectance = 0

-- Awkward: rotated, see-through and off-grid, so float32 and rotation-matrix handling get exercised.
local awkward = part("Awkward", lab, Vector3.new(2, 3, 4), CFrame.new(10, 1.5, -20) * CFrame.Angles(0, math.rad(30), 0))
awkward.Transparency = 0.3
awkward.Color = Color3.new(0.2, 0.4, 0.6)
awkward.Material = Enum.Material.SmoothPlastic

-- Twins: two siblings with the same name; a path read returns only one of them.
local twins = folder("Twins", lab)
part("Twin", twins, Vector3.new(1, 1, 1), CFrame.new(-14, 0.5, -20))
part("Twin", twins, Vector3.new(2, 2, 2), CFrame.new(-10, 1, -20))

-- Nest: models inside models, with a PrimaryPart.
local nest = model("Nest", lab)
nest.PrimaryPart = part("Base", nest, Vector3.new(4, 1, 4), CFrame.new(20, 0.5, -20))
local level2 = model("Level2", model("Level1", nest))
part("Leaf", level2, Vector3.new(1, 1, 1), CFrame.new(20, 3.5, -20))

-- Door: a ProximityPrompt that the server script above handles, and the count a playtest reads back.
local door = part("Door", lab, Vector3.new(6, 8, 1), CFrame.new(0, 4, -44))
door.Material = Enum.Material.Wood
local prompt = Instance.new("ProximityPrompt")
prompt.Name = "Prompt"
prompt.ActionText = "Open"
prompt.ObjectText = "Fixture door"
prompt.HoldDuration = 0
prompt.MaxActivationDistance = 10
prompt.KeyboardKeyCode = Enum.KeyCode.E
prompt.Parent = door
local openCount = Instance.new("IntValue")
openCount.Name = "OpenCount"
openCount.Value = 0
openCount.Parent = door

-- FixtureSpawn: 14 studs from the door, so a player has to walk up to it.
local fixtureSpawn = Instance.new("SpawnLocation")
fixtureSpawn.Name = "FixtureSpawn"
fixtureSpawn.Anchored = true
fixtureSpawn.Size = Vector3.new(6, 1, 6)
fixtureSpawn.CFrame = CFrame.new(0, 0.5, -30)
fixtureSpawn.Enabled = true
fixtureSpawn.Neutral = true
fixtureSpawn.Parent = lab

-- Code, laid out as Roblox's rbx-unit-test guide expects.
moduleScript("DoorConfig", folder("FixtureShared", ReplicatedStorage), DOOR_CONFIG_SOURCE)
moduleScript("FixtureDoorLogic", ServerScriptService, DOOR_LOGIC_SOURCE)
serverScript("FixtureDoor", ServerScriptService, DOOR_SCRIPT_SOURCE, true)
serverScript("UnitTestRunner", ServerScriptService, UNIT_TEST_RUNNER_SOURCE, false)
local unitTest = folder("UnitTest", ServerStorage)
moduleScript("RunUnitTest", unitTest, RUN_UNIT_TEST_SOURCE)
moduleScript("FixtureDoorLogic_Test", folder("Cases", unitTest), DOOR_LOGIC_TEST_SOURCE)

-- The marker goes last, so its presence means the build finished. Scripts and tests check for it (R28).
local marker = Instance.new("StringValue")
marker.Name = "BetterStudioFixture"
marker.Value = FIXTURE_VERSION
marker.Parent = Workspace

return `built {FIXTURE_VERSION}`
