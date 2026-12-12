// Phase 3.1: start StudioMCP over stdio, list its tools and the open Studio instances.
// Usage: node preflight.mjs [--out <relative evidence path>]
import { connect, call, pickStudio, saveEvidence, nowIso, round, tryJson, STUDIO_MCP } from "./lib.mjs";

const outIdx = process.argv.indexOf("--out");
const out = outIdx > 0 ? process.argv[outIdx + 1] : "preflight.json";

const result = { script: "preflight", startedAt: nowIso(), studioMcpPath: STUDIO_MCP, node: process.version };
let exitCode = 0;
let conn;
try {
  conn = await connect();
  result.connectMs = round(conn.connectMs);
  result.serverVersion = conn.serverVersion;
  result.serverCapabilities = conn.serverCapabilities;

  const t0 = performance.now();
  const tools = await conn.client.listTools();
  result.toolsListMs = round(performance.now() - t0);
  result.toolNames = tools.tools.map((t) => t.name).sort();
  result.tools = tools.tools.map((t) => ({
    name: t.name,
    description: t.description,
    inputSchema: t.inputSchema,
    annotations: t.annotations ?? null,
  }));

  const { studio, list, listResult } = await pickStudio(conn.client);
  result.listRobloxStudios = { ms: round(listResult.ms), ok: listResult.ok, text: listResult.text, error: listResult.error ?? null, parsed: tryJson(listResult.text ?? "") };
  result.studios = list ?? [];
  result.selectedStudio = studio;
  if (!listResult.ok || !studio) exitCode = 2;
  for (const need of ["search_game_tree", "inspect_instance", "execute_luau"]) {
    if (!result.toolNames.includes(need)) exitCode = 3;
  }
} catch (e) {
  result.error = { name: e.name, code: e.code ?? null, message: e.message };
  exitCode = 1;
} finally {
  result.stderr = conn?.stderr() ?? null;
  await conn?.close();
}
result.finishedAt = nowIso();
result.exitCode = exitCode;
const p = saveEvidence(out, result);
console.log(JSON.stringify({ exitCode, saved: p, toolCount: result.toolNames?.length, studios: result.studios, error: result.error }, null, 2));
process.exit(exitCode);
