// Phase 3.4 cases C, D, E, F: how does the bridge fail?
// Usage: node failures.mjs <C|D|E|F|S|all>   (S = case B follow-up, run only after case B; "all" is C-F)
// Cases A and B (MCP server off, Studio quit) are run with preflight.mjs / roundtrip.mjs
// and --out failures/<case>.json while Rik changes Studio's state.
import { connect, call, pickStudio, saveEvidence, nowIso, round, tryJson, classify, DEFAULT_TIMEOUT_MS } from "./lib.mjs";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { EVIDENCE } from "./lib.mjs";

const which = (process.argv[2] ?? "all").toUpperCase();
const conn = await connect();
const { studio } = await pickStudio(conn.client);
const SID = studio.id;
const inspect = (path, sid = SID) => call(conn.client, "inspect_instance", { studio_id: sid, path });
const luau = (code, sid = SID) => call(conn.client, "execute_luau", { studio_id: sid, datamodel_type: "Edit", code });
const view = (r) => ({ classification: classify(r), ok: r.ok, isError: r.isError, ms: round(r.ms), text: r.text ?? null, parsed: tryJson(r.text ?? ""), error: r.error ?? null, timedOut: r.error?.code === "TIMEOUT" });

async function runCase(id, title, fn) {
  const t0 = performance.now();
  const record = { case: id, title, startedAt: nowIso(), studioId: SID, timeoutMs: DEFAULT_TIMEOUT_MS };
  try {
    Object.assign(record, await fn());
  } catch (e) {
    record.thrown = { name: e.name, code: e.code ?? null, message: e.message };
  }
  record.totalMs = round(performance.now() - t0);
  record.withinTimeout = record.totalMs <= DEFAULT_TIMEOUT_MS;
  record.finishedAt = nowIso();
  const p = saveEvidence(`failures/${id}.json`, record);
  console.log(`${id}: errorSeen=${record.errorSeen} exitCode=${record.exitCode} totalMs=${record.totalMs} -> ${p}`);
}

const cases = {
  C: () =>
    runCase("C-unknown-studio-id", "A made-up studio_id", async () => {
      const fake = "00000000-0000-0000-0000-000000000000";
      const i = view(await inspect("Workspace.Baseplate", fake));
      const l = view(await luau("return 1", fake));
      const s = view(await call(conn.client, "get_studio_state", { studio_id: fake }));
      return { fakeStudioId: fake, inspect_instance: i, execute_luau: l, get_studio_state: s, errorSeen: !i.ok && !l.ok && !s.ok, exitCode: 4 };
    }),
  D: () =>
    runCase("D-missing-instance-path", "An instance path that doesn't exist", async () => {
      const path = "Workspace.DoesNotExist_0_2_Spike";
      const i = view(await inspect(path));
      const t = view(await call(conn.client, "search_game_tree", { studio_id: SID, datamodel_type: "Edit", path }));
      const l = view(await luau(`workspace.DoesNotExist_0_2_Spike.Transparency = 0.5`));
      return { path, inspect_instance: i, search_game_tree: t, execute_luau_write: l, errorSeen: !i.ok || !l.ok || !t.ok || i.parsed == null, exitCode: 5 };
    }),
  E: () =>
    runCase("E-missing-property", "A property name that doesn't exist", async () => {
      const prop = "NotARealProperty";
      const i = view(await inspect("Workspace.Baseplate"));
      const present = i.parsed?.properties ? prop in i.parsed.properties : null;
      const lw = view(await luau(`workspace.Baseplate.${prop} = 1`));
      const lr = view(await luau(`return workspace.Baseplate.${prop}`));
      // Drop the full property dump from the saved inspect result; only presence matters here.
      return { property: prop, inspect_instance: { ok: i.ok, ms: i.ms, propertyPresent: present, propertyCount: i.parsed ? Object.keys(i.parsed.properties ?? {}).length : null }, execute_luau_write: lw, execute_luau_read: lr, errorSeen: !lw.ok && !lr.ok, exitCode: 6 };
    }),
  F: () =>
    runCase("F-partial-failure", "Luau that errors halfway through a two-step change", async () => {
      const baseline = tryJson(readFileSync(join(EVIDENCE, "read-baseplate-run1.json"), "utf8")).parsed.properties;
      const before = view(await inspect("Workspace.Baseplate"));
      const code = `workspace.Baseplate.Transparency = 0.5\nerror("deliberate failure between step 1 and step 2")\nworkspace.Baseplate.Reflectance = 0.5`;
      const l = view(await luau(code));
      const after = tryJson((await inspect("Workspace.Baseplate")).text).properties;
      const partial = { transparencyAfter: after.Transparency, reflectanceAfter: after.Reflectance, step1Applied: after.Transparency === 0.5, step2Applied: after.Reflectance === 0.5 };
      const restore = view(await luau(`workspace.Baseplate.Transparency = ${baseline.Transparency}\nworkspace.Baseplate.Reflectance = ${baseline.Reflectance}\nreturn "restored"`));
      const restoredProps = tryJson((await inspect("Workspace.Baseplate")).text).properties;
      const diffs = Object.keys({ ...baseline, ...restoredProps }).filter((k) => JSON.stringify(baseline[k]) !== JSON.stringify(restoredProps[k]));
      const ws = tryJson((await call(conn.client, "search_game_tree", { studio_id: SID, datamodel_type: "Edit", path: "Workspace", max_depth: 2 })).text);
      return {
        luau: code,
        beforeTransparency: before.parsed?.properties?.Transparency,
        execute_luau: l,
        partial,
        reportedWhichStepsRan: /step|Reflectance|Transparency/.test(l.text ?? "") ? "error text only; see execute_luau.text" : "no",
        restore,
        baselineCompare: { against: "evidence/read-baseplate-run1.json", differingProperties: diffs, identical: diffs.length === 0 },
        workspaceAfter: Array.isArray(ws) ? ws.map((n) => n.fullPath) : ws,
        errorSeen: !l.ok || /error/i.test(l.text ?? ""),
        exitCode: 7,
      };
    }),
  // Case B follow-up: call tools with the studio_id of a Studio that was quit, and compare the
  // reply with case C's (a made-up id). Run only after case B; OLD_STUDIO_ID names the closed one.
  S: () =>
    runCase("B-followup-stale-studio-id", "The studio_id of a Studio that was quit and reopened", async () => {
      const old = process.env.OLD_STUDIO_ID ?? "5f128d87-096c-46e9-a198-ce9c62711b1b";
      const i = view(await inspect("Workspace.Baseplate", old));
      const l = view(await luau("return 1", old));
      const s = view(await call(conn.client, "get_studio_state", { studio_id: old }));
      const c = tryJson(readFileSync(join(EVIDENCE, "failures/C-unknown-studio-id.json"), "utf8"));
      const sameAsC = {
        inspect_instance: i.text === c.inspect_instance.text && i.isError === c.inspect_instance.isError,
        execute_luau: l.text === c.execute_luau.text && l.isError === c.execute_luau.isError,
        get_studio_state: s.text === c.get_studio_state.text && s.isError === c.get_studio_state.isError,
      };
      return { staleStudioId: old, currentStudioId: SID, inspect_instance: i, execute_luau: l, get_studio_state: s, sameReplyAsCaseC: sameAsC, distinguishableFromMadeUpId: !Object.values(sameAsC).every(Boolean), errorSeen: !i.ok && !l.ok && !s.ok, exitCode: 8 };
    }),
};

for (const k of which === "ALL" ? ["C", "D", "E", "F"] : [which]) await cases[k]();
await conn.close();
