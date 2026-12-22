// Read-only check of an open fixture place against its manifest (roadmap 0.6). It calls only
// list_roblox_studios and inspect_instance, and refuses any window that isn't a fixture copy.
//
// Usage:
//   node fixture-check.mjs [--manifest <path>] [--out <file under EVIDENCE>] [--allow-unsaved]
//   node fixture-check.mjs --compare-ids <a.json> <b.json> [--out <file>]   (reports under EVIDENCE; no Studio)
// Pick the window with STUDIO_ID (or PLACE_NAME); see fixtures/roblox/README.md. A window with no file is refused
// unless --allow-unsaved, which is only for checking a new place while the fixture is being built.
// Exit: 0 all match; 1 mismatch; 2 no Studio, no connection, a missing or malformed manifest, not a fixture copy,
//       or (with --compare-ids) a report it can't read; 3 the original fixture-place.rbxlx is open.

import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { connect, call, pickStudio, saveEvidence, tryJson, nowIso, EVIDENCE, HERE } from "./lib.mjs";
import { checkManifest, compareIds, manifestProblems, windowDecision, windowFileName } from "./fixture-lib.mjs";

const argv = process.argv.slice(2);
const option = (name, fallback) => {
  const i = argv.indexOf(name);
  return i >= 0 && argv[i + 1] ? argv[i + 1] : fallback;
};

if (argv.includes("--compare-ids")) {
  const i = argv.indexOf("--compare-ids");
  const [a, b] = [argv[i + 1], argv[i + 2]];
  if (!a || !b) {
    console.error("usage: node fixture-check.mjs --compare-ids <a.json> <b.json> [--out <file>]");
    process.exit(2);
  }
  const ids = (name) => {
    try {
      return JSON.parse(readFileSync(join(EVIDENCE, name), "utf8")).ids ?? {};
    } catch (e) {
      console.error(`can't read ${name}: ${e.message}`);
      process.exit(2);
    }
  };
  const result = { script: "fixture-check --compare-ids", startedAt: nowIso(), a, b, ...compareIds(ids(a), ids(b)) };
  saveEvidence(option("--out", "ids-compare.json"), result);
  console.log(`same ${result.same.length}, changed ${result.changed.length}, missing ${result.missing.length}`);
  process.exit(0);
}

const out = option("--out", "fixture-check.json");
const report = { script: "fixture-check", startedAt: nowIso(), fixture: null, studio: null, ok: false, result: null, ids: {}, raw: {} };
let conn = null;

async function finish(code, message) {
  if (message) (code === 0 ? console.log : console.error)(message);
  report.exitCode = code;
  saveEvidence(out, report);
  await conn?.close();
  process.exit(code);
}

let manifest;
try {
  manifest = JSON.parse(readFileSync(resolve(HERE, option("--manifest", "../fixture-place.manifest.json")), "utf8"));
} catch (e) {
  await finish(2, `manifest unreadable: ${e.message}`);
}
const problems = manifestProblems(manifest);
if (problems.length) await finish(2, `manifest unreadable: ${problems.join("; ")}`);
report.fixture = manifest.fixture ?? null;

try {
  conn = await connect();
} catch (e) {
  await finish(2, `can't start or reach Studio's MCP server: ${e.message}`);
}

const { studio, list, listResult } = await pickStudio(conn.client);
if (!listResult.ok || !studio) await finish(2, "no Studio window to check: open a fixture copy and set STUDIO_ID (or PLACE_NAME)");
// Look the window up even when STUDIO_ID is set: its file name decides whether it may be read at all.
const entry = (list ?? []).find((s) => s.id === studio.id);
if (!entry) await finish(2, `Studio window ${studio.id} isn't in list_roblox_studios`);
const decision = windowDecision(entry, { allowUnsaved: argv.includes("--allow-unsaved") });
report.studio = { id: studio.id, file: decision.kind === "other" ? "<other-place>" : windowFileName(entry) ?? null };
if (decision.exit !== null) await finish(decision.exit, decision.message);

const paths = new Set([manifest.marker.path, ...manifest.instances.map((e) => e.path), ...(manifest.duplicates ?? []).map((d) => d.parent)]);
const reads = {};
for (const path of [...paths].sort()) {
  const r = await call(conn.client, "inspect_instance", { studio_id: studio.id, datamodel_type: "Edit", path });
  if (r.error) await finish(2, `inspect_instance ${path} failed: ${r.error.message}`);
  // A missing path comes back as isError:false with the text "Error: Could not find…", which isn't JSON.
  const parsed = tryJson(r.text ?? "");
  reads[path] = parsed && typeof parsed === "object" ? parsed : null;
  if (reads[path] === null) report.raw[path] = r.text ?? "";
  else if (parsed.uniqueId) report.ids[path] = parsed.uniqueId;
}

report.result = checkManifest(manifest, reads);
report.ok = report.result.ok;
const failing = [report.result.marker, ...report.result.instances].filter((i) => !i.ok);
const wrongCounts = report.result.duplicates.filter((d) => !d.ok);
console.log(`${manifest.fixture}: ${report.ok ? "MATCH" : "MISMATCH"}, ${paths.size} paths read, ${failing.length} instances failing, ${wrongCounts.length} same-name counts wrong`);
for (const i of failing) {
  for (const f of i.failures) {
    console.log(`  ${i.path}${f.property ? ` ${f.property}` : ""}: ${f.reason} (expected ${JSON.stringify(f.expected)}, got ${JSON.stringify(f.actual)})`);
  }
}
for (const d of wrongCounts) console.log(`  ${d.parent}: ${d.actual} children named ${d.name}, expected ${d.expected}`);
await finish(report.ok ? 0 : 1);
