// Helpers for the 2E trial. Reuses the fixture checker's Studio client (run `npm ci` in fixtures/roblox/checker first).
import { readFileSync, writeFileSync, mkdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { connect, call } from "../../../fixtures/roblox/checker/lib.mjs";

export const HERE = dirname(fileURLToPath(import.meta.url));
const COMMON = readFileSync(join(HERE, "probes", "_common.luau"), "utf8");
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const probe = (name) => readFileSync(join(HERE, "probes", name), "utf8");

// The only Studio tools this trial can name. None of them uploads. save_place writes back to the local file the
// copy was opened from: it is refused below unless the open place is an unpublished fixture-run-* file.
const TOOLS = new Set(["list_roblox_studios", "get_studio_state", "execute_luau", "start_stop_play", "screen_capture", "save_place", "close_place", "open_place"]);

export class Studio {
  static async open(copy) {
    const s = new Studio();
    s.copy = copy;
    s.failures = []; // every Luau call that failed: run.mjs reports them and exits with 1
    s.conn = await connect();
    await s.find();
    return s;
  }
  async tool(name, args = {}, timeoutMs = 30_000) {
    if (!TOOLS.has(name)) throw new Error(`${name} is not a tool of this trial`);
    return call(this.conn.client, name, args, { timeoutMs });
  }
  async list() {
    const r = await this.tool("list_roblox_studios");
    try {
      return JSON.parse(r.text).studios ?? [];
    } catch {
      return [];
    }
  }
  // Finds the window that has the copy open. Never falls back to another window.
  async find() {
    for (let i = 0; i < 60; i++) {
      const s = (await this.list()).find((x) => x.name === `${this.copy}.rbxlx`);
      if (s && s.persistedToCloud === false) return (this.id = s.id);
      await sleep(500);
    }
    throw new Error(`no Studio window has ${this.copy}.rbxlx open`);
  }
  // Runs Luau (with the shared guard in front) and returns { ms, value } or { ms, error }.
  async luau(code, { model = "Edit", data = null, timeoutMs, quiet = false } = {}) {
    const params = data === null ? "" : `local DATA = [====[${data}]====]\n`;
    const r = await this.tool("execute_luau", { studio_id: this.id, datamodel_type: model, code: COMMON + params + code }, timeoutMs);
    const ms = Math.round(r.ms);
    if (!r.ok) {
      const error = r.text ?? r.error?.message;
      if (!quiet) this.failures.push(error);
      return { ms, error };
    }
    try {
      return { ms, value: JSON.parse(r.text) };
    } catch {
      return { ms, value: r.text };
    }
  }
  async play(on) {
    return this.tool("start_stop_play", { studio_id: this.id, is_start: on });
  }
  async guard() {
    const r = await this.luau(`return json({ name = game.Name, place_id = game.PlaceId, marker = marker.Value })`);
    const v = r.value;
    if (r.error || v.place_id !== 0 || v.name !== `${this.copy}.rbxlx`) throw new Error(`not the fixture copy: ${JSON.stringify(r)}`);
  }
  // Saves a picture of the viewport next to the results. The old one goes first, so it can't pass for a new one.
  async picture(folder, name, model, from, at) {
    for (const type of ["png", "jpg"]) rmSync(join(HERE, folder, `${name}.${type}`), { force: true });
    const r = await this.tool("screen_capture", { studio_id: this.id, capture_id: name, datamodel_type: model, camera_position: from, look_at_position: at });
    const img = r.raw?.content?.find((c) => c.type === "image");
    if (!img) {
      const error = `no picture ${name}: ${r.text ?? r.error?.message}`;
      this.failures.push(error);
      return error;
    }
    const file = `${name}.${img.mimeType === "image/png" ? "png" : "jpg"}`;
    mkdirSync(join(HERE, folder), { recursive: true });
    writeFileSync(join(HERE, folder, file), Buffer.from(img.data, "base64"));
    return file;
  }
  // `file` is for comparing only, never for the results: on Windows its folder holds the person's name.
  async save() {
    await this.guard();
    const text = (await this.tool("save_place", { studio_id: this.id })).text ?? "";
    return { status: /"status":\s*"(\w+)"/.exec(text)?.[1] ?? "none", file: JSON.parse(/"filePath":\s*("(?:[^"\\]|\\.)*")/.exec(text)?.[1] ?? "null") };
  }
  async close() {
    await this.conn.close();
  }
}

// Results go to a public repo, and a path can hold a person's name. So every absolute path in them is blanked,
// spaces included: from the drive or root up to a double quote, a line break or the end.
const PATHS = /(?:\b[A-Za-z]:[\\/]|\\\\|(?<![\w.])\/(?:Users|home|root|tmp|private|var|Volumes|Applications)\b)[^"\r\n]*/g;
export const scrub = (v) =>
  typeof v === "string" ? v.replace(PATHS, "<path>")
  : Array.isArray(v) ? v.map(scrub)
  : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, scrub(x)]))
  : v;

export function report(folder, name, data) {
  mkdirSync(join(HERE, folder), { recursive: true });
  writeFileSync(join(HERE, folder, name), JSON.stringify(scrub(data), null, 1) + "\n");
}
