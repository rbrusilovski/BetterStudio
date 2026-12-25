// The 2E trial, step by step, in a real Studio that has a fixture copy open. Uploads and publishes nothing.
//   node run.mjs <results folder> <copy name> [step ...]
//   steps: build limits redo waiting playtest plates precision reopen, and by-hand, which only runs when it is named
// Exits with 1, and says why, when a call failed or an edit missed the moment it was meant to land in.
// "reopen" saves the copy to its own local file, closes it and opens it again, so pass the file's path in COPY_PATH.
import { readFileSync, statSync } from "node:fs";
import { basename } from "node:path";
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
const build = (name, y, model = "Edit", hold = false) => s.luau(`${shapes}return buildAll("${name}", ${y}, ${hold})`, { model });
// Every part is there with its 36 triangles.
const whole = (r) => ["editable", "content", "color", "both", "Hull", "Default", "Box"].every((k) => r.value?.[k]?.triangles === 36);
const LONG = 120_000; // Studio has no such limit itself: a slow PC should still finish and be timed.
const problems = [];
const wrong = (text) => problems.push(text);
// Asks until the answer is good, for a slow PC.
async function until(ask, good, ms = 60_000) {
  const end = Date.now() + ms;
  for (;;) {
    const r = await ask();
    if (good(r) || Date.now() > end) return r;
    await sleep(500);
  }
}
const PLATES = [[3.5, 76, 92], [3.5, 73, 60]];
const FRONT = (y) => [[0, y + 2, 65], [0, y, -20]];

// Each step writes into `out` as it goes, so a step that stops early keeps what it had.
const steps = {
  async build(out) {
    out.probe = await s.luau(probe("_plates.luau") + probe("1-build.luau"));
    out.picture = await s.picture(folder, "1-build", "Edit", [0, 74, 100], [3.5, 66, 60]);
    out.picture_lit = await s.picture(folder, "1-build-lit", "Edit", ...PLATES);
  },

  async limits(out) {
    Object.assign(out, { meshes: {}, payload: {} });
    const cases = { "2,000 triangles": [2000], "20,000 triangles": [20000], "30,000 vertices": [10000, { shared: false }], "30,003 vertices": [10001, { shared: false }], "20,000 loose triangles": [20000, { shared: false }], "20,001 triangles": [20001], "60,001 vertices": [20000, { shared: false, extraVertices: 1 }] };
    for (const [name, args] of Object.entries(cases)) out.meshes[name] = await s.luau(probe("2-limits.luau"), { data: sheet(...args), timeoutMs: LONG });
    for (const mb of [3, 12]) out.payload[`${mb} MB`] = await s.luau("return json({ length = #DATA })", { data: "A".repeat(mb * 1048576) });
    // 16 MB got no answer within 15 s on macOS. Its own connection, so a hang can't touch the other steps.
    const other = await Studio.open(copy);
    const r = await other.tool("execute_luau", { studio_id: other.id, datamodel_type: "Edit", code: `return #[====[${"A".repeat(16 * 1048576)}]====]` }, 15_000);
    out.payload["16 MB"] = { ms: Math.round(r.ms), value: r.text, error: r.error?.message };
    await other.close();
    out.studio_still_answers = (await s.luau("return json(true)")).value === true;
  },

  // Prepared in one call, added in the next, then one undo and one redo: is everything back?
  async redo(out) {
    out.prepare = await build("Redo", 220, "Edit", true);
    out.add = await s.luau(`${shapes}return addHeld()`);
    out.before = await look("Redo");
    out.undo_redo = await s.luau(`
      local function there() return workspace:FindFirstChild("Redo") ~= nil end
      local r = { before = there() }
      ChangeHistoryService:Undo() r.after_undo = there()
      ChangeHistoryService:Redo() r.after_redo = there()
      return json(r)`);
    out.after = await look("Redo");
    out.same_after_redo = out.after.value !== undefined && JSON.stringify(out.before.value) === JSON.stringify(out.after.value);
    const u = out.undo_redo.value;
    if (!u?.before || u.after_undo || !u.after_redo) wrong("redo: the model wasn't there, then gone, then back");
    if (!whole(out.before) || !out.same_after_redo) wrong("redo: the model wasn't whole, or came back different");
    out.picture = await s.picture(folder, "3-after-redo", "Edit", ...FRONT(220));
  },

  async waiting(out) {
    out.content = await s.luau(probe("3-content.luau"));
    const data = sheet(4000);
    const clean = `for _, n in { "Waiting_early", "Waiting_late", "Waiting_prepare" } do local m = workspace:FindFirstChild(n) if m then m:Destroy() end end
      workspace.FixtureLab.RoundTrip.Transparency = 0 shared.Trial2E, shared.began, shared.ended, shared.release = nil, nil, nil, nil return json(true)`;
    // An edit by another agent. With `hold` its call stays open until the undo steps have been looked at.
    const edit = (hold) =>
      s.luau(`workspace.FixtureLab.RoundTrip.Transparency = 0.5 local t = os.clock() ${hold ? "while not shared.release and os.clock() - t < 25 do task.wait(0.05) end" : ""} return json({ t = t })`, { timeoutMs: LONG });
    const add = () => s.luau(probe("3-add.luau"));
    const undo = (mode) => s.luau(`local NAME, N = "Waiting_${mode}", 2\n${probe("3-undo-steps.luau")}`);
    const cases = ["early", "late", "prepare"].flatMap((mode) => ["none", "ends first", "ends last"].map((other) => [mode, other]));
    cases.push(["prepare", "starts between the calls, ends last"]);
    for (const [mode, other] of cases) {
      const name = `${mode}, other edit: ${other}`;
      await s.luau(clean);
      const building = s.luau(`local MODE = "${mode}"\n${probe("3-waiting.luau")}`, { data, timeoutMs: LONG });
      const row = {};
      let pending;
      if (other.startsWith("ends")) {
        await sleep(300);
        pending = edit(other === "ends last");
      }
      row.build = await building;
      if (other.startsWith("starts")) {
        pending = edit(true);
        await sleep(300);
      }
      if (other === "ends first") await pending;
      if (mode === "prepare") {
        row.add = await add();
        if (row.add.value?.whole.waited !== false || !row.add.value.read_back) wrong(`${name}: the add waited or was refused`);
      }
      row.undo = await undo(mode);
      await s.luau("shared.release = true return json(true)");
      if (pending) {
        row.other = await pending;
        const [from, to, t] = [row.build.value?.start.t, row.build.value?.after_wait.t, row.other.value?.t];
        row.landed_during_the_wait = t > from && t < to;
        if (other.startsWith("ends") && !row.landed_during_the_wait) wrong(`${name}: the other edit missed the wait, so this row says nothing`);
      }
      // A later count of the model that was added. It may wait and changes nothing.
      if (mode === "prepare")
        row.count_later = await s.luau(`local m = workspace.Waiting_prepare.Second.MeshContent local info, back = timed(function() return AssetService:CreateEditableMeshAsync(m) end) info.triangles = back and #back:GetFaces() return json(info)`);
      out[name] = row;
    }

    // What makes the add stop, and is the place unchanged then?
    const count = `local n = #workspace:GetDescendants()`;
    const spoil = {
      "nothing was prepared": "shared.Trial2E = nil",
      "the name is taken": `local f = Instance.new("Folder") f.Name = "Waiting_prepare" f.Parent = workspace`,
      "a script was put in": `Instance.new("Script").Parent = shared.Trial2E.model.Second`,
      "a part was swapped for one with its name": `local m = shared.Trial2E.model m.First:Destroy() local p = Instance.new("Part") p.Name = "First" p.Parent = m`,
      // A copy of the same mesh: same size and triangle count, so only the content itself can tell.
      "another mesh was put in": `local k = shared.Trial2E local e = AssetService:CreateEditableMeshAsync(k.mesh) local r, c = AssetService:CreateDataModelContentAsync(Content.fromObject(e)) local p = AssetService:CreateMeshPartAsync(c, { CollisionFidelity = Enum.CollisionFidelity.Box }) k.second:ApplyMesh(p) k.second.Size = k.size`,
    };
    out.add_refused = {};
    for (const [why, code] of Object.entries(spoil)) {
      await s.luau(clean);
      await s.luau(`local MODE = "prepare"\n${probe("3-waiting.luau")}`, { data: sheet(200), timeoutMs: LONG });
      await s.luau(`${code} return json(true)`);
      const before = (await s.luau(`${count} return json(n)`)).value;
      const answer = (await add()).value;
      out.add_refused[why] = { refused: answer?.refused, place_unchanged: before === (await s.luau(`${count} return json(n)`)).value };
      if (!answer?.refused || !out.add_refused[why].place_unchanged) wrong(`add with "${why}" wasn't refused cleanly`);
    }

    // Calls cut off while they wait: the client gives up (and says so to the server), or the server this script
    // started is killed. "began" and "ended" are set by the call itself. "plain" only waits a second.
    const state = `local k = shared.Trial2E return json({ began = shared.began == true, ended = shared.ended == true, in_place = workspace:FindFirstChild("Waiting_late") ~= nil or workspace:FindFirstChild("Waiting_prepare") ~= nil, prepared = k ~= nil, added = k ~= nil and k.added == true })`;
    const body = (mode) =>
      mode === "plain" ? "shared.began = true task.wait(1) shared.ended = true return json(true)"
      : `shared.began = true local MODE = "${mode}"\n${probe("3-waiting.luau").replace("return json(out)", "shared.ended = true return json(out)")}`;
    out.cut_off = {};
    for (const mode of ["plain", "late", "prepare"])
      for (const how of ["client gives up", "server killed"]) {
        await s.luau(clean);
        const other = await Studio.open(copy);
        const call = other.luau(body(mode), { data, timeoutMs: how === "client gives up" ? 300 : LONG });
        if (how === "server killed") {
          await sleep(300);
          process.kill(other.conn.transport.pid, "SIGKILL");
        }
        const row = { call: await call, right_after: (await s.luau(state)).value };
        if (!row.right_after?.began || row.right_after.ended) wrong(`${mode}, ${how}: it wasn't cut off during the wait, so this row says nothing`);
        // Long enough for the whole build, however slow the PC: four times what it took uninterrupted.
        await sleep(4000 + 4 * out["late, other edit: none"].build.ms);
        row.later = (await s.luau(state)).value;
        await other.close();
        out.cut_off[`${mode}, ${how}`] = row;
      }

    // The add's own answer is lost: its server is killed right after it is sent. What prepare kept says whether it ran.
    await s.luau(clean);
    await s.luau(`local MODE = "prepare"\n${probe("3-waiting.luau")}`, { data: sheet(200), timeoutMs: LONG });
    const lost = await Studio.open(copy);
    const call = lost.luau(probe("3-add.luau"));
    await sleep(10);
    process.kill(lost.conn.transport.pid, "SIGKILL");
    out.add_answer_lost = { call: await call };
    await sleep(1000);
    out.add_answer_lost.later = (await s.luau(state)).value;
    await lost.close();
    await s.luau(clean);
  },

  // A person's edit during a 20,000-triangle build, then Undo and Redo from Studio's menu. Say where the keys are
  // pressed and by whom in the pull request. On a fast PC the wait is about 14 s.
  async "by-hand"(out) {
    const data = sheet(20000, { shared: false });
    const copies = `local n = 0 for _, x in workspace.FixtureLab:GetChildren() do if x.Name == "Awkward" then n += 1 end end`;
    for (const mode of ["early", "late", "prepare"]) {
      await s.luau(`for _, n in { "Waiting_early", "Waiting_late", "Waiting_prepare" } do local m = workspace:FindFirstChild(n) if m then m:Destroy() end end
        for i, x in workspace.FixtureLab:GetChildren() do if x.Name == "Awkward" and x ~= workspace.FixtureLab.Awkward then x:Destroy() end end
        game:GetService("Selection"):Set({ workspace.FixtureLab.Awkward }) shared.Hand = {}
        shared.HandSeen = workspace.FixtureLab.ChildAdded:Connect(function(x) table.insert(shared.Hand, { name = x.Name, t = os.clock() }) end) return json(true)`);
      console.log(`${mode}: press Edit > Duplicate in Studio now, once`);
      const row = { build: await s.luau(`local MODE = "${mode}"\n${probe("3-waiting.luau")}`, { data, timeoutMs: LONG }) };
      if (mode === "prepare") row.add = await s.luau(probe("3-add.luau"));
      row.by_hand = (await s.luau("shared.HandSeen:Disconnect() return json(shared.Hand)")).value;
      const [from, to] = [row.build.value?.start.t, row.build.value?.after_wait.t];
      row.landed_during_the_wait = row.by_hand?.length === 1 && row.by_hand[0].t > from && row.by_hand[0].t < to;
      if (!row.landed_during_the_wait) wrong(`by hand, ${mode}: Duplicate wasn't pressed once during the wait, so this row says nothing`);
      row.undo_from_newest = await s.luau(`
        local function look() ${copies} local can, step = ChangeHistoryService:GetCanUndo() return { copies_of_Awkward = n, model_there = workspace:FindFirstChild("Waiting_${mode}") ~= nil, next_undo = can and step or false } end
        local r = { look() } for _ = 1, 3 do if ChangeHistoryService:GetCanUndo() then ChangeHistoryService:Undo() end table.insert(r, look()) end
        for _ = 1, 3 do ChangeHistoryService:Redo() end return json(r)`);
      out[mode] = row;
    }
    // Menu undo and redo of a prepared build. The events are watched, because any call in between empties Redo.
    await build("Menu", 260, "Edit", true);
    await s.luau(`${shapes}return addHeld()`);
    const before = await look("Menu");
    await s.luau(`shared.Hand = {} local function on(what) return function(step) table.insert(shared.Hand, { what = what, step = step, model_there = workspace:FindFirstChild("Menu") ~= nil }) end end
      shared.HandSeen = { ChangeHistoryService.OnUndo:Connect(on("undo")), ChangeHistoryService.OnRedo:Connect(on("redo")) } return json(true)`);
    console.log("menu: press Edit > Undo and then Edit > Redo in Studio now, once each, within 30 s");
    await sleep(30_000);
    out.menu = { events: (await s.luau("for _, c in shared.HandSeen do c:Disconnect() end return json(shared.Hand)")).value };
    const after = await look("Menu");
    out.menu.same_after_redo = after.value !== undefined && JSON.stringify(before.value) === JSON.stringify(after.value);
    const seen = (out.menu.events ?? []).map((e) => `${e.what} ${e.model_there}`).join();
    if (seen !== "undo false,redo true" || !whole(before) || !out.menu.same_after_redo) wrong("by hand, menu: one Undo and one Redo didn't take the model away and bring it back whole");
  },

  async playtest(out) {
    out.build = await build("Kept", 100);
    out.edit = await look("Kept");
    out.picture_edit = await s.picture(folder, "4-edit", "Edit", ...FRONT(100));
    out.start = (await s.play(true)).text;
    try {
      for (const model of ["Server", "Client"]) await until(() => s.luau("return json(#workspace:GetChildren())", { model, quiet: true, timeoutMs: 5000 }), (r) => r.value > 0);
      await sleep(3000);
      for (const model of ["Server", "Client"]) out[`built before, ${model}`] = await look("Kept", model);
      out.picture_before = await s.picture(folder, "4-playtest-built-before", "Client", ...FRONT(100));
      out.server_build = await build("ByServer", 140, "Server");
      await sleep(1500);
      out["built by the server, Client"] = await look("ByServer", "Client");
      out.picture_server = await s.picture(folder, "4-playtest-built-by-server", "Client", ...FRONT(140));
      out.client_build = await build("ByClient", 180, "Client");
      out["built by the client, Client"] = await look("ByClient", "Client");
      await sleep(1000);
      out.picture_client = await s.picture(folder, "4-playtest-built-by-client", "Client", ...FRONT(180));
      out["built by the client, Server"] = await look("ByClient", "Server");
    } finally {
      out.stop = (await s.play(false)).text;
    }
    // A call sent too soon after the stop is never answered.
    await sleep(3000);
    await until(() => s.luau("return json(true)", { quiet: true, timeoutMs: 5000 }), (r) => r.value === true);
    out.edit_after = await look("Kept");
  },

  // A playtest of its own: the player's side has little memory for meshes and images, and playtest's fill it.
  async plates(out) {
    out.memory_edit = await s.luau(probe("4-memory.luau"));
    out.start = (await s.play(true)).text;
    try {
      await until(() => s.luau("return json(#workspace:GetChildren())", { model: "Client", quiet: true, timeoutMs: 5000 }), (r) => r.value > 0);
      await sleep(3000);
      out.memory_client = await s.luau(probe("4-memory.luau"), { model: "Client" });
      out.plates = await s.luau(probe("_plates.luau") + probe("4-plates-by-client.luau"), { model: "Client" });
      // Studio draws more detail as a playtest goes on. After 2 s only color showed here, after 20 s every map did.
      await sleep(40_000);
      out.picture = await s.picture(folder, "4-playtest-plates-by-client", "Client", ...PLATES.map(([x, y, z]) => [x, y + 340, z]));
    } finally {
      out.stop = (await s.play(false)).text;
    }
    await sleep(3000);
    await until(() => s.luau("return json(true)", { quiet: true, timeoutMs: 5000 }), (r) => r.value === true);
  },

  async precision(out) {
    Object.assign(out, await s.luau(probe("7-precision.luau")));
  },

  async reopen(out) {
    // Checked first, so no other file is ever read or opened.
    const path = process.env.COPY_PATH ?? "";
    if (basename(path) !== `${copy}.rbxlx`) throw new Error(`set COPY_PATH to the full path of ${copy}.rbxlx`);
    if (!readFileSync(path, "utf8").includes("BetterStudioFixture")) throw new Error("COPY_PATH isn't a copy of the fixture place");
    out.build = await build("Kept", 100);
    out.before = await look("Kept");
    if (!whole(out.before)) throw new Error("the model wasn't whole before the save");
    const save = await s.save();
    out.save = save.status;
    if (save.status !== "Saved") throw new Error("Studio didn't save, so nothing after this would mean anything");
    const id = (file) => ((f) => `${f.dev} ${f.ino}`)(statSync(file, { bigint: true }));
    if (!save.file || id(save.file) !== id(path)) throw new Error("COPY_PATH is another file than the one that is open");
    // Every mesh part and SurfaceAppearance in the copy is one of this trial's: the fixture has none.
    const saved = {};
    for (const [, name, value] of readFileSync(path, "utf8").matchAll(/<Content name="(MeshContent|TextureContent|\w+Map(?:Content)?|EmissiveMask\w*)">\s*(.*?)\s*<\/Content>/gs)) {
      const row = (saved[name] ??= { times: 0, saved_as: [] });
      row.times += 1;
      if (!row.saved_as.includes(value)) row.saved_as.push(value.slice(0, 80));
    }
    out.file = saved;
    out.closed = /"closed":\s*true/.test((await s.tool("close_place", { studio_id: s.id }, 70_000)).text ?? "");
    if (!out.closed) throw new Error("Studio didn't close the place, so nothing was reopened");
    // The window's id can change some seconds after the close, so list again until an open works. Only a window with
    // nothing open can take it, so somebody's own place is never touched. A window that
    // is still loading one may have no name yet either; what its state says then isn't recorded.
    // A window with the copy's name counts only after this step asked for it, so the one just closed never does.
    let windows = [];
    let asked = false;
    out.opened = await until(async () => {
      windows = await s.list();
      if (windows.some((x) => x.name === `${copy}.rbxlx`)) return asked;
      const start = windows.find((x) => x.name === null && x.state === "Place is not open");
      if (!start) return false;
      asked = true;
      return /"opened":\s*true/.test((await s.tool("open_place", { studio_id: start.id, file_path: path })).text ?? "");
    }, Boolean);
    if (!out.opened) {
      const states = windows.map((x) => (x.name === `${copy}.rbxlx` ? "the copy, still open" : x.name === null ? x.state : "another place"));
      throw new Error(`the copy didn't open again. Studio's windows say: ${JSON.stringify(states)}. Open it by hand and look at Kept`);
    }
    await sleep(3000);
    await s.find();
    await until(() => s.luau("return json(true)", { quiet: true, timeoutMs: 5000 }), (r) => r.value === true);
    await s.guard();
    out.after = await look("Kept");
    out.picture = await s.picture(folder, "6-reopened", "Edit", ...FRONT(100));
  },
};

const all = Object.keys(steps).filter((name) => name !== "by-hand");
for (const name of picked.length ? picked : all) {
  if (!steps[name]) throw new Error(`no step is called ${name}`);
  const t = Date.now();
  const about = (await s.luau(`return json({ studio = version(), place = game.Name })`)).value;
  s.failures.length = problems.length = 0;
  const result = {};
  try {
    await steps[name](result);
  } catch (e) {
    wrong(`the step stopped: ${e.message}`);
  }
  for (const f of s.failures) wrong(`a call failed: ${f}`);
  report(folder, `${name}.json`, { step: name, ...about, os: process.platform, date: new Date().toISOString(), problems: [...problems], result });
  console.log(`${name}: ${Math.round((Date.now() - t) / 1000)} s${problems.length ? `, WITH PROBLEMS\n  ${problems.join("\n  ")}` : ""}`);
  if (problems.length) process.exitCode = 1;
}
await s.close();
