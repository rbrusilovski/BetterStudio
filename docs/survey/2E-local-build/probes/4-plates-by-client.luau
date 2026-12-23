-- Question: does each texture map show when the player's side builds during a playtest? Run after _plates.luau.
local out = {}
local folder = Instance.new("Folder")
folder.Name = "PlatesByClient"
folder.Parent = workspace
buildPlates(folder, Vector3.new(0, 390, 60), out)
return json(out)
