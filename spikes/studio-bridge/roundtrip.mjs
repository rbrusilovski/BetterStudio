// Phase 3.3: read -> write -> independent read-back -> restore, N times.
// Read and read-back use inspect_instance. The write uses execute_luau in the Edit data model,
// because Studio's MCP server has no dedicated set-property tool.
// Usage: node roundtrip.mjs [N] [--out <relative evidence path>]
// Env: TARGET_PATH (default Workspace.Baseplate), PROPERTY (default Transparency), STUDIO_ID, PLACE_NAME
import { connect, call, pickStudio, saveEvidence, nowIso, round, tryJson, median } from "./lib.mjs";

const N = Number(process.argv[2] && !process.argv[2].startsWith("--") ? process.argv[2] : 10);
const outIdx = process.argv.indexOf("--out");
const out = outIdx > 0 ? process.argv[outIdx + 1] : `roundtrip-${N}.json`;
const TARGET = process.env.TARGET_PATH ?? "Workspace.Baseplate";
const PROPERTY = process.env.PROPERTY ?? "Transparency";
// Values exactly representable as float32, so a read-back can be compared exactly.
const VALUES = [0.25, 0.5, 0.75, 0.125, 0.375, 0.625, 0.875, 0.0625, 0.1875, 0.3125];
const EPS = 1e-6;

// Luau that resolves a dot path by exact child names, sets one numeric property and returns
// JSON. Errors are caught and returned as data so the caller sees them in one place.
function writeLuau(path, prop, value) {
  return `
local HttpService = game:GetService("HttpService")
local path, prop, value = ${JSON.stringify(path)}, ${JSON.stringify(prop)}, ${value}
local ok, res = pcall(function()
  local inst = game
  for name in string.gmatch(path, "[^%.]+") do
    local nxt = inst:FindFirstChild(name)
    if not nxt and inst == game then
      local okS, svc = pcall(function() return game:GetService(name) end)
      if okS then nxt = svc end
    end
    if not nxt then error("NOT_FOUND: no child '" .. name .. "' under " .. inst:GetFullName(), 0) end
    inst = nxt
  end
  local before = inst[prop]
  inst[prop] = value
  return { before = before, after = inst[prop], debugId = inst:GetDebugId() }
end)
if ok then return HttpService:JSONEncode({ ok = true, before = res.before, after = res.after, debugId = res.debugId }) end
return HttpService:JSONEncode({ ok = false, error = tostring(res) })
`;
}

async function readProp(client, studioId) {
  const r = await call(client, "inspect_instance", { studio_id: studioId, path: TARGET });
  const parsed = tryJson(r.text ?? "");
  const value = parsed?.properties?.[PROPERTY];
  return { ms: r.ms, ok: r.ok && typeof value === "number", value, uniqueId: parsed?.uniqueId ?? null, rawText: parsed ? undefined : r.text, error: r.error ?? null };
}

async function writeProp(client, studioId, value) {
  const r = await call(client, "execute_luau", { studio_id: studioId, datamodel_type: "Edit", code: writeLuau(TARGET, PROPERTY, value) });
  const parsed = tryJson(r.text ?? "");
  return { ms: r.ms, ok: r.ok && parsed?.ok === true, luauResult: parsed, rawText: parsed ? undefined : r.text, error: r.error ?? null };
}

const result = { script: "roundtrip", startedAt: nowIso(), n: N, target: TARGET, property: PROPERTY, readTool: "inspect_instance", writeTool: "execute_luau (Edit)" };
let exitCode = 0;
let conn;
try {
  conn = await connect();
  const { studio } = await pickStudio(conn.client);
  if (!studio) throw Object.assign(new Error("no Studio instance found"), { code: "NO_STUDIO" });
  result.studioId = studio.id;

  const orig = await readProp(conn.client, studio.id);
  result.original = orig;
  if (!orig.ok) throw Object.assign(new Error(`initial read failed for ${TARGET}.${PROPERTY}`), { code: "READ_FAILED", detail: orig });

  result.cycles = [];
  for (let i = 0; i < N; i++) {
    const target = VALUES[i % VALUES.length];
    const c0 = performance.now();
    const before = await readProp(conn.client, studio.id);
    const write = await writeProp(conn.client, studio.id, target);
    const readBack = await readProp(conn.client, studio.id);
    const match = readBack.ok && Math.abs(readBack.value - target) < EPS;
    const restore = await writeProp(conn.client, studio.id, orig.value);
    const restoreRead = await readProp(conn.client, studio.id);
    const restored = restoreRead.ok && Math.abs(restoreRead.value - orig.value) < EPS;
    const cycle = {
      i: i + 1,
      before: before.value,
      wrote: target,
      luauAck: write.luauResult?.after ?? null,
      readBack: readBack.value,
      match,
      restoredTo: restoreRead.value,
      restored,
      uniqueIdStable: readBack.uniqueId === orig.uniqueId,
      ms: { cycle: round(performance.now() - c0), readBefore: round(before.ms), write: round(write.ms), readBack: round(readBack.ms), restore: round(restore.ms), restoreRead: round(restoreRead.ms) },
    };
    if (!write.ok) cycle.writeError = write.luauResult?.error ?? write.error ?? write.rawText;
    if (!restore.ok) cycle.restoreError = restore.luauResult?.error ?? restore.error ?? restore.rawText;
    result.cycles.push(cycle);
    // Stop early if a write fails: a failure-mode run should report, not loop.
    if (!write.ok || !restore.ok || !readBack.ok) break;
  }

  const final = await readProp(conn.client, studio.id);
  const matches = result.cycles.filter((c) => c.match).length;
  const cycleMs = result.cycles.map((c) => c.ms.cycle);
  const callMs = result.cycles.flatMap((c) => [c.ms.readBefore, c.ms.write, c.ms.readBack, c.ms.restore, c.ms.restoreRead]);
  result.summary = {
    matches: `${matches}/${N}`,
    restored: final.ok && Math.abs(final.value - orig.value) < EPS,
    originalValue: orig.value,
    finalValue: final.value,
    cycleMs: cycleMs.length ? { median: median(cycleMs), max: Math.max(...cycleMs), min: Math.min(...cycleMs) } : null,
    singleCallMs: callMs.length ? { median: median(callMs), max: Math.max(...callMs) } : null,
  };
  if (matches !== N || !result.summary.restored) exitCode = 2;
} catch (e) {
  result.error = { name: e.name, code: e.code ?? null, message: e.message, detail: e.detail ?? null };
  exitCode = 1;
} finally {
  result.stderr = conn?.stderr() || null;
  await conn?.close();
}
result.finishedAt = nowIso();
result.exitCode = exitCode;
saveEvidence(out, result);
if (result.summary) console.log(`matches: ${result.summary.matches}  restored: ${result.summary.restored}  median cycle: ${result.summary.cycleMs?.median} ms  max cycle: ${result.summary.cycleMs?.max} ms`);
else console.log(JSON.stringify({ error: result.error }, null, 2));
console.log(`exit ${exitCode}, saved evidence/${out}`);
process.exit(exitCode);
