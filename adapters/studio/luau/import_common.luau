-- The start of every import template (decision 0018), after the line that names it. It holds the
-- parameters, the guard and what more than one template needs. The parameters are one JSON document
-- the adapter puts between the long brackets; agent input and the file's names never become Luau
-- code. DATA is base64 the adapter wrote. No template calls anything that uploads or publishes, or
-- that reads from the web.
local PARAMS = __BETTERSTUDIO_PARAMS__
local DATA = __BETTERSTUDIO_DATA__
local HttpService = game:GetService("HttpService")
local RunService = game:GetService("RunService")

local function answer(out)
	out.template = TEMPLATE
	return HttpService:JSONEncode(out)
end

-- JSONEncode refuses text that isn't UTF-8, so such bytes become "?".
local function clean(text)
	text = tostring(text)
	if utf8.len(text) == nil then
		return (string.gsub(text, "[\128-\255]", "?"))
	end
	return text
end

local function refuse(reason, detail)
	return answer({ refused = { reason = reason, detail = detail and clean(detail) } })
end

local okDecode, params = pcall(function()
	return HttpService:JSONDecode(PARAMS)
end)
if not okDecode or type(params) ~= "table" or params.template ~= TEMPLATE then
	return refuse("bad_parameters")
end

-- Only an unpublished copy of the fixture place, in Edit. A place stored on Roblox has both IDs.
local marker = workspace:FindFirstChild("BetterStudioFixture")
if
	game.PlaceId ~= 0
	or game.GameId ~= 0
	or not (marker and marker:IsA("StringValue") and string.sub(marker.Value, 1, 14) == "fixture-place/")
then
	return refuse("not_a_fixture")
end
if not RunService:IsEdit() then
	return refuse("not_edit")
end

-- What the runs in this Studio keep, by run key: state is "preparing", "prepared" or "added".
local runs = shared.BetterStudioImports
if type(runs) ~= "table" then
	runs = {}
	shared.BetterStudioImports = runs
end
local run = params.key and runs[params.key]
if run and run.place ~= game then
	run = nil
end
local started = os.clock()
