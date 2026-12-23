//! Test-only: small `.glb` files built here, for the sizes and counts no fixture has.

use serde_json::{Value, json};

/// A `.glb` in which each of `objects` (its name and where it is) has the same mesh, "Much too fine".
pub fn glb(objects: &[(String, [f32; 3])], points: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<u8> {
    let mut data: Vec<u8> = points
        .iter()
        .flatten()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    let split = data.len();
    data.extend(triangles.iter().flatten().flat_map(|i| i.to_le_bytes()));
    let nodes: Vec<Value> = objects
        .iter()
        .map(|(name, at)| json!({ "name": name, "mesh": 0, "translation": at }))
        .collect();
    let mut text = json!({
        "asset": { "version": "2.0" },
        "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": [{ "name": "Much too fine", "primitives": [
            { "attributes": { "POSITION": 0 }, "indices": 1 },
        ] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "type": "VEC3", "count": points.len() },
            { "bufferView": 1, "componentType": 5125, "type": "SCALAR", "count": triangles.len() * 3 },
        ],
        "bufferViews": [
            { "buffer": 0, "byteLength": split },
            { "buffer": 0, "byteOffset": split, "byteLength": data.len() - split },
        ],
        "buffers": [{ "byteLength": data.len() }],
    })
    .to_string()
    .into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut file = b"glTF".to_vec();
    for word in [2, 28 + text.len() + data.len(), text.len()] {
        file.extend(u32::try_from(word).unwrap().to_le_bytes());
    }
    file.extend(b"JSON");
    file.extend(text);
    file.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    file.extend(b"BIN\0");
    file.extend(data);
    file
}

/// One triangle.
#[allow(dead_code)]
pub const TRIANGLE: [[f32; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 2., 0.]];

/// A bumpy square sheet of `side` by `side` fields with two triangles each, as points and triangles.
#[allow(dead_code)]
pub fn sheet(side: u32) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let height = |x: u32, z: u32| ((x as f32 * 0.7).sin() + (z as f32 * 0.4).cos()) * 0.5;
    let points = (0..=side)
        .flat_map(|z| (0..=side).map(move |x| [x as f32 * 0.2, height(x, z), z as f32 * 0.2]));
    let corner = |x: u32, z: u32| z * (side + 1) + x;
    let triangles = (0..side).flat_map(|z| {
        (0..side).flat_map(move |x| {
            let (a, b) = (corner(x, z), corner(x + 1, z));
            let (c, d) = (corner(x, z + 1), corner(x + 1, z + 1));
            [[a, c, b], [b, c, d]]
        })
    });
    (points.collect(), triangles.collect())
}
