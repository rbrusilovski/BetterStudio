//! `asset.import_by_hand` through the dispatcher (roadmap 2E, checks 8 to 11), with the real template
//! run against a stand-in for Studio's objects (`mock_studio.rs`). What arrives is built there locally:
//! nothing is uploaded. How arrivals are told apart is in the adapter's `tests/adapter/arrived.rs`, and
//! how a person says yes in `sdk/cli/tests/by_hand.rs`.

#[path = "../../adapters/studio/tests/support/by_hand.rs"]
mod by_hand;
#[path = "../../adapters/studio/tests/support/mock_studio.rs"]
mod mock_studio;
mod support;

use std::path::{Path, PathBuf};

use betterstudio_core::ops::by_hand::ImportByHand;
use betterstudio_core::ops::by_hand::yes::{Model, Spot, Yeses};
use betterstudio_core::registry::Registry;
use betterstudio_model_file::ModelFile;
use betterstudio_protocol::{ErrorCode, OperationResult, Status};
use by_hand::{import, pieces};
use mock_studio::MockStudio;
use serde_json::{Value, json};
use support::harness::{Harness, Options, STUDIO};
use tempfile::TempDir;

const FILE: &str = "props/crate.glb";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/glb")
        .join(name)
        .with_extension("glb")
}

fn model(name: &str) -> ModelFile {
    betterstudio_model_file::read_file(&fixture(name)).unwrap()
}

struct Setup {
    studio: MockStudio,
    h: Harness,
    home: TempDir,
}

impl Setup {
    fn new() -> Self {
        Self::on(MockStudio::open(), tempfile::tempdir().unwrap(), None)
    }

    fn on(studio: MockStudio, home: TempDir, project: Option<TempDir>) -> Self {
        let is_new = project.is_none();
        let mut registry = Registry::new();
        registry.add_tool(ImportByHand::new(yeses(&home)));
        let h = Harness::with(Options {
            scenario: &studio.scenario(),
            project,
            registry,
            ..Options::default()
        });
        let setup = Self { studio, h, home };
        if is_new {
            std::fs::create_dir(setup.h.folder().join("props")).unwrap();
            setup.put("multi_material_prop");
        }
        setup
    }

    /// The daemon stops, and another one starts. Studio goes on.
    fn restarted(self) -> Self {
        let project = self.h.stop();
        Self::on(self.studio, self.home, Some(project))
    }

    /// Makes the project's file this fixture.
    fn put(&self, name: &str) {
        std::fs::copy(fixture(name), self.h.folder().join(FILE)).unwrap();
    }

    fn spot(&self) -> Spot {
        let project = self.h.session.project();
        let path = project.roots().resolve(FILE).unwrap();
        yeses(&self.home).spot(project, &path).unwrap()
    }

    /// What `betterstudio asset approve-upload` does once the person typed the number.
    fn say_yes(&self) {
        let model = Model::read(&self.h.folder().join(FILE)).unwrap();
        self.spot().give(FILE, &model).unwrap();
    }

    fn run(&self) -> OperationResult {
        self.with(json!({ "studio_id": STUDIO, "file": FILE }))
    }

    fn with(&self, input: Value) -> OperationResult {
        self.h.run("asset.import_by_hand", input).0
    }

    /// Runs it, and gives the answer.
    #[track_caller]
    fn answer(&self) -> Value {
        answer(&self.run())
    }

    fn import(&self, name: &str, first_id: u64) {
        let pieces = pieces(&model(name), first_id);
        self.studio.person::<()>(&import("crate", &pieces));
    }
}

fn yeses(home: &TempDir) -> Yeses {
    Yeses::in_folder(home.path().join(".betterstudio"))
}

#[track_caller]
fn answer(result: &OperationResult) -> Value {
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.changes.is_empty());
    let answer = result.output.as_ref().unwrap()["answer"].clone();
    assert_eq!(answer["done"], answer["result"] == "arrived", "{answer:#}");
    // The steps are there exactly when it is the person's turn.
    let waits =
        ["waiting_for_person", "nothing_arrived"].contains(&answer["result"].as_str().unwrap());
    assert_eq!(answer.get("steps").is_some(), waits, "{answer:#}");
    assert_eq!(answer.get("settings").is_some(), waits);
    answer
}

#[track_caller]
fn refused(result: &OperationResult) -> (ErrorCode, String) {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert!(result.output.is_none());
    // Nothing in a refusal helps to import the file.
    let said = serde_json::to_string(result).unwrap();
    for word in [
        "File menu",
        "Press Import",
        "Scale Unit",
        "/imports/",
        r"\\imports\\",
    ] {
        assert!(!said.contains(word), "{word}: {said}");
    }
    let error = &result.errors[0];
    let reason = &error.details.as_ref().unwrap()["reason"];
    (error.code, reason.as_str().unwrap().to_string())
}

#[test]
fn without_a_yes_it_says_what_to_ask_and_gives_no_step() {
    let s = Setup::new();
    let result = s.run();
    assert_eq!(
        refused(&result),
        (ErrorCode::ApprovalRequired, "no_yes".into())
    );
    let error = &result.errors[0];
    let details = error.details.as_ref().unwrap();
    let file = model("multi_material_prop");
    assert_eq!(details["sha256"], file.sha256.as_str());
    assert_eq!(details["bytes"], file.bytes);
    assert_eq!(details["can_be_undone"], false);
    for shown in [
        FILE,
        &file.sha256,
        "3 meshes",
        "can't be undone",
        "Creator",
        "betterstudio asset approve-upload \\\"props/crate.glb\\\"",
    ] {
        let said = json!(error.message).to_string();
        assert!(said.contains(shown), "{shown}: {said}");
    }
    assert!(
        s.studio.ran().is_empty(),
        "Studio wasn't asked for anything"
    );
}

#[test]
fn an_agent_cant_say_yes_in_the_input() {
    let s = Setup::new();
    for field in ["yes", "approved", "approval", "confirm", "sha256"] {
        let mut input = json!({ "studio_id": STUDIO, "file": FILE });
        input[field] = json!(true);
        let result = s.with(input);
        assert_eq!(result.errors[0].code, ErrorCode::InvalidRequest, "{field}");
    }
    // Nor with any other operation the daemon has.
    for operation in betterstudio_core::daemon::registry().list() {
        let schema = operation.input_schema.to_string().to_lowercase();
        let name = operation.name.as_str();
        for word in ["approve", "\"yes", "imports/"] {
            assert!(!name.contains(word) && !schema.contains(word), "{name}");
        }
    }
}

#[test]
fn with_a_yes_it_gives_the_steps_waits_and_goes_on_from_there() {
    let s = Setup::new();
    s.say_yes();
    let first = s.answer();
    assert_eq!(first["result"], "waiting_for_person");
    let file = &first["file"];
    let sha256 = model("multi_material_prop").sha256;
    assert_eq!(file["sha256"], sha256.as_str());
    let import_this = file["import_this"].as_str().unwrap();
    assert!(import_this.ends_with("crate.glb") && import_this.contains("imports"));
    assert!(!import_this.contains(&s.home.path().display().to_string()));
    let steps = first["steps"].to_string();
    for said in [
        "File menu",
        "crate.glb",
        "Press Import, once",
        "fixture-run-1.rbxl",
    ] {
        assert!(steps.contains(said), "{said}: {steps}");
    }
    let settings = first["settings"].as_array().unwrap();
    let upload = settings.iter().find(|s| s["name"] == "Upload to Roblox");
    assert_eq!(upload.unwrap()["set_to"], "Off");

    // The person hasn't done it yet. Another daemon knows as much.
    let s = s.restarted();
    let later = s.answer();
    assert_eq!(later["result"], "nothing_arrived");
    assert_eq!(later["steps"], first["steps"]);
    let summary = later["summary"].as_str().unwrap();
    assert!(summary.contains("doesn't show that nothing was uploaded"));

    s.import("multi_material_prop", 100);
    let done = s.answer();
    assert_eq!(done["result"], "arrived", "{done:#}");
    let found = &done["found"];
    assert_eq!(found["path"], "Workspace.crate");
    assert_eq!(found["parts"].as_array().unwrap().len(), 3);
    for part in found["parts"].as_array().unwrap() {
        assert!(part["mesh_id"].as_str().unwrap().parse::<u64>().is_ok());
        assert_eq!(part["size"].as_array().unwrap().len(), 3);
    }
    assert!(done["not_compared"].as_str().unwrap().contains("account"));
    let s = s.restarted();
    assert_eq!(s.answer()["result"], "arrived");
}

#[test]
fn only_the_whole_file_counts_as_done() {
    let whole = pieces(&model("multi_material_prop"), 100);
    let cases = [
        ("partly_arrived", import("crate", &whole[1..])),
        (
            "not_this_file",
            import("crate", &pieces(&model("lopsided_axes"), 100)),
        ),
        ("cant_tell", {
            let mut other = whole.clone();
            for piece in &mut other {
                piece.triangles = None;
                (piece.name, piece.object) = ("x".into(), "y".into());
            }
            import("crate", &other)
        }),
    ];
    for (wanted, code) in cases {
        let s = Setup::new();
        s.say_yes();
        s.answer();
        s.studio.person::<()>(&code);
        let answer = s.answer();
        assert_eq!(answer["result"], wanted, "{answer:#}");
        assert!(
            answer["summary"]
                .as_str()
                .unwrap()
                .contains("another upload")
        );
        // The model is left alone, and once it is gone, the steps don't come back.
        let there = "return workspace:FindFirstChild('crate') ~= nil";
        assert!(s.studio.person::<bool>(there));
        s.studio.person::<()>("workspace.crate:Destroy()");
        assert_eq!(s.answer()["result"], "gone");
    }
}

#[test]
fn what_was_there_before_the_steps_never_arrived() {
    let s = Setup::new();
    // An import from before, or one that somebody did too early.
    s.import("multi_material_prop", 100);
    s.say_yes();
    assert_eq!(s.answer()["result"], "waiting_for_person");
    assert_eq!(s.answer()["result"], "nothing_arrived");
    s.studio.person::<()>(
        "workspace.crate.Name = 'mine' workspace.mine.Parent = game:GetService('ServerStorage')",
    );
    assert_eq!(s.answer()["result"], "nothing_arrived");
}

#[test]
fn a_yes_is_for_one_version_of_the_file() {
    let s = Setup::new();
    s.say_yes();
    s.put("nested_parents");
    let changed = (ErrorCode::ApprovalRequired, "file_changed".to_string());
    assert_eq!(refused(&s.run()), changed);
    assert!(s.studio.ran().is_empty());

    // Once the person has the steps, it stays about what they said yes to.
    s.put("multi_material_prop");
    assert_eq!(s.answer()["result"], "waiting_for_person");
    s.put("nested_parents");
    let result = s.run();
    assert_eq!(answer(&result)["result"], "nothing_arrived");
    assert!(result.warnings[0].message.contains("has changed"));
    s.import("multi_material_prop", 100);
    assert_eq!(s.answer()["result"], "arrived");
    // Then it is used up, and the new version needs its own.
    assert_eq!(refused(&s.run()), changed);
}

#[test]
fn a_copy_that_isnt_what_the_person_saw_isnt_imported() {
    let s = Setup::new();
    s.say_yes();
    let imports = s.home.path().join(".betterstudio/imports");
    let folder = std::fs::read_dir(imports).unwrap().next().unwrap().unwrap();
    std::fs::copy(fixture("nested_parents"), folder.path().join("crate.glb")).unwrap();
    let result = s.run();
    assert_eq!(
        refused_but_for_the_copy(&result),
        (ErrorCode::ApprovalRequired, "copy_changed".into())
    );
}

/// This one refusal names the copy, for the person to know which file not to import.
#[track_caller]
fn refused_but_for_the_copy(result: &OperationResult) -> (ErrorCode, String) {
    let error = &result.errors[0];
    let reason = &error.details.as_ref().unwrap()["reason"];
    (error.code, reason.as_str().unwrap().to_string())
}

#[test]
fn a_yes_is_for_one_import() {
    let s = Setup::new();
    s.say_yes();
    s.answer();
    s.import("multi_material_prop", 100);
    assert_eq!(s.answer()["result"], "arrived");
    s.import("multi_material_prop", 200);
    let result = s.run();
    assert_eq!(answer(&result)["result"], "arrived");
    assert!(result.warnings[0].message.contains("more than once"));

    // With a new yes, what is there counts no more.
    s.say_yes();
    assert_eq!(s.answer()["result"], "waiting_for_person");
    assert_eq!(s.answer()["result"], "nothing_arrived");
    s.import("multi_material_prop", 300);
    assert_eq!(s.answer()["result"], "arrived");
}

#[test]
fn another_studio_another_place_or_a_playtest_never_counts() {
    let s = Setup::new();
    s.say_yes();
    s.answer();
    let result = s.with(json!({ "studio_id": "<studio-id-2>", "file": FILE }));
    assert_eq!(
        refused(&result),
        (ErrorCode::InvalidRequest, "another_studio".into())
    );
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["import_studio_id"],
        STUDIO
    );
    s.import("multi_material_prop", 100);
    s.studio.person::<()>("Studio.edit = false");
    let playing = refused(&s.run());
    assert_eq!(
        playing,
        (ErrorCode::CapabilityUnavailable, "not_edit".into())
    );
    // The place was closed, and it or another one opened.
    s.studio.person::<()>("Studio.edit = true reopen()");
    let closed = refused(&s.run());
    assert_eq!(closed, (ErrorCode::InvalidRequest, "place_closed".into()));
}

#[test]
fn two_agents_at_once_use_one_yes() {
    let s = Setup::new();
    s.say_yes();
    let results: Vec<OperationResult> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..4).map(|_| scope.spawn(|| s.run())).collect();
        runs.into_iter().map(|run| run.join().unwrap()).collect()
    });
    let gave_steps = |r: &&OperationResult| {
        r.status == Status::Succeeded && answer(r)["result"] == "waiting_for_person"
    };
    assert_eq!(results.iter().filter(gave_steps).count(), 1);
    for result in &results {
        if result.status == Status::Failed {
            assert_eq!(refused(result).1, "yes_changed");
            assert!(result.errors[0].retriable);
        }
    }
    s.import("multi_material_prop", 100);
    assert_eq!(s.answer()["result"], "arrived");
}

#[test]
fn a_file_that_isnt_a_prop_is_refused_before_anyone_is_asked() {
    let s = Setup::new();
    s.put("rigged_prop");
    assert_eq!(
        refused(&s.run()),
        (ErrorCode::InvalidRequest, "not_a_prop".into())
    );
    std::fs::write(s.h.folder().join(FILE), b"glTF, says who").unwrap();
    assert_eq!(refused(&s.run()).1, "not_glb");
    // A name that a person couldn't check, or Studio couldn't open.
    for name in ["crate\u{202e}.glb", "crate.txt"] {
        let file = format!("props/{name}");
        std::fs::copy(fixture("nested_parents"), s.h.folder().join(&file)).unwrap();
        let result = s.with(json!({ "studio_id": STUDIO, "file": file }));
        assert_eq!(result.errors[0].code, ErrorCode::InvalidRequest, "{name:?}");
    }
}

/// An agent may write anywhere in the project, so a yes in there would say nothing.
#[test]
fn a_home_folder_inside_the_project_is_refused() {
    let s = Setup::new();
    let project = s.h.session.project();
    let path = project.roots().resolve(FILE).unwrap();
    for folder in [s.h.folder().to_path_buf(), s.h.folder().join("props")] {
        let refused = Yeses::in_folder(folder.join(".betterstudio")).spot(project, &path);
        let details = refused.unwrap_err().details.unwrap();
        assert_eq!(details["reason"], "home_in_project");
    }
}
