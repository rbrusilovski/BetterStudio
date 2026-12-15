import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { compareValue, checkInstance, countNamedChildren, checkManifest, compareIds, isOriginalFixture, fixtureWindowKind, manifestProblems, windowFileName, windowDecision } from "./fixture-lib.mjs";

test("compareValue accepts float32 noise on a number", () => assert.equal(compareValue(0.3, 0.30000001192092896).ok, true));
test("compareValue rejects a number outside tolerance", () => assert.equal(compareValue(0, 0.0001).ok, false));
test("compareValue scales the tolerance with magnitude", () => assert.equal(compareValue(123.45, 123.44999694824219).ok, true));
test("compareValue compares number lists per component and treats -0 as 0", () => {
  assert.equal(compareValue("0.8660254, 0, 0.5, 0, 1, 0, -0.5, 0, 0.8660254", "0.866025388240814, -0, 0.49999997, 0, 1, 0, -0.5, 0, 0.866025388240814").ok, true);
  assert.equal(compareValue("0, 0.5, -20", "0, 0.5, -19.9").ok, false);
});
test("compareValue rejects a list with a different number of components", () => assert.equal(compareValue("1, 2, 3", "1, 2").ok, false));
test("compareValue compares enums and plain strings exactly", () => {
  assert.equal(compareValue("Enum.Material.Plastic", "Enum.Material.Plastic").ok, true);
  assert.equal(compareValue("Enum.Material.Plastic", "Enum.Material.Wood").ok, false);
  assert.equal(compareValue("fixture-place/1", "fixture-place/2").ok, false);
});
test("compareValue rejects a type mismatch", () => {
  assert.equal(compareValue(true, "true").ok, false);
  assert.equal(compareValue(1, "1").ok, false);
});
test("compareValue reports a missing property", () => assert.deepEqual(compareValue(5, undefined), { ok: false, reason: "missing" }));

const part = { path: "Workspace.FixtureLab.RoundTrip", className: "Part", properties: { Transparency: 0, Size: "4, 1, 4" } };
const twinsRead = { path: "Workspace.FixtureLab.Twins", className: "Folder", children: { immediateChildren: [
  { path: "Workspace.FixtureLab.Twins.Twin", className: "Part" },
  { path: "Workspace.FixtureLab.Twins.Twin", className: "Part" },
  { path: "Workspace.FixtureLab.Twins.BigTwin", className: "Part" } ] } };

test("checkInstance reports a missing instance when Studio's reply was not JSON", () => {
  const r = checkInstance(part, null);
  assert.equal(r.ok, false);
  assert.deepEqual(r.failures.map((f) => f.reason), ["missing"]);
});
test("checkInstance reports a wrong className and a missing property", () => {
  const r = checkInstance(part, { path: part.path, className: "MeshPart", properties: { Transparency: 0 } });
  assert.deepEqual(r.failures.map((f) => [f.property, f.reason]).sort(), [["Size", "missing"], ["className", "mismatch"]]);
});
test("checkInstance passes a matching instance and ignores extra properties", () => {
  const r = checkInstance(part, { path: part.path, className: "Part", properties: { Transparency: 0, Size: "4, 1, 4", Anchored: true } });
  assert.deepEqual(r, { path: part.path, ok: true, failures: [] });
});
test("countNamedChildren counts same-name children through their parent", () => {
  assert.equal(countNamedChildren(twinsRead, "Twin"), 2);
  assert.equal(countNamedChildren(twinsRead, "Nope"), 0);
  assert.equal(countNamedChildren(null, "Twin"), 0);
});

const manifest = {
  marker: { path: "Workspace.BetterStudioFixture", className: "StringValue", value: "fixture-place/1" },
  instances: [part],
  duplicates: [{ parent: "Workspace.FixtureLab.Twins", name: "Twin", count: 2 }],
};
const markerRead = { path: "Workspace.BetterStudioFixture", className: "StringValue", properties: { Value: "fixture-place/1" } };
const goodReads = { [markerRead.path]: markerRead, [part.path]: { path: part.path, className: "Part", properties: { Transparency: 0, Size: "4, 1, 4" } }, [twinsRead.path]: twinsRead };

test("checkManifest passes a complete matching read set", () => assert.equal(checkManifest(manifest, goodReads).ok, true));
test("checkManifest fails when the marker value differs", () => {
  const r = checkManifest(manifest, { ...goodReads, [markerRead.path]: { ...markerRead, properties: { Value: "fixture-place/0" } } });
  assert.equal(r.ok, false);
  assert.equal(r.marker.ok, false);
});
test("checkManifest fails when a same-name count is wrong", () => {
  const one = { ...twinsRead, children: { immediateChildren: twinsRead.children.immediateChildren.slice(1) } };
  const r = checkManifest(manifest, { ...goodReads, [twinsRead.path]: one });
  assert.deepEqual(r.duplicates, [{ parent: twinsRead.path, name: "Twin", expected: 2, actual: 1, ok: false }]);
});
test("compareIds sorts ids into same, changed and missing", () => {
  assert.deepEqual(compareIds({ A: "1", B: "2", C: "3" }, { A: "1", B: "9", D: "4" }),
    { same: ["A"], changed: [{ path: "B", a: "2", b: "9" }], missing: ["C", "D"] });
});
test("isOriginalFixture matches the original file name in any case or folder, and nothing else", () => {
  assert.equal(isOriginalFixture("fixture-place.rbxlx"), true);
  assert.equal(isOriginalFixture("FIXTURE-PLACE.RBXLX"), true);
  assert.equal(isOriginalFixture("C:\\x\\fixture-place.rbxlx"), true);
  assert.equal(isOriginalFixture("fixture-run-a.rbxlx"), false);
  assert.equal(isOriginalFixture(undefined), false);
});
test("fixtureWindowKind sorts Studio windows by file name, so scripts stay off places that aren't fixture copies", () => {
  assert.equal(fixtureWindowKind("fixture-place.rbxlx"), "original");
  assert.equal(fixtureWindowKind("C:\\x\\Fixture-Place.rbxlx"), "original");
  assert.equal(fixtureWindowKind("fixture-run-a.rbxlx"), "copy");
  assert.equal(fixtureWindowKind("FIXTURE-RUN-B.RBXL"), "copy");
  assert.equal(fixtureWindowKind(undefined), "unsaved");
  assert.equal(fixtureWindowKind(""), "unsaved");
  assert.equal(fixtureWindowKind("MyGame.rbxlx"), "other");
  assert.equal(fixtureWindowKind("fixture-run-.rbxlx"), "other");
  assert.equal(fixtureWindowKind("fixture-run-a.rbxlx.bak"), "other");
  assert.equal(fixtureWindowKind(undefined, true), "other");
  assert.equal(fixtureWindowKind("fixture-run-a.rbxlx", true), "other");
});
test("manifestProblems accepts the committed manifest", () => {
  const m = JSON.parse(readFileSync(new URL("../../fixtures/roblox/fixture-place.manifest.json", import.meta.url), "utf8"));
  assert.deepEqual(manifestProblems(m), []);
});
test("manifestProblems names what is wrong with a manifest's shape, so the check can refuse it instead of reporting a mismatch", () => {
  const good = {
    fixture: "f/1",
    marker: { path: "Workspace.M", className: "StringValue", value: "f/1" },
    instances: [{ path: "Workspace.A", className: "Part", properties: { Anchored: true, Size: "1, 2, 3", Transparency: 0 } }],
    duplicates: [{ parent: "Workspace.A", name: "B", count: 2 }],
  };
  assert.deepEqual(manifestProblems(good), []);
  assert.deepEqual(manifestProblems({ ...good, duplicates: undefined }), []);
  const cases = [
    [null, /manifest/],
    [[], /manifest/],
    [{ ...good, marker: undefined }, /marker/],
    [{ ...good, marker: { className: "StringValue", value: "x" } }, /marker\.path/],
    [{ ...good, marker: { path: "Workspace.M", value: "x" } }, /marker\.className/],
    [{ ...good, marker: { path: "Workspace.M", className: "StringValue" } }, /marker\.value/],
    [{ ...good, instances: undefined }, /instances/],
    [{ ...good, instances: {} }, /instances/],
    [{ ...good, instances: [{ className: "Part" }] }, /instances\[0\]\.path/],
    [{ ...good, instances: [{ path: "Workspace.A" }] }, /instances\[0\]\.className/],
    [{ ...good, instances: [{ path: "Workspace.A", className: "Part", properties: { Size: { x: 1 } } }] }, /instances\[0\]\.properties\.Size/],
    [{ ...good, instances: [good.instances[0], good.instances[0]] }, /instances\[1\]\.path/],
    [{ ...good, duplicates: {} }, /duplicates/],
    [{ ...good, duplicates: [{ parent: "Workspace.A", name: "B", count: 1.5 }] }, /duplicates\[0\]\.count/],
    [{ ...good, duplicates: [{ name: "B", count: 2 }] }, /duplicates\[0\]\.parent/],
  ];
  for (const [m, want] of cases) {
    const problems = manifestProblems(m);
    assert.ok(problems.some((p) => want.test(p)), `${String(JSON.stringify(m)).slice(0, 90)} → ${JSON.stringify(problems)}`);
  }
});
test("windowFileName falls back to a name that is a place file, so the guard still sees the original if `file` goes missing", () => {
  assert.equal(windowFileName({ file: "fixture-run-a.rbxlx", name: "fixture-run-a.rbxlx" }), "fixture-run-a.rbxlx");
  assert.equal(windowFileName({ name: "fixture-place.rbxlx" }), "fixture-place.rbxlx");
  assert.equal(windowFileName({ name: "FIXTURE-RUN-B.RBXL" }), "FIXTURE-RUN-B.RBXL");
  assert.equal(windowFileName({ name: "Place1" }), undefined);
  assert.equal(windowFileName({ name: null }), undefined);
  assert.equal(windowFileName({}), undefined);
  assert.equal(windowFileName(undefined), undefined);
});
test("windowDecision refuses the original and other places, and a window with no file unless --allow-unsaved", () => {
  const d = (entry, opts) => {
    const r = windowDecision(entry, opts);
    return [r.kind, r.exit];
  };
  assert.deepEqual(d({ file: "fixture-run-a.rbxlx" }), ["copy", null]);
  assert.deepEqual(d({ file: "fixture-place.rbxlx" }), ["original", 3]);
  assert.deepEqual(d({ name: "fixture-place.rbxlx" }), ["original", 3]);
  assert.deepEqual(d({ name: "fixture-place.rbxlx" }, { allowUnsaved: true }), ["original", 3]);
  assert.deepEqual(d({ file: "MyGame.rbxlx" }), ["other", 2]);
  assert.deepEqual(d({ name: "My Game", persistedToCloud: true }), ["other", 2]);
  assert.deepEqual(d({ name: "Place1" }), ["unsaved", 2]);
  assert.deepEqual(d({ name: "Place1" }, { allowUnsaved: true }), ["unsaved", null]);
  assert.match(windowDecision({ name: "Place1" }).message, /--allow-unsaved/);
});
