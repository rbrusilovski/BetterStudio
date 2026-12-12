// Phase 3.1 extra: can several MCP clients use Studio at the same time?
// Opens two StudioMCP processes from this script, while any other clients (for example a
// Claude Code session) stay connected, and runs parallel read-only calls for DURATION_S seconds.
// Usage: node concurrency.mjs [seconds]
import { execSync } from "node:child_process";
import { basename } from "node:path";
import { connect, call, pickStudio, saveEvidence, nowIso, round, median } from "./lib.mjs";

const DURATION_S = Number(process.argv[2] ?? 20);

// Lists StudioMCP processes and the program name (not the full command line) of each parent.
function studioMcpProcesses() {
  try {
    const pids = execSync("pgrep -f Contents/MacOS/StudioMCP").toString().trim().split("\n").filter(Boolean);
    return pids.map((pid) => {
      const ppid = execSync(`ps -o ppid= -p ${pid}`).toString().trim();
      const parentCmd = execSync(`ps -o comm= -p ${ppid}`).toString().trim();
      return { pid: Number(pid), ppid: Number(ppid), parent: basename(parentCmd) };
    });
  } catch {
    return [];
  }
}

const result = { script: "concurrency", startedAt: nowIso(), durationS: DURATION_S, ownPid: process.pid };
result.processesBefore = studioMcpProcesses();
const a = await connect();
const b = await connect();
result.processesDuring = studioMcpProcesses();
const { studio } = await pickStudio(a.client);
result.studioId = studio?.id ?? null;

const calls = { a: [], b: [] };
const end = Date.now() + DURATION_S * 1000;
async function loop(conn, key) {
  while (Date.now() < end) {
    const r = await call(conn.client, "inspect_instance", { studio_id: studio.id, path: "Workspace.Baseplate" });
    calls[key].push({ t: nowIso(), ok: r.ok, ms: round(r.ms), error: r.error?.message ?? (r.ok ? null : r.text) });
  }
}
await Promise.all([loop(a, "a"), loop(b, "b")]);
await a.close();
await b.close();

for (const k of ["a", "b"]) {
  const ms = calls[k].map((c) => c.ms);
  result[`client_${k}`] = { calls: calls[k].length, failures: calls[k].filter((c) => !c.ok).length, medianMs: median(ms), maxMs: Math.max(...ms), firstFailure: calls[k].find((c) => !c.ok) ?? null };
}
result.finishedAt = nowIso();
const ok = result.client_a.failures === 0 && result.client_b.failures === 0;
result.exitCode = ok ? 0 : 2;
saveEvidence("concurrency.json", result);
console.log(JSON.stringify(result, null, 2));
process.exit(result.exitCode);
