// Tool-list drift check (feeds 0.3's capability probing): list StudioMCP's tools now and diff
// them against a saved preflight file (names, descriptions, input schemas). Also reads the
// Studio build via Luau version(). Read-only.
// Usage: node tooldiff.mjs [--base preflight.json] [--out toollist-diff.json]
import { connect, call, pickStudio, saveEvidence, nowIso, round, EVIDENCE } from "./lib.mjs";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const arg = (k, d) => (process.argv.indexOf(k) > 0 ? process.argv[process.argv.indexOf(k) + 1] : d);
const base = arg("--base", "preflight.json");
const out = arg("--out", "toollist-diff.json");

const before = JSON.parse(readFileSync(join(EVIDENCE, base), "utf8"));
const result = { script: "tooldiff", startedAt: nowIso(), base, baseCapturedAt: before.startedAt, baseServerVersion: before.serverVersion };
let exitCode = 0;
let conn;
try {
  conn = await connect();
  result.serverVersion = conn.serverVersion;
  const tools = (await conn.client.listTools()).tools;
  const now = new Map(tools.map((t) => [t.name, t]));
  const old = new Map(before.tools.map((t) => [t.name, t]));
  result.toolCountBefore = old.size;
  result.toolCountNow = now.size;
  result.added = [...now.keys()].filter((n) => !old.has(n)).sort();
  result.removed = [...old.keys()].filter((n) => !now.has(n)).sort();
  result.descriptionChanged = [];
  result.schemaChanged = [];
  for (const [n, t] of now) {
    const o = old.get(n);
    if (!o) continue;
    if ((o.description ?? "") !== (t.description ?? "")) result.descriptionChanged.push({ name: n, before: o.description, now: t.description });
    if (JSON.stringify(o.inputSchema) !== JSON.stringify(t.inputSchema)) result.schemaChanged.push({ name: n, before: o.inputSchema, now: t.inputSchema });
  }
  result.addedTools = tools.filter((t) => result.added.includes(t.name)).map((t) => ({ name: t.name, description: t.description, inputSchema: t.inputSchema }));
  result.toolNamesNow = [...now.keys()].sort();

  const { studio } = await pickStudio(conn.client);
  if (studio) {
    result.studioId = studio.id;
    const v = await call(conn.client, "execute_luau", { studio_id: studio.id, datamodel_type: "Edit", code: "return version()" });
    result.studioBuild = { ok: v.ok, ms: round(v.ms), text: v.text ?? null, error: v.error ?? null };
  } else exitCode = 2;
} catch (e) {
  result.error = { name: e.name, code: e.code ?? null, message: e.message };
  exitCode = 1;
} finally {
  await conn?.close();
}
result.finishedAt = nowIso();
result.exitCode = exitCode;
saveEvidence(out, result);
console.log(JSON.stringify({ exitCode, before: result.toolCountBefore, now: result.toolCountNow, added: result.added, removed: result.removed, descriptionChanged: result.descriptionChanged?.map((d) => d.name), schemaChanged: result.schemaChanged?.map((d) => d.name), studioBuild: result.studioBuild?.text, saved: `evidence/${out}` }, null, 2));
process.exit(exitCode);
