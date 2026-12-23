//! Meshes: the size check, then their vertices and triangles.

use std::collections::{BTreeMap, BTreeSet};

use crate::buffer::Numbers;
use crate::error::{OversizedMesh, ReadError, broken, quoted, unsupported};
use crate::gltf::{self, Gltf, Primitive, list_extras, name_of};
use crate::model::{Bounds, Item, ItemKind, LeftOutList, Mesh, Piece};
use crate::{MAX_MESH_TRIANGLES, MAX_MESH_VERTICES};

/// The most triangles in all meshes together. Many meshes can share the same bytes, so the size of
/// the file alone doesn't limit this.
const MAX_ALL_TRIANGLES: usize = 2_000_000;

const POINTS_AND_LINES: std::ops::RangeInclusive<u32> = 0..=3;
const TRIANGLES: u32 = 4;
const STRIP: u32 = 5;
const FAN: u32 = 6;

const CARRIED: [&str; 4] = ["POSITION", "NORMAL", "TEXCOORD_0", "COLOR_0"];

fn mode(primitive: &Primitive) -> u32 {
    primitive.mode.unwrap_or(TRIANGLES)
}

/// What a message calls a mesh.
fn label(mesh: &gltf::Mesh, index: usize) -> String {
    format!(
        "mesh {}",
        quoted(&name_of(mesh.name.as_ref(), "mesh", index))
    )
}

/// How many triangles a primitive has, and the list that says which vertices they use.
fn triangle_count<'a>(
    file: &Gltf,
    data: &'a [u8],
    primitive: &Primitive,
    vertices: usize,
    label: &str,
) -> Result<(usize, Option<Numbers<'a>>), ReadError> {
    let indices = match primitive.indices {
        Some(index) => {
            let what = format!("the triangle list of {label}");
            let indices = Numbers::open(file, data, index, &what)?;
            if !indices.are_indices() {
                return broken(format!("{what} isn't made of whole numbers"));
            }
            Some(indices)
        }
        None => None,
    };
    let corners = indices.as_ref().map_or(vertices, |i| i.count);
    let count = match mode(primitive) {
        TRIANGLES if corners.is_multiple_of(3) => corners / 3,
        STRIP | FAN if corners >= 3 => corners - 2,
        TRIANGLES | STRIP | FAN => {
            return broken(format!("{label} has a triangle with corners missing"));
        }
        _ => return broken(format!("{label} is made of a shape glTF doesn't have")),
    };
    Ok((count, indices))
}

fn open_positions<'a>(
    file: &Gltf,
    data: &'a [u8],
    primitive: &Primitive,
    label: &str,
) -> Result<(usize, Numbers<'a>), ReadError> {
    let Some(&index) = primitive.attributes.get("POSITION") else {
        return unsupported(format!("{label} has a part with no positions"));
    };
    let what = format!("the positions of {label}");
    let positions = Numbers::open(file, data, index, &what)?;
    if !positions.are_floats(3) {
        return broken(format!("{what} aren't three decimal numbers each"));
    }
    Ok((index, positions))
}

/// Refuses the file if any mesh is over Studio's limits, naming every one that is. It looks only at
/// counts, after checking that the data for them is really there.
pub(crate) fn check_sizes(file: &Gltf, data: &[u8]) -> Result<(), ReadError> {
    let mut too_big = Vec::new();
    let mut all = 0_usize;
    for (index, mesh) in file.meshes.iter().enumerate() {
        let label = label(mesh, index);
        let mut triangles = 0_usize;
        let mut vertices = BTreeMap::new();
        for primitive in &mesh.primitives {
            if POINTS_AND_LINES.contains(&mode(primitive)) {
                continue;
            }
            let (list, positions) = open_positions(file, data, primitive, &label)?;
            let count = triangle_count(file, data, primitive, positions.count, &label)?.0;
            triangles = triangles.saturating_add(count);
            // Parts can share one list of vertices, which then counts once.
            vertices.insert(list, positions.count);
        }
        let vertices = vertices
            .values()
            .fold(0_usize, |sum, n| sum.saturating_add(*n));
        all = all.saturating_add(triangles);
        if triangles > MAX_MESH_TRIANGLES || vertices > MAX_MESH_VERTICES {
            too_big.push((index, vertices, triangles));
        }
    }
    if !too_big.is_empty() {
        let mut users: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (index, node) in file.nodes.iter().enumerate() {
            if let Some(mesh) = node.mesh {
                let name = name_of(node.name.as_ref(), "object", index);
                users.entry(mesh).or_default().push(name);
            }
        }
        let meshes = too_big.into_iter().map(|(index, vertices, triangles)| {
            let name = name_of(file.meshes[index].name.as_ref(), "mesh", index);
            OversizedMesh {
                name,
                objects: users.remove(&index).unwrap_or_default(),
                vertices,
                triangles,
            }
        });
        return Err(ReadError::MeshTooBig(meshes.collect()));
    }
    if all > MAX_ALL_TRIANGLES {
        return Err(ReadError::TooMuch(format!(
            "its meshes have {all} triangles together, over {MAX_ALL_TRIANGLES}"
        )));
    }
    Ok(())
}

pub(crate) fn read_all(
    file: &Gltf,
    data: &[u8],
    left_out: &mut LeftOutList,
) -> Result<Vec<Mesh>, ReadError> {
    let meshes = file.meshes.iter().enumerate();
    meshes
        .map(|(index, mesh)| read(file, data, index, mesh, left_out))
        .collect()
}

fn read(
    file: &Gltf,
    data: &[u8],
    index: usize,
    mesh: &gltf::Mesh,
    left_out: &mut LeftOutList,
) -> Result<Mesh, ReadError> {
    let name = name_of(mesh.name.as_ref(), "mesh", index);
    let label = label(mesh, index);
    let mut pieces = Vec::new();
    let mut not_carried = BTreeSet::new();
    let mut extensions = mesh.extensions.clone();
    // Per list of positions: how many it has, and which of them a triangle uses.
    let mut used: BTreeMap<usize, (usize, BTreeSet<u32>)> = BTreeMap::new();
    let mut custom = mesh.extras.custom;
    for primitive in &mesh.primitives {
        extensions.extend(primitive.extensions.clone());
        custom |= primitive.extras.is_some();
        if POINTS_AND_LINES.contains(&mode(primitive)) {
            not_carried.insert("its loose points or lines".to_owned());
            continue;
        }
        if primitive
            .material
            .is_some_and(|m| m >= file.materials.len())
        {
            return broken(format!("{label} uses a material the file doesn't have"));
        }
        if !primitive.targets.is_empty() {
            not_carried.insert("its shape keys (morph targets)".to_owned());
        }
        for attribute in primitive.attributes.keys() {
            if !CARRIED.contains(&attribute.as_str()) {
                not_carried.insert(describe_attribute(attribute));
            }
        }
        // Many parts can add to this before any of it is counted.
        if not_carried.len() + extensions.len() > LeftOutList::MAX {
            return Err(LeftOutList::too_long());
        }
        if let Some(material) = primitive.material
            && !primitive.attributes.contains_key("TEXCOORD_0")
            && has_usable_image(&file.materials[material])
        {
            let material = name_of(file.materials[material].name.as_ref(), "material", material);
            not_carried.insert(format!(
                "the images of its material {}, because it has no UV map to place them",
                quoted(&material)
            ));
        }
        let (list, piece, old) = read_piece(file, data, primitive, &label)?;
        let (_, seen) = used
            .entry(list.0)
            .or_insert_with(|| (list.1, BTreeSet::new()));
        seen.extend(old);
        pieces.push(piece);
    }

    let unused: usize = used.values().map(|(count, seen)| count - seen.len()).sum();
    if unused > 0 {
        not_carried.insert(format!("{unused} vertices that no triangle uses"));
    }
    let item = Item {
        kind: ItemKind::Mesh,
        index,
        name: &name,
    };
    for detail in not_carried {
        left_out.not_carried(item, detail);
    }
    list_extras(item, &extensions, custom, left_out);

    let points = pieces.iter().flat_map(|p: &Piece| &p.positions);
    Ok(Mesh {
        vertices: pieces.iter().map(|p| p.positions.len()).sum(),
        triangles: pieces.iter().map(|p| p.triangles.len()).sum(),
        bounds: Bounds::around(points.map(|p| p.map(f64::from))),
        name,
        pieces,
    })
}

/// Whether a material has an image that would go by the mesh's first UV map.
fn has_usable_image(material: &gltf::Material) -> bool {
    let pbr = &material.pbr_metallic_roughness;
    let maps = [
        &pbr.base_color_texture,
        &pbr.metallic_roughness_texture,
        &material.normal_texture,
    ];
    maps.into_iter().flatten().any(|map| map.tex_coord == 0)
}

fn describe_attribute(attribute: &str) -> String {
    if attribute.starts_with("TEXCOORD_") {
        format!("its extra UV map {}", quoted(attribute))
    } else if attribute.starts_with("COLOR_") {
        format!("its extra vertex colors {}", quoted(attribute))
    } else if attribute.starts_with("JOINTS_") || attribute.starts_with("WEIGHTS_") {
        "how it follows bones".to_owned()
    } else {
        format!("its vertex data {}", quoted(attribute))
    }
}

/// Reads one piece, keeping only the vertices its triangles use. Also returns which list of
/// positions it came from, how long that is, and which of its vertices were used.
#[allow(clippy::type_complexity)]
fn read_piece(
    file: &Gltf,
    data: &[u8],
    primitive: &Primitive,
    label: &str,
) -> Result<((usize, usize), Piece, Vec<u32>), ReadError> {
    let (list, positions) = open_positions(file, data, primitive, label)?;
    let (count, indices) = triangle_count(file, data, primitive, positions.count, label)?;
    let corner = |at: usize| match &indices {
        Some(indices) => indices.index(at),
        // `check_sizes` keeps this far below u32's limit.
        None => at as u32,
    };
    let mut triangles: Vec<[u32; 3]> = (0..count)
        .map(|t| match mode(primitive) {
            // Every second triangle of a strip is wound the other way round.
            STRIP => [corner(t), corner(t + 1 + t % 2), corner(t + 2 - t % 2)],
            FAN => [corner(t + 1), corner(t + 2), corner(0)],
            _ => [corner(t * 3), corner(t * 3 + 1), corner(t * 3 + 2)],
        })
        .collect();

    let mut old: Vec<u32> = triangles.iter().flatten().copied().collect();
    old.sort_unstable();
    old.dedup();
    if old.last().is_some_and(|&v| v as usize >= positions.count) {
        return broken(format!("{label} has a triangle that uses a missing vertex"));
    }
    if old.len() != positions.count {
        for corner in triangles.iter_mut().flatten() {
            *corner = old.partition_point(|v| v < corner) as u32;
        }
    }

    // One of the vertex's other lists, if the piece has it.
    let open = |attribute: &str, what: &str| -> Result<Option<Numbers<'_>>, ReadError> {
        let Some(&index) = primitive.attributes.get(attribute) else {
            return Ok(None);
        };
        let what = format!("the {what} of {label}");
        let numbers = Numbers::open(file, data, index, &what)?;
        let fits = match attribute {
            "NORMAL" => numbers.are_floats(3),
            "TEXCOORD_0" => numbers.width == 2 && numbers.are_fractions(),
            _ => numbers.width >= 3 && numbers.are_fractions(),
        };
        if !fits {
            return broken(format!("{what} are in a number format they can't be in"));
        }
        if numbers.count != positions.count {
            return broken(format!("{what} don't match its vertices in number"));
        }
        Ok(Some(numbers))
    };
    let normals = open("NORMAL", "normals")?;
    let uvs = open("TEXCOORD_0", "UVs")?;
    let colors = open("COLOR_0", "vertex colors")?;
    let piece = Piece {
        material: primitive.material,
        positions: take(&positions, &old, label)?,
        normals: normals.map(|n| take(&n, &old, label)).transpose()?,
        uvs: uvs.map(|n| take(&n, &old, label)).transpose()?,
        colors: colors.map(|n| take(&n, &old, label)).transpose()?,
        triangles,
    };
    Ok(((list, positions.count), piece, old))
}

/// The vertices in `which`, `N` numbers each. A missing fourth number (a color's alpha) is 1.
fn take<const N: usize>(
    numbers: &Numbers<'_>,
    which: &[u32],
    label: &str,
) -> Result<Vec<[f32; N]>, ReadError> {
    let mut list = Vec::with_capacity(which.len());
    for &vertex in which {
        let item: [f32; N] = std::array::from_fn(|part| {
            if part < numbers.width {
                numbers.float(vertex as usize, part)
            } else {
                1.0
            }
        });
        if !item.iter().all(|n| n.is_finite()) {
            return broken(format!("{label} has a vertex whose numbers aren't numbers"));
        }
        list.push(item);
    }
    Ok(list)
}

impl Bounds {
    /// The box around `points`, or None without any.
    pub(crate) fn around(points: impl Iterator<Item = [f64; 3]>) -> Option<Self> {
        points.fold(None, |bounds, point| {
            let Bounds { mut min, mut max } = bounds.unwrap_or(Bounds {
                min: point,
                max: point,
            });
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
            Some(Bounds { min, max })
        })
    }
}
