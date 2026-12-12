// Phase 3.4 cases A and B: poll the bridge while Rik changes Studio's state.
// Every INTERVAL_S seconds it (1) starts a fresh StudioMCP process and lists studios, and
// (2) reuses one long-lived connection to list studios and read the Baseplate. Each tick is
// classified, and state changes are logged, so the saved file shows the failure and the recovery.
// Usage: node watch.mjs <case-name> [seconds=180] [interval=3]
import { connect, call, saveEvidence, nowIso, round, tryJson, classify, withTimeout, parseStudios } from "./lib.mjs";

const name = process.argv[2] ?? "watch";
const SECONDS = Number(process.argv[3] ?? 180);
const INTERVAL_S = Number(process.argv[4] ?? 3);

const ticks = [];
const transitions = [];
let last = null;
let longConn = null;

async function freshProbe() {
  let c;
  const t0 = performance.now();
  try {
    c = await connect({ timeoutMs: 10_000 });
    const r = await call(c.client, "list_roblox_studios", {}, { timeoutMs: 10_000 });
    const list = parseStudios(r.text);
    return { ms: round(performance.now() - t0), classification: Array.isArray(list) && list.length === 0 ? { code: "NO_STUDIO_INSTANCES", spec23: "not connected" } : classify(r), studios: Array.isArray(list) ? list.map((s) => ({ id: s.id, name: s.name, mode: s.mode })) : null, text: Array.isArray(list) ? undefined : r.text, error: r.error ?? null };
  } catch (e) {
    const err = { name: e.name, code: e.code ?? null, message: e.message };
    return { ms: round(performance.now() - t0), classification: classify({ error: err }), error: err };
  } finally {
    await c?.close();
  }
}

async function longProbe() {
  try {
    if (!longConn) longConn = await connect({ timeoutMs: 10_000 });
  } catch (e) {
    longConn = null;
    const err = { name: e.name, code: e.code ?? null, message: e.message };
    return { reconnected: false, classification: classify({ error: err }), error: err };
  }
  const r = await call(longConn.client, "list_roblox_studios", {}, { timeoutMs: 10_000 });
  const list = parseStudios(r.text);
  const out = { listMs: round(r.ms), studios: Array.isArray(list) ? list.map((s) => ({ id: s.id, name: s.name, mode: s.mode })) : null, listClassification: Array.isArray(list) && list.length === 0 ? { code: "NO_STUDIO_INSTANCES", spec23: "not connected" } : classify(r), listText: Array.isArray(list) ? undefined : r.text, listError: r.error ?? null };
  const sid = Array.isArray(list) && list[0]?.id;
  if (sid) {
    const i = await call(longConn.client, "inspect_instance", { studio_id: sid, path: "Workspace.Baseplate" }, { timeoutMs: 10_000 });
    const p = tryJson(i.text ?? "");
    out.inspect = { ms: round(i.ms), classification: classify(i), transparency: p?.properties?.Transparency, uniqueId: p?.uniqueId ?? null, text: p ? undefined : i.text };
  }
  if (r.error) {
    // The long-lived transport died; drop it so the next tick reconnects.
    await longConn.close();
    longConn = null;
    out.droppedLongConnection = true;
  }
  return out;
}

console.log(`watching for ${SECONDS}s, every ${INTERVAL_S}s; saving evidence/failures/${name}.json`);
const end = Date.now() + SECONDS * 1000;
while (Date.now() < end) {
  const t = nowIso();
  const [fresh, long] = await Promise.all([withTimeout(freshProbe(), 25_000, "fresh probe").catch((e) => ({ classification: { code: "TIMEOUT" }, error: { message: e.message } })), withTimeout(longProbe(), 25_000, "long probe").catch((e) => ({ listClassification: { code: "TIMEOUT" }, error: { message: e.message } }))]);
  const key = `${fresh.classification?.code}|${long.listClassification?.code ?? long.classification?.code}|${long.inspect?.classification?.code ?? "-"}|${(fresh.studios ?? []).map((s) => s.id).join(",")}`;
  ticks.push({ t, fresh, long });
  if (key !== last) {
    transitions.push({ t, key });
    console.log(`${t}  fresh=${fresh.classification?.code}  long=${long.listClassification?.code ?? long.classification?.code}  inspect=${long.inspect?.classification?.code ?? "-"}  studios=${JSON.stringify(fresh.studios ?? fresh.text ?? fresh.error?.message)}`);
    last = key;
  }
  saveEvidence(`failures/${name}.json`, { case: name, startedAt: ticks[0].t, lastTick: t, intervalS: INTERVAL_S, transitions, ticks });
  await new Promise((r) => setTimeout(r, INTERVAL_S * 1000));
}
await longConn?.close();
console.log("done");
