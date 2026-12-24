//! `asset.import` and `asset.check` in the adapter (roadmap 2E, decision 0018): the real templates
//! run in a real Luau against a stand-in for Studio's objects (`support/mock_studio.rs`).

use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::import::{
    Collision, ImportOptions, ImportOutcome, ImportPlan, LeftOutItem, ModelReport, ModelResult,
    Show, SourceFile,
};
use betterstudio_adapter_studio::test_support::{call, connection, linger};
use betterstudio_adapter_studio::{StudioAdapter, StudioTool};
use betterstudio_model_file::{ItemKind, LeftOut, Matrix, ModelFile, Why, read_bytes, read_file};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationError};
use serde_json::{Value, json};

use crate::glb;
use crate::mock_studio::{MockStudio, Ran, Then};
use crate::support::{LogDir, PATIENT, STUDIO, patient_config, world_config};

fn fixture(name: &str) -> ModelFile {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/glb");
    read_file(&folder.join(format!("{name}.glb"))).unwrap()
}

fn plan_with(file: &ModelFile, name: &str, options: ImportOptions) -> ImportPlan {
    ImportPlan::new(file, name.into(), options, &mut || Ok(())).unwrap()
}

fn source(file: &ModelFile) -> SourceFile {
    SourceFile {
        path: "props/it.glb".into(),
        sha256: file.sha256.clone(),
        bytes: file.bytes,
        made_with: file.made_with.clone(),
    }
}

struct Setup {
    studio: MockStudio,
    adapter: StudioAdapter,
    log: LogDir,
    file: ModelFile,
    options: ImportOptions,
}

/// How long a call that never gets an answer lasts in these tests.
const CUT_OFF: Duration = Duration::from_secs(5);

impl Setup {
    fn new(fixture_name: &str) -> Self {
        Self::with(fixture_name, "", PATIENT)
    }

    /// For a test in which an answer never comes: each call is cut off after [`CUT_OFF`].
    fn cut_off(fixture_name: &str) -> Self {
        Self::with(fixture_name, "", CUT_OFF)
    }

    /// With more options for the fake server, and this cap on each call.
    fn with(fixture_name: &str, more: &str, call_timeout: Duration) -> Self {
        let studio = MockStudio::open();
        let log = LogDir::new();
        let scenario = studio.scenario() + more;
        let mut config = world_config(&scenario, &log, call_timeout);
        config.settle_after = Duration::from_millis(600);
        // Time for a look that is cut off, and for another one.
        config.recovery_budget = CUT_OFF * 2 + Duration::from_secs(2);
        Self {
            adapter: StudioAdapter::new(config),
            studio,
            log,
            file: fixture(fixture_name),
            options: ImportOptions::default(),
        }
    }

    /// An adapter whose calls have a minute, with more options for the fake server.
    fn patient(&self, more: &str) -> StudioAdapter {
        let scenario = self.studio.scenario() + more;
        StudioAdapter::new(world_config(&scenario, &self.log, Duration::from_secs(60)))
    }

    async fn import(&self, name: &str) -> ImportOutcome {
        self.import_until(name, || false).await
    }

    /// An import that is cancelled as soon as `cancel` says so.
    async fn import_until(&self, name: &str, cancel: impl Fn() -> bool) -> ImportOutcome {
        let plan = plan_with(&self.file, name, self.options);
        let source = source(&self.file);
        let stop = async {
            while !cancel() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            OperationError {
                code: ErrorCode::Cancelled,
                message: "Cancelled.".into(),
                resource: None,
                details: Some(json!({ "reason": "cancel_requested", "all_gone": true })),
                retriable: false,
            }
        };
        self.adapter
            .import_model(&plan, STUDIO, source, false, stop, || Ok(()))
            .await
    }

    async fn check(&self, name: &str) -> ModelReport {
        let plan = plan_with(&self.file, name, self.options);
        let checked = self.adapter.check_model(&plan, STUDIO, source(&self.file));
        checked.await.unwrap().0
    }

    /// How many things in Workspace have the name.
    fn there(&self, name: &str) -> usize {
        self.studio.person(&format!(
            "local n = 0 for _, c in workspace:GetChildren() do if c.Name == {name:?} then n += 1 end end return n"
        ))
    }
}

/// Waits until `done` says so, and fails the test if that takes longer than [`PATIENT`].
async fn wait_until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < PATIENT, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

const FIXTURES: [&str; 5] = [
    "nested_parents",
    "lopsided_axes",
    "multi_material_prop",
    "awkward_prop",
    "rigged_prop",
];

#[track_caller]
fn assert_done(out: &ImportOutcome) {
    let report = &out.report;
    assert!(out.errors.is_empty(), "{:#?}\n{report:#?}", out.errors);
    assert_eq!(report.result, ModelResult::Matches, "{report:#?}");
    assert_eq!(out.change, Some(ChangeState::Verified));
}

#[tokio::test]
async fn every_fixture_is_built_and_read_back() {
    for show in [Show::Color, Show::AllMaps] {
        for name in FIXTURES {
            let mut s = Setup::new(name);
            s.options = ImportOptions {
                show,
                collision: Collision::Precise,
            };
            let out = s.import("Prop").await;
            assert_done(&out);
            assert_eq!(s.there("Prop"), 1);
            assert_eq!(s.check("Prop").await.result, ModelResult::Matches);
        }
    }
}

/// Checks that nothing was added, for this reason, and gives the message.
#[track_caller]
fn assert_refused(out: &ImportOutcome, code: ErrorCode, reason: &str) -> String {
    assert_eq!(out.change, None, "{out:#?}");
    let [error] = &out.errors[..] else {
        panic!("{:#?}", out.errors)
    };
    let given = error.details.as_ref().and_then(|d| d["reason"].as_str());
    assert_eq!(
        (error.code, given.unwrap_or_default()),
        (code, reason),
        "{error:#?}"
    );
    error.message.clone()
}

#[track_caller]
fn assert_differs(out: &ImportOutcome, whats: &[&str]) {
    assert_eq!(out.change, Some(ChangeState::Synced), "{out:#?}");
    assert_eq!(out.report.result, ModelResult::Differs);
    let found: Vec<&str> = (out.report.differences.first.iter())
        .map(|d| d.what.as_str())
        .collect();
    assert_eq!(found, whats, "{:#?}", out.report.differences);
    assert!(out.errors[0].message.contains(&out.report.summary));
}

const FIRST_PART: &str = "local part for _, d in workspace.Prop:GetDescendants() do \
                          if d:IsA('MeshPart') then part = d break end end ";

type Row = Vec<f64>;

fn numbers(value: &Value) -> Vec<f64> {
    let list = value.as_array().expect("a list").iter();
    list.map(|n| n.as_f64().expect("a number")).collect()
}

/// A corner of a file's mesh, placed in the scene: position, direction and UV.
fn placed(world: &Matrix, corner: &[f64]) -> Row {
    let column = |c: usize| [0, 1, 2].map(|r| world[r][c]);
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [0, 1, 2].map(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
    };
    let (x, y, z) = (column(0), column(1), column(2));
    // Directions turn with the inverse transpose, whose columns are these over the determinant.
    let turn = [cross(y, z), cross(z, x), cross(x, y)];
    let inside_out = (0..3).map(|i| x[i] * turn[0][i]).sum::<f64>().signum();
    let normal =
        [0, 1, 2].map(|r| inside_out * (0..3).map(|c| turn[c][r] * corner[3 + c]).sum::<f64>());
    let long = normal.iter().map(|n| n * n).sum::<f64>().sqrt();
    let mut row: Row = (0..3)
        .map(|r| (0..3).map(|c| world[r][c] * corner[c]).sum::<f64>() + world[r][3])
        .collect();
    row.extend(normal.map(|n| n / long));
    row.extend(&corner[6..]);
    row
}

#[tokio::test]
async fn every_corner_lands_where_blender_has_it() {
    for name in FIXTURES {
        let s = Setup::new(name);
        assert_done(&s.import("Prop").await);
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/glb");
        let text = std::fs::read_to_string(folder.join(format!("{name}.expected.json"))).unwrap();
        let expected: Value = serde_json::from_str(&text).unwrap();
        for (object, wanted) in expected["objects"].as_object().unwrap() {
            let Some(mesh) = wanted["mesh"].as_str() else {
                continue;
            };
            let rows: Vec<Vec<f64>> = wanted["world"]
                .as_array()
                .unwrap()
                .iter()
                .map(numbers)
                .collect();
            let world: Matrix = std::array::from_fn(|r| std::array::from_fn(|c| rows[r][c]));
            let pieces = expected["meshes"][mesh]["pieces"].as_array().unwrap();
            let wanted: Vec<Row> = (pieces.iter())
                .flat_map(|piece| piece["corners"].as_array().unwrap())
                .map(|corner| placed(&world, &numbers(corner)))
                .collect();
            // The object's own part, or the parts for its materials.
            let found: Vec<Row> = s.studio.person(&format!(
                "local out = {{}} \
                 for _, d in workspace.Prop:GetDescendants() do \
                   if d:IsA('MeshPart') and (d.Name == {object:?} or d.Parent.Name == {object:?} and d.Parent.ClassName == 'Model') then \
                     if d.Name == {object:?} or #d.Parent:GetChildren() == {} then \
                       for _, c in corners(d) do table.insert(out, c) end end end end \
                 return out",
                pieces.len()
            ));
            let near = |a: &Row, b: &Row| {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001)
            };
            let what = format!("{name}, {object:?}");
            assert_eq!(found.len(), 3 * triangles(pieces), "{what}");
            for row in &found {
                assert!(
                    wanted.iter().any(|w| near(w, row)),
                    "{what}: {row:?} is extra"
                );
            }
            for row in &wanted {
                assert!(
                    found.iter().any(|f| near(row, f)),
                    "{what}: {row:?} is missing"
                );
            }
            // Seen from the side its directions point to, every triangle is counter-clockwise.
            for t in found.chunks(3) {
                let edge = |i: usize| [0, 1, 2].map(|k| t[i][k] - t[0][k]);
                let (a, b) = (edge(1), edge(2));
                let front: f64 = (0..3)
                    .map(|i| {
                        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                        (a[j] * b[k] - a[k] * b[j]) * t[0][3 + i]
                    })
                    .sum();
                assert!(front > 0.0, "{what}: {t:?} is inside out");
            }
        }
    }
}

fn triangles(pieces: &[Value]) -> usize {
    let counts = pieces.iter().map(|p| p["triangles"].as_u64().unwrap());
    usize::try_from(counts.sum::<u64>()).unwrap()
}

#[tokio::test]
async fn the_add_is_one_call_that_never_waits_and_one_undo_takes_it_back() {
    let s = Setup::new("awkward_prop");
    let before: usize = s.studio.person("return #workspace:GetDescendants()");
    assert_done(&s.import("Prop").await);
    let ran = s.studio.ran();
    let adds: Vec<&Ran> = ran.iter().filter(|r| r.template == "import_add").collect();
    assert_eq!(adds.len(), 1);
    assert_eq!(adds[0].waits, 0);
    assert!(ran.iter().any(|r| r.waits > 0), "the stand-in does wait");
    assert_eq!(s.studio.person::<usize>("return #Studio.undo"), 1);
    s.studio.person::<()>("undo()");
    let after: usize = s.studio.person("return #workspace:GetDescendants()");
    assert_eq!((s.there("Prop"), after), (0, before));

    // Where Studio has no recording of the call open, the import makes its own.
    let s = Setup::new("awkward_prop");
    s.studio.person::<()>("Studio.no_recording = true");
    assert_done(&s.import("Prop").await);
    assert_eq!(s.studio.person::<usize>("return #Studio.undo"), 1);
    s.studio.person::<()>("undo()");
    assert_eq!(s.there("Prop"), 0);
    assert_eq!(s.check("Prop").await.result, ModelResult::NotThere);
}

#[tokio::test]
async fn a_local_build_says_what_it_is() {
    let s = Setup::new("multi_material_prop");
    let out = s.import("Prop").await;
    let local = serde_json::to_value(&out.report).unwrap()["local_build"].clone();
    assert_eq!(local["uploaded"], false);
    assert_eq!(local["roblox_asset_id"], Value::Null);
    let said = local.to_string();
    for word in [
        "saved and reopened",
        "no Roblox asset",
        "One unit in the file is one stud",
    ] {
        assert!(said.contains(word), "{word}: {said}");
    }
    assert!(out.report.summary.contains("isn't on Roblox"));
}

/// Nearly every material has these two numbers, so the answer says it once for all of them.
#[tokio::test]
async fn the_answer_says_that_metalness_and_roughness_numbers_arent_built() {
    for show in [Show::Color, Show::AllMaps] {
        let mut s = Setup::new("lopsided_axes");
        s.options.show = show;
        for material in &mut s.file.materials {
            (material.metallic, material.roughness) = (1.0, 0.1);
        }
        let out = s.import("Bar").await;
        assert_done(&out);
        for report in [&out.report, &s.check("Bar").await] {
            let not = &report.local_build.not_good_for;
            let said = |n: &String| {
                n.starts_with("Judging how metallic or rough") && n.contains("never built")
            };
            assert_eq!(not.iter().filter(|n| said(n)).count(), 1, "{not:#?}");
        }
    }
}

/// Studio's parts have one color, so colors on the vertices are lost, whatever the material.
#[tokio::test]
async fn colors_on_vertices_are_named_with_and_without_a_material() {
    let red = |file: &mut ModelFile, mesh: usize, piece: usize| {
        let piece = &mut file.meshes[mesh].pieces[piece];
        piece.colors = Some(vec![[1.0, 0.0, 0.0, 1.0]; piece.positions.len()]);
    };
    // All of the mesh without a material, one part of it without one, and one with one.
    for (fixture_name, bare) in [
        ("nested_parents", true),
        ("multi_material_prop", true),
        ("multi_material_prop", false),
    ] {
        let mut s = Setup::new(fixture_name);
        s.file.left_out.clear();
        let mesh = (s.file.objects.iter()).find_map(|o| o.mesh).unwrap();
        red(&mut s.file, mesh, 0);
        let pieces = &mut s.file.meshes[mesh].pieces;
        if bare {
            pieces[0].material = None;
        }
        let material = pieces[0].material;
        let out = s.import("Prop").await;
        assert_done(&out);
        let named = |i: &&LeftOutItem| i.detail.contains("vertices");
        let items = &out.report.left_out.first;
        let named: Vec<_> = items.iter().filter(named).collect();
        let [item] = named[..] else {
            panic!("once: {items:#?}")
        };
        let (kind, index) = match material {
            Some(material) => ("material", material),
            None => ("mesh", mesh),
        };
        assert_eq!((item.kind.as_str(), item.index), (kind, index), "{item:#?}");
        assert!(!item.changed);
        let summary = &out.report.summary;
        assert!(!summary.contains("match it"), "{summary}");
        assert!(summary.contains("It isn't the whole file"), "{summary}");
    }
}

/// See-through parts of a picture are only lost where the material would show them.
#[tokio::test]
async fn see_through_parts_of_a_picture_are_named_only_if_they_show() {
    use betterstudio_model_file::Alpha::{Blended, Cutoff, Ignored};
    let picture = |alpha: u8| {
        let mut pixels = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 100, 50, 255]));
        pixels.put_pixel(1, 2, image::Rgba([200, 100, 50, alpha]));
        let mut png = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
        png.into_inner()
    };
    for (least, own, alpha, lost) in [
        (128, 1.0, Ignored, false),
        (128, 1.0, Blended, true),
        (255, 1.0, Blended, false),
        (128, 1.0, Cutoff(0.5), false),
        (128, 1.0, Cutoff(0.6), true),
        (128, 0.8, Cutoff(0.5), true),
        // Nothing of the surface shows, in Studio too.
        (128, 0.4, Cutoff(0.5), false),
    ] {
        let mut s = Setup::new("multi_material_prop");
        let material = (s.file.materials.iter())
            .position(|m| m.color_image.is_some())
            .unwrap();
        let image = s.file.materials[material].color_image.unwrap();
        let image = &mut s.file.images[image];
        image.data = picture(least).into();
        (image.width, image.height) = (4, 4);
        image.format = betterstudio_model_file::ImageFormat::Png;
        s.file.materials[material].alpha = alpha;
        s.file.materials[material].color[3] = own;
        let out = s.import("Prop").await;
        assert_done(&out);
        let mut items = out.report.left_out.first.iter();
        let named = items.any(|i| i.index == material && i.detail.contains("see-through"));
        assert_eq!(named, lost, "{least} {own} {alpha:?}");
    }
}

/// One material on two pieces, of which one has no UV map: they are one part, so both lose the
/// pictures, and the answer says why.
#[tokio::test]
async fn a_piece_that_loses_its_pictures_to_another_is_named() {
    let mut s = Setup::new("multi_material_prop");
    s.file.left_out.clear();
    let pictured = |m: Option<usize>| m.is_some_and(|m| s.file.materials[m].color_image.is_some());
    let mesh = (s.file.meshes.iter())
        .position(|mesh| mesh.pieces.iter().any(|p| pictured(p.material)))
        .unwrap();
    let pieces = &s.file.meshes[mesh].pieces;
    let mut bare = (pieces.iter().find(|p| pictured(p.material)))
        .unwrap()
        .clone();
    bare.uvs = None;
    s.file.meshes[mesh].pieces.push(bare);
    let out = s.import("Prop").await;
    assert_done(&out);
    let items = &out.report.left_out.first;
    let named = items
        .iter()
        .filter(|i| i.detail.contains("has a UV map too"));
    let named: Vec<_> = named.collect();
    assert_eq!(named.len(), 1, "{items:#?}");
    assert_eq!((named[0].kind.as_str(), named[0].index), ("mesh", mesh));
}

#[tokio::test]
async fn a_reopened_model_is_reported_as_empty() {
    let s = Setup::new("multi_material_prop");
    assert_done(&s.import("Prop").await);
    s.studio.person::<()>("reopen()");
    let report = s.check("Prop").await;
    assert_eq!(report.result, ModelResult::Empty, "{report:#?}");
    assert!(report.objects.iter().any(|o| o.empty));
    assert!(report.summary.contains("empty"));
    let out = s.import("Prop").await;
    assert_refused(&out, ErrorCode::InvalidRequest, "name_taken");
    assert_eq!(s.there("Prop"), 1);
}

#[tokio::test]
async fn a_second_copy_needs_a_name_of_its_own() {
    let s = Setup::new("nested_parents");
    assert_done(&s.import("Prop").await);
    let out = s.import("Prop").await;
    let said = assert_refused(&out, ErrorCode::InvalidRequest, "name_taken");
    assert_eq!(out.report.result, ModelResult::NameTaken);
    assert!(said.contains("another `name`"), "{said}");
    assert!(said.contains("isn't from this import"), "{said}");
    assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
    assert_done(&s.import("Prop 2").await);
    assert_eq!((s.there("Prop"), s.there("Prop 2")), (1, 1));
}

#[tokio::test]
async fn something_that_looked_like_the_model_before_isnt_taken_for_it() {
    let s = Setup::cut_off("nested_parents");
    assert_done(&s.import("Prop").await);
    s.studio.then("import_add", 2, Then::Never);
    let out = s.import("Other").await;
    assert_refused(&out, ErrorCode::Timeout, "");
    assert_eq!((s.there("Prop"), s.there("Other")), (1, 0));
}

#[tokio::test]
async fn two_imports_at_once_never_mix() {
    let s = Setup::new("multi_material_prop");
    // Without the edit turn the core gives one of them at a time.
    let (a, b) = tokio::join!(s.import("A"), s.import("B"));
    for (out, name) in [(&a, "A"), (&b, "B")] {
        if out.change.is_some() {
            assert_done(out);
        } else {
            assert_refused(out, ErrorCode::CapabilityUnavailable, "run_lost");
        }
        assert_eq!(s.there(name), usize::from(out.change.is_some()));
    }
}

#[tokio::test]
async fn a_name_taken_while_preparing_is_seen_by_the_add() {
    let s = Setup::new("nested_parents");
    s.studio.before(
        "import_add",
        1,
        "local f = Instance.new('Folder') f.Name = 'Prop' f.Parent = workspace",
    );
    let out = s.import("Prop").await;
    assert_refused(&out, ErrorCode::InvalidRequest, "name_taken");
    let class: String = s.studio.person("return workspace.Prop.ClassName");
    assert_eq!((s.there("Prop"), class.as_str()), (1, "Folder"));
}

/// The add checks everything decision 0018 rule 4 names. Each line changes one thing that no other
/// check would see.
#[tokio::test]
async fn a_model_changed_while_it_was_prepared_isnt_added() {
    let find = "local _, run = next(shared.BetterStudioImports) local model = run.made[1].instance \
                local part, plain, look for _, d in model:GetDescendants() do \
                  if d:IsA('MeshPart') then \
                    if d.TextureContent ~= nothing then part = part or d else plain = plain or d end \
                  elseif d:IsA('SurfaceAppearance') then look = look or d end end ";
    let color = [
        "part.Name = 'Mine'",
        "force(part, 'ClassName', 'Part')",
        "part.Parent = part.Parent ~= model and model or plain",
        "part.Parent = nil",
        "part.Size = Vector3.new(1, 2, 3)",
        "part.CFrame = CFrame.new(9, 9, 9)",
        "force(part, 'MeshContent', other_mesh(1))",
        "part.TextureContent = other_picture(part.TextureContent)",
        "part.TextureContent = nothing",
        "plain.TextureContent = part.TextureContent",
        "Instance.new('Folder').Parent = part",
        "table.remove(run.made).instance:Destroy()",
    ];
    let maps = [
        "look.Parent = plain or model",
        "force(look, 'ColorMapContent', other_picture(look.ColorMapContent))",
        "force(look, 'NormalMapContent', other_picture(look.ColorMapContent))",
        "force(look, 'RoughnessMapContent', other_picture(look.ColorMapContent))",
        "force(look, 'MetalnessMapContent', other_picture(look.ColorMapContent))",
    ];
    let color = color.map(|change| (Show::Color, change));
    let maps = maps.map(|change| (Show::AllMaps, change));
    for (show, change) in color.into_iter().chain(maps) {
        let mut s = Setup::new("multi_material_prop");
        s.options.show = show;
        s.studio
            .before("import_add", 1, &format!("{find} {change}"));
        let out = s.import("Prop").await;
        assert_eq!(s.there("Prop"), 0, "{change}");
        assert_refused(&out, ErrorCode::CapabilityUnavailable, "prepared_changed");
    }
}

/// Everything the read back compares, one thing at a time: `compare.rs` can't lose one of them
/// without this seeing it.
#[tokio::test]
async fn every_way_a_model_can_differ_is_named() {
    let find = "local part, plain, look, group for _, d in workspace.Prop:GetDescendants() do \
                  if d:IsA('MeshPart') then \
                    if d.TextureContent ~= nothing then part = part or d else plain = plain or d end \
                  elseif d:IsA('SurfaceAppearance') then look = look or d \
                  elseif d:IsA('Model') then group = group or d end end \
                local turned = CFrame.new(0, 0, 0, 0.9998, -0.02, 0, 0.02, 0.9998, 0, 0, 0, 1) ";
    let color: &[(&str, &[&str])] = &[
        (
            "part.CFrame = CFrame.new(0, 0.0015, 0) * part.CFrame",
            &["position"],
        ),
        ("part.CFrame = part.CFrame * turned", &["rotation"]),
        // A small turn: the far end of a part 4 studs long is 0.006 studs off.
        (
            "part.CFrame = part.CFrame * CFrame.new(0, 0, 0, 0.9999989, -0.0015, 0, 0.0015, 0.9999989, 0, 0, 0, 1)",
            &["rotation"],
        ),
        (
            "part.PivotOffset = CFrame.new(0.0015, 0, 0) * part.PivotOffset",
            &["pivot"],
        ),
        (
            "part.PivotOffset = part.PivotOffset * turned",
            &["pivot_rotation"],
        ),
        (
            "group.WorldPivot = CFrame.new(0, 0, 0.0015) * group.WorldPivot",
            &["position"],
        ),
        (
            "group.WorldPivot = group.WorldPivot * turned",
            &["rotation"],
        ),
        (
            "part.Size = part.Size + Vector3.new(0, 0.0015, 0)",
            &["size"],
        ),
        ("force(part, 'MeshContent', other_mesh(1))", &["triangles"]),
        ("force(part, 'MeshContent', nothing)", &["empty"]),
        (
            "force(plain, 'CollisionFidelity', Enum.CollisionFidelity.Hull)",
            &["collision"],
        ),
        // `part` is flat, and the stand-in gives a flat part no hull.
        (
            "force(part, 'CollisionFidelity', Enum.CollisionFidelity.Hull)",
            &["collision", "solid"],
        ),
        ("part.CanCollide = false", &["collides"]),
        ("part.Anchored = false", &["anchored"]),
        ("Studio.ghost = part", &["solid"]),
        ("part.Material = Enum.Material.Neon", &["material"]),
        ("part.Color = Color3.fromRGB(1, 2, 3)", &["color"]),
        ("part.Transparency = 0.5", &["transparency"]),
        ("part.DoubleSided = not part.DoubleSided", &["double_sided"]),
        (
            "part.TextureContent = other_picture(part.TextureContent)",
            &["color_picture"],
        ),
        (
            "part.TextureContent = stretched(part.TextureContent)",
            &["color_picture"],
        ),
        (
            "part.TextureContent = stretched(part.TextureContent, true)",
            &["color_picture"],
        ),
        ("part.TextureContent = nothing", &["color_picture"]),
        (
            "plain.TextureContent = part.TextureContent",
            &["color_picture"],
        ),
        ("Studio.room = 0", &["triangles", "color_picture"]),
        ("workspace.Prop.Name = 'Mine'", &["name"]),
        ("part.Name = 'Mine'", &["missing", "unexpected"]),
        ("part.Parent = workspace.Prop", &["missing", "unexpected"]),
        ("part:Destroy()", &["missing"]),
        ("Instance.new('Folder').Parent = part", &["unexpected"]),
        ("force(part, 'ClassName', 'Part')", &["class"]),
        ("force(part, 'Transparency', nil)", &["unreadable"]),
        // Within what decision 0018 rule 7 allows.
        ("part.CFrame = CFrame.new(0, 0.0008, 0) * part.CFrame", &[]),
    ];
    let maps: &[(&str, &[&str])] = &[
        (
            "force(look, 'ColorMapContent', other_picture(look.ColorMapContent))",
            &["color_picture"],
        ),
        (
            "force(look, 'NormalMapContent', other_picture(look.ColorMapContent))",
            &["normal_picture"],
        ),
        (
            "force(look, 'RoughnessMapContent', other_picture(look.ColorMapContent))",
            &["roughness_picture"],
        ),
        (
            "force(look, 'MetalnessMapContent', other_picture(look.ColorMapContent))",
            &["metalness_picture"],
        ),
    ];
    for (show, cases) in [(Show::Color, color), (Show::AllMaps, maps)] {
        for (act, whats) in cases {
            let mut s = Setup::new("multi_material_prop");
            s.options.show = show;
            s.studio.before("import_read", 1, &format!("{find} {act}"));
            let out = s.import("Prop").await;
            let mut found: Vec<&str> = (out.report.differences.first.iter())
                .map(|d| d.what.as_str())
                .collect();
            // Of something else, or of something that can't be read, nothing matches.
            let rest = ["class", "unreadable"].contains(whats.first().unwrap_or(&""));
            if rest || act.contains("room") {
                assert_eq!(found.first(), whats.first(), "{act}: {out:#?}");
                assert!(whats.iter().all(|what| found.contains(what)), "{act}");
                found.clear();
            } else {
                assert_eq!(&found, whats, "{act}: {:#?}", out.report.differences);
            }
            if whats.is_empty() {
                assert_done(&out);
            } else {
                assert_eq!(out.change, Some(ChangeState::Synced), "{act}");
                assert_eq!(out.report.result, ModelResult::Differs, "{act}");
            }
        }
    }
}

#[tokio::test]
async fn what_a_person_does_before_the_read_back_is_reported_and_left_alone() {
    let first = |act: &str| format!("{FIRST_PART} {act}");
    for (act, whats) in [
        (
            "part.CFrame = CFrame.new(1, 2, 3)",
            &["position", "solid"][..],
        ),
        ("part.Name = 'Mine'", &["missing", "unexpected"]),
        ("part:Destroy()", &["missing"]),
        ("part.Color = Color3.fromRGB(1, 2, 3)", &["color"]),
        ("part.CanCollide = false", &["collides"]),
        ("Instance.new('Folder').Parent = part", &["unexpected"]),
        ("workspace.Prop.Name = 'Mine'", &["name"]),
    ] {
        let s = Setup::new("lopsided_axes");
        s.studio.before("import_read", 1, &first(act));
        let out = s.import("Prop").await;
        assert_differs(&out, whats);
        assert_eq!(s.studio.count("import_add"), 1, "{act}");
    }

    let s = Setup::new("lopsided_axes");
    s.studio
        .before("import_read", 1, "workspace.Prop:Destroy()");
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Synced));
    assert_eq!(out.report.result, ModelResult::NotThere);
    assert!(
        out.errors[0]
            .message
            .contains("isn't in the place any more")
    );
    assert_eq!(s.there("Prop"), 0, "it isn't put back");
}

#[tokio::test]
async fn an_add_whose_answer_is_lost_is_found_and_never_sent_again() {
    for then in [Then::Silence, Then::Exit] {
        let s = Setup::cut_off("nested_parents");
        s.studio.then("import_add", 1, then);
        let out = s.import("Prop").await;
        assert_done(&out);
        assert!(out.warnings.iter().any(|w| w.message.contains("was lost")));
        assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
        assert_eq!(s.adapter.imports_in_doubt(None), 0);
        assert_refused(
            &s.import("Prop").await,
            ErrorCode::InvalidRequest,
            "name_taken",
        );
        assert_eq!(s.there("Prop"), 1);
    }
}

/// Whatever the answer to the add says, a model that is there was added.
#[tokio::test]
async fn a_model_that_is_there_is_never_called_missing() {
    let s = Setup::new("nested_parents");
    s.studio.then("import_add", 1, Then::Gone);
    let out = s.import("Prop").await;
    assert_done(&out);
    assert!(out.warnings.iter().any(|w| w.message.contains("was added")));

    // Nobody can look: it may be there, so it isn't to be sent again just like that.
    let s = Setup::new("nested_parents");
    s.studio.then("import_add", 1, Then::Gone);
    (1..=20).for_each(|nth| s.studio.then("import_read", nth, Then::Exit));
    let out = s.import("Prop").await;
    assert_eq!(out.report.result, ModelResult::Unknown, "{out:#?}");
    assert_eq!(out.change, Some(ChangeState::Unknown));
    let said = &out.errors[0].message;
    assert!(!said.contains("not added"), "nobody knows that: {said}");
    assert!(said.contains("asset.check"), "{said}");
    assert!(!out.errors[0].retriable);
    // It is there, and the next look settles it.
    assert_eq!(s.adapter.imports_in_doubt(None), 1);
    (1..=20).for_each(|nth| s.studio.then("import_read", nth, Then::Answer));
    assert_eq!(s.check("Prop").await.result, ModelResult::Matches);
    assert_eq!(s.adapter.imports_in_doubt(None), 0);
}

/// The mark the add leaves says that it ran, also when its model is gone before anybody looked.
#[tokio::test]
async fn an_added_model_that_was_undone_at_once_was_still_added() {
    let s = Setup::cut_off("nested_parents");
    s.studio.then("import_add", 1, Then::Silence);
    s.studio.before("import_read", 1, "undo()");
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Synced), "{out:#?}");
    assert_eq!(out.report.result, ModelResult::NotThere);
    let said = &out.errors[0].message;
    assert!(said.contains("removed or undone"), "{said}");
    assert_eq!(s.there("Prop"), 0);
}

/// The same when Studio said that it never got the add.
#[tokio::test]
async fn an_added_model_that_studio_denied_and_was_undone_was_still_added() {
    let s = Setup::new("nested_parents");
    s.studio.then("import_add", 1, Then::Gone);
    s.studio.before("import_read", 1, "undo()");
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Synced), "{out:#?}");
    assert_eq!(out.report.result, ModelResult::NotThere);
    let said = &out.errors[0].message;
    assert!(said.contains("removed or undone"), "{said}");
}

/// The add said that it added nothing. When nobody can look at the place then, the import isn't to
/// be sent again just like that, though the add's own error would allow it.
#[tokio::test]
async fn a_refused_add_that_nobody_can_check_isnt_to_be_sent_again() {
    for reads in [Then::Answer, Then::Exit] {
        let s = Setup::new("nested_parents");
        let busy = "Studio.no_recording = true Studio.busy_recording = true";
        s.studio.before("import_add", 1, busy);
        (1..=20).for_each(|nth| s.studio.then("import_read", nth, reads));
        let out = s.import("Prop").await;
        assert_refused(
            &out,
            ErrorCode::CapabilityUnavailable,
            "recording_unavailable",
        );
        assert_eq!(out.errors[0].retriable, reads == Then::Answer, "{out:#?}");
    }
}

/// The model was added, so nothing may invite an agent to send it again.
#[tokio::test]
async fn an_added_model_that_cant_be_read_back_isnt_to_be_sent_again() {
    let s = Setup::new("nested_parents");
    (1..=20).for_each(|nth| s.studio.then("import_read", nth, Then::Exit));
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Synced), "{out:#?}");
    assert_eq!(out.report.result, ModelResult::Unknown);
    assert!(out.errors[0].message.contains("asset.check"));
    assert!(!out.errors[0].retriable);
}

/// The one who asks may have been answered already: then the model isn't added.
#[tokio::test]
async fn it_asks_right_before_the_add() {
    let s = Setup::new("nested_parents");
    let plan = plan_with(&s.file, "Prop", s.options);
    let prepared = || {
        let steps = s.studio.ran();
        assert_eq!(steps.last().unwrap().step, "end");
        Err(OperationError {
            code: ErrorCode::Cancelled,
            message: "Too late".into(),
            resource: None,
            details: Some(json!({ "reason": "cancel_requested" })),
            retriable: false,
        })
    };
    let out = s
        .adapter
        .import_model(
            &plan,
            STUDIO,
            source(&s.file),
            false,
            std::future::pending(),
            prepared,
        )
        .await;
    let said = assert_refused(&out, ErrorCode::Cancelled, "cancel_requested");
    assert!(
        said.starts_with("Too late. The model was not added"),
        "{said}"
    );
    assert_eq!((s.there("Prop"), s.studio.count("import_add")), (0, 0));
}

#[tokio::test]
async fn an_add_that_never_reached_studio_is_said_not_to_have_landed() {
    let s = Setup::cut_off("nested_parents");
    s.studio.then("import_add", 1, Then::Never);
    let started = std::time::Instant::now();
    let out = s.import("Prop").await;
    let said = assert_refused(&out, ErrorCode::Timeout, "");
    assert!(said.contains("was not added"), "{said}");
    // The call, and the 0.6 s this test gives Studio to get to it.
    assert!(started.elapsed() > CUT_OFF + Duration::from_millis(600));
    assert_eq!((s.there("Prop"), s.adapter.imports_in_doubt(None)), (0, 0));
    assert_done(&s.import("Prop").await);
    assert_eq!(s.there("Prop"), 1);
}

#[tokio::test]
async fn an_add_nobody_can_settle_stays_unknown_until_studio_shows_it() {
    // Studio is stuck: it gets to the add, and to every look at it, only when the test says.
    let s = Setup::cut_off("nested_parents");
    s.studio.then("import_add", 1, Then::Later);
    for nth in 1..=20 {
        s.studio.then("import_read", nth, Then::Never);
    }
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Unknown), "{out:#?}");
    assert_eq!(out.report.result, ModelResult::Unknown);
    assert!(out.errors[0].message.contains("asset.check"));
    assert!(!out.errors[0].retriable, "it may still land");
    assert_eq!(s.adapter.imports_in_doubt(Some(STUDIO)), 1);
    let looks = s.log.count("luau import");

    // Another import keeps what the first one prepared, so the first can still land.
    let out = s.import("Other").await;
    assert!(s.log.count("luau import") > looks);
    assert!(
        out.warnings
            .iter()
            .any(|w| w.message.contains("still unknown")),
        "{out:#?}"
    );
    let answers = s.studio.do_the_rest();
    assert!(
        answers[0]["text"]
            .as_str()
            .unwrap()
            .contains("\"added\":true"),
        "{answers:?}"
    );
    for nth in 1..=20 {
        s.studio.then("import_read", nth, Then::Answer);
    }
    assert_eq!(s.check("Prop").await.result, ModelResult::Matches);
    assert_eq!(s.there("Prop"), 1);
}

#[tokio::test]
async fn a_place_closed_while_the_add_was_out_is_on_the_lost_list() {
    let s = Setup::cut_off("nested_parents");
    s.studio.then("import_add", 1, Then::Never);
    s.studio.before("import_read", 1, "reopen()");
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Unknown), "{out:#?}");
    assert!(out.errors[0].message.contains("forgot"));
    assert_eq!(s.adapter.imports_in_doubt(None), 0);
    let revisions = s.adapter.revisions();
    let lost: Vec<_> = revisions.lost().collect();
    assert_eq!(lost.len(), 1);
    assert!(format!("{lost:?}").contains("Workspace.Prop"));
}

#[tokio::test]
async fn a_place_closed_while_preparing_adds_nothing() {
    for step in ["meshes", "parts", "end"] {
        let s = Setup::new("multi_material_prop");
        s.studio.before(step, 1, "reopen()");
        let out = s.import("Prop").await;
        assert_refused(&out, ErrorCode::CapabilityUnavailable, "run_lost");
        assert_eq!((s.there("Prop"), s.studio.count("import_add")), (0, 0));
    }
}

#[tokio::test]
async fn a_prepare_call_that_fails_means_no_add() {
    for then in [Then::Silence, Then::Exit, Then::Never] {
        let s = Setup::cut_off("multi_material_prop");
        s.studio.then("import_prepare", 3, then);
        let out = s.import("Prop").await;
        assert_eq!(out.change, None, "{out:#?}");
        assert!(out.errors[0].message.contains("was not added"));
        assert_eq!((s.there("Prop"), s.studio.count("import_add")), (0, 0));
        assert_done(&s.import("Prop").await);
    }
    let s = Setup::new("multi_material_prop");
    s.studio.person::<()>("Studio.room = 0");
    let out = s.import("Prop").await;
    let said = assert_refused(&out, ErrorCode::CapabilityUnavailable, "not_prepared");
    assert!(said.contains("mesh"), "{said}");
    // Studio's own words are only in the details (decision 0007 rule 7).
    let error = &out.errors[0];
    let studio_text = error.details.as_ref().unwrap()["studio_text"]
        .as_str()
        .unwrap();
    assert!(
        !studio_text.is_empty() && !said.contains(studio_text),
        "{error:#?}"
    );
    assert_eq!(s.there("Prop"), 0);
}

/// The daemon runs each request on a thread with 2 MiB of stack, and a stack that overflows ends the
/// whole daemon. An import nests many calls, so it must do with half of that.
#[test]
fn an_import_leaves_room_on_the_stack() {
    let run = || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        runtime.unwrap().block_on(async {
            let s = Setup::new("multi_material_prop");
            s.studio.then("import_add", 1, Then::Exit);
            assert_done(&s.import("Prop").await);
        });
    };
    let small = std::thread::Builder::new().stack_size(1024 * 1024);
    small.spawn(run).unwrap().join().unwrap();
}

/// Cancelled after each of its calls in turn: nothing is there, or the whole model is and the
/// answer says so. Importing it again never makes a second one.
#[tokio::test]
async fn a_cancelled_import_leaves_nothing_or_the_whole_model() {
    let calls = {
        let s = Setup::new("multi_material_prop");
        assert_done(&s.import("Prop").await);
        s.studio.ran().len()
    };
    let (mut cancelled, mut finished) = (0, 0);
    for after in 0..=calls {
        let s = Setup::new("multi_material_prop");
        let out = s
            .import_until("Prop", || s.studio.ran().len() >= after)
            .await;
        if out.change.is_none() {
            assert_refused(&out, ErrorCode::Cancelled, "cancel_requested");
            assert_eq!(out.report.result, ModelResult::NotThere);
            assert_eq!((s.there("Prop"), s.studio.count("import_add")), (0, 0));
            assert_done(&s.import("Prop").await);
            cancelled += 1;
        } else {
            assert_done(&out);
            let again = s.import("Prop").await;
            assert_refused(&again, ErrorCode::InvalidRequest, "name_taken");
            finished += 1;
        }
        assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
    }
    assert!(cancelled >= 4 && finished >= 2, "{cancelled}, {finished}");
}

/// Studio can be busy with a prepare call for longer than whoever cancels has to wait (decision
/// 0017 rule 6: 5 s). The import's last look is given 2.5 s of that, and gets no answer here. A
/// late answer is only tried again if the machine was seen to stand still meanwhile.
#[tokio::test]
async fn a_cancel_doesnt_wait_for_a_busy_studio() {
    for _ in 0..3 {
        let watch = PauseWatch::start();
        let took = cancel_while_studio_is_busy().await;
        let paused = watch.longest_pause();
        if took < Duration::from_secs(4) {
            return;
        }
        assert!(
            paused > Duration::from_millis(500),
            "the cancel was answered after {took:?}, and the machine didn't stand still"
        );
    }
    panic!("the machine stood still in each of the three tries");
}

/// Notices when the whole machine stands still. It has a thread of its own, because a product that
/// blocks the test's runtime isn't a machine that stands still.
struct PauseWatch {
    done: Arc<AtomicBool>,
    thread: JoinHandle<Duration>,
}

impl PauseWatch {
    fn start() -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let ended = done.clone();
        let thread = std::thread::spawn(move || {
            let mut longest = Duration::ZERO;
            while !ended.load(Ordering::Relaxed) {
                let asleep = Instant::now();
                std::thread::sleep(Duration::from_millis(20));
                longest = longest.max(asleep.elapsed());
            }
            longest
        });
        Self { done, thread }
    }

    /// The longest that a sleep of 20 ms took since the start.
    fn longest_pause(self) -> Duration {
        self.done.store(true, Ordering::Relaxed);
        self.thread.join().unwrap()
    }
}

/// Checks everything about such a cancel but how long its answer took, and gives that.
async fn cancel_while_studio_is_busy() -> Duration {
    let s = Setup::new("multi_material_prop");
    s.studio.then("import_prepare", 2, Then::Later);
    s.studio.then("import_read", 1, Then::Never);
    // Seen by the test itself: the import may be late to ask whether it was cancelled.
    let cancelled = Cell::new(None);
    let cancel = async {
        let busy = || s.studio.times_asked("import_prepare") == 2;
        wait_until("the second prepare call", busy).await;
        cancelled.set(Some(Instant::now()));
    };
    let import = async {
        let out = s.import_until("Prop", || cancelled.get().is_some()).await;
        (out, cancelled.get().expect("it ended by itself").elapsed())
    };
    let ((out, took), ()) = tokio::join!(import, cancel);
    assert_refused(&out, ErrorCode::Cancelled, "cancel_requested");
    assert_eq!(
        out.report.result,
        ModelResult::NotAdded,
        "nobody could look"
    );
    // The call it left behind can't bring the model back, nor get into the next import's way.
    assert_done(&s.import("Prop").await);
    s.studio.do_the_rest();
    assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
    took
}

#[tokio::test]
async fn a_cancelled_import_names_every_server_it_leaves_running() {
    // Both the server that starts for it, and the one that starts for its last look, are cut short.
    let mut s = Setup::new("multi_material_prop");
    s.adapter = s.patient(",slow_start_ms=60000");
    linger(connection(&s.adapter), Duration::from_secs(5));
    let starts = || s.log.count("initialize") == 1;
    let out = s.import_until("Prop", starts).await;
    assert_refused(&out, ErrorCode::Cancelled, "cancel_requested");
    let mut pids = s.log.pids();
    // Named in order, and Windows doesn't give out process IDs in order.
    pids.sort_unstable();
    assert_eq!(pids.len(), 2);
    assert!(pids.iter().all(|pid| s.log.runs(*pid)));
    assert_eq!(s.adapter.servers_slow_to_exit(), pids);
    s.adapter.shutdown().await;
    s.log.assert_all_gone();
}

#[tokio::test]
async fn a_cancelled_import_names_the_server_it_was_the_last_to_use() {
    // Another agent's call gave the server up, and it stayed only for the import. The last look
    // gets a new one, and is done long before the first has gone.
    let mut s = Setup::new("multi_material_prop");
    s.adapter = s.patient(",never_answer=1:inspect_instance");
    s.studio.then("import_prepare", 2, Then::Never);
    let c = connection(&s.adapter);
    c.server_info().await.unwrap();
    linger(c, Duration::from_secs(5));
    let given_up = AtomicBool::new(false);
    let other = async {
        let busy = || s.studio.times_asked("import_prepare") >= 2;
        wait_until("the second prepare call", busy).await;
        let ends = Instant::now() + Duration::from_secs(3);
        let ask = call(c, StudioTool::InspectInstance, serde_json::Map::new());
        deadline::within(ends, ask).await.unwrap_err();
        assert_eq!(s.log.count("tools/call inspect_instance"), 1);
        given_up.store(true, Ordering::Relaxed);
    };
    let import = async {
        let out = s
            .import_until("Prop", || given_up.load(Ordering::Relaxed))
            .await;
        assert_refused(&out, ErrorCode::Cancelled, "cancel_requested");
        let first = s.log.pids()[0];
        assert!(s.log.runs(first));
        assert_eq!(s.adapter.servers_slow_to_exit(), [first]);
    };
    tokio::join!(other, import);
    s.adapter.shutdown().await;
    s.log.assert_all_gone();
}

/// Once the add is out, only what Studio shows can say how the import ended.
#[tokio::test]
async fn a_cancel_during_the_add_waits_for_the_truth() {
    let s = Setup::cut_off("nested_parents");
    s.studio.then("import_add", 1, Then::Silence);
    let adding = || s.studio.count("import_add") == 1;
    let out = s.import_until("Prop", adding).await;
    assert_done(&out);
    assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
}

#[tokio::test]
async fn a_stopping_daemon_ends_an_import_before_the_add() {
    let s = Setup::new("multi_material_prop");
    s.adapter.wind_down_handle()();
    let out = s.import("Prop").await;
    assert_refused(&out, ErrorCode::Cancelled, "daemon_stopping");
    assert_eq!(s.studio.count("import_add"), 0);
}

#[tokio::test]
async fn only_a_fixture_copy_in_edit_is_built_in() {
    for (more, code, reason) in [
        (
            ",place=My Game.rbxl",
            ErrorCode::PermissionDenied,
            "not_a_fixture",
        ),
        (",cloud", ErrorCode::PermissionDenied, "not_a_fixture"),
        (
            ",playtest=already",
            ErrorCode::CapabilityUnavailable,
            "not_edit",
        ),
    ] {
        let s = Setup::with("nested_parents", more, PATIENT);
        let out = s.import("Prop").await;
        assert_refused(&out, code, reason);
        assert_eq!(s.studio.count("import_prepare"), 0, "{more}");
    }
    // The templates look for themselves too.
    for (change, code, reason) in [
        (
            "Studio.edit = false",
            ErrorCode::CapabilityUnavailable,
            "not_edit",
        ),
        (
            "workspace.BetterStudioFixture:Destroy()",
            ErrorCode::PermissionDenied,
            "not_a_fixture",
        ),
        (
            "force(game, 'PlaceId', 7)",
            ErrorCode::PermissionDenied,
            "not_a_fixture",
        ),
        (
            "force(game, 'GameId', 7)",
            ErrorCode::PermissionDenied,
            "not_a_fixture",
        ),
    ] {
        for when in ["begin", "import_add"] {
            let s = Setup::new("nested_parents");
            s.studio.before(when, 1, change);
            assert_refused(&s.import("Prop").await, code, reason);
            assert_eq!(s.there("Prop"), 0);
        }
    }
    let s = Setup::new("nested_parents");
    s.studio
        .person::<()>("Studio.no_recording = true Studio.busy_recording = true");
    let out = s.import("Prop").await;
    assert_refused(
        &out,
        ErrorCode::CapabilityUnavailable,
        "recording_unavailable",
    );
    assert_eq!(s.there("Prop"), 0);
}

#[tokio::test]
async fn it_builds_in_the_studio_that_was_named() {
    let s = Setup::with("nested_parents", ",two_studios", PATIENT);
    assert_done(&s.import("Prop").await);
    assert!(s.studio.ran().iter().all(|r| r.studio_id == STUDIO));
}

#[tokio::test]
async fn a_dry_run_calls_nothing() {
    let s = Setup::new("awkward_prop");
    let plan = plan_with(&s.file, "Prop", s.options);
    let out = s
        .adapter
        .import_model(
            &plan,
            STUDIO,
            source(&s.file),
            true,
            std::future::pending(),
            || Ok(()),
        )
        .await;
    assert_eq!(out.change, Some(ChangeState::Planned));
    assert_eq!(out.report.result, ModelResult::Planned);
    assert_eq!(out.report.needs.parts, 4);
    assert!(s.log.lines().is_empty());
}

#[tokio::test]
async fn awkward_names_and_twins_are_kept_apart() {
    let s = Setup::new("lopsided_axes");
    let mut file = s.file.clone();
    let nasty = "]]==] error('no') \\ \"箱\" \u{202e}__BETTERSTUDIO_DATA__";
    for object in &mut file.objects {
        object.name = nasty.into();
    }
    let s = Setup { file, ..s };
    let out = s.import(nasty).await;
    assert_done(&out);
    assert!(out.report.objects.iter().all(|o| o.name == nasty));

    // Two of the twins swap places: each is still compared with the one it is nearest to.
    let plan = plan_with(&s.file, nasty, s.options);
    let checked = s.adapter.check_model(&plan, STUDIO, source(&s.file)).await;
    assert_eq!(checked.unwrap().0.result, ModelResult::Matches);
}

#[tokio::test]
async fn a_model_that_keeps_changing_is_read_again() {
    let s = Setup::new("multi_material_prop");
    assert_done(&s.import("Prop").await);
    // The read is two calls: the parts, then the rays. A person renames one in between.
    s.studio.before(
        "import_read",
        4,
        &format!("{FIRST_PART} part.Name = 'Mine'"),
    );
    let report = s.check("Prop").await;
    assert_eq!(report.result, ModelResult::Differs, "{report:#?}");
    assert_eq!(report.differences.total, 2);
}

/// A daemon that has just started can't know of an add that the last one sent, so it waits as long as
/// that could still take before it says that nothing is there.
#[tokio::test]
async fn a_new_daemon_waits_for_what_the_last_one_sent() {
    let s = Setup::new("nested_parents");
    s.studio.then("import_add", 1, Then::Later);
    let file = s.file.clone();
    let plan = plan_with(&file, "Prop", s.options);
    let mut config = patient_config(&s.studio.scenario(), &s.log);
    // The whole of it goes by, so no longer than a slow machine needs to get to the first look.
    config.settle_after = Duration::from_secs(10);
    let adding = || s.studio.times_asked("import_add") == 1;
    let last = s.import_until("Prop", || false);
    tokio::select! {
        _ = last => panic!("it ended"),
        () = wait_until("the add", adding) => {}
    }
    let next = StudioAdapter::new(config);
    let late = async {
        wait_until("the first look", || s.studio.count("import_read") > 0).await;
        s.studio.do_the_rest();
    };
    let (report, ()) = tokio::join!(next.check_model(&plan, STUDIO, source(&file)), late);
    assert_eq!(report.unwrap().0.result, ModelResult::Matches);
}

/// A ray goes through every part that is in the way, however many there are.
#[tokio::test]
async fn a_part_under_a_tower_of_others_is_still_tested() {
    let s = Setup::new("nested_parents");
    let parts: Vec<_> = (0..=60).map(|i| (format!("Floor {i}"), [0.0; 3])).collect();
    let corners = [
        [0.0, 0.0, 0.0],
        [50.0, 0.0, 0.0],
        [0.0, 0.0, 50.0],
        [50.0, 0.0, 50.0],
    ];
    let mut file = read_bytes(&glb::glb(&parts, &corners, &[[0, 2, 1], [1, 2, 3]])).unwrap();
    for i in 1..file.objects.len() {
        file.objects[i].parent = Some(0);
        file.objects[i].position[1] = 0.5 * i as f64;
        file.objects[i].world[1][3] = 0.5 * i as f64;
    }
    let s = Setup { file, ..s };
    assert_done(&s.import("Prop").await);
}

/// Scaled to nothing, or to a line, a mesh has nothing to build. It is named, and the rest is built.
#[tokio::test]
async fn an_object_scaled_to_nothing_is_named_as_left_out() {
    for keep in [0, 1, 2] {
        let s = Setup::new("lopsided_axes");
        let mut file = s.file.clone();
        let object = (file.objects.iter())
            .position(|o| o.mesh.is_some())
            .unwrap();
        file.objects[object].name = "Hidden".into();
        file.objects[object].flat = true;
        for row in &mut file.objects[object].world {
            row[keep..3].fill(0.0);
        }
        file.left_out = vec![over(
            ItemKind::Object,
            &file.objects[object].name,
            "it is scaled to nothing in at least one direction",
        )];
        let s = Setup { file, ..s };
        let out = s.import("Prop").await;
        assert_done(&out);
        let named: Vec<_> = (out.report.left_out.first.iter())
            .filter(|i| i.name == "Hidden")
            .collect();
        let [named] = named[..] else {
            panic!("once: {named:#?}")
        };
        // Scaled to nothing in one direction it is a sheet, which is there, as thin as can be.
        assert_eq!(named.changed, keep == 2, "{named:#?}");
        let said = ["no triangle with an area", "makes it 0.001 studs"][usize::from(keep == 2)];
        assert!(named.detail.contains(said), "{named:#?}");
    }
}

/// "Match" is about what was built. What wasn't is said next to it.
#[tokio::test]
async fn a_match_says_when_it_isnt_the_whole_file() {
    let s = Setup::new("rigged_prop");
    let out = s.import("Prop").await;
    assert_done(&out);
    let left_out = &out.report.left_out;
    assert_eq!(left_out.first.len(), left_out.total);
    let gone = left_out.first.iter().filter(|i| !i.changed).count();
    assert!(gone > 1);
    let summary = &out.report.summary;
    let said = format!("It isn't the whole file: {gone} things in it are left out");
    assert!(summary.contains(&said), "{summary}");

    let mut file = s.file.clone();
    for object in &mut file.objects {
        object.mesh = None;
    }
    file.left_out.retain(|i| i.why == Why::NotCarried);
    file.left_out.truncate(1);
    let s = Setup {
        file,
        ..Setup::new("rigged_prop")
    };
    let out = s.import("Prop").await;
    let summary = &out.report.summary;
    assert!(summary.contains("1 thing in it is left out"), "{summary}");
    assert!(summary.contains("nothing to see"), "{summary}");

    let mut file = s.file.clone();
    file.left_out.clear();
    file.objects = fixture("lopsided_axes").objects;
    file.meshes = fixture("lopsided_axes").meshes;
    file.materials = fixture("lopsided_axes").materials;
    let s = Setup {
        file,
        ..Setup::new("rigged_prop")
    };
    let out = s.import("Prop").await;
    assert_done(&out);
    assert_eq!(out.report.left_out.total, 0, "{:#?}", out.report.left_out);
    assert!(!out.report.summary.contains("whole file"));
    assert!(out.report.summary.contains("and match it."));
}

/// An entry of the reader's list for something over one of Studio's limits.
fn over(kind: ItemKind, name: &str, detail: &str) -> LeftOut {
    LeftOut {
        kind,
        index: 0,
        name: name.into(),
        why: Why::WontFit,
        detail: detail.into(),
    }
}

/// Whatever the file goes over, the answer says what became of it in Studio: not built, built a
/// little differently, or nothing, because it was built as it is.
#[tokio::test]
async fn what_is_over_a_limit_is_said_as_it_was_built() {
    // A picture that is too large is never built.
    for show in [Show::Color, Show::AllMaps] {
        let mut s = Setup::new("multi_material_prop");
        s.options.show = show;
        s.file.left_out.clear();
        for image in &mut s.file.images {
            image.width = 2048;
            let mut item = over(ItemKind::Image, &image.name, "it is 2048 by 64 pixels");
            item.index = image.index;
            s.file.left_out.push(item);
        }
        let out = s.import("Prop").await;
        assert_done(&out);
        let report = &out.report;
        let items = &report.left_out.first;
        assert!(items.iter().all(|i| !i.changed || i.kind == "object"));
        for image in &s.file.images {
            let named = |i: &&LeftOutItem| i.kind == "image" && i.index == image.index;
            let item = items.iter().find(named).expect("it is named");
            assert!(item.detail.ends_with("so it isn't built"), "{item:#?}");
        }
        assert!(report.summary.contains("It isn't the whole file"));
        let said = format!("{:?}", report.local_build.good_for);
        assert!(!said.contains("every"), "{said}");
        let not = &report.local_build.not_good_for[0];
        assert!(not.contains("`left_out`"), "{not}");
        let worn: usize = s.studio.person(
            "local n = 0 for _, d in workspace.Prop:GetDescendants() do \
               if d:IsA('SurfaceAppearance') or d:IsA('MeshPart') and d.TextureContent ~= nothing then n += 1 end end return n",
        );
        assert_eq!(worn, 0, "no picture is there");
    }

    // An object that only its materials' parts make fit is built as the file has it.
    let mut s = Setup::new("multi_material_prop");
    s.file.left_out.clear();
    let object = (s.file.objects.iter())
        .position(|o| o.mesh.is_some_and(|m| s.file.meshes[m].pieces.len() > 1))
        .unwrap();
    let mesh = s.file.objects[object].mesh.unwrap();
    let pieces = &mut s.file.meshes[mesh].pieces;
    let first = pieces[0].material;
    for piece in pieces.iter_mut().filter(|p| p.material != first) {
        piece.positions.iter_mut().for_each(|p| p[0] += 2100.0);
    }
    let name = s.file.objects[object].name.clone();
    (s.file.left_out).push(over(ItemKind::Object, &name, "it is 2101 by 1 by 1 studs"));
    let out = s.import("Prop").await;
    assert_done(&out);
    let left_out = &out.report.left_out.first;
    let of_size = |i: &&LeftOutItem| i.detail.contains("2101") || i.detail.contains("side is at");
    assert_eq!(left_out.iter().find(of_size), None);

    // A name that is too long is there, cut short.
    let mut s = Setup::new("lopsided_axes");
    s.file.left_out.clear();
    s.file.objects[0].name = "é".repeat(130);
    (s.file.left_out).push(over(ItemKind::Object, &s.file.objects[0].name, "its name"));
    let out = s.import("Prop").await;
    assert_done(&out);
    let [item] = &out.report.left_out.first[..] else {
        panic!("once: {:#?}", out.report.left_out)
    };
    assert!(
        item.changed && item.detail.contains("cut short"),
        "{item:#?}"
    );
    let summary = &out.report.summary;
    assert!(
        summary.contains("1 thing in it is built a little differently"),
        "{summary}"
    );
    assert!(!summary.contains("whole file") && !summary.contains("match it"));
    let there: bool = s.studio.person(&format!(
        "return workspace.Prop:FindFirstChild('{}', true) ~= nil",
        "é".repeat(100)
    ));
    assert!(there);

    // A material's name, which its part has.
    let mut s = Setup::new("multi_material_prop");
    s.file.left_out.clear();
    let mesh = (s.file.meshes.iter())
        .position(|mesh| mesh.pieces.len() > 1)
        .unwrap();
    let material = s.file.meshes[mesh].pieces[0].material.unwrap();
    s.file.materials[material].name = "m".repeat(101);
    let out = s.import("Prop").await;
    assert_done(&out);
    let cut = |i: &&LeftOutItem| i.detail.contains("cut short");
    let items = &out.report.left_out.first;
    let cut: Vec<_> = items.iter().filter(cut).collect();
    let [item] = cut[..] else {
        panic!("once: {items:#?}")
    };
    let is = (item.kind.as_str(), item.index, item.changed);
    assert_eq!(is, ("material", material, true));
}

/// A file can hold as much work as it likes, so its planning can be ended at every step, and the
/// same picture is only decoded once.
#[test]
fn planning_can_be_ended_between_any_two_steps() {
    let file = fixture("multi_material_prop");
    let options = ImportOptions {
        show: Show::AllMaps,
        ..ImportOptions::default()
    };
    let ended_after = |steps: usize| {
        let mut asked = 0;
        let plan = ImportPlan::new(&file, "Prop".into(), options, &mut || {
            asked += 1;
            if asked > steps {
                return Err(OperationError {
                    code: ErrorCode::Cancelled,
                    message: "Enough".into(),
                    resource: None,
                    details: None,
                    retriable: false,
                });
            }
            Ok(())
        });
        (plan.map(|_| ()).map_err(|e| e.message), asked)
    };
    let (plan, steps) = ended_after(usize::MAX);
    assert_eq!(plan, Ok(()));
    let parts: usize = file.meshes.iter().map(|m| m.pieces.len()).sum();
    let pictures = file.images.len();
    assert!(steps >= file.objects.len() + parts + pictures, "{steps}");
    for n in 0..steps {
        assert_eq!(ended_after(n), (Err("Enough".into()), n + 1));
    }
    // The same picture under ten thousand names is one step more, not ten thousand.
    let mut many = file.clone();
    let used = (many.materials.iter())
        .position(|m| m.color_image.is_some())
        .unwrap();
    let image = many.images[many.materials[used].color_image.unwrap()].clone();
    let broken = betterstudio_model_file::Image {
        data: image.data[..image.data.len() / 2].into(),
        ..image
    };
    let object = many.objects[0].clone();
    let mesh = many.objects.iter().find_map(|o| o.mesh).unwrap();
    let mut piece = many.meshes[mesh].pieces[0].clone();
    piece
        .uvs
        .get_or_insert_with(|| vec![[0.0; 2]; piece.positions.len()]);
    many.objects.clear();
    for i in 0..300 {
        let mut material = many.materials[used].clone();
        material.color_image = Some(many.images.len());
        many.images.push(broken.clone());
        piece.material = Some(many.materials.len());
        many.materials.push(material);
        let mut own = many.meshes[mesh].clone();
        own.pieces = vec![piece.clone()];
        let mut object = object.clone();
        (object.index, object.parent, object.mesh) = (i, None, Some(many.meshes.len()));
        many.meshes.push(own);
        many.objects.push(object);
    }
    let mut asked = 0;
    let plan = ImportPlan::new(&many, "Prop".into(), ImportOptions::default(), &mut || {
        asked += 1;
        Ok(())
    });
    plan.unwrap();
    assert_eq!(asked, 300 * 2 + 1, "each object, its part, and one picture");
}

#[test]
fn what_wont_fit_is_refused_by_name() {
    let refused = |change: &dyn Fn(&mut ModelFile)| {
        let mut file = fixture("nested_parents");
        change(&mut file);
        let error = ImportPlan::new(&file, "Prop".into(), ImportOptions::default(), &mut || {
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains("Nothing was changed in Studio"));
        error.message
    };
    let last = fixture("nested_parents").objects.len() - 1;
    let long = refused(&|file| {
        file.objects[last].name = "Long one".into();
        for row in &mut file.objects[last].world {
            row[0] *= 100_000.0;
        }
    });
    assert!(
        long.contains("\"Long one\"") && long.contains("2048"),
        "{long}"
    );
    let far = refused(&|file| {
        file.objects[last].name = "Far one".into();
        file.objects[last].world[0][3] = 40_000.0;
        file.objects[last].position[0] = 40_000.0;
    });
    assert!(
        far.contains("\"Far one\"") && far.contains("32000"),
        "{far}"
    );
    let many = refused(&|file| {
        let one = file.objects[0].clone();
        file.objects.resize(1200, one);
    });
    assert!(many.contains("1000 instances"), "{many}");
}

#[tokio::test]
async fn a_damaged_picture_is_left_out_and_said() {
    let s = Setup::new("multi_material_prop");
    let mut file = s.file.clone();
    let used = file
        .materials
        .iter()
        .position(|m| m.color_image.is_some())
        .unwrap();
    let image = file.materials[used].color_image.unwrap();
    let half = file.images[image].data.len() / 2;
    file.images[image].data = file.images[image].data[..half].into();
    let s = Setup { file, ..s };
    let out = s.import("Prop").await;
    assert_done(&out);
    let left_out = &out.report.left_out.first;
    assert!(
        left_out
            .iter()
            .any(|i| i.kind == "image" && i.detail.contains("damaged")),
        "{left_out:#?}"
    );
    assert!(
        left_out
            .iter()
            .any(|i| i.kind == "material" && i.detail.contains("color picture"))
    );
}
