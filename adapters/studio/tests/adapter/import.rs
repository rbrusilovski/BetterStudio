//! `asset.import` and `asset.check` in the adapter (roadmap 2E, decision 0018): the real templates
//! run in a real Luau against a stand-in for Studio's objects (`support/mock_studio.rs`).

use std::path::Path;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::import::{
    Collision, ImportOptions, ImportOutcome, ImportPlan, ModelReport, ModelResult, Show, SourceFile,
};
use betterstudio_model_file::{Matrix, ModelFile, read_file};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationError};
use serde_json::{Value, json};

use crate::mock_studio::{MockStudio, Ran, Then};
use crate::support::{LogDir, STUDIO, world_config};

fn fixture(name: &str) -> ModelFile {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/glb");
    read_file(&folder.join(format!("{name}.glb"))).unwrap()
}

fn plan_with(file: &ModelFile, name: &str, options: ImportOptions) -> ImportPlan {
    ImportPlan::new(file, name.into(), options).unwrap()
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

impl Setup {
    fn new(fixture_name: &str) -> Self {
        Self::with(fixture_name, "")
    }

    /// With more options for the fake server.
    fn with(fixture_name: &str, more: &str) -> Self {
        let studio = MockStudio::open();
        let log = LogDir::new();
        let scenario = studio.scenario() + more;
        let mut config = world_config(&scenario, &log, Duration::from_secs(1));
        config.settle_after = Duration::from_millis(600);
        config.recovery_budget = Duration::from_secs(6);
        Self {
            adapter: StudioAdapter::new(config),
            studio,
            log,
            file: fixture(fixture_name),
            options: ImportOptions::default(),
        }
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
            .import_model(&plan, STUDIO, source, false, stop)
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
    assert!(said.contains("another `name`"), "{said}");
    assert!(said.contains("isn't from this import"), "{said}");
    assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
    assert_done(&s.import("Prop 2").await);
    assert_eq!((s.there("Prop"), s.there("Prop 2")), (1, 1));
}

#[tokio::test]
async fn something_that_looked_like_the_model_before_isnt_taken_for_it() {
    let s = Setup::new("nested_parents");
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

#[tokio::test]
async fn a_model_changed_while_it_was_prepared_isnt_added() {
    let model = "local _, run = next(shared.BetterStudioImports) local model = run.made[1].instance \
                 local part for _, d in model:GetDescendants() do if d:IsA('MeshPart') then part = d break end end ";
    for change in [
        "part.Name = 'Mine'",
        "part.Size = Vector3.new(1, 2, 3)",
        "part.CFrame = CFrame.new(9, 9, 9)",
        "part.Parent = nil",
        "Instance.new('Folder').Parent = part",
        "run.shapes = {} table.remove(run.made)",
    ] {
        let s = Setup::new("multi_material_prop");
        s.studio
            .before("import_add", 1, &format!("{model} {change}"));
        let out = s.import("Prop").await;
        assert_refused(&out, ErrorCode::CapabilityUnavailable, "prepared_changed");
        assert_eq!(s.there("Prop"), 0, "{change}");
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
        let s = Setup::new("nested_parents");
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

#[tokio::test]
async fn an_add_that_never_reached_studio_is_said_not_to_have_landed() {
    let s = Setup::new("nested_parents");
    s.studio.then("import_add", 1, Then::Never);
    let started = std::time::Instant::now();
    let out = s.import("Prop").await;
    let said = assert_refused(&out, ErrorCode::Timeout, "");
    assert!(said.contains("was not added"), "{said}");
    // 1 s for the call, and the 0.6 s this test gives Studio to get to it.
    assert!(started.elapsed() > Duration::from_millis(1600));
    assert_eq!((s.there("Prop"), s.adapter.imports_in_doubt(None)), (0, 0));
    assert_done(&s.import("Prop").await);
    assert_eq!(s.there("Prop"), 1);
}

#[tokio::test]
async fn an_add_nobody_can_settle_stays_unknown_until_studio_shows_it() {
    // Studio is stuck: it gets to the add, and to every look at it, only when the test says.
    let s = Setup::new("nested_parents");
    s.studio.then("import_add", 1, Then::Later);
    for nth in 1..=20 {
        s.studio.then("import_read", nth, Then::Never);
    }
    let out = s.import("Prop").await;
    assert_eq!(out.change, Some(ChangeState::Unknown), "{out:#?}");
    assert_eq!(out.report.result, ModelResult::Unknown);
    assert!(out.errors[0].message.contains("asset.check"));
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
    let s = Setup::new("nested_parents");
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
        let s = Setup::new("multi_material_prop");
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
/// 0017 rule 6).
#[tokio::test]
async fn a_cancel_doesnt_wait_for_a_busy_studio() {
    let s = Setup::new("multi_material_prop");
    s.studio.then("import_prepare", 2, Then::Later);
    s.studio.then("import_read", 1, Then::Never);
    let begun = || s.studio.times_asked("import_prepare") == 2;
    let started = Instant::now();
    let out = s.import_until("Prop", begun).await;
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_refused(&out, ErrorCode::Cancelled, "cancel_requested");
    // The call it left behind can't bring the model back, nor get into the next import's way.
    assert_done(&s.import("Prop").await);
    s.studio.do_the_rest();
    assert_eq!((s.there("Prop"), s.studio.count("import_add")), (1, 1));
}

/// Once the add is out, only what Studio shows can say how the import ended.
#[tokio::test]
async fn a_cancel_during_the_add_waits_for_the_truth() {
    let s = Setup::new("nested_parents");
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
    ] {
        let s = Setup::with("nested_parents", more);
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
    let s = Setup::with("nested_parents", ",two_studios");
    assert_done(&s.import("Prop").await);
    assert!(s.studio.ran().iter().all(|r| r.studio_id == STUDIO));
}

#[tokio::test]
async fn a_dry_run_calls_nothing() {
    let s = Setup::new("awkward_prop");
    let plan = plan_with(&s.file, "Prop", s.options);
    let out = s
        .adapter
        .import_model(&plan, STUDIO, source(&s.file), true, std::future::pending())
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

#[test]
fn what_wont_fit_is_refused_by_name() {
    let refused = |change: &dyn Fn(&mut ModelFile)| {
        let mut file = fixture("nested_parents");
        change(&mut file);
        let error = ImportPlan::new(&file, "Prop".into(), ImportOptions::default()).unwrap_err();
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
