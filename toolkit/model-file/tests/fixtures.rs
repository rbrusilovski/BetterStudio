//! The exported fixtures in `fixtures/glb`, against the files that say what Blender had in them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use betterstudio_model_file::{Bounds, ItemKind, ModelFile, Piece, Why, read_bytes, read_file};
use serde_json::Value;

/// Studio positions have to agree within 0.001 studs, so the reader is held to much less.
const NEAR: f64 = 1e-5;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn read(fixture: &str) -> (ModelFile, Value) {
    let folder = fixtures().join("glb");
    let model = read_file(&folder.join(format!("{fixture}.glb"))).expect("the fixture reads");
    let expected = std::fs::read(folder.join(format!("{fixture}.expected.json"))).expect("JSON");
    (model, serde_json::from_slice(&expected).expect("JSON"))
}

fn numbers(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items.iter().flat_map(numbers).collect(),
        number => vec![number.as_f64().expect("a number")],
    }
}

fn assert_near(got: &[f64], want: &Value, what: &str) {
    let want = numbers(want);
    let near = got.iter().zip(&want).all(|(a, b)| (a - b).abs() <= NEAR);
    assert!(
        got.len() == want.len() && near,
        "{what}: {got:?} isn't {want:?}"
    );
}

fn assert_bounds(got: Option<Bounds>, want: &Value, what: &str) {
    let got = got.unwrap_or_else(|| panic!("{what} has no bounds"));
    assert_near(&got.min, &want["min"], what);
    assert_near(&got.max, &want["max"], what);
}

fn keys(value: &Value) -> BTreeSet<&str> {
    let map = value.as_object().expect("an object");
    map.keys().map(String::as_str).collect()
}

fn corner_points(piece: &Piece) -> impl Iterator<Item = [[f64; 3]; 3]> + '_ {
    let point = |v: u32| piece.positions[v as usize].map(f64::from);
    piece.triangles.iter().map(move |t| t.map(point))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn area(piece: &Piece) -> f64 {
    let double = |[a, b, c]: [[f64; 3]; 3]| {
        let normal = cross(minus(b, a), minus(c, a));
        dot(normal, normal).sqrt()
    };
    corner_points(piece).map(double).sum::<f64>() / 2.0
}

/// Positive only when the triangles face outwards.
fn volume(pieces: &[Piece]) -> f64 {
    let corners = pieces.iter().flat_map(corner_points);
    corners.map(|[a, b, c]| dot(a, cross(b, c))).sum::<f64>() / 6.0
}

/// Every vertex as one row: position, normal, UV. Sorted by the row's rounded numbers.
fn corners(piece: &Piece) -> Vec<Vec<f64>> {
    let normals = piece.normals.as_ref().expect("Blender writes normals");
    let rows = (0..piece.positions.len()).map(|v| {
        let uv = piece.uvs.as_ref().map(|uvs| uvs[v]);
        let row = piece.positions[v].iter().chain(&normals[v]);
        row.chain(uv.iter().flatten())
            .map(|n| f64::from(*n))
            .collect()
    });
    sorted(rows.collect())
}

fn sorted(mut rows: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    rows.sort_by_key(|row| {
        row.iter()
            .map(|n| (n * 1000.0).round() as i64)
            .collect::<Vec<_>>()
    });
    rows
}

fn check(fixture: &str) -> ModelFile {
    let (model, expected) = read(fixture);

    let names: BTreeSet<&str> = model.objects.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, keys(&expected["objects"]), "{fixture}: objects");
    assert_eq!(names.len(), model.objects.len(), "{fixture}: a name twice");
    for (index, object) in model.objects.iter().enumerate() {
        let want = &expected["objects"][&object.name];
        let what = format!("{fixture}, object {:?}", object.name);
        assert!(object.parent.is_none_or(|p| p < index), "{what}: order");
        let parent = object.parent.map(|p| model.objects[p].name.as_str());
        assert_eq!(parent, want["parent"].as_str(), "{what}: parent");
        let mesh = object.mesh.map(|m| model.meshes[m].name.as_str());
        assert_eq!(mesh, want["mesh"].as_str(), "{what}: mesh");
        assert_near(&object.position, &want["position"], &what);
        assert_near(&object.world.concat(), &want["world"], &what);
        if mesh.is_some() {
            assert_bounds(object.bounds, &want["bounds"], &what);
        } else {
            assert_eq!((object.bounds, object.size), (None, None), "{what}");
        }
    }

    let names: BTreeSet<&str> = model.meshes.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, keys(&expected["meshes"]), "{fixture}: meshes");
    for mesh in &model.meshes {
        let want = &expected["meshes"][&mesh.name];
        let what = format!("{fixture}, mesh {:?}", mesh.name);
        assert_eq!(mesh.vertices as u64, want["vertices"], "{what}: vertices");
        assert_eq!(
            mesh.triangles as u64, want["triangles"],
            "{what}: triangles"
        );
        assert_bounds(mesh.bounds, &want["bounds"], &what);
        assert_near(&[volume(&mesh.pieces)], &want["volume"], &what);
        let material = |p: &Piece| p.material.map(|m| model.materials[m].name.as_str());
        let pieces: BTreeMap<_, _> = mesh.pieces.iter().map(|p| (material(p), p)).collect();
        let want = want["pieces"].as_array().expect("a list");
        assert_eq!(mesh.pieces.len(), want.len(), "{what}: pieces");
        for want in want {
            let piece = pieces[&want["material"].as_str()];
            assert_eq!(piece.triangles.len() as u64, want["triangles"], "{what}");
            assert_near(&[area(piece)], &want["area"], &what);
            let rows = want["corners"].as_array().expect("a list");
            let rows = sorted(rows.iter().map(numbers).collect());
            for (got, want) in corners(piece).iter().zip(&rows) {
                assert_near(got, &serde_json::json!(want), &what);
            }
            assert_eq!(piece.positions.len(), rows.len(), "{what}: corners");
        }
    }

    let names: BTreeSet<&str> = model.materials.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, keys(&expected["materials"]), "{fixture}: materials");
    for material in &model.materials {
        let want = &expected["materials"][&material.name];
        let what = format!("{fixture}, material {:?}", material.name);
        assert_near(&material.color, &want["color"], &what);
        assert_near(&[material.metallic], &want["metallic"], &what);
        assert_near(&[material.roughness], &want["roughness"], &what);
        assert_eq!(material.double_sided, want["double_sided"], "{what}");
        assert_eq!(material.pixelated, want["pixelated"], "{what}");
        let image = |i: Option<usize>| i.map(|i| model.images[i].name.as_str());
        let want = &want["images"];
        assert_eq!(image(material.color_image), want["color"].as_str());
        assert_eq!(image(material.normal_image), want["normal"].as_str());
        assert_eq!(
            image(material.metallic_roughness_image),
            want["metallic_roughness"].as_str()
        );
    }

    let names: BTreeSet<&str> = model.images.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, keys(&expected["images"]), "{fixture}: images");
    for image in &model.images {
        let want = &expected["images"][&image.name]["size"];
        assert_near(&[image.width.into(), image.height.into()], want, fixture);
    }

    let kind = |kind: ItemKind| serde_json::to_value(kind).expect("JSON");
    let mut left_out: Vec<Value> = (model.left_out.iter())
        .map(|item| serde_json::json!([kind(item.kind), item.name]))
        .collect();
    left_out.sort_by_key(Value::to_string);
    let mut want = expected["not_carried"].as_array().expect("a list").clone();
    want.sort_by_key(Value::to_string);
    assert_eq!(left_out, want, "{fixture}: left out");
    assert!(model.left_out.iter().all(|i| i.why == Why::NotCarried));
    model
}

#[test]
fn lopsided_axes() {
    let model = check("lopsided_axes");
    // Blender's Z axis is up in the file too: glTF calls it Y.
    let up = model.objects.iter().find(|o| o.name == "Axis_Z").unwrap();
    let size = up.size.unwrap();
    assert!((size[1] - 3.4).abs() < NEAR, "{size:?}");
}

#[test]
fn nested_parents() {
    let model = check("nested_parents");
    let mirrored: Vec<_> = model.objects.iter().filter(|o| o.mirrored).collect();
    let names: BTreeSet<&str> = mirrored.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, BTreeSet::from(["Child_B", "Leaf"]));
    assert!(model.objects.iter().all(|o| !o.sheared));
    let child = model.objects.iter().find(|o| o.name == "Child_A").unwrap();
    let size = child.size.unwrap();
    assert!((size[1] - 0.5).abs() < NEAR && (size[2] - 2.0).abs() < NEAR);
}

#[test]
fn multi_material_prop() {
    let model = check("multi_material_prop");
    let label = std::fs::read(fixtures().join("blender/textures/fixture_label.png")).unwrap();
    assert!(model.images[0].data[..] == label, "the label isn't the PNG");
}

#[test]
fn awkward_prop() {
    let model = check("awkward_prop");
    let named = |name: &str| model.objects.iter().find(|o| o.name == name).unwrap();
    assert!(named("Sheared").sheared && !named("  spaced  out  ").sheared);
    assert!(named("Mirrored copy").mirrored);
    let details: Vec<&str> = model.left_out.iter().map(|i| i.detail.as_str()).collect();
    for part in ["light", "camera", "shape keys", "UV map", "glow"] {
        assert!(details.iter().any(|d| d.contains(part)), "{part}");
    }
}

#[test]
fn rigged_prop() {
    let model = check("rigged_prop");
    // Blender shows the boxes at x 5 and at twice their size. Applying the objects' own placement
    // to them would do that twice, so they come without a mesh, and say so.
    let details = |name: &str| {
        let item = model.left_out.iter().find(|i| i.name == name);
        item.unwrap().detail.as_str()
    };
    for name in ["Moved box", "Scaled box"] {
        assert!(details(name).contains("bones place it"));
    }
    assert!(details("Pixels without UVs").contains("no UV map"));
    let pixels = model.materials.iter().find(|m| m.name == "Pixels").unwrap();
    assert!(pixels.pixelated && pixels.color_image.is_some());
}

#[test]
fn the_checksum_is_the_files() {
    // Written by `sha256sum`: a second opinion on the checksum.
    let sums = std::fs::read_to_string(fixtures().join("glb/SHA256SUMS")).unwrap();
    for line in sums.lines() {
        let (sum, name) = line.split_once("  ").expect("sha256sum's format");
        let model = read_file(&fixtures().join("glb").join(name)).unwrap();
        assert_eq!(model.sha256, sum, "{name}");
    }
    assert_eq!(sums.lines().count(), 5);
}

/// Damaged files are refused or read as something else, but never crash the reader.
#[test]
fn damage_never_panics() {
    let mut random = 0x2E_u64;
    let mut next = |below: usize| {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        (random >> 33) as usize % below
    };
    for fixture in [
        "nested_parents",
        "multi_material_prop",
        "awkward_prop",
        "rigged_prop",
    ] {
        let path = fixtures().join(format!("glb/{fixture}.glb"));
        let whole = std::fs::read(path).unwrap();
        for length in 0..whole.len() {
            assert!(read_bytes(&whole[..length]).is_err(), "cut at {length}");
        }
        let mut read = 0;
        for _ in 0..3000 {
            let mut bytes = whole.clone();
            for _ in 0..=next(3) {
                let at = 12 + next(bytes.len() - 12);
                // Digits for digits, so that the description often stays readable JSON.
                bytes[at] = match bytes[at] {
                    b'0'..=b'9' => b'0' + next(10) as u8,
                    _ => next(256) as u8,
                };
            }
            read += usize::from(read_bytes(&bytes).is_ok());
        }
        assert!((1..3000).contains(&read), "{fixture}: {read} of 3000 read");
    }
}
