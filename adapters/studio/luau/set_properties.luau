-- betterstudio:set_properties v2 (decision 0007 rule 10). Run by studio.set_properties through
-- execute_luau in the Edit data model. Its only input is the JSON document the adapter puts
-- between the long brackets on the PARAMS line; agent input never becomes Luau code. The chunk
-- never yields, so nothing else in Studio runs between its check and its writes. It answers with
-- one JSON document: { conflict = ... }, { refused = ... } or { steps = ..., recording = ... },
-- always with the template version. recording is "studio" (Studio's per-call recording held the
-- write), "own_committed" or "own_cancelled" (no per-call recording, so the template opened one).
local PARAMS = __BETTERSTUDIO_PARAMS__
local TEMPLATE = "set_properties/2"
local TOLERANCE = 1e-6
local HttpService = game:GetService("HttpService")
local ChangeHistoryService = game:GetService("ChangeHistoryService")

local function answer(out)
	out.template = TEMPLATE
	return HttpService:JSONEncode(out)
end

-- Numbers agree within float32 precision: Studio stores 0.3 as 0.30000001192092896.
local function near(a, b)
	return math.abs(a - b) <= TOLERANCE * math.max(1, math.abs(a), math.abs(b))
end

-- Two values in the adapter's JSON form, compared the way the adapter compares them.
local function same(a, b)
	if type(a) == "number" and type(b) == "number" then
		return near(a, b)
	end
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b
	end
	for k, v in pairs(b) do
		if not same(a[k], v) then
			return false
		end
	end
	for k in pairs(a) do
		if b[k] == nil then
			return false
		end
	end
	return true
end

-- A live value in the adapter's JSON form: numbers, booleans and strings as they are, the three
-- tagged types as tables, anything else (enums, BrickColor) as tostring.
local function encode(v)
	local t = typeof(v)
	if t == "number" or t == "boolean" or t == "string" then
		return v
	elseif t == "Vector3" then
		return { type = "Vector3", x = v.X, y = v.Y, z = v.Z }
	elseif t == "Color3" then
		return { type = "Color3", r = v.R, g = v.G, b = v.B }
	elseif t == "CFrame" then
		local c = { v:GetComponents() }
		return {
			type = "CFrame",
			position = { c[1], c[2], c[3] },
			rotation = { c[4], c[5], c[6], c[7], c[8], c[9], c[10], c[11], c[12] },
		}
	end
	return tostring(v)
end

-- A value from the parameters as the Studio type it names.
local function decode(v)
	if type(v) ~= "table" then
		return v
	elseif v.type == "Vector3" then
		return Vector3.new(v.x, v.y, v.z)
	elseif v.type == "Color3" then
		return Color3.new(v.r, v.g, v.b)
	elseif v.type == "CFrame" then
		local p, r = v.position, v.rotation
		return CFrame.new(p[1], p[2], p[3], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], r[9])
	end
	error("unknown value type")
end

-- The one instance at a dot path, or nil and why not. A name that two siblings share is ambiguous.
local function find(path)
	local node = game
	for segment in string.gmatch(path, "[^%.]+") do
		local found, count = nil, 0
		for _, child in ipairs(node:GetChildren()) do
			if child.Name == segment then
				found = found or child
				count += 1
			end
		end
		if count == 0 then
			return nil, "not_found"
		elseif count > 1 then
			return nil, "ambiguous"
		end
		node = found
	end
	return node, nil
end

local okDecode, params = pcall(function()
	return HttpService:JSONDecode(PARAMS)
end)
if not okDecode or type(params) ~= "table" or params.template ~= TEMPLATE or type(params.steps) ~= "table" then
	return answer({ refused = { reason = "bad_parameters" } })
end

-- 1. The instance: the only match at its path, of the class the adapter read.
local okFind, instance, why = pcall(find, params.path)
if not okFind then
	return answer({ refused = { reason = "not_found", detail = tostring(instance) } })
elseif instance == nil then
	return answer({ refused = { reason = why } })
elseif instance.ClassName ~= params.class_name then
	return answer({ refused = { reason = "class_mismatch", detail = instance.ClassName } })
end

-- 2. Every property with a baseline must still hold it; any difference stops before a change.
local conflicts = {}
for _, step in ipairs(params.steps) do
	if step.baseline ~= nil then
		local okRead, live = pcall(function()
			return instance[step.property]
		end)
		if okRead and not same(encode(live), step.baseline) then
			table.insert(conflicts, { property = step.property, live = encode(live) })
		end
	end
end
if #conflicts > 0 then
	return answer({ conflict = conflicts })
end

-- 3. One undo step for the whole write. Studio's MCP server wraps each execute_luau call in its
-- own "Assistant" recording, already open here; that step is the write's undo step, and a
-- nested TryBeginRecording would return nil. Only without it does the template open its own.
local studioRecording = ChangeHistoryService:IsRecordingInProgress()
local recording = nil
if not studioRecording then
	recording = ChangeHistoryService:TryBeginRecording("BetterStudio set_properties")
	if recording == nil then
		return answer({ refused = { reason = "recording_unavailable" } })
	end
end

-- 4. Apply in order, each under pcall, stopping at the first failure.
local steps = {}
local applied = 0
local stopped = false
for i, step in ipairs(params.steps) do
	if stopped then
		steps[i] = { property = step.property, status = "not_reached" }
	else
		local okSet, err = pcall(function()
			instance[step.property] = decode(step.value)
		end)
		if okSet then
			applied += 1
			steps[i] = { property = step.property, status = "applied" }
		else
			stopped = true
			steps[i] = { property = step.property, status = "failed", error = tostring(err) }
		end
	end
end

-- 5. Read each applied property back in the same chunk.
for _, s in ipairs(steps) do
	if s.status == "applied" then
		local okRead, live = pcall(function()
			return instance[s.property]
		end)
		if okRead then
			s.readback = encode(live)
		end
	end
end

-- 6. Studio's recording closes itself after the call. Our own: commit what landed, or cancel an
-- empty one.
local recordingUsed = "studio"
if recording ~= nil then
	if applied > 0 then
		ChangeHistoryService:FinishRecording(recording, Enum.FinishRecordingOperation.Commit)
		recordingUsed = "own_committed"
	else
		ChangeHistoryService:FinishRecording(recording, Enum.FinishRecordingOperation.Cancel)
		recordingUsed = "own_cancelled"
	end
end

-- 7. Per-step status, read-back values, which recording held the write, and the template version.
return answer({ steps = steps, recording = recordingUsed })
