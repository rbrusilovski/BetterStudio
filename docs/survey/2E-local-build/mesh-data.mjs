// A bumpy sheet as base64 for probes/2-limits.luau. shared: neighbouring triangles share vertices.
export function sheet(triangles, { shared = true, extraVertices = 0 } = {}) {
  const w = Math.ceil(Math.sqrt(triangles / 2));
  const at = (x, z) => [x * 0.1, Math.sin(x * 0.3) * Math.cos(z * 0.3), z * 0.1];
  const verts = [], idx = [], seen = new Map();
  const vertex = (x, z) => {
    const key = x * 100000 + z;
    if (shared && seen.has(key)) return seen.get(key);
    verts.push([...at(x, z), 0, 1, 0, x / w, z / w]);
    seen.set(key, verts.length - 1);
    return verts.length - 1;
  };
  for (let z = 0; idx.length < triangles; z++)
    for (let x = 0; x < w && idx.length < triangles; x++) {
      idx.push([vertex(x, z), vertex(x, z + 1), vertex(x + 1, z)]);
      if (idx.length < triangles) idx.push([vertex(x + 1, z), vertex(x, z + 1), vertex(x + 1, z + 1)]);
    }
  for (let i = 0; i < extraVertices; i++) verts.push([i, 5, 0, 0, 1, 0, 0, 0]);
  const b = Buffer.alloc(8 + verts.length * 32 + idx.length * 12);
  b.writeUInt32LE(verts.length, 0);
  b.writeUInt32LE(idx.length, 4);
  let o = 8;
  for (const v of verts) for (const n of v) o = b.writeFloatLE(n, o);
  for (const t of idx) for (const n of t) o = b.writeUInt32LE(n, o);
  return b.toString("base64");
}
