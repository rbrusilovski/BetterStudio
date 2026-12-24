//! Test-only: what Studio's own importer leaves in the place when a person imports a `.glb` by hand,
//! as Roblox documents it, built locally in the stand-in for Studio (`mock_studio.rs`). Nothing is
//! uploaded, here or anywhere in the tests. What the real one leaves is for `tests/LIVE.md`.

#![allow(dead_code)]

use betterstudio_model_file::ModelFile;

/// One part to make.
#[derive(Debug, Clone)]
pub struct Piece {
    pub object: String,
    pub name: String,
    pub size: [f64; 3],
    /// None if Studio doesn't let them be read.
    pub triangles: Option<usize>,
    /// None for a mesh that never got to Roblox.
    pub mesh_id: Option<u64>,
    /// Color, normal, roughness and metalness.
    pub maps: [Option<u64>; 4],
}

/// What importing `file` leaves: a part for each material of each object. The asset IDs count up
/// from `id`.
pub fn pieces(file: &ModelFile, mut id: u64) -> Vec<Piece> {
    let mut all = Vec::new();
    let mut next = || {
        id += 1;
        id
    };
    for object in &file.objects {
        let Some(mesh) = object.mesh.map(|at| &file.meshes[at]) else {
            continue;
        };
        for (nth, piece) in mesh.pieces.iter().enumerate() {
            let m = object.world;
            // A slanted object has no size of its own, so its slant is in the mesh.
            let placed = |p: [f32; 3]| {
                let p = p.map(f64::from);
                match object.sheared {
                    true => [0, 1, 2].map(|r| (0..3).map(|c| m[r][c] * p[c]).sum()),
                    false => p,
                }
            };
            let size = [0, 1, 2].map(|axis| {
                let along = piece.positions.iter().map(|p| placed(*p)[axis]);
                let low = along.clone().fold(f64::MAX, f64::min);
                let long = along.fold(f64::MIN, f64::max) - low;
                let scale = m[0][axis].hypot(m[1][axis]).hypot(m[2][axis]);
                let side = if object.sheared { long } else { long * scale };
                side.max(0.001)
            });
            let material = piece.material.map(|at| &file.materials[at]);
            let mut map = |there: Option<Option<usize>>| there.flatten().map(|_| next());
            let rough = material.map(|m| m.metallic_roughness_image);
            let maps = [
                map(material.map(|m| m.color_image)),
                map(material.map(|m| m.normal_image)),
                map(rough),
                map(rough),
            ];
            let name = match mesh.pieces.len() {
                1 => mesh.name.clone(),
                _ => format!("{}_{nth}", mesh.name),
            };
            all.push(Piece {
                object: object.name.clone(),
                name,
                size,
                triangles: Some(piece.triangles.len()),
                mesh_id: Some(next()),
                maps,
            });
        }
    }
    all
}

/// Luau that puts `pieces` in Workspace as the model `name`, for `MockStudio::person`.
pub fn import(name: &str, pieces: &[Piece]) -> String {
    let id = |id: Option<u64>| id.map_or("nil".to_string(), |id| format!("\"{id}\""));
    let mut code = format!("local model = Instance.new('Model') model.Name = {name:?}\n");
    for piece in pieces {
        let maps: Vec<String> = piece
            .maps
            .iter()
            .enumerate()
            .filter_map(|(at, map)| map.map(|map| format!("[{}] = \"{map}\"", at + 1)))
            .collect();
        let triangles = piece.triangles.map_or("nil".into(), |n| n.to_string());
        let [x, y, z] = piece.size;
        code.push_str(&format!(
            "do local node = Instance.new('Model') node.Name = {:?} node.Parent = model\n\
             imported_part({:?}, {{ {x}, {y}, {z} }}, {triangles}, {}, {{ {} }}).Parent = node end\n",
            format!("{}_Node", piece.object),
            piece.name,
            id(piece.mesh_id),
            maps.join(", "),
        ));
    }
    code + "model.Parent = workspace"
}
