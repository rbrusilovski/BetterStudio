// Phase 3.2: read the instance tree and one object's properties without changing anything.
// Usage: node read.mjs [--tag <suffix>]   (writes evidence/read-tree[-tag].json, read-baseplate[-tag].json, read-probe[-tag].json)
import { connect, call, pickStudio, saveEvidence, nowIso, round, tryJson } from "./lib.mjs";

const tagIdx = process.argv.indexOf("--tag");
const tag = tagIdx > 0 ? `-${process.argv[tagIdx + 1]}` : "";
const TARGET = process.env.TARGET_PATH ?? "Workspace.Baseplate";

// Read-only Luau: environment facts and candidate identifier / revision sources.
// Every probe is wrapped in pcall so one missing API does not hide the others.
const PROBE_LUAU = `
local HttpService = game:GetService("HttpService")
local out = {}
local function try(name, fn)
  local ok, v = pcall(fn)
  out[name] = ok and v or ("ERROR: " .. tostring(v))
end
local bp = workspace:FindFirstChild("Baseplate")
try("studioVersion", function() return version() end)
try("placeId", function() return game.PlaceId end)
try("placeVersion", function() return game.PlaceVersion end)
try("gameName", function() return game.Name end)
try("baseplateFullName", function() return bp and bp:GetFullName() end)
try("baseplateGetDebugId", function() return bp and bp:GetDebugId() end)
try("baseplateUniqueIdProp", function() return bp and tostring(bp.UniqueId) end)
try("baseplateHasTags", function() return bp and #bp:GetTags() end)
try("changeHistoryCanUndo", function() local ok, n = game:GetService("ChangeHistoryService"):GetCanUndo(); return tostring(ok) .. " " .. tostring(n) end)
try("isEditDataModel", function() return game:GetService("RunService"):IsEdit() end)
try("workspaceChildCount", function() return #workspace:GetChildren() end)
return HttpService:JSONEncode(out)
`;

const result = { script: "read", tag, startedAt: nowIso(), target: TARGET };
let exitCode = 0;
let conn;
try {
  conn = await connect();
  const { studio } = await pickStudio(conn.client);
  if (!studio) throw Object.assign(new Error("no Studio instance found"), { code: "NO_STUDIO" });
  result.studioId = studio.id;

  const tree = await call(conn.client, "search_game_tree", { studio_id: studio.id, datamodel_type: "Edit", max_depth: 1 });
  const treeParsed = tryJson(tree.text ?? "");
  const ws = await call(conn.client, "search_game_tree", { studio_id: studio.id, datamodel_type: "Edit", path: "Workspace", max_depth: 2 });
  const bp = await call(conn.client, "inspect_instance", { studio_id: studio.id, path: TARGET });
  const bpParsed = tryJson(bp.text ?? "");
  const probe = await call(conn.client, "execute_luau", { studio_id: studio.id, datamodel_type: "Edit", code: PROBE_LUAU });

  const topNames = Array.isArray(treeParsed) ? treeParsed.map((n) => n.name) : [];
  const props = bpParsed?.properties ?? {};
  result.checks = {
    treeOk: tree.ok,
    hasWorkspace: topNames.includes("Workspace"),
    hasLighting: topNames.includes("Lighting"),
    hasServerScriptService: topNames.includes("ServerScriptService"),
    baseplateOk: bp.ok,
    hasTransparency: "Transparency" in props,
    hasSize: "Size" in props,
  };
  result.summary = {
    transparency: props.Transparency,
    size: props.Size,
    uniqueId: bpParsed?.uniqueId ?? null,
    path: bpParsed?.path ?? null,
    propertyCount: Object.keys(props).length,
  };
  result.timingsMs = { treeTop: round(tree.ms), treeWorkspace: round(ws.ms), inspect: round(bp.ms), probe: round(probe.ms) };
  if (!Object.values(result.checks).every(Boolean)) exitCode = 2;

  saveEvidence(`read-tree${tag}.json`, { capturedAt: nowIso(), studioId: studio.id, top: { ms: round(tree.ms), ok: tree.ok, parsed: treeParsed, text: treeParsed ? undefined : tree.text, error: tree.error ?? null }, workspace: { ms: round(ws.ms), ok: ws.ok, parsed: tryJson(ws.text ?? ""), error: ws.error ?? null } });
  saveEvidence(`read-baseplate${tag}.json`, { capturedAt: nowIso(), studioId: studio.id, ms: round(bp.ms), ok: bp.ok, parsed: bpParsed, text: bpParsed ? undefined : bp.text, error: bp.error ?? null });
  saveEvidence(`read-probe${tag}.json`, { capturedAt: nowIso(), studioId: studio.id, ms: round(probe.ms), ok: probe.ok, rawText: probe.text, parsed: tryJson(probe.text ?? ""), error: probe.error ?? null, luau: PROBE_LUAU });
} catch (e) {
  result.error = { name: e.name, code: e.code ?? null, message: e.message };
  exitCode = 1;
} finally {
  await conn?.close();
}
result.finishedAt = nowIso();
result.exitCode = exitCode;
saveEvidence(`read-summary${tag}.json`, result);
console.log(JSON.stringify(result, null, 2));
process.exit(exitCode);
