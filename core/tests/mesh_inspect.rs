//! `mesh.inspect`, and giving its answers again (roadmap 2A). The tests with a real Blender are
//! ignored; `toolkit/README.md` says how to run them. The others use a stand-in
//! (`support/fake_blender.rs`), so what surrounds Blender is tested on every system.

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use betterstudio_core::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
use betterstudio_core::project::Project;
use betterstudio_core::registry::Registry;
use betterstudio_core::session::{ClientInfo, Session, SessionTable};
use betterstudio_core::tools::mesh_inspect::MeshInspect;
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_protocol::{
    AccessLevel, ErrorCode, OperationResult, ResourceId, ResourceKind, ResourceRef, Status,
};
use betterstudio_toolkit::blender::{choice_file, installed, read_choice, write_choice};
use serde_json::{Value, json};
use support::project_dir;
use tempfile::TempDir;

/// A project, and the tool on a computer whose person made a choice of Blender.
struct World {
    project: TempDir,
    /// Holds the choice.
    home: TempDir,
    sessions: Arc<SessionTable>,
    session: Arc<Session>,
    dispatcher: Dispatcher,
}

impl World {
    fn new(program: Option<&Path>) -> Self {
        Self::with(program, Vec::new, vec![])
    }

    fn with(
        program: Option<&Path>,
        installed: fn() -> Vec<PathBuf>,
        scope: Vec<ResourceRef>,
    ) -> Self {
        let project = project_dir(AccessLevel::ReadOnly);
        let home = tempfile::tempdir().unwrap();
        let choice = choice_file(home.path());
        if let Some(program) = program {
            write_choice(&choice, program).unwrap();
        }
        let sessions = Arc::new(SessionTable::new());
        let session = open(&sessions, &project, scope);
        let mut registry = Registry::new();
        registry.add_tool(MeshInspect::on(choice, installed));
        let dispatcher = Dispatcher::new(registry, Arc::clone(&sessions), DEFAULT_IDEMPOTENCY_CAP);
        Self {
            project,
            home,
            sessions,
            session,
            dispatcher,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.project.path().join(name)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.path(name), bytes).unwrap();
    }

    fn choose(&self, program: &Path) {
        write_choice(&choice_file(self.home.path()), program).unwrap();
    }

    fn run(&self, input: Value) -> OperationResult {
        self.run_in(&self.session, input)
    }

    fn run_in(&self, session: &Arc<Session>, input: Value) -> OperationResult {
        let request = json!({
            "envelope_version": 1,
            "project": session.project_id(),
            "session": session.id(),
            "operation": { "name": "mesh.inspect", "version": 1 },
            "input": input,
        });
        let result = self
            .dispatcher
            .handle(session, request.to_string().as_bytes());
        result.validate().unwrap();
        result
    }

    /// Runs it, and gives the answer, read from its file if it was saved, and whether it was reused.
    fn answer(&self, input: Value) -> (Value, bool) {
        let result = self.run(input);
        assert_eq!(result.status, Status::Succeeded, "{result:?}");
        let output = result.output.unwrap();
        let reused = output["reused"] == json!(true);
        let answer = match output["saved"]["path"].as_str() {
            Some(path) => serde_json::from_slice(&fs::read(self.path(path)).unwrap()).unwrap(),
            None => output["answer"].clone(),
        };
        (answer, reused)
    }

    fn reused(&self, input: &Value) -> bool {
        self.answer(input.clone()).1
    }

    /// Runs it, and gives the code and reason with which it failed, and the message.
    fn failed(&self, input: Value) -> (ErrorCode, String, String) {
        let result = self.run(input);
        assert_eq!(result.status, Status::Failed, "{result:?}");
        let error = &result.errors[0];
        let reason = error.details.as_ref().unwrap()["reason"].clone();
        (
            error.code,
            reason.as_str().unwrap().to_string(),
            error.message.clone(),
        )
    }
}

fn open(sessions: &SessionTable, project: &TempDir, scope: Vec<ResourceRef>) -> Arc<Session> {
    let client = ClientInfo {
        name: "test".into(),
        version: "1".into(),
    };
    let project = Project::open(project.path()).unwrap();
    sessions
        .open(project.into(), AccessLevel::ReadOnly, scope, client)
        .unwrap()
}

// ---- with the stand-in

/// The stand-in, in a folder of its own.
struct Fake(TempDir);

const VERSION: &str = "Blender 5.2.5 LTS\n\tbuild hash: aaaa\n";

impl Fake {
    fn new() -> Self {
        // On the same disk as the program, so that a link will do: a copy just written can't always
        // be started while other tests start programs.
        let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let fake = Self(folder);
        fs::hard_link(
            env!("CARGO_BIN_EXE_betterstudio-core-fake-blender"),
            fake.program(),
        )
        .unwrap();
        fake.set("version", VERSION);
        fake.set("runs", "");
        fake.finds(json!({}));
        fake
    }

    fn program(&self) -> PathBuf {
        self.0.path().join(if cfg!(windows) {
            "blender.exe"
        } else {
            "blender"
        })
    }

    fn set(&self, name: &str, text: &str) {
        fs::write(self.0.path().join(name), text).unwrap();
    }

    /// It finds an empty scene, except for `more`.
    fn finds(&self, more: Value) {
        let mut scene = json!({
            "scene": "Scene",
            "units": { "system": "METRIC", "scale_length": 1.0, "length_unit": "METERS" },
            "objects": [], "materials": [], "images": [], "libraries": [],
            "reads_other_files": false,
            "warnings": ["A warning."],
        });
        for (key, value) in more.as_object().unwrap() {
            scene[key] = value.clone();
        }
        self.set("result.json", &json!({ "found": scene }).to_string());
    }

    fn refuses(&self, more: Value) {
        self.set("result.json", &json!({ "refused": more }).to_string());
    }

    fn runs(&self) -> usize {
        let runs = fs::read_to_string(self.0.path().join("runs")).unwrap();
        runs.lines().count()
    }
}

fn image(path: &Path) -> Value {
    let path = path.to_str().unwrap();
    json!({ "name": "i", "filepath": "//i.png", "packed": false, "has_file": true, "paths": [path] })
}

#[test]
fn an_answer_is_given_again_only_while_everything_is_the_same() {
    let fake = Fake::new();
    let world = World::new(Some(&fake.program()));
    world.write("a é.blend", "one");
    world.write("i.png", "picture");
    let library = world.path("library.blend");
    fs::write(&library, "library").unwrap();
    let finds = |library_holds: Option<&str>| {
        fake.finds(json!({
            "images": [image(&world.path("i.png")), image(&world.path("gone.png"))],
            "libraries": [{
                "filepath": "//library.blend",
                "path": library.to_str().unwrap(),
                "sha256": library_holds.map(|text| sha256_hex(text.as_bytes())),
            }],
        }));
    };
    finds(Some("library"));
    let input = json!({ "file": "a é.blend" });

    let (first, reused) = world.answer(input.clone());
    assert!(!reused);
    assert_eq!(first["file"]["path"], "a é.blend");
    assert_eq!(first["file"]["sha256"], sha256_hex(b"one"));
    assert_eq!(first["images"][0]["status"], "found");
    assert_eq!(first["images"][1]["status"], "missing");
    let again = world.run(input.clone());
    assert_eq!(again.output.as_ref().unwrap()["reused"], true);
    assert_eq!(again.output.unwrap()["answer"], first);
    assert_eq!(again.warnings[0].message, "A warning.");
    assert_eq!(fake.runs(), 1);

    // Written again with the same in it: a new time alone changes nothing.
    world.write("a é.blend", "one");
    assert!(world.reused(&input));
    assert_eq!(fake.runs(), 1);

    let changes: [(&str, &dyn Fn()); 8] = [
        ("the file, to the same size", &|| {
            world.write("a é.blend", "two");
        }),
        ("a picture", &|| world.write("i.png", "Picture")),
        ("a picture that is gone", &|| {
            fs::remove_file(world.path("i.png")).unwrap();
        }),
        ("a missing picture that is there now", &|| {
            world.write("gone.png", "found");
        }),
        ("a linked file", &|| {
            fs::write(&library, "LIBRARY").unwrap();
            finds(Some("LIBRARY"));
        }),
        ("a linked file that is gone", &|| {
            fs::remove_file(&library).unwrap();
            finds(None);
        }),
        ("Blender's version", &|| {
            fake.set("version", "Blender 5.2.6 LTS\n\tbuild hash: aaaa\n");
        }),
        ("another build of that version", &|| {
            fake.set("version", "Blender 5.2.6 LTS\n\tbuild hash: bbbb\n");
        }),
    ];
    for (n, (what, change)) in changes.iter().enumerate() {
        change();
        assert!(!world.reused(&input), "{what} changed");
        assert_eq!(fake.runs(), n + 2, "{what}");
        assert!(world.reused(&input), "{what} changed, and then nothing");
        assert_eq!(fake.runs(), n + 2, "{what}");
    }

    // Every option.
    for (n, more) in [
        json!({ "uv_coordinates": true }),
        json!({ "scene": "Scene" }),
        json!({ "objects": ["a"] }),
        json!({ "objects": ["b"] }),
    ]
    .iter_mut()
    .enumerate()
    {
        more["file"] = input["file"].clone();
        assert!(!world.reused(more), "{more}");
        assert!(world.reused(more), "{more}");
        assert_eq!(fake.runs(), 10 + n);
    }
    assert!(world.reused(&input), "the other options didn't push it out");

    // Another Blender.
    let other = Fake::new();
    world.choose(&other.program());
    assert!(!world.reused(&input));
    assert_eq!(other.runs(), 1);
}

#[test]
fn a_file_that_changes_while_it_is_read_gives_no_answer() {
    let fake = Fake::new();
    let world = World::new(Some(&fake.program()));
    let library = world.path("library.blend");
    fs::write(&library, "library").unwrap();
    world.write("a.blend", "one");
    fake.finds(json!({ "libraries": [{
        "filepath": "//library.blend",
        "path": library.to_str().unwrap(),
        "sha256": sha256_hex(b"library"),
    }]}));
    let input = json!({ "file": "a.blend" });
    for file in [&world.path("a.blend"), &library] {
        fake.set("edit", file.to_str().unwrap());
        let (code, reason, message) = world.failed(input.clone());
        assert_eq!(
            (code, reason.as_str()),
            (ErrorCode::Internal, "file_changed")
        );
        assert!(message.contains("changed while"), "{message}");
        fs::remove_file(fake.0.path().join("edit")).unwrap();
        fs::write(&library, "library").unwrap();
        assert!(!world.reused(&input), "nothing was kept");
        assert!(world.reused(&input));
        world.write("a.blend", "three");
    }

    // An answer that may depend on a file nobody tracks isn't kept.
    fake.finds(json!({ "reads_other_files": true }));
    world.write("a.blend", "four");
    assert!(!world.reused(&input));
    assert!(!world.reused(&input));
}

#[test]
fn nothing_outside_the_project_or_the_scope_is_looked_at() {
    let fake = Fake::new();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.blend");
    fs::write(&secret, "secret").unwrap();
    let world = World::new(Some(&fake.program()));
    world.write("a.blend", "one");
    let input = json!({ "file": "a.blend" });

    fake.finds(json!({ "images": [image(&secret), image(&outside.path().join("none.png"))] }));
    let (answer, _) = world.answer(input.clone());
    for image in answer["images"].as_array().unwrap() {
        assert_eq!(image["status"], "outside_project", "there or not");
    }
    assert_eq!(answer["faults"], json!([]));

    let library = |path: &Path| {
        fake.finds(json!({ "libraries": [{
            "filepath": "//linked.blend",
            "path": path.to_str().unwrap(),
            "sha256": sha256_hex(b"secret"),
        }]}));
    };
    library(&secret);
    world.write("a.blend", "two");
    let (code, reason, message) = world.failed(input.clone());
    assert_eq!(code, ErrorCode::PathOutsideProject);
    assert_eq!(reason, "linked_file_outside");
    assert!(message.contains("//linked.blend"), "{message}");

    // A session that may see less gets no answer made for one that may see more.
    let inside = world.path("inside.blend");
    fs::write(&inside, "secret").unwrap();
    library(&inside);
    assert!(!world.reused(&input));
    assert!(world.reused(&input));
    let scope = vec![ResourceRef {
        kind: ResourceKind::parse("file").unwrap(),
        id: ResourceId::parse("a.blend").unwrap(),
    }];
    let narrow = open(&world.sessions, &world.project, scope);
    let result = world.run_in(&narrow, input);
    assert_eq!(result.errors[0].code, ErrorCode::PathOutsideProject);
}

#[test]
fn only_the_persons_blender_runs() {
    // None at all: it says what is missing and what to do.
    let world = World::new(None);
    world.write("a.blend", "one");
    let input = json!({ "file": "a.blend" });
    let missing = |world: &World, expected: &str| {
        let (code, reason, message) = world.failed(input.clone());
        assert_eq!(code, ErrorCode::CapabilityUnavailable, "{message}");
        assert_eq!(reason, expected, "{message}");
        for said in ["Blender 5.2 or later", "blender.org", "blender use"] {
            assert!(message.contains(said), "{said}: {message}");
        }
    };
    missing(&world, "program_missing");

    // One in the project is never run, chosen or not.
    let fake = Fake::new();
    let program = world.path("blender.exe");
    fs::copy(fake.program(), &program).unwrap();
    world.write("version", VERSION);
    world.write("result.json", "{}");
    world.choose(&program);
    missing(&world, "blender_in_project");
    assert!(!world.path("runs").exists());

    // A choice that can't be used never means "take another one".
    world.choose(&fake.0.path().join("gone"));
    missing(&world, "not_blender");
    fake.set("version", "Something else 5.2.5\n");
    world.choose(&fake.program());
    missing(&world, "not_blender");
    fake.set("version", "Blender 4.5.18 LTS\n");
    let (_, _, message) = world.failed(input.clone());
    assert!(message.contains("4.5.18"), "{message}");
    missing(&world, "blender_too_old");
    fs::write(choice_file(world.home.path()), "{}").unwrap();
    missing(&world, "blender_choice_unreadable");
    assert_eq!(fake.runs(), 0);

    // An agent can't name one.
    let (code, _, message) =
        world.failed(json!({ "file": "a.blend", "blender": fake.program().to_str().unwrap() }));
    assert_eq!(code, ErrorCode::InvalidRequest);
    assert!(message.contains("blender"), "{message}");
}

#[test]
fn what_blender_cant_do_is_told_apart_from_a_bad_file() {
    let fake = Fake::new();
    let world = World::new(Some(&fake.program()));
    world.write("a.blend", "one");
    let path = fs::canonicalize(world.path("a.blend")).unwrap();
    let path = betterstudio_core::paths::display_path(&path);
    let input = json!({ "file": "a.blend" });
    let cases = [
        (
            json!({ "reason": "newer_file", "version": "7.1" }),
            ErrorCode::CapabilityUnavailable,
            "blender_too_old_for_file",
            "Nothing is wrong with the file",
        ),
        (
            json!({ "reason": "not_a_blend" }),
            ErrorCode::InvalidRequest,
            "not_a_blend",
            "`file` isn't a .blend file",
        ),
        (
            json!({ "reason": "cant_open", "said": format!("Failed to read '{path}':\nno DNA") }),
            ErrorCode::InvalidRequest,
            "cant_open",
            "Failed to read 'the file': no DNA",
        ),
        (
            json!({ "reason": "no_such_object", "name": "Böx" }),
            ErrorCode::InvalidRequest,
            "bad_value",
            "`objects` names \"Böx\"",
        ),
        (
            json!({ "reason": "no_such_scene" }),
            ErrorCode::InvalidRequest,
            "bad_value",
            "`scene` names",
        ),
    ];
    for (refusal, code, reason, words) in cases {
        fake.refuses(refusal);
        let failed = world.failed(input.clone());
        assert_eq!((failed.0, failed.1.as_str()), (code, reason));
        assert!(failed.2.contains(words), "{}", failed.2);
    }
    // A script that ended without an answer isn't the file's fault.
    fake.set("result.json", "{");
    let (code, reason, _) = world.failed(input);
    assert_eq!((code, reason.as_str()), (ErrorCode::Internal, "no_result"));
}

// ---- with a real Blender

/// The Blender to test with: `BETTERSTUDIO_TEST_BLENDER`, or the one the tool would run here.
fn real_blender() -> PathBuf {
    let named = std::env::var_os("BETTERSTUDIO_TEST_BLENDER").map(PathBuf::from);
    let chosen = || read_choice(&choice_file(&std::env::home_dir()?)).unwrap();
    named
        .or_else(chosen)
        .or_else(|| installed().pop())
        .expect("needs a real Blender: install one, or set BETTERSTUDIO_TEST_BLENDER")
}

/// A project with the files `support/mesh_files.py` makes.
fn real_world() -> World {
    let program = real_blender();
    let world = World::new(Some(&program));
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/mesh_files.py");
    let made = Command::new(&program)
        .args(["--background", "--factory-startup", "--disable-autoexec"])
        .args(["--python-exit-code", "1", "--python", script, "--"])
        .arg(world.project.path())
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    world
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/blender")
}

/// Every place where `found` hasn't what `expected` has. Numbers may differ by 1e-5, and `found` may
/// have more fields.
fn differences(expected: &Value, found: &Value, at: &str, into: &mut Vec<String>) {
    match (expected, found) {
        (Value::Object(wanted), Value::Object(_)) => {
            for (key, value) in wanted {
                differences(value, &found[key], &format!("{at}.{key}"), into);
            }
        }
        (Value::Array(wanted), Value::Array(have)) if wanted.len() == have.len() => {
            for (n, value) in wanted.iter().enumerate() {
                differences(value, &have[n], &format!("{at}[{n}]"), into);
            }
        }
        (Value::Number(wanted), Value::Number(have))
            if (wanted.as_f64().unwrap() - have.as_f64().unwrap()).abs() <= 1e-5 => {}
        _ if expected == found => {}
        _ => into.push(format!("{at}: {expected} but found {found}")),
    }
}

#[test]
#[ignore = "needs a real Blender"]
fn real_the_fixtures_are_described_as_expected() {
    let world = World::new(Some(&real_blender()));
    fs::create_dir(world.path("textures")).unwrap();
    let label = "textures/fixture_label.png";
    fs::copy(fixtures().join(label), world.path(label)).unwrap();
    // Every fault that is really in them.
    let no_uvs = |object: &str| json!({ "kind": "missing_uvs", "object": object });
    let mirrored =
        json!({ "kind": "negative_scale", "object": "Child_B", "scale": [-1.0, 1.0, 1.0] });
    let cases = [
        ("lopsided_axes", None),
        (
            "nested_parents",
            Some(json!([
                no_uvs("Child_A"),
                no_uvs("Child_B"),
                mirrored,
                no_uvs("Inverse_Child"),
                no_uvs("Leaf"),
            ])),
        ),
        ("multi_material_prop", Some(json!([]))),
    ];
    for (name, faults) in cases {
        let file = format!("{name}.blend");
        fs::copy(fixtures().join(&file), world.path(&file)).unwrap();
        let expected = fs::read(fixtures().join(format!("{name}.expected.json"))).unwrap();
        let mut expected: Value = serde_json::from_slice(&expected).unwrap();
        // About pictures it says only whether they are there. `blender` is another field here.
        for key in ["schema_version", "fixture", "blender"] {
            expected.as_object_mut().unwrap().remove(key);
        }
        for image in expected["images"].as_array_mut().unwrap() {
            let image = image.as_object_mut().unwrap();
            image.remove("size");
            image.remove("pixels_sha256");
            image.insert("status".into(), "found".into());
        }
        let (found, _) = world.answer(json!({ "file": file, "uv_coordinates": true }));
        let mut wrong = Vec::new();
        differences(&expected, &found, name, &mut wrong);
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(found["units"]["up"], "Z");
        assert_eq!(found["units"]["handedness"], "right");
        match faults {
            Some(faults) => assert_eq!(found["faults"], faults, "{name}"),
            // Every mesh in it that has no UVs, and nothing else.
            None => {
                let objects = expected["objects"].as_array().unwrap();
                let bare = objects.iter().filter(|o| o["uv_layers"] == json!([]));
                let bare: Vec<Value> = bare.map(|o| no_uvs(o["name"].as_str().unwrap())).collect();
                assert_eq!(found["faults"], json!(bare), "{name}");
            }
        }
    }
}

#[test]
#[ignore = "needs a real Blender"]
fn real_faults_are_named_and_no_others() {
    let world = real_world();
    let (found, _) = world.answer(json!({ "file": "faults.blend" }));
    let missing = |object: &str, name: &str, path: &str| {
        json!({
            "kind": "missing_image", "object": object, "material": name,
            "image": format!("{name} picture"), "filepath": path,
        })
    };
    let flat = |object: &str, face: u64| json!({ "kind": "zero_area_faces", "object": object, "count": 1, "faces": [face] });
    let expected = json!([
        {
            "kind": "edges_with_many_faces", "object": "Fin", "count": 1,
            "edges": [{ "edge": found["faults"][0]["edges"][0]["edge"], "vertices": [0, 1], "faces": 3 }],
        },
        flat("Folded back", 0),
        { "kind": "negative_scale", "object": "Mirrored", "scale": [1.0, -2.0, 1.0] },
        { "kind": "missing_uvs", "object": "No UVs" },
        flat("On one line é", 1),
        flat("One point", 0),
        missing("Picture In a group", "In a group", "//gone in a group.png"),
        missing("Picture Not there", "Not there", "//gone/picture.png"),
        { "kind": "negative_scale", "object": "Turned by two minuses", "scale": [-1.0, -1.0, 1.0] },
    ]);
    assert_eq!(found["faults"], expected, "{:#}", found["faults"]);

    let object = |name: &str| {
        let objects = found["objects"].as_array().unwrap();
        objects.iter().find(|o| o["name"] == name).unwrap()
    };
    // Its fault is its parent's, but it says so.
    assert_eq!(object("Child of mirrored")["mirrored"], true);
    assert_eq!(object("Turned by two minuses")["mirrored"], false);
    for name in ["Hidden", "Left out"] {
        let at = &object(name)["bounds_world"]["min"];
        assert_eq!(*at, json!([1.0, 2.0, 3.0]), "{name}");
    }
    assert_eq!(object("Modified")["modifiers"], json!(["ARRAY"]));
    assert_eq!(object("Modified")["faces"], 1);
    assert_eq!(found["units"]["scale_length"], 0.01);
    let statuses: Vec<_> = found["images"]
        .as_array()
        .unwrap()
        .iter()
        .map(|image| {
            (
                image["name"].as_str().unwrap(),
                image["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        statuses,
        [
            ("In a group picture", "missing"),
            ("Made here picture", "generated"),
            ("Not there picture", "missing"),
            ("Outside picture", "outside_project"),
            ("Packed picture", "packed"),
            ("There picture", "found"),
        ]
    );

    // Some objects only, and one that isn't there.
    let (some, _) =
        world.answer(json!({ "file": "faults.blend", "objects": ["Fin", "On one line é"] }));
    assert_eq!(some["objects"].as_array().unwrap().len(), 2);
    assert_eq!(some["faults"].as_array().unwrap().len(), 2);
    let (code, _, message) = world.failed(json!({ "file": "faults.blend", "objects": ["Nö"] }));
    assert_eq!(code, ErrorCode::InvalidRequest);
    assert!(message.contains("\"Nö\""), "{message}");
}

#[test]
#[ignore = "needs a real Blender"]
fn real_no_script_in_a_file_runs_and_nothing_is_changed() {
    let world = real_world();
    let ran = || fs::read_dir(world.path("ran")).unwrap().count();
    let files = || {
        let mut found = Vec::new();
        for folder in ["", "parts", "ran"] {
            for entry in fs::read_dir(world.path(folder)).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    let changed = fs::metadata(&path).unwrap().modified().unwrap();
                    found.push((path.clone(), changed, sha256_hex(&fs::read(&path).unwrap())));
                }
            }
        }
        found.sort();
        found
    };
    let before = files();
    let result = world.run(json!({ "file": "scripts.blend" }));
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(ran(), 0);
    assert!(result.warnings[0].message.contains("not run"), "{result:?}");
    for file in ["faults.blend", "linked.blend"] {
        world.answer(json!({ "file": file }));
    }
    assert_eq!(files(), before);

    // The scripts do run in a Blender that allows them, so the test above means something.
    let status = Command::new(real_blender())
        .args(["--background", "--factory-startup", "--enable-autoexec"])
        .arg(world.path("scripts.blend"))
        .output()
        .unwrap();
    assert!(status.status.success());
    assert!(ran() >= 3, "{}", ran());
}

#[test]
#[ignore = "needs a real Blender"]
fn real_answers_are_given_again_until_a_file_changes() {
    let world = real_world();
    let input = json!({ "file": "linked.blend" });
    let (first, reused) = world.answer(input.clone());
    assert!(!reused);
    assert_eq!(first["libraries"], json!(["//parts/library.blend"]));
    let part = &first["objects"][1];
    assert_eq!((&part["name"], &part["faces"]), (&json!("Part"), &json!(1)));
    assert_eq!(first["faults"][0]["filepath"], "//later.png");
    assert!(world.reused(&input));

    // The linked file changes: "Part" is still in it.
    fs::copy(
        world.path("parts/library_changed.blend"),
        world.path("parts/library.blend"),
    )
    .unwrap();
    assert!(!world.reused(&input));
    assert!(world.reused(&input));
    // The picture it shows changes, and the missing one turns up.
    world.write("shown.png", "another");
    assert!(!world.reused(&input));
    fs::copy(world.path("there é.png"), world.path("later.png")).unwrap();
    let (found, reused) = world.answer(input.clone());
    assert!(!reused);
    assert_eq!(found["faults"], json!([]));
    // The linked file goes. What came from it is said to be missing, not described.
    fs::remove_file(world.path("parts/library.blend")).unwrap();
    let (found, reused) = world.answer(input.clone());
    assert!(!reused);
    assert!(found["objects"][1]["not_inspected"].is_string(), "{found}");
    assert_eq!(found["objects"][1].get("faces"), None);
    // The file itself changes.
    fs::copy(world.path("faults.blend"), world.path("linked.blend")).unwrap();
    assert!(!world.reused(&input));
}

#[test]
#[ignore = "needs a real Blender"]
fn real_bad_and_newer_files_are_told_apart() {
    let world = World::new(Some(&real_blender()));
    let good = fs::read(fixtures().join("nested_parents.blend")).unwrap();
    let start = b"BLENDER17-01v0502";
    assert!(good.starts_with(start), "the fixture's header");
    let with_start = |start: &[u8]| [start, &good[start.len()..]].concat();
    let cases: [(&str, Vec<u8>, ErrorCode, &str); 6] = [
        ("empty", vec![], ErrorCode::InvalidRequest, "not_a_blend"),
        (
            "text",
            b"BLENDER? No.".to_vec(),
            ErrorCode::InvalidRequest,
            "not_a_blend",
        ),
        (
            "half zstd",
            vec![0x28, 0xb5, 0x2f, 0xfd, 1],
            ErrorCode::InvalidRequest,
            "not_a_blend",
        ),
        (
            "cut short",
            good[..good.len() / 2].to_vec(),
            ErrorCode::InvalidRequest,
            "cant_open",
        ),
        (
            "newer",
            with_start(b"BLENDER17-01v9900"),
            ErrorCode::CapabilityUnavailable,
            "blender_too_old_for_file",
        ),
        (
            "newer format",
            with_start(b"BLENDER17-02v9900"),
            ErrorCode::CapabilityUnavailable,
            "blender_too_old_for_file",
        ),
    ];
    for (name, bytes, code, reason) in cases {
        world.write("a.blend", bytes);
        let failed = world.failed(json!({ "file": "a.blend" }));
        assert_eq!(
            (failed.0, failed.1.as_str()),
            (code, reason),
            "{name}: {}",
            failed.2
        );
        let folder = world.project.path().file_name().unwrap().to_str().unwrap();
        assert!(!failed.2.contains(folder), "a whole path: {}", failed.2);
    }
}
