-- Test-only. The few Studio objects the import templates use, so that tests can run the real
-- templates in a real Luau (see mock_studio.rs). It behaves as the 2E trial recorded in
-- docs/survey/2E-local-build and as Roblox documents. Anything it doesn't have is an error, as an
-- unknown member is in Studio, so a template can't quietly call something else.
local host = ...
local plain_typeof = typeof
local function typeof(v)
	local meta = type(v) == "table" and getmetatable(v)
	return meta and meta.__type or plain_typeof(v)
end
local env = {}
local Studio = { edit = true, waits = 0, room = math.huge, undo = {}, step = nil }

local scratch = buffer.create(4)
local function f32(x)
	buffer.writef32(scratch, 0, x)
	return buffer.readf32(scratch, 0)
end

-- What Studio calls that make a thread wait: anything else may run before it goes on.
local function wait()
	Studio.waits += 1
	coroutine.yield()
end

-- A value type: fields through `get`, equality by value, never writable.
local function value(name, get, methods, extra)
	local meta = extra or {}
	meta.__type = name
	meta.__index = function(self, key)
		local method = methods[key]
		if method then
			return method
		end
		local raw = rawget(self, "_")
		local found = get(raw, key)
		if found == nil then
			error(`{key} is not a valid member of {name}`, 2)
		end
		return found
	end
	meta.__newindex = function(_, key)
		error(`{key} of {name} can't be assigned to`, 2)
	end
	return function(raw)
		return setmetatable({ _ = raw }, meta)
	end
end

local function raw(v)
	return rawget(v, "_")
end

local function same(a, b)
	a, b = raw(a), raw(b)
	for i = 1, math.max(#a, #b) do
		if a[i] ~= b[i] then
			return false
		end
	end
	return true
end

-- Vectors, colors and frames, in the 32-bit numbers Studio keeps.
local vector3
local function length(v)
	return math.sqrt(v[1] ^ 2 + v[2] ^ 2 + v[3] ^ 2)
end
vector3 = value("Vector3", function(v, key)
	if key == "Unit" then
		local l = length(v)
		return vector3({ v[1] / l, v[2] / l, v[3] / l })
	elseif key == "Magnitude" then
		return length(v)
	end
	return ({ X = v[1], Y = v[2], Z = v[3] })[key]
end, {}, {
	__eq = same,
	__add = function(a, b)
		a, b = raw(a), raw(b)
		return env.Vector3.new(a[1] + b[1], a[2] + b[2], a[3] + b[3])
	end,
	__sub = function(a, b)
		a, b = raw(a), raw(b)
		return env.Vector3.new(a[1] - b[1], a[2] - b[2], a[3] - b[3])
	end,
	__mul = function(a, b)
		a = raw(a)
		return env.Vector3.new(a[1] * b, a[2] * b, a[3] * b)
	end,
})
env.Vector3 = {
	new = function(x, y, z)
		return vector3({ f32(x or 0), f32(y or 0), f32(z or 0) })
	end,
}
local vector2 = value("Vector2", function(v, key)
	return ({ X = v[1], Y = v[2] })[key]
end, {}, { __eq = same })
env.Vector2 = {
	new = function(x, y)
		return vector2({ f32(x), f32(y) })
	end,
	zero = vector2({ 0, 0 }),
}
local color3 = value("Color3", function(c, key)
	return ({ R = c[1] / 255, G = c[2] / 255, B = c[3] / 255 })[key]
end, {}, { __eq = same })
env.Color3 = {
	fromRGB = function(r, g, b)
		return color3({ r, g, b })
	end,
}
local function turned(c, x, y, z)
	return c[4] * x + c[5] * y + c[6] * z, c[7] * x + c[8] * y + c[9] * z, c[10] * x + c[11] * y + c[12] * z
end
local cframe
cframe = value("CFrame", function(c, key)
	return key == "Position" and env.Vector3.new(c[1], c[2], c[3]) or nil
end, {
	GetComponents = function(self)
		return table.unpack(raw(self))
	end,
}, {
	__eq = same,
	__mul = function(a, b)
		a, b = raw(a), raw(b)
		local x, y, z = turned(a, b[1], b[2], b[3])
		local out = { a[1] + x, a[2] + y, a[3] + z }
		for row = 0, 2 do
			for column = 0, 2 do
				local sum = 0
				for i = 0, 2 do
					sum += a[4 + row * 3 + i] * b[4 + i * 3 + column]
				end
				table.insert(out, sum)
			end
		end
		return env.CFrame.new(table.unpack(out))
	end,
})
env.CFrame = {
	new = function(...)
		local c = { ... }
		if #c <= 3 then
			c = { c[1] or 0, c[2] or 0, c[3] or 0, 1, 0, 0, 0, 1, 0, 0, 0, 1 }
		end
		assert(#c == 12, "CFrame.new takes 3 or 12 numbers here")
		for i, n in c do
			c[i] = f32(n)
		end
		return cframe(c)
	end,
}

-- Enums: only the items the templates name, so that a wrong name is an error.
local function enum(name, items)
	local out = {}
	for _, item in items do
		out[item] = value("EnumItem", function(_, key)
			return key == "Name" and item or nil
		end, {}, {
			__tostring = function()
				return `Enum.{name}.{item}`
			end,
		})({ item })
	end
	return setmetatable(out, {
		__index = function(_, key)
			error(`{key} is not a valid member of Enum.{name}`, 2)
		end,
	})
end
env.Enum = {
	ContentSourceType = enum("ContentSourceType", { "None", "Uri", "Object", "Opaque" }),
	CreateContentResult = enum("CreateContentResult", { "Success", "StorageLimitExceeded" }),
	MeshAttribute = enum("MeshAttribute", { "Vertex", "Normal", "UV", "Color", "Face" }),
	CollisionFidelity = enum("CollisionFidelity", { "Default", "Hull", "Box", "PreciseConvexDecomposition" }),
	Material = enum("Material", { "Plastic", "SmoothPlastic", "Neon" }),
	RaycastFilterType = enum("RaycastFilterType", { "Include", "Exclude" }),
	FinishRecordingOperation = enum("FinishRecordingOperation", { "Commit", "Cancel" }),
}
local Enum = env.Enum

-- A Content: `object` is live, `kept` a copy in the place's memory. Reading a property gives a new
-- one each time, equal to the last.
local content = value("Content", function(c, key)
	return key == "SourceType" and c[1] or nil
end, {}, { __eq = same })
local nothing = content({ Enum.ContentSourceType.None })
env.Content = {
	fromObject = function(object)
		assert(raw(object).room, "Content.fromObject takes an editable object")
		return content({ Enum.ContentSourceType.Object, object })
	end,
}
local function data_of(c)
	c = raw(c)
	local source = c[2]
	if source == nil then
		error("this content is empty", 0)
	end
	return raw(source)
end

-- Instances.
local instance
local function inside(object, ancestor)
	local at = object
	while at do
		if at == ancestor then
			return true
		end
		at = raw(at).parent
	end
	return false
end
-- A change to the place, for undo. Studio puts everything one execute_luau call does in one step.
local function log(object, field, before)
	if Studio.undoing then
		return
	end
	if inside(object, env.game) or (field == "parent" and before and inside(before, env.game)) then
		-- With no recording open, Studio has nothing to undo it by.
		if Studio.no_recording and not Studio.own_recording then
			return
		end
		local step = Studio.step
		if step == nil then
			step = {}
			table.insert(Studio.undo, step)
		end
		table.insert(step, { object, field, before })
	end
end
local function set_parent(object, parent)
	local o = raw(object)
	if parent and inside(parent, object) then
		error("a parent can't be inside its child", 0)
	end
	local before = o.parent
	if before then
		local siblings = raw(before).children
		table.remove(siblings, table.find(siblings, object))
	end
	o.parent = parent
	if parent then
		table.insert(raw(parent).children, object)
	end
	log(object, "parent", before)
end
-- Puts back what the changes of an undo step replaced.
local function take_back(step)
	Studio.undoing = true
	for i = #step, 1, -1 do
		local object, field, before = table.unpack(step[i], 1, 3)
		if field == "parent" then
			set_parent(object, before)
		else
			raw(object).props[field] = before
		end
	end
	Studio.undoing = false
end

local PART = { "Part", "MeshPart" }
local READ_ONLY = { MeshContent = true, CollisionFidelity = true, ClassName = true, ColorMapContent = true, NormalMapContent = true, RoughnessMapContent = true, MetalnessMapContent = true }
local methods = {}
function methods.GetChildren(self)
	return table.clone(raw(self).children)
end
function methods.GetDescendants(self)
	local out = {}
	local function add(object)
		for _, child in raw(object).children do
			table.insert(out, child)
			add(child)
		end
	end
	add(self)
	return out
end
function methods.FindFirstChild(self, name)
	for _, child in raw(self).children do
		if raw(child).props.Name == name then
			return child
		end
	end
	return nil
end
function methods.IsDescendantOf(self, other)
	return self ~= other and inside(self, other)
end
function methods.IsA(self, class)
	local own = raw(self).class
	return own == class
		or (class == "BasePart" and table.find(PART, own) ~= nil)
		or (class == "PVInstance" and (own == "Model" or table.find(PART, own) ~= nil))
end
function methods.GetFullName(self)
	local names, at = {}, self
	while at and at ~= env.game do
		table.insert(names, 1, raw(at).props.Name)
		at = raw(at).parent
	end
	return table.concat(names, ".")
end
function methods.SetAttribute(self, name, v)
	raw(self).attributes[name] = v
end
function methods.GetAttribute(self, name)
	return raw(self).attributes[name]
end
function methods.GetPivot(self)
	local props = raw(self).props
	return props.WorldPivot or props.CFrame * props.PivotOffset
end
function methods.Destroy(self)
	set_parent(self, nil)
end
instance = function(class, props, extra)
	props.Name = props.Name or class
	return setmetatable({ _ = { class = class, props = props, children = {}, attributes = {}, methods = extra } }, {
		__type = "Instance",
		__index = function(self, key)
			local o = raw(self)
			if key == "ClassName" then
				return o.class
			elseif key == "Parent" then
				return o.parent
			end
			local found = o.props[key]
			if found ~= nil then
				if typeof(found) == "Content" then
					return content(table.clone(raw(found)))
				end
				return found
			end
			local method = (o.methods and o.methods[key]) or methods[key]
			if method == nil then
				method = methods.FindFirstChild(self, key)
			end
			if method == nil then
				error(`{key} is not a valid member of {o.class} "{o.props.Name}"`, 2)
			end
			return method
		end,
		__newindex = function(self, key, v)
			local o = raw(self)
			if key == "Parent" then
				return set_parent(self, v)
			end
			local before = o.props[key]
			if before == nil then
				error(`{key} is not a valid member of {o.class} "{o.props.Name}"`, 2)
			elseif READ_ONLY[key] then
				error(`{key} can't be set by a script`, 2)
			elseif typeof(before) ~= typeof(v) then
				error(`{key} takes a {typeof(before)}, not a {typeof(v)}`, 2)
			end
			o.props[key] = type(v) == "number" and f32(v) or v
			log(self, key, before)
		end,
	})
end
local function part_props(extra)
	local props = {
		CFrame = env.CFrame.new(),
		PivotOffset = env.CFrame.new(),
		Size = env.Vector3.new(1, 1, 1),
		Color = env.Color3.fromRGB(163, 162, 165),
		Material = Enum.Material.Plastic,
		Transparency = 0,
		Anchored = false,
		CanCollide = true,
	}
	for key, v in extra do
		props[key] = v
	end
	return props
end
env.Instance = {
	new = function(class)
		local props = {
			Model = { WorldPivot = env.CFrame.new() },
			Folder = {},
			StringValue = { Value = "" },
			Part = part_props({}),
		}
		return instance(class, props[class] or error(`can't make a {class}`))
	end,
}

-- Editable meshes and images. Only so many fit in memory.
local function editable(kind, data, own)
	if Studio.room <= 0 then
		return nil
	end
	Studio.room -= 1
	data.room = true
	function own.Destroy(self)
		if data.room then
			Studio.room += 1
		end
		data.room = false
	end
	return setmetatable({ _ = data }, {
		__type = kind,
		__index = function(_, key)
			if not data.room then
				error(`this {kind} was destroyed`, 2)
			end
			return own[key] or (key == "Size" and data.size) or error(`{key} is not a valid member of {kind}`, 2)
		end,
	})
end
local function editable_mesh(data)
	local own = {}
	function own.BatchAdd(_, attribute, list)
		local kept = data[tostring(attribute)]
		local wanted = attribute == Enum.MeshAttribute.UV and "Vector2" or "Vector3"
		local ids = {}
		for i, v in list do
			assert(typeof(v) == wanted, "a wrong kind of value")
			table.insert(kept, v)
			ids[i] = #kept
		end
		if #data["Enum.MeshAttribute.Vertex"] > 60000 then
			error("Vertex count above limit", 0)
		end
		return ids
	end
	function own.AddTriangle(_, a, b, c)
		local points = data["Enum.MeshAttribute.Vertex"]
		assert(points[a] and points[b] and points[c], "no such vertex")
		assert(a ~= b and b ~= c and a ~= c, "a triangle needs three vertices")
		table.insert(data.faces, { a, b, c })
		if #data.faces > 20000 then
			error("Triangle count above limit", 0)
		end
		return #data.faces
	end
	function own.SetFaceNormals(_, face, ids)
		data.faces[face].normals = ids
	end
	function own.SetFaceUVs(_, face, ids)
		data.faces[face].uvs = ids
	end
	function own.GetFaces()
		local ids = {}
		for i in data.faces do
			ids[i] = i
		end
		return ids
	end
	return editable("EditableMesh", data, own)
end
local function new_mesh()
	return {
		faces = {},
		["Enum.MeshAttribute.Vertex"] = {},
		["Enum.MeshAttribute.Normal"] = {},
		["Enum.MeshAttribute.UV"] = {},
	}
end
local function editable_image(data)
	local own = {}
	function own.WritePixelsBuffer(_, at, size, pixels)
		assert(at == env.Vector2.zero and size == data.size, "only whole pictures here")
		assert(buffer.len(pixels) == size.X * size.Y * 4, "a wrong number of bytes")
		buffer.copy(data.pixels, 0, pixels)
	end
	function own.ReadPixelsBuffer(_, at, size)
		assert(at == env.Vector2.zero and size == data.size, "only whole pictures here")
		local out = buffer.create(buffer.len(data.pixels))
		buffer.copy(out, 0, data.pixels)
		return out
	end
	return editable("EditableImage", data, own)
end
local function new_image(size)
	assert(size.X <= 1024 and size.Y <= 1024, "Image size is above the limit")
	return { size = size, pixels = buffer.create(size.X * size.Y * 4) }
end
local function copy(data)
	if data.pixels then
		local out = new_image(data.size)
		buffer.copy(out.pixels, 0, data.pixels)
		return out
	end
	local out = new_mesh()
	for key, list in data do
		if type(list) == "table" then
			out[key] = table.clone(list)
		end
	end
	return out
end

local AssetService = {}
function AssetService.CreateEditableMesh()
	return editable_mesh(new_mesh())
end
function AssetService.CreateEditableImage(_, options)
	return editable_image(new_image(options.Size))
end
function AssetService.CreateDataModelContentAsync(_, from)
	wait()
	assert(raw(from)[1] == Enum.ContentSourceType.Object, "only live content can be kept")
	return Enum.CreateContentResult.Success,
		content({ Enum.ContentSourceType.Opaque, setmetatable({ _ = copy(data_of(from)) }, {}) })
end
function AssetService.CreateEditableMeshAsync(_, from)
	wait()
	return editable_mesh(copy(data_of(from))) or error("no room", 0)
end
function AssetService.CreateEditableImageAsync(_, from)
	wait()
	return editable_image(copy(data_of(from))) or error("no room", 0)
end
function AssetService.CreateMeshPartAsync(_, from, options)
	wait()
	local low, high = { math.huge, math.huge, math.huge }, { -math.huge, -math.huge, -math.huge }
	for _, v in data_of(from)["Enum.MeshAttribute.Vertex"] do
		for i, n in raw(v) do
			low[i], high[i] = math.min(low[i], n), math.max(high[i], n)
		end
	end
	local size = {}
	for i = 1, 3 do
		size[i] = math.max(high[i] - low[i], 0.001)
		if size[i] > 2048 then
			error("Mesh extents size too large", 0)
		end
	end
	return instance(
		"MeshPart",
		part_props({
			MeshContent = from,
			TextureContent = nothing,
			Size = env.Vector3.new(size[1], size[2], size[3]),
			CollisionFidelity = options.CollisionFidelity,
			DoubleSided = false,
			MeshId = "",
			TextureID = "",
		})
	)
end
function AssetService.CreateSurfaceAppearanceAsync(_, maps)
	wait()
	assert(next(maps), "at least one map is needed")
	local props = {}
	for _, map in { "ColorMap", "NormalMap", "RoughnessMap", "MetalnessMap" } do
		props[map] = ""
		if maps[map] and raw(maps[map])[1] ~= Enum.ContentSourceType.Object then
			error("only live images can be used", 0)
		end
		props[map .. "Content"] = maps[map] or nothing
	end
	return instance("SurfaceAppearance", props)
end

-- Rays hit a precise part's triangles, and the box around any other. One that starts inside a part
-- doesn't see it.
local function box_hit(part, from, way)
	local enter, leave = 0, 1
	local size = raw(part.Size)
	for i = 1, 3 do
		local half = math.max(size[i], 0.001) / 2
		if math.abs(way[i]) < 1e-12 then
			if math.abs(from[i]) > half then
				return nil
			end
		else
			local a, b = (-half - from[i]) / way[i], (half - from[i]) / way[i]
			enter, leave = math.max(enter, math.min(a, b)), math.min(leave, math.max(a, b))
		end
	end
	return enter > 0 and enter <= leave and enter or nil
end
local function cross(a, b)
	return { a[2] * b[3] - a[3] * b[2], a[3] * b[1] - a[1] * b[3], a[1] * b[2] - a[2] * b[1] }
end
local function dot(a, b)
	return a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
end
local function minus(a, b)
	return { a[1] - b[1], a[2] - b[2], a[3] - b[3] }
end
local function mesh_hit(part, from, way)
	local data = data_of(part.MeshContent)
	local points, best = data["Enum.MeshAttribute.Vertex"], nil
	for _, face in data.faces do
		local a = raw(points[face[1]])
		local ab, ac = minus(raw(points[face[2]]), a), minus(raw(points[face[3]]), a)
		local p = cross(way, ac)
		local det = dot(ab, p)
		if math.abs(det) > 1e-15 then
			local t = minus(from, a)
			local u = dot(t, p) / det
			local q = cross(t, ab)
			local v, at = dot(way, q) / det, dot(ac, q) / det
			if u >= -1e-6 and v >= -1e-6 and u + v <= 1 + 1e-6 and at > 0 and at <= 1 then
				best = math.min(best or 1, at)
			end
		end
	end
	return best
end
local function raycast(_, from, way, filter)
	local best, hit = nil, nil
	local wanted = {}
	for _, object in filter.FilterDescendantsInstances do
		table.insert(wanted, object)
		for _, inner in object:GetDescendants() do
			table.insert(wanted, inner)
		end
	end
	for _, part in wanted do
		if part ~= Studio.ghost and part:IsA("BasePart") and part:IsDescendantOf(env.workspace) then
			local c, f, w = raw(part.CFrame), raw(from), raw(way)
			local back = { 0, 0, 0, c[4], c[7], c[10], c[5], c[8], c[11], c[6], c[9], c[12] }
			local lf = { turned(back, f[1] - c[1], f[2] - c[2], f[3] - c[3]) }
			local lw = { turned(back, w[1], w[2], w[3]) }
			local fidelity = raw(part).props.CollisionFidelity
			local precise = fidelity == Enum.CollisionFidelity.PreciseConvexDecomposition
			local size = raw(part.Size)
			-- A ray goes through a flat part with a hull. This rule comes from one exactly flat part
			-- in Studio 0.751 on macOS. No side is under 0.001, which Studio holds as a little more.
			local flat = math.min(size[1], size[2], size[3]) < 0.00101
			local solid = not (flat and fidelity == Enum.CollisionFidelity.Hull)
			local at = solid and (precise and mesh_hit or box_hit)(part, lf, lw)
			if at and (best == nil or at < best) then
				best, hit = at, part
			end
		end
	end
	return hit and { Instance = hit, Position = from + way * best } or nil
end
env.RaycastParams = {
	new = function()
		return {}
	end,
}

local services = {
	HttpService = {
		JSONEncode = function(_, v)
			return host.encode(v)
		end,
		JSONDecode = function(_, text)
			return host.decode(text)
		end,
	},
	EncodingService = {
		Base64Decode = function(_, b)
			return host.unbase64(b)
		end,
	},
	RunService = {
		IsEdit = function()
			return Studio.edit
		end,
	},
	ChangeHistoryService = {
		IsRecordingInProgress = function()
			return Studio.step ~= nil and not Studio.no_recording
		end,
		TryBeginRecording = function()
			if Studio.busy_recording then
				return nil
			end
			Studio.own_recording = true
			return "own"
		end,
		FinishRecording = function(_, _, ending)
			Studio.own_recording = nil
			if ending == env.Enum.FinishRecordingOperation.Cancel then
				take_back(Studio.step)
				table.clear(Studio.step)
			end
		end,
	},
	AssetService = AssetService,
}
env.game = instance("DataModel", { Name = "fixture-run-1.rbxl", PlaceId = 0, GameId = 0 }, {
	GetService = function(self, name)
		return raw(self).services[name] or error(`{name} is not a service here`, 2)
	end,
})
raw(env.game).services = {}
for name, own in services do
	raw(env.game).services[name] = instance(name, {}, own)
end
for _, name in { "ServerStorage", "ReplicatedStorage", "Workspace" } do
	local service = instance(name, {}, name == "Workspace" and { Raycast = raycast } or nil)
	raw(env.game).services[name] = service
	set_parent(service, env.game)
end
env.workspace = raw(env.game).services.Workspace
local marker = env.Instance.new("StringValue")
marker.Name = "BetterStudioFixture"
marker.Value = "fixture-place/1"
marker.Parent = env.workspace
Studio.undo = {}

env.shared = {}
env.typeof = typeof
local plain = {
	assert = assert,
	buffer = buffer,
	bit32 = bit32,
	error = error,
	ipairs = ipairs,
	math = math,
	next = next,
	os = os,
	pairs = pairs,
	pcall = pcall,
	string = string,
	table = table,
	tostring = tostring,
	type = type,
	utf8 = utf8,
}
for name, own in plain do
	env[name] = own
end
setmetatable(env, {
	__index = function(_, key)
		error(`unknown global '{key}'`, 2)
	end,
})

-- What a person does in Studio, for the tests. `game`, `workspace` and the rest are there too.
local person = setmetatable({}, { __index = env })
person.Studio = Studio
function person.undo()
	take_back(table.remove(Studio.undo) or error("nothing to undo"))
end
-- Saves the place, closes it and opens it again: only what a place file holds is left.
function person.reopen()
	for _, object in env.game:GetDescendants() do
		for key, v in raw(object).props do
			if typeof(v) == "Content" then
				raw(object).props[key] = nothing
			end
		end
	end
	env.shared = {}
	Studio.undo = {}
end
-- Changes what no script can: to see that a check looks at it.
function person.force(object, key, v)
	if key == "ClassName" then
		raw(object).class = v
	else
		raw(object).props[key] = v
	end
end
person.nothing = nothing
-- A mesh with `count` triangles, and a picture as large as another one, all in one shade.
function person.other_mesh(count)
	local data = new_mesh()
	data["Enum.MeshAttribute.Vertex"] = { env.Vector3.new(0, 0, 0), env.Vector3.new(1, 0, 0), env.Vector3.new(0, 1, 0) }
	for i = 1, count do
		data.faces[i] = { 1, 2, 3 }
	end
	return content({ Enum.ContentSourceType.Opaque, setmetatable({ _ = data }, {}) })
end
function person.other_picture(like)
	local data = new_image(data_of(like).size)
	buffer.fill(data.pixels, 0, 77)
	return content({ Enum.ContentSourceType.Opaque, setmetatable({ _ = data }, {}) })
end
-- A part as Studio's own importer leaves it: its mesh and pictures are on Roblox. `count` is its
-- triangles, or nil if Studio doesn't let them be read. `maps` are the asset IDs of its color, normal,
-- roughness and metalness pictures.
function person.imported_part(name, size, count, id, maps)
	local part = instance(
		"MeshPart",
		part_props({
			Name = name,
			Size = env.Vector3.new(table.unpack(size)),
			MeshContent = count and person.other_mesh(count) or content({ Enum.ContentSourceType.Uri }),
			TextureContent = nothing,
			CollisionFidelity = Enum.CollisionFidelity.Default,
			DoubleSided = false,
			MeshId = id and `rbxassetid://{id}` or "",
			TextureID = "",
			-- As the steps ask for it.
			Anchored = true,
		})
	)
	if next(maps) then
		local props = {}
		for i, map in { "ColorMap", "NormalMap", "RoughnessMap", "MetalnessMap" } do
			props[map] = maps[i] and `rbxassetid://{maps[i]}` or ""
		end
		instance("SurfaceAppearance", props).Parent = part
	end
	return part
end
-- Gives every mesh in `model` the kind of address that a Rig Builder character's meshes have in real
-- Studio (seen in 0.751.0.7511598).
function person.other_addresses(model)
	for _, part in model:GetDescendants() do
		if part:IsA("MeshPart") then
			part.MeshId = string.gsub(part.MeshId, "^rbxassetid://", "https://assetdelivery.roblox.com/v1/asset/?id=")
		end
	end
end
-- The same picture, with every pixel twice as wide, or twice as high.
function person.stretched(like, up)
	local old = data_of(like)
	local w, h = old.size.X, old.size.Y
	local data = new_image(up and env.Vector2.new(w, 2 * h) or env.Vector2.new(2 * w, h))
	for i = 0, 2 * w * h - 1 do
		local from = up and i // w // 2 * w + i % w or i // 2
		buffer.writeu32(data.pixels, i * 4, buffer.readu32(old.pixels, from * 4))
	end
	return content({ Enum.ContentSourceType.Opaque, setmetatable({ _ = data }, {}) })
end
-- A part's mesh as it would be drawn: its corners in the place, and their directions and UVs.
function person.corners(part)
	local data = data_of(part.MeshContent)
	local out = {}
	for _, face in data.faces do
		for i = 1, 3 do
			local p = raw(part.CFrame * env.CFrame.new(table.unpack(raw(data["Enum.MeshAttribute.Vertex"][face[i]]))))
			local n = raw(data["Enum.MeshAttribute.Normal"][face.normals[i]])
			local corner = { p[1], p[2], p[3], turned(raw(part.CFrame), n[1], n[2], n[3]) }
			if face.uvs then
				local uv = raw(data["Enum.MeshAttribute.UV"][face.uvs[i]])
				table.insert(corner, uv[1])
				table.insert(corner, uv[2])
			end
			table.insert(out, corner)
		end
	end
	return out
end

return env, person, Studio
