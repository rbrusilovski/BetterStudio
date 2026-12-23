-- betterstudio:inspect_rig v1 (roadmap 2A). Run by rig.inspect through execute_luau in the Edit data
-- model. It finds the one instance at a path and lists what can make it a rig: its joints, bones,
-- parts, what else holds parts together, and what animates it. It judges nothing (that is
-- toolkit/src/rig.rs) and changes nothing. It never yields, so all it lists was true at one moment. It
-- stops, with too_long, before its answer takes more than params.most_bytes (a control character counts
-- as one byte here and takes six in JSON).
-- PARAMS is data.
local HttpService = game:GetService("HttpService")
local RunService = game:GetService("RunService")
local PARAMS = __BETTERSTUDIO_PARAMS__
local params = HttpService:JSONDecode(PARAMS)

-- JSONEncode refuses text that isn't UTF-8, so such bytes become "?".
local function clean(text)
	if utf8.len(text) == nil then
		return (string.gsub(text, "[\128-\255]", "?"))
	end
	return text
end

local out: any = {
	template = "inspect_rig/1",
	place_name = clean(game.Name),
	place_id = game.PlaceId,
	is_edit = RunService:IsEdit(),
}
local okVersion, build = pcall(version)
if okVersion then
	out.build = build
end

-- Every instance at a dot path. A name can hold dots itself, so each child whose name the rest of the
-- path starts with is followed.
local found = {}
local function find(node, rest)
	for _, child in node:GetChildren() do
		local name = child.Name
		if name == rest then
			table.insert(found, child)
		elseif name ~= "" and string.sub(rest, 1, #name + 1) == name .. "." then
			find(child, string.sub(rest, #name + 2))
		end
	end
end

local nodes = {}
local ids = {}
local top

-- What one instance takes in the answer besides its name.
local NODE_BYTES = 150
local TOO_LONG = {}
local left = params.most_bytes
local function spend(bytes)
	left -= bytes
	if left < 0 then
		error(TOO_LONG)
	end
end

-- Lists one instance whose parent is listed. What is outside the rig is listed by its whole path, with
-- nothing above it.
local function add_one(instance)
	spend(NODE_BYTES)
	local node: any = { class = instance.ClassName }
	if instance == top or ids[instance.Parent] and instance:IsDescendantOf(top) then
		spend(#instance.Name)
		node.parent = if instance == top then nil else ids[instance.Parent]
		node.name = clean(instance.Name)
	else
		-- Its length first: the path of something nested deep can be longer than all of the answer.
		local up = instance
		while up and up ~= game do
			spend(#up.Name + 1)
			up = up.Parent
		end
		node.outside = true
		node.name = clean(instance:GetFullName())
	end
	if instance:IsA("BasePart") then
		node.kind = "part"
		node.anchored = instance.Anchored
	end
	table.insert(nodes, node)
	ids[instance] = #nodes
end

-- The number of `instance` in `nodes`, which lists it after everything above it.
local function add(instance)
	if ids[instance] then
		return ids[instance]
	end
	local above = {}
	if instance ~= top and instance:IsDescendantOf(top) then
		local up = instance.Parent
		while not ids[up] do
			table.insert(above, up)
			up = up.Parent
		end
	end
	for i = #above, 1, -1 do
		add_one(above[i])
	end
	add_one(instance)
	return ids[instance]
end

local RIGID = { "Weld", "Snap", "ManualWeld", "WeldConstraint", "RigidConstraint" }

-- What a joint, a weld or a constraint holds together: two parts, or the parts two attachments are in.
local function ends(instance, node)
	node.enabled = instance.Enabled
	if instance:IsA("Constraint") then
		for i, attachment in { instance.Attachment0 or false, instance.Attachment1 or false } do
			if attachment then
				node["attachment" .. i] = add(attachment)
				local part = attachment:FindFirstAncestorWhichIsA("BasePart")
				if part then
					node["part" .. i] = add(part)
				end
			end
		end
	else
		for i, part in { instance.Part0 or false, instance.Part1 or false } do
			if part then
				node["part" .. i] = add(part)
			end
		end
	end
end

local function list(instance)
	if instance:IsA("BasePart") then
		add(instance)
	elseif instance:IsA("Bone") then
		nodes[add(instance)].kind = "bone"
	elseif instance:IsA("Motor6D") or instance:IsA("AnimationConstraint") then
		local node = nodes[add(instance)]
		node.kind = "joint"
		ends(instance, node)
	elseif instance:IsA("JointInstance") or instance:IsA("WeldConstraint") or instance:IsA("Constraint") then
		local node = nodes[add(instance)]
		node.kind = "link"
		node.rigid = false
		for _, class in RIGID do
			node.rigid = node.rigid or instance:IsA(class)
		end
		ends(instance, node)
	elseif instance:IsA("Humanoid") then
		local node = nodes[add(instance)]
		node.kind = "controller"
		node.rig_type = instance.RigType.Name
	elseif instance:IsA("AnimationController") then
		nodes[add(instance)].kind = "controller"
	elseif instance:IsA("Animator") then
		nodes[add(instance)].kind = "animator"
	end
end

local ok, why = pcall(function()
	find(game, params.path)
	out.found = {}
	for i = 1, math.min(#found, 20) do
		table.insert(out.found, { path = clean(found[i]:GetFullName()), class_name = found[i].ClassName })
	end
	if #found ~= 1 then
		return
	end
	top = found[1]
	local inside = top:GetDescendants()
	if #inside > params.most_instances then
		out.instances = #inside
		return
	end
	out.container = top.Parent == game or top:IsA("WorldRoot") or top:IsA("Folder")
	add(top)
	list(top)
	for _, instance in inside do
		list(instance)
	end
	if top:IsA("Model") and top.PrimaryPart then
		out.primary = add(top.PrimaryPart)
	end
	out.nodes = nodes
end)
if not ok then
	out.nodes = nil
	if why == TOO_LONG then
		out.too_long = true
	else
		out.error = clean(tostring(why))
	end
end
return HttpService:JSONEncode(out)
