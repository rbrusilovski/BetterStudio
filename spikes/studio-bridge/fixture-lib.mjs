// Pure helpers that decide whether a fixture place read through Studio's MCP server matches its manifest
// (roadmap 0.6). No I/O here, so the PASS/FAIL logic is tested without Studio: see fixture-lib.test.mjs.

export const ORIGINAL_FIXTURE_FILE = "fixture-place.rbxlx";

const NUMBER = /^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/;

// "0.866, -0, 4.4e-08" → [0.866, -0, 4.4e-8]; null unless the string holds two or more numbers.
function numberList(value) {
  if (typeof value !== "string") return null;
  const parts = value.split(",").map((p) => p.trim());
  if (parts.length < 2 || !parts.every((p) => NUMBER.test(p))) return null;
  return parts.map(Number);
}

// Studio reports properties as float32, so 0.3 reads back as 0.30000001192092896.
function closeEnough(expected, actual, relTol) {
  return Math.abs(actual - expected) <= relTol * Math.max(1, Math.abs(expected));
}

const pass = { ok: true, reason: null };
const fail = (reason) => ({ ok: false, reason });

export function compareValue(expected, actual, relTol = 1e-6) {
  if (actual === undefined) return fail("missing");
  if (typeof expected !== typeof actual) return fail("mismatch");
  if (typeof expected === "number") return closeEnough(expected, actual, relTol) ? pass : fail("mismatch");
  if (typeof expected === "string") {
    const e = numberList(expected);
    if (e) {
      const a = numberList(actual);
      if (!a || a.length !== e.length) return fail("mismatch");
      return e.every((x, i) => closeEnough(x, a[i], relTol)) ? pass : fail("mismatch");
    }
  }
  return expected === actual ? pass : fail("mismatch");
}

// entry: { path, className, properties? } from the manifest; parsed: inspect_instance's reply as JSON, or null when
// the reply wasn't JSON (Studio answers a missing path with isError:false and the text "Error: Could not find…").
export function checkInstance(entry, parsed) {
  const failures = [];
  if (parsed === null || parsed === undefined) {
    failures.push({ property: null, expected: entry.className, actual: null, reason: "missing" });
  } else {
    if (parsed.className !== entry.className) {
      failures.push({ property: "className", expected: entry.className, actual: parsed.className ?? null, reason: "mismatch" });
    }
    for (const [property, expected] of Object.entries(entry.properties ?? {})) {
      const actual = parsed.properties?.[property];
      const r = compareValue(expected, actual);
      if (!r.ok) failures.push({ property, expected, actual: actual ?? null, reason: r.reason });
    }
  }
  failures.sort((x, y) => String(x.property ?? "").localeCompare(String(y.property ?? "")));
  return { path: entry.path, ok: failures.length === 0, failures };
}

// A path read returns only one of two same-name siblings, so count them through the parent's child list.
export function countNamedChildren(parsedParent, name) {
  if (!parsedParent) return 0;
  const want = `${parsedParent.path}.${name}`;
  return (parsedParent.children?.immediateChildren ?? []).filter((c) => c.path === want).length;
}

const byPath = (x, y) => x.path.localeCompare(y.path);
const isObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
const isText = (v) => typeof v === "string" && v.length > 0;

// What is wrong with a manifest's shape, one readable line per problem; empty when checkManifest can use it.
// fixture-check exits 2 on any of these before reading Studio, so a broken manifest never looks like a broken place.
export function manifestProblems(manifest) {
  if (!isObject(manifest)) return ["the manifest must be a JSON object"];
  const problems = [];
  const m = manifest.marker;
  if (!isObject(m)) problems.push("marker: missing or not an object");
  else {
    if (!isText(m.path)) problems.push("marker.path: missing");
    if (!isText(m.className)) problems.push("marker.className: missing");
    if (typeof m.value !== "string") problems.push("marker.value: missing or not a string");
  }
  if (!Array.isArray(manifest.instances)) problems.push("instances: missing or not a list");
  else {
    const seen = new Map();
    manifest.instances.forEach((e, i) => {
      if (!isObject(e)) {
        problems.push(`instances[${i}]: not an object`);
        return;
      }
      if (!isText(e.path)) problems.push(`instances[${i}].path: missing`);
      else if (seen.has(e.path)) problems.push(`instances[${i}].path: repeats instances[${seen.get(e.path)}]`);
      else seen.set(e.path, i);
      if (!isText(e.className)) problems.push(`instances[${i}].className: missing`);
      if (e.properties !== undefined && !isObject(e.properties)) problems.push(`instances[${i}].properties: not an object`);
      for (const [k, v] of Object.entries(isObject(e.properties) ? e.properties : {})) {
        if (!["number", "string", "boolean"].includes(typeof v)) problems.push(`instances[${i}].properties.${k}: must be a number, string or boolean`);
      }
    });
  }
  if (manifest.duplicates !== undefined) {
    if (!Array.isArray(manifest.duplicates)) problems.push("duplicates: not a list");
    else {
      manifest.duplicates.forEach((d, i) => {
        if (!isObject(d)) {
          problems.push(`duplicates[${i}]: not an object`);
          return;
        }
        if (!isText(d.parent)) problems.push(`duplicates[${i}].parent: missing`);
        if (!isText(d.name)) problems.push(`duplicates[${i}].name: missing`);
        if (!Number.isInteger(d.count) || d.count < 0) problems.push(`duplicates[${i}].count: must be a whole number`);
      });
    }
  }
  return problems;
}

// reads maps each path to its parsed inspect_instance reply (null when unreadable).
export function checkManifest(manifest, reads) {
  const m = manifest.marker;
  const marker = checkInstance({ path: m.path, className: m.className, properties: { Value: m.value } }, reads[m.path] ?? null);
  const instances = manifest.instances.map((e) => checkInstance(e, reads[e.path] ?? null)).sort(byPath);
  const duplicates = (manifest.duplicates ?? [])
    .map((d) => {
      const actual = countNamedChildren(reads[d.parent] ?? null, d.name);
      return { parent: d.parent, name: d.name, expected: d.count, actual, ok: actual === d.count };
    })
    .sort((x, y) => x.parent.localeCompare(y.parent) || x.name.localeCompare(y.name));
  const ok = marker.ok && instances.every((i) => i.ok) && duplicates.every((d) => d.ok);
  return { ok, marker, instances, duplicates };
}

// a, b: path → uniqueId maps from two fixture-check reports (decision 0001 rule 7: do ids survive a reload?).
export function compareIds(a, b) {
  const same = [];
  const changed = [];
  const missing = [];
  for (const path of [...new Set([...Object.keys(a), ...Object.keys(b)])].sort()) {
    if (!(path in a) || !(path in b)) missing.push(path);
    else if (a[path] === b[path]) same.push(path);
    else changed.push({ path, a: a[path], b: b[path] });
  }
  return { same, changed, missing };
}

// Studio's list_roblox_studios reports only the file name; folders are stripped here anyway.
export function isOriginalFixture(fileName) {
  if (!fileName) return false;
  const last = String(fileName).split(/[\\/]/).pop().toLowerCase();
  return last === ORIGINAL_FIXTURE_FILE;
}

// Which kind of Studio window a list_roblox_studios entry is, from its file and persistedToCloud fields:
// "original" (never check or write it), "copy" (fixture-run-<x>.rbxl/.rbxlx), "unsaved" (no file: a new place
// while the fixture is being built) or "other" (anything else, such as the person's own or a cloud place).
export function fixtureWindowKind(fileName, persistedToCloud = false) {
  if (persistedToCloud) return "other";
  if (!fileName) return "unsaved";
  if (isOriginalFixture(fileName)) return "original";
  const last = String(fileName).split(/[\\/]/).pop();
  return /^fixture-run-.+\.rbxlx?$/i.test(last) ? "copy" : "other";
}

// The file a list_roblox_studios entry has open: its `file`, or else its `name` when that is a place file name (Studio
// names a window opened from a file after the file). `file` isn't in the tool's documented fields, so the guard must
// still find the original if the server ever stops sending it.
export function windowFileName(entry) {
  if (entry?.file) return entry.file;
  const name = entry?.name;
  return typeof name === "string" && /\.rbxlx?$/i.test(name) ? name : undefined;
}

// What fixture-check may do with a window: { kind, exit, message }, where exit null means it may read the window.
// A window with no file (a new place while the fixture is being built) is refused unless allowUnsaved, so the guard
// fails closed when it can't tell what is open.
export function windowDecision(entry, { allowUnsaved = false } = {}) {
  const kind = fixtureWindowKind(windowFileName(entry), entry?.persistedToCloud === true);
  if (kind === "original") return { kind, exit: 3, message: "the original fixture-place.rbxlx is open: open a copy named fixture-run-<x>.rbxlx instead" };
  if (kind === "other") return { kind, exit: 2, message: "this window isn't a fixture copy: open one named fixture-run-<x>.rbxlx" };
  if (kind === "unsaved" && !allowUnsaved) {
    return { kind, exit: 2, message: "this window has no file: open a fixture copy, or pass --allow-unsaved while building the fixture in a new place" };
  }
  return { kind, exit: null, message: null };
}
