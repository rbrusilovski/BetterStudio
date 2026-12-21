-- betterstudio:run_tests v1 (decision 0013 rule 4). Run by studio.run_tests through execute_luau
-- in the Server data model of a playtest BetterStudio started, on a fixture copy only. It calls the
-- place's own runner, ServerStorage.UnitTest.RunUnitTest, and answers with one JSON document:
-- { refused = reason }, { ok = false, error = text } or { ok = true, run, passed, failed, lines },
-- always with the template version. lines are the runner's own [PASS], [FAIL] and [TIMEOUT] lines
-- since this run's mark, so none if the log lost the mark. MARK's 32 hex digits come from the
-- adapter: no agent input ever reaches this chunk. Unlike the write template it yields, since it
-- changes nothing in the place.
local MARK = "[betterstudio run_tests __BETTERSTUDIO_MARK__]"
local TEMPLATE = "run_tests/1"
-- The fixture has five tests, and Studio ends this chunk after 25 seconds: even if every test runs
-- into this limit, the runner still gets to say so.
local SECONDS_PER_TEST = 4
local MAX_LINES = 200
local HttpService = game:GetService("HttpService")
local LogService = game:GetService("LogService")
local ServerStorage = game:GetService("ServerStorage")

local function answer(out)
	out.template = TEMPLATE
	return HttpService:JSONEncode(out)
end

-- JSONEncode refuses text that isn't UTF-8, so such bytes become "?".
local function clean(text)
	if utf8.len(text) == nil then
		return (string.gsub(text, "[\128-\255]", "?"))
	end
	return text
end

local function starts(text, prefix)
	return string.sub(text, 1, #prefix) == prefix
end

-- A local file has neither ID. A place stored on Roblox has both, and its scripts can reach that
-- game's live data.
local stored = game.PlaceId ~= 0 or game.GameId ~= 0
local marker = workspace:FindFirstChild("BetterStudioFixture")
if stored or not (marker and marker:IsA("StringValue") and starts(marker.Value, "fixture-place/")) then
	return answer({ refused = "not_a_fixture" })
end
local folder = ServerStorage:FindFirstChild("UnitTest")
local runner = folder and folder:FindFirstChild("RunUnitTest")
if not (runner and runner:IsA("ModuleScript")) then
	return answer({ refused = "no_test_runner" })
end

print(MARK)
local ok, result = pcall(function()
	return require(runner)(nil, SECONDS_PER_TEST)
end)
if not ok then
	return answer({ ok = false, error = clean(tostring(result)) })
elseif type(result) ~= "table" then
	return answer({ ok = false, error = "the runner returned a " .. type(result) .. ", not a table of counts" })
end

-- The log gets the runner's last lines a moment after they are printed.
task.wait()
local lines = {}
local marked = false
for _, entry in LogService:GetLogHistory() do
	local message = entry.message
	if message == MARK then
		marked = true
	elseif marked and #lines < MAX_LINES then
		if starts(message, "[PASS] ") or starts(message, "[FAIL] ") or starts(message, "[TIMEOUT] ") then
			table.insert(lines, clean(message))
		end
	end
end

return answer({
	ok = true,
	run = result.run,
	passed = result.passed,
	failed = result.failed,
	lines = lines,
})
