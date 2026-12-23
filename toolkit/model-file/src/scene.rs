//! Objects: who is whose parent, and where each one ends up.

use crate::error::{ReadError, broken, quoted};
use crate::gltf::{Gltf, Node, list_extras, name_of};
use crate::model::{Bounds, Item, ItemKind, LeftOutList, Matrix, Mesh, Object};
use crate::{MAX_NAME_LENGTH, MAX_PART_SIDE, MIN_PART_SIDE};

/// The most vertices in all objects together, counting a shared mesh once per object.
const MAX_PLACED_VERTICES: usize = 20_000_000;

const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub(crate) fn read(
    file: &Gltf,
    meshes: &[Mesh],
    left_out: &mut LeftOutList,
) -> Result<Vec<Object>, ReadError> {
    let mut has_parent = vec![false; file.nodes.len()];
    for &child in file.nodes.iter().flat_map(|n| &n.children) {
        match has_parent.get_mut(child) {
            Some(seen @ false) => *seen = true,
            Some(true) => return broken("an object has two parents"),
            None => return broken("an object has a child the file doesn't have"),
        }
    }
    let roots: Vec<usize> = match file.scenes.get(file.scene.unwrap_or(0)) {
        Some(scene) => scene.nodes.clone(),
        None if file.scene.is_some() => return broken("the scene it shows isn't in it"),
        None => (0..file.nodes.len()).filter(|n| !has_parent[*n]).collect(),
    };

    let mut objects: Vec<Object> = Vec::new();
    let mut reached = vec![false; file.nodes.len()];
    let mut placed = 0_usize;
    // A list of what is still to do instead of recursion, so a deep file can't exhaust the stack.
    // Last in, first out, so children go in backwards to come out in the file's order.
    let mut to_do: Vec<(usize, Option<usize>)> = roots.iter().rev().map(|n| (*n, None)).collect();
    while let Some((index, parent)) = to_do.pop() {
        let Some(node) = file.nodes.get(index) else {
            return broken("its scene has an object the file doesn't have");
        };
        // With one parent at most and roots that have none, no object can come up twice or go
        // round in a circle.
        if reached[index] || (parent.is_none() && has_parent[index]) {
            return broken("its scene has the same object in two places");
        }
        reached[index] = true;

        let name = name_of(node.name.as_ref(), "object", index);
        let label = format!("object {}", quoted(&name));
        let mesh = match node.mesh.map(|m| meshes.get(m)) {
            Some(None) => return broken(format!("{label} uses a mesh the file doesn't have")),
            // Bones place this mesh, and its object doesn't (glTF says to ignore it), so giving the
            // object that mesh would put it in the wrong place.
            Some(_) if node.skin.is_some() => None,
            Some(mesh) => mesh,
            None => None,
        };
        placed += mesh.map_or(0, |m| m.vertices);
        if placed > MAX_PLACED_VERTICES {
            return Err(ReadError::TooMuch(format!(
                "its objects have over {MAX_PLACED_VERTICES} vertices together"
            )));
        }
        let above = parent.map(|p| &objects[p]);
        let object = place(node, index, name, parent, above, mesh, &label)?;
        list_losses(node, &object, left_out)?;
        to_do.extend(
            node.children
                .iter()
                .rev()
                .map(|c| (*c, Some(objects.len()))),
        );
        objects.push(object);
    }

    if objects.is_empty() {
        return broken("it has no objects");
    }
    for (index, node) in file.nodes.iter().enumerate() {
        if !reached[index] {
            let name = name_of(node.name.as_ref(), "object", index);
            let why = "it isn't in the scene the file shows";
            let kind = ItemKind::Object;
            let name = &name;
            left_out.not_carried(Item { kind, index, name }, why)?;
        }
    }
    for (index, animation) in file.animations.iter().enumerate() {
        let name = name_of(animation.name.as_ref(), "animation", index);
        let why = "animations aren't carried over";
        let kind = ItemKind::Animation;
        let name = &name;
        left_out.not_carried(Item { kind, index, name }, why)?;
    }
    Ok(objects)
}

fn place(
    node: &Node,
    index: usize,
    name: String,
    parent: Option<usize>,
    above: Option<&Object>,
    mesh: Option<&Mesh>,
    label: &str,
) -> Result<Object, ReadError> {
    let local = local_matrix(node, label)?;
    let world = above.map_or(local, |above| multiply(&above.world, &local));
    // Worked out step by step, because rounding errors in the product can hide both.
    let flat = above.is_some_and(|a| a.flat) || flattens(&local);
    let mirrored = above.is_some_and(|a| a.mirrored) != (determinant(&local) < 0.0);
    let mesh_bounds = mesh.and_then(|m| m.bounds);
    let lengths = [0, 1, 2].map(|c| dot(axis(&world, c), axis(&world, c)).sqrt());
    let size = mesh_bounds.map(|b| [0, 1, 2].map(|i| (b.max[i] - b.min[i]) * lengths[i]));
    let points = mesh.into_iter().flat_map(|m| &m.pieces);
    let points = points.flat_map(|p| &p.positions);
    let bounds = Bounds::around(points.map(|p| apply(&world, p.map(f64::from))));
    let numbers = world.iter().flatten().chain(size.iter().flatten());
    if !numbers.chain(&lengths).all(|n| n.is_finite()) {
        return broken(format!(
            "{label} is placed or scaled beyond any real number"
        ));
    }
    let slanted = |a: usize, b: usize| {
        dot(axis(&world, a), axis(&world, b)).abs() > 1e-5 * lengths[a] * lengths[b]
    };
    Ok(Object {
        name,
        index,
        parent,
        mesh: mesh.and(node.mesh),
        on_bones: node.mesh.is_some() && node.skin.is_some(),
        local,
        position: axis(&world, 3),
        size,
        bounds,
        flat,
        mirrored: mirrored && !flat,
        sheared: slanted(0, 1) || slanted(0, 2) || slanted(1, 2),
        world,
    })
}

fn list_losses(node: &Node, object: &Object, left_out: &mut LeftOutList) -> Result<(), ReadError> {
    let name = &object.name;
    let item = Item {
        kind: ItemKind::Object,
        index: object.index,
        name,
    };
    if node.camera.is_some() {
        left_out.not_carried(item, "its camera")?;
    }
    if node.skin.is_some() {
        let detail = "its mesh, because bones place it (a rig), and those aren't carried over";
        left_out.not_carried(item, detail)?;
    }
    let custom = node.extras.is_some();
    list_extras(item, &node.extensions, custom, left_out)?;

    let length = name.chars().count();
    if length > MAX_NAME_LENGTH {
        let detail =
            format!("its name has {length} characters, and Studio takes at most {MAX_NAME_LENGTH}");
        left_out.wont_fit(item, detail)?;
    }
    let (Some(mut size), Some(bounds)) = (object.size, object.bounds) else {
        return Ok(());
    };
    if object.sheared {
        // No turned box describes a slanted object, so its part follows the scene's axes.
        size = [0, 1, 2].map(|i| bounds.max[i] - bounds.min[i]);
    }
    if size.iter().any(|side| *side > MAX_PART_SIDE) {
        let [x, y, z] = size;
        let detail = format!(
            "it is {x:.3} by {y:.3} by {z:.3} studs, and a part's side is at most {MAX_PART_SIDE}"
        );
        left_out.wont_fit(item, detail)?;
    }
    if object.flat {
        let detail = "it is scaled to nothing in at least one direction";
        left_out.wont_fit(item, detail)?;
    } else if size.iter().any(|side| *side < MIN_PART_SIDE) {
        let detail =
            format!("it is thinner than {MIN_PART_SIDE} studs, the least a part's side can be");
        left_out.wont_fit(item, detail)?;
    }
    Ok(())
}

fn local_matrix(node: &Node, label: &str) -> Result<Matrix, ReadError> {
    if let Some(m) = node.matrix {
        // glTF writes a matrix column by column.
        let rows: Matrix = [0, 1, 2, 3].map(|r| [0, 1, 2, 3].map(|c| m[c * 4 + r]));
        if rows[3] != IDENTITY[3] {
            return broken(format!("{label} has a matrix that isn't a placement"));
        }
        return Ok(rows);
    }
    let [px, py, pz] = node.translation.unwrap_or([0.0; 3]);
    let [sx, sy, sz] = node.scale.unwrap_or([1.0; 3]);
    let q = node.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let length = q.iter().map(|n| n * n).sum::<f64>().sqrt();
    // The format asks for length 1. Rounding is made up for; anything further off is an error.
    if (length - 1.0).abs() > 0.01 {
        return broken(format!("{label} has a rotation that isn't one"));
    }
    let [x, y, z, w] = q.map(|n| n / length);
    Ok([
        [
            (1.0 - 2.0 * (y * y + z * z)) * sx,
            2.0 * (x * y - z * w) * sy,
            2.0 * (x * z + y * w) * sz,
            px,
        ],
        [
            2.0 * (x * y + z * w) * sx,
            (1.0 - 2.0 * (x * x + z * z)) * sy,
            2.0 * (y * z - x * w) * sz,
            py,
        ],
        [
            2.0 * (x * z - y * w) * sx,
            2.0 * (y * z + x * w) * sy,
            (1.0 - 2.0 * (x * x + y * y)) * sz,
            pz,
        ],
        IDENTITY[3],
    ])
}

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum()))
}

fn apply(m: &Matrix, p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|r| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3])
}

/// The first three numbers of a column: an axis, or for column 3 the position.
fn axis(m: &Matrix, column: usize) -> [f64; 3] {
    [0, 1, 2].map(|r| m[r][column])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Whether a matrix flattens what it places. A flat matrix that was multiplied together elsewhere
/// has rounding errors, so nearly no volume counts as none.
fn flattens(m: &Matrix) -> bool {
    let lengths = [0, 1, 2].map(|c| dot(axis(m, c), axis(m, c)).sqrt());
    determinant(m).abs() <= 1e-9 * lengths.iter().product::<f64>()
}

fn determinant(m: &Matrix) -> f64 {
    let ([ax, ay, az], [bx, by, bz]) = (axis(m, 0), axis(m, 1));
    let cross = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
    dot(cross, axis(m, 2))
}
