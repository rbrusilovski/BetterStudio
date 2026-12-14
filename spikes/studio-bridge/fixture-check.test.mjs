// fixture-check.mjs's exit codes for problems found before Studio is reached (no Studio needed).
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";

const HERE = fileURLToPath(new URL(".", import.meta.url));

// STUDIO_MCP_PATH points nowhere: a run that got as far as Studio would fail with "can't start or reach…" instead.
function run(args, dir) {
  return spawnSync(process.execPath, ["fixture-check.mjs", ...args], {
    cwd: HERE,
    encoding: "utf8",
    env: { ...process.env, EVIDENCE_DIR: dir, STUDIO_MCP_PATH: join(dir, "no-such-StudioMCP"), STUDIO_ID: "" },
  });
}

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), "fixture-check-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test("a manifest with the wrong shape exits 2 and names the problem, before Studio is contacted", (t) => {
  const dir = scratch(t);
  const file = join(dir, "no-marker.json");
  writeFileSync(file, JSON.stringify({ fixture: "f/1", instances: [] }));
  const r = run(["--manifest", file, "--out", "report.json"], dir);
  assert.equal(r.status, 2, r.stderr);
  assert.match(r.stderr, /manifest unreadable: .*marker/);
  assert.doesNotMatch(r.stderr, /can't start or reach/);
});

test("--compare-ids exits 2 with a message when a report is missing or isn't JSON", (t) => {
  const dir = scratch(t);
  writeFileSync(join(dir, "a.json"), JSON.stringify({ ids: { "Workspace.A": "id-1" } }));
  writeFileSync(join(dir, "bad.json"), "{ not json");
  for (const other of ["missing.json", "bad.json"]) {
    const r = run(["--compare-ids", "a.json", other, "--out", "ids.json"], dir);
    assert.equal(r.status, 2, `${other}: ${r.stderr}`);
    assert.match(r.stderr, new RegExp(`can't read ${other.replace(".", "\\.")}`));
  }
});

test("--compare-ids still compares two readable reports", (t) => {
  const dir = scratch(t);
  writeFileSync(join(dir, "a.json"), JSON.stringify({ ids: { "Workspace.A": "id-1", "Workspace.B": "id-2" } }));
  writeFileSync(join(dir, "b.json"), JSON.stringify({ ids: { "Workspace.A": "id-1", "Workspace.B": "id-9" } }));
  const r = run(["--compare-ids", "a.json", "b.json", "--out", "ids.json"], dir);
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stdout, /same 1, changed 1, missing 0/);
});
