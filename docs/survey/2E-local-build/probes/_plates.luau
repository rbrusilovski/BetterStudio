-- Put after _common.luau by run.mjs, for step "build" and for the player's side of a playtest.
local function buildPlates(folder, base, out)
	-- A plate with every texture map, and one twin per map without it, side by side.
	local plate = newShape()
	addBox(plate, Vector3.new(-3, -3, -0.25), Vector3.new(3, 3, 0.25))
	-- As DataModel content, because of parts that share one live EditableMesh Studio left out the one whose textures
	-- differed from the rest.
	local result, plateContent = AssetService:CreateDataModelContentAsync(Content.fromObject(buildMesh(plate.p, plate.n, plate.uv, plate.t)))
	assert(result == Enum.CreateContentResult.Success, result.Name)
	local maps = {
		-- Upright reading: red top left, green top right, blue bottom left, white bottom right.
		ColorMap = image(64, function(x, y)
			if y < 32 then
				if x < 32 then return 220, 30, 30 else return 30, 200, 30 end
			end
			if x < 32 then return 30, 30, 220 else return 235, 235, 235 end
		end),
		-- Vertical ridges.
		NormalMap = image(64, function(x)
			local t = math.sin(x / 64 * math.pi * 8) * 0.8
			return math.floor(128 + 127 * t), 128, math.floor(128 + 127 * math.sqrt(1 - t * t))
		end),
		RoughnessMap = image(64, function(x) local v = x < 32 and 10 or 245 return v, v, v end),
		MetalnessMap = image(64, function(_, y) local v = y < 32 and 255 or 0 return v, v, v end),
		-- Used only by the Metal plate, where the top half should look like metal and the bottom half like paint.
		FlatColor = image(8, function() return 210, 130, 40 end),
		Smooth = image(8, function() return 50, 50, 50 end),
		EmissiveMask = image(64, function(x, y) local v = (x - 32) ^ 2 + (y - 32) ^ 2 < 150 and 255 or 0 return v, v, v end),
	}
	local sets = {
		All = { "ColorMap", "NormalMap", "RoughnessMap", "MetalnessMap" },
		OnlyColor = { "ColorMap" },
		OnlyNormal = { "NormalMap" },
		OnlyRoughness = { "RoughnessMap" },
		OnlyMetalness = { "MetalnessMap" },
		OnlyEmissive = { "EmissiveMask" },
		Metal = { "FlatColor", "Smooth", "MetalnessMap" },
		Nothing = {},
	}
	out.textures = {}
	for i, name in { "All", "OnlyColor", "OnlyNormal", "OnlyRoughness", "OnlyMetalness", "OnlyEmissive", "Metal", "Nothing" } do
		local part = AssetService:CreateMeshPartAsync(plateContent)
		part.Name = "Plate_" .. name
		part.Color = Color3.fromRGB(90, 90, 90)
		part.Anchored = true
		part.CFrame = CFrame.new(base + Vector3.new(((i - 1) % 2) * 7, 12 + math.floor((i - 1) / 2) * 7, 0))
		local content = {}
		for _, m in sets[name] do
			local map = m == "FlatColor" and "ColorMap" or m == "Smooth" and "RoughnessMap" or m
			content[map] = Content.fromObject(maps[m])
		end
		local info, sa = timed(function()
			return AssetService:CreateSurfaceAppearanceAsync(content)
		end)
		if sa then
			sa.Parent = part
			for _, m in { "ColorMap", "NormalMap", "RoughnessMap", "MetalnessMap", "EmissiveMask" } do
				local ok, c = pcall(function()
					return (sa :: any)[m .. "Content"]
				end)
				info[m] = ok and (c.SourceType.Name .. (c.Object == maps[m] and ":same image" or "")) or tostring(c)
			end
		end
		part.Parent = folder
		out.textures[name] = info
	end
	-- A light close to the plates, so the roughness and metalness halves differ in the picture.
	local lamp = Instance.new("Part")
	lamp.Name = "Lamp"
	lamp.Anchored = true
	lamp.Size = Vector3.one * 0.2
	lamp.Position = base + Vector3.new(3.5, 29, 3)
	local light = Instance.new("PointLight")
	light.Brightness = 1.5
	light.Range = 16
	light.Parent = lamp
	lamp.Parent = folder
	-- Studio's own diamond plate: when its pattern shows, Studio is drawing in enough detail to judge the maps.
	local control = Instance.new("Part")
	control.Name = "Control"
	control.Anchored = true
	control.Size = Vector3.new(3, 3, 0.5)
	control.Material = Enum.Material.DiamondPlate
	control.Position = base + Vector3.new(3.5, 38, 0)
	control.Parent = folder
	return maps
end
