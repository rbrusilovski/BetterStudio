// Phase 3.5: playtest probe. get_studio_state -> start_stop_play(start) -> wait for play ->
// get_console_output -> screen_capture -> start_stop_play(stop) -> get_studio_state.
// Always tries to stop play before exiting, so Studio is left in Edit mode.
// Usage: node playtest.mjs [--out playtest-probe.json]
import { connect, call, pickStudio, saveEvidence, nowIso, round, tryJson } from "./lib.mjs";

const outIdx = process.argv.indexOf("--out");
const out = outIdx > 0 ? process.argv[outIdx + 1] : "playtest-probe.json";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Summarise a tool result without dumping image bytes into the evidence file.
function view(r) {
  const content = (r.raw?.content ?? []).map((c) =>
    c.type === "image" ? { type: "image", mimeType: c.mimeType, base64Length: c.data?.length ?? 0 } : c.type === "text" ? { type: "text", length: c.text.length } : { type: c.type },
  );
  return { ok: r.ok, isError: r.isError, ms: round(r.ms), text: r.text ?? null, parsed: tryJson(r.text ?? ""), content, error: r.error ?? null };
}

const result = { script: "playtest", startedAt: nowIso(), steps: [] };
let exitCode = 0;
let conn;
let sid;
let started = false;
const step = (name, r) => {
  const v = { step: name, at: nowIso(), ...view(r) };
  result.steps.push(v);
  console.log(`${v.at} ${name}: ok=${v.ok} ms=${v.ms} ${String(v.text ?? v.error?.message ?? "").slice(0, 160).replace(/\n/g, " ")}`);
  return v;
};
try {
  conn = await connect();
  const { studio } = await pickStudio(conn.client);
  if (!studio) throw Object.assign(new Error("no Studio instance found"), { code: "NO_STUDIO" });
  sid = studio.id;
  result.studioId = sid;

  step("get_studio_state (before)", await call(conn.client, "get_studio_state", { studio_id: sid }));
  const s = step("start_stop_play (start)", await call(conn.client, "start_stop_play", { studio_id: sid, is_start: true }));
  started = s.ok;

  // Poll until the state text no longer looks like edit-only, up to 20 s.
  const t0 = performance.now();
  let playSeen = null;
  while (performance.now() - t0 < 20_000) {
    const st = await call(conn.client, "get_studio_state", { studio_id: sid });
    if (/play|run|server|client/i.test(st.text ?? "") && !/^\s*edit\s*$/i.test(st.text ?? "")) {
      playSeen = step("get_studio_state (during)", st);
      break;
    }
    await sleep(1000);
  }
  result.waitForPlayMs = round(performance.now() - t0);
  if (!playSeen) step("get_studio_state (during, last poll)", await call(conn.client, "get_studio_state", { studio_id: sid }));
  await sleep(2000); // let scripts print something
  step("get_console_output", await call(conn.client, "get_console_output", { studio_id: sid }));
  const cap = step("screen_capture", await call(conn.client, "screen_capture", { studio_id: sid, capture_id: "ScreenCapture_0_2_playtest" }));
  result.captureNonEmpty = cap.content.some((c) => (c.type === "image" && c.base64Length > 0)) || (cap.ok && (cap.text ?? "").length > 0);
} catch (e) {
  result.error = { name: e.name, code: e.code ?? null, message: e.message };
  exitCode = 1;
} finally {
  if (conn && sid) {
    if (started) step("start_stop_play (stop)", await call(conn.client, "start_stop_play", { studio_id: sid, is_start: false }));
    await sleep(2000);
    step("get_studio_state (after)", await call(conn.client, "get_studio_state", { studio_id: sid }));
  }
  await conn?.close();
}
result.finishedAt = nowIso();
result.exitCode = exitCode;
saveEvidence(out, result);
console.log(`exit ${exitCode}, saved evidence/${out}`);
process.exit(exitCode);
