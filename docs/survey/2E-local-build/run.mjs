// The 2E trial, step by step, in a real Studio that has a fixture copy open. Uploads and publishes nothing.
//   node run.mjs <results folder> <copy name> [step ...]      steps: build limits waiting playtest precision reopen
// "reopen" saves the copy to its own local file, closes it and opens it again, so pass the file's path in COPY_PATH.
import { existsSync, readFileSync } from "node:fs";
import { Studio, probe, report, sleep } from "./lib.mjs";
import { sheet } from "./mesh-data.mjs";

const [folder, copy, ...picked] = process.argv.slice(2);
if (!folder || !/^fixture-run-/.test(copy ?? "")) {
  console.error("usage: node run.mjs <results folder> fixture-run-<x> [step ...]");
  process.exit(2);
}
const s = await Studio.open(copy);
await s.guard();
const shapes = probe("_ushapes.luau");
const look = (name, model = "Edit") => s.luau(`${shapes}return lookAll("${name}")`, { model });
const build = (name, y, model = "Edit") => s.luau(`${shapes}return buildAll("${name}", ${y})`, { model });
const FRONT = (y) => [[0, y + 2, 65], [0, y, -20]];

const steps = {
  async build() {
    const out = { probe: await s.luau(probe("1-build.luau")) };
    out.picture = await s.picture(folder, "1-build", "Edit", [0, 74, 100], [3.5, 66, 60]);
    out.picture_lit = await s.picture(folder, "1-build-lit", "Edit", [3.5, 76, 92], [3.5, 73, 60]);
    return out;
  },

  async limits() {
    const out = { meshes: {}, payload: {} };
    const cases = { "2,000 triangles": [2000], "20,000 triangles": [20000], "30,000 vertices": [10000, { shared: false }], "30,003 vertices": [10001, { shared: false }], "20,000 loose triangles": [20000, { shared: false }], "20,001 triangles": [20001], "60,001 vertices": [20000, { shared: false, extraVertices: 1 }] };
    for (const [name, args] of Object.entries(cases)) out.meshes[name] = await s.luau(probe("2-limits.luau"), { data: sheet(...args) });
    for (const mb of [3, 12]) out.payload[`${mb} MB`] = await s.luau("return json({ length = #DATA })", { data: "A".repeat(mb * 1048576) });
    // 16 MB got no answer on macOS. Its own connection, so a hang can't touch the other steps.
    const other = await Studio.open(copy);
    const r = await other.tool("execute_luau", { studio_id: other.id, datamodel_type: "Edit", code: `return #[====[${"A".repeat(16 * 1048576)}]====]` }, 15_000);
    out.payload["16 MB"] = { ms: Math.round(r.ms), value: r.text, error: r.error?.message };
    await other.close();
    out.studio_still_answers = (await s.luau("return json(true)")).value === true;
    return out;
  },

  async waiting() {
    const out = {};
    const data = sheet(4000);
    for (const mode of ["early", "late", "prepare"])
      for (const other of ["none", "ends first", "ends last"]) {
        await s.luau(`for _, n in { "Waiting_early", "Waiting_late", "Waiting_prepare" } do local m = workspace:FindFirstChild(n) if m then m:Destroy() end end workspace.FixtureLab.RoundTrip.Transparency = 0 return json(true)`);
        const building = s.luau(`local MODE = "${mode}"\n${probe("3-waiting.luau")}`, { data });
        const row = {};
        if (other !== "none") {
          await sleep(300);
          const edit = s.luau(`workspace.FixtureLab.RoundTrip.Transparency = 0.5 local t = os.clock() ${other === "ends last" ? "task.wait(2.5)" : ""} return json({ t = t })`);
          if (other === "ends first") row.other = await edit;
          else row.pending = edit;
        }
        row.build = await building;
        if (mode === "prepare") row.commit = await s.luau(probe("3-commit.luau"));
        row.undo = await s.luau(`local NAME, N = "Waiting_${mode}", 2\n${probe("3-undo-steps.luau")}`);
        if (row.pending) row.other = await row.pending;
        delete row.pending;
        out[`${mode}, other edit: ${other}`] = row;
      }
    await s.luau("workspace.FixtureLab.RoundTrip.Transparency = 0 return json(true)");

    // A build cut off 0.3 s in, while it waits: the client gives up (and says so to the server), or the server this
    // script started is killed. "began" and "ended" are set by the build itself.
    const state = `local m = workspace:FindFirstChild("Waiting_late") return json({ began = shared.began == true, ended = shared.ended == true, in_place = m ~= nil })`;
    const cut = `shared.began = true local MODE = "late"\n${probe("3-waiting.luau").replace("return json(out)", "shared.ended = true return json(out)")}`;
    for (const how of ["client gives up", "server killed"]) {
      await s.luau(`shared.began, shared.ended = nil, nil local m = workspace:FindFirstChild("Waiting_late") if m then m:Destroy() end return json(true)`);
      const other = await Studio.open(copy);
      const call = other.luau(cut, { data, timeoutMs: how === "client gives up" ? 300 : 5000 });
      if (how === "server killed") {
        await sleep(300);
        process.kill(other.conn.transport.pid, "SIGKILL");
      }
      const row = { call: await call, right_after: await s.luau(state) };
      await sleep(2500);
      row.later = await s.luau(state);
      await other.close();
      out[`late build, ${how}`] = row;
    }
    await s.luau(`shared.began, shared.ended, shared.Trial2E = nil, nil, nil return json(true)`);
    return out;
  },

  async playtest() {
    const out = { build: await build("Kept", 100), edit: await look("Kept") };
    out.picture_edit = await s.picture(folder, "4-edit", "Edit", ...FRONT(100));
    out.start = (await s.play(true)).text;
    try {
      await sleep(3000);
      for (const model of ["Server", "Client"]) out[`built before, ${model}`] = await look("Kept", model);
      out.picture_before = await s.picture(folder, "4-playtest-built-before", "Client", ...FRONT(100));
      out.server_build = await build("ByServer", 140, "Server");
      await sleep(1500);
      out["built by the server, Client"] = await look("ByServer", "Client");
      out.picture_server = await s.picture(folder, "4-playtest-built-by-server", "Client", ...FRONT(140));
      out.client_build = await build("ByClient", 180, "Client");
      out["built by the client, Client"] = await look("ByClient", "Client");
      out["built by the client, Server"] = await look("ByClient", "Server");
    } finally {
      out.stop = (await s.play(false)).text;
    }
    await sleep(1500);
    out.edit_after = await look("Kept");
    return out;
  },

  async precision() {
    return s.luau(probe("7-precision.luau"));
  },

  async reopen() {
    const path = process.env.COPY_PATH;
    if (!path || !existsSync(path)) throw new Error("set COPY_PATH to the open copy's file");
    const out = { build: await build("Kept", 100), before: await look("Kept") };
    out.save = await s.save();
    const file = readFileSync(path, "utf8");
    // Every MeshPart in the copy is one of this trial's: the fixture has none.
    const saved = [...file.matchAll(/<Content name="MeshContent">\s*(.*?)\s*<\/Content>/gs)].map((m) => m[1]);
    out.file = { mesh_parts: saved.length, mesh_content_saved_as: [...new Set(saved)] };
    out.close = (await s.tool("close_place", { studio_id: s.id }, 70_000)).text;
    await sleep(2000);
    // Only a window with nothing open can take it, so somebody's own place is never touched.
    const start = (await s.list()).find((x) => x.name === null);
    if (!start) throw new Error("no Studio window is at the start page: open the copy by hand");
    // Only whether it opened: the full answer names this window's id.
    out.opened = /"opened":\s*true/.test((await s.tool("open_place", { studio_id: start.id, file_path: path })).text ?? "");
    await sleep(3000);
    await s.find();
    await s.guard();
    out.after = await look("Kept");
    out.picture = await s.picture(folder, "6-reopened", "Edit", ...FRONT(100));
    return out;
  },
};

for (const name of picked.length ? picked : Object.keys(steps)) {
  const t = Date.now();
  const about = (await s.luau(`return json({ studio = version(), place = game.Name })`)).value;
  const result = await steps[name]();
  report(folder, `${name}.json`, { step: name, ...about, os: process.platform, date: new Date().toISOString(), result });
  console.log(`${name}: ${Math.round((Date.now() - t) / 1000)} s`);
}
await s.close();
