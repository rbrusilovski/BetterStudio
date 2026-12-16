// Shared helpers for the fixture checker, first written for the 0.2 Studio bridge spike.
// Starts Roblox Studio's built-in MCP server (StudioMCP) over stdio and wraps tool calls
// with timing, timeouts and a structured result.

import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
import { writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const HERE = dirname(fileURLToPath(import.meta.url));
// Reports go to a folder outside the repo, so a check never leaves files to commit by mistake. EVIDENCE_DIR
// (optional, resolved against this folder) sends them somewhere else.
export const EVIDENCE = process.env.EVIDENCE_DIR
  ? resolve(HERE, process.env.EVIDENCE_DIR)
  : join(tmpdir(), "betterstudio-fixture-check");
export const STUDIO_MCP =
  process.env.STUDIO_MCP_PATH ?? "/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP";
export const DEFAULT_TIMEOUT_MS = 30_000;

export function nowIso() {
  return new Date().toISOString();
}

export function saveEvidence(relPath, data) {
  const p = join(EVIDENCE, relPath);
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, JSON.stringify(data, null, 2) + "\n");
  return p;
}

// Rejects after ms with a named error so no call can hang past the timeout.
export function withTimeout(promise, ms, label) {
  let t;
  const timer = new Promise((_, reject) => {
    t = setTimeout(() => {
      const e = new Error(`timeout after ${ms} ms: ${label}`);
      e.code = "TIMEOUT";
      reject(e);
    }, ms);
  });
  return Promise.race([promise, timer]).finally(() => clearTimeout(t));
}

export async function connect({ timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  const transport = new StdioClientTransport({
    command: STUDIO_MCP,
    args: [],
    stderr: "pipe",
  });
  const stderrChunks = [];
  const client = new Client({ name: "betterstudio-0.2-spike", version: "0.0.0" });
  const t0 = performance.now();
  const connecting = client.connect(transport);
  transport.stderr?.on("data", (d) => stderrChunks.push(d.toString()));
  await withTimeout(connecting, timeoutMs, "connect");
  const connectMs = performance.now() - t0;
  return {
    client,
    transport,
    connectMs,
    serverVersion: client.getServerVersion(),
    serverCapabilities: client.getServerCapabilities(),
    stderr: () => stderrChunks.join(""),
    close: async () => {
      try {
        await client.close();
      } catch {}
    },
  };
}

// Calls a tool and returns { ok, isError, ms, text, raw, error }. Never throws.
export async function call(client, name, args = {}, { timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  const t0 = performance.now();
  try {
    const raw = await withTimeout(
      client.callTool({ name, arguments: args }, undefined, { timeout: timeoutMs }),
      timeoutMs + 1000,
      `tools/call ${name}`,
    );
    const ms = performance.now() - t0;
    const text = (raw.content ?? [])
      .filter((c) => c.type === "text")
      .map((c) => c.text)
      .join("\n");
    return { ok: !raw.isError, isError: !!raw.isError, ms, text, raw };
  } catch (e) {
    const ms = performance.now() - t0;
    return {
      ok: false,
      isError: true,
      ms,
      error: { name: e.name, code: e.code ?? null, message: e.message, data: e.data ?? null },
    };
  }
}

export function tryJson(text) {
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

// Finds a Studio instance. Uses STUDIO_ID if set, else the one named in PLACE_NAME
// (default "Place1"), else the only one.
export async function pickStudio(client, { placeName = process.env.PLACE_NAME ?? "Place1" } = {}) {
  const r = await call(client, "list_roblox_studios");
  if (!r.ok) return { studio: null, listResult: r };
  const parsed = tryJson(r.text);
  const list = Array.isArray(parsed) ? parsed : parsed?.studios ?? parsed?.instances ?? [];
  let studio = null;
  if (process.env.STUDIO_ID) studio = { id: process.env.STUDIO_ID, fromEnv: true };
  else studio = list.find((s) => String(s.name ?? "").includes(placeName)) ?? (list.length === 1 ? list[0] : null);
  return { studio, list, listResult: r };
}

export function median(xs) {
  const s = [...xs].sort((a, b) => a - b);
  const m = Math.floor(s.length / 2);
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

export function round(x) {
  return Math.round(x * 10) / 10;
}

// Maps one call result to a named spike error code, and to the spec §23 category where one fits.
// The server returns no machine-readable error codes, so this matches on message text. That is
// brittle, which is itself a finding: Phase 1 should not depend on these strings without a test.
export function classify(r) {
  if (!r) return { code: "NO_RESULT", spec23: "can't tell" };
  if (r.error) {
    const m = r.error.message ?? "";
    if (r.error.code === "TIMEOUT") return { code: "TIMEOUT", spec23: "not connected (can't tell from a hang)" };
    if (r.error.code === "ENOENT" || /ENOENT|spawn/i.test(m)) return { code: "SERVER_BINARY_MISSING", spec23: "capability unavailable" };
    if (/closed|EPIPE|not connected/i.test(m)) return { code: "TRANSPORT_CLOSED", spec23: "not connected" };
    return { code: "PROTOCOL_ERROR", spec23: "can't tell" };
  }
  const t = r.text ?? "";
  if (/studio_id.*not connected/i.test(t)) return { code: "STUDIO_NOT_CONNECTED", spec23: "not connected" };
  if (/no .*studio|no roblox studio/i.test(t)) return { code: "NO_STUDIO_INSTANCES", spec23: "not connected" };
  if (/^Error: Could not find/i.test(t)) return { code: "INSTANCE_NOT_FOUND", spec23: "none (input error: target missing)" };
  if (/is not a valid member of/i.test(t)) return { code: "MEMBER_NOT_FOUND", spec23: "none (input error: child or property missing, can't tell which)" };
  if (/lacking capability|permission/i.test(t)) return { code: "PERMISSION_DENIED", spec23: "permission denied" };
  if (r.isError) return { code: "LUAU_RUNTIME_ERROR", spec23: "can't tell (partial failure possible, not reported)" };
  return { code: "OK", spec23: null };
}

// list_roblox_studios returns {"studios":[...]}; returns the array, or null if the text is not that shape.
export function parseStudios(text) {
  const p = tryJson(text ?? "");
  if (Array.isArray(p)) return p;
  if (p && Array.isArray(p.studios)) return p.studios;
  return null;
}
