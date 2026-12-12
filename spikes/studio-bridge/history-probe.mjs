// Phase 3.3 extra: does an execute_luau write enter Studio's undo history, and how does a
// value that is not exact in float32 (0.3) read back? Restores the original value.
import { connect, call, pickStudio, saveEvidence, nowIso, tryJson } from "./lib.mjs";
const conn = await connect();
const { studio } = await pickStudio(conn.client);
const luau = (code) => call(conn.client, "execute_luau", { studio_id: studio.id, datamodel_type: "Edit", code });
const canUndo = async () => (await luau(`local ok, n = game:GetService("ChangeHistoryService"):GetCanUndo(); return tostring(ok) .. " " .. tostring(n)`)).text;
const inspect = async () => tryJson((await call(conn.client, "inspect_instance", { studio_id: studio.id, path: "Workspace.Baseplate" })).text).properties.Transparency;
const r = { script: "history-probe", startedAt: nowIso() };
r.original = await inspect();
r.canUndoBefore = await canUndo();
r.luauWriteAck = (await luau(`workspace.Baseplate.Transparency = 0.3; return workspace.Baseplate.Transparency`)).text;
r.inspectAfterWrite0_3 = await inspect();
r.canUndoAfterWrite = await canUndo();
await luau(`workspace.Baseplate.Transparency = ${r.original}`);
r.inspectAfterRestore = await inspect();
r.canUndoAfterRestore = await canUndo();
r.finishedAt = nowIso();
await conn.close();
saveEvidence("history-probe.json", r);
console.log(JSON.stringify(r, null, 2));
