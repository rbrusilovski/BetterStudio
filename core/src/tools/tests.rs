//! What every tool shares, on tools that run no program. Programs and the front doors are tested
//! in `sdk/cli/tests/tools.rs`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use betterstudio_protocol::digest::sha256_hex;
use betterstudio_protocol::{AccessLevel, OperationResult, ResourceRef, Status};
use serde::Deserialize;
use tempfile::TempDir;

use super::*;
use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
use crate::registry::Registry;
use crate::session::tests::{client, file, project};
use crate::session::{Session, SessionTable};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Camera {
    #[allow(dead_code)]
    height: f64,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Input {
    file: Option<String>,
    letters: usize,
    camera: Option<Camera>,
    warnings: usize,
}

#[derive(Serialize, JsonSchema)]
struct Answer {
    text: String,
}

/// Answers with as many letters as asked, and counts how often it really ran.
struct Letters(Arc<AtomicUsize>);

fn info() -> ToolInfo {
    ToolInfo {
        name: "test.letters",
        version: 3,
        description: "Gives letters.",
        duration: DurationClass::Instant,
        cost: "None.",
        needs: &[(STUDIO, "To test what needing it does.")],
        changes: &[("undo_step", "Adds a step to Studio's undo history.")],
        time_seconds: 120,
        file_bytes: Some(8),
    }
}

impl Tool for Letters {
    type Input = Input;
    type Output = Answer;

    fn info(&self) -> ToolInfo {
        info()
    }

    fn check(&self, input: &Input) -> Result<(), OperationError> {
        match input.letters {
            13 => Err(bad_value("letters", "must not be 13")),
            _ => Ok(()),
        }
    }

    fn files<'i>(&self, input: &'i Input) -> Vec<(&'static str, &'i str)> {
        input.file.iter().map(|f| ("file", f.as_str())).collect()
    }

    fn run(&self, run: &ToolRun<'_>, input: Input) -> Result<Answer, OperationError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        assert_eq!(run.files().len(), usize::from(input.file.is_some()));
        for _ in 0..input.warnings {
            run.warn(&"\u{1}é".repeat(5000));
        }
        Ok(Answer {
            text: "x".repeat(input.letters),
        })
    }
}

struct World {
    dir: TempDir,
    session: Arc<Session>,
    dispatcher: Dispatcher,
    ran: Arc<AtomicUsize>,
}

impl World {
    fn new() -> Self {
        Self::scoped(vec![])
    }

    fn scoped(scope: Vec<ResourceRef>) -> Self {
        // `src/main.luau` in it is 8 bytes.
        let (dir, project) = project(AccessLevel::ReadOnly);
        let sessions = Arc::new(SessionTable::new());
        let session = sessions
            .open(project, AccessLevel::ReadOnly, scope, client())
            .unwrap();
        let ran = Arc::new(AtomicUsize::new(0));
        let mut registry = Registry::new();
        registry.add_tool(Letters(Arc::clone(&ran)));
        Self {
            dir,
            session,
            dispatcher: Dispatcher::new(registry, sessions, DEFAULT_IDEMPOTENCY_CAP),
            ran,
        }
    }

    fn send(&self, input: Value, more: Value) -> OperationResult {
        let mut request = json!({
            "envelope_version": 1,
            "project": self.session.project_id(),
            "session": self.session.id(),
            "operation": { "name": "test.letters", "version": 3 },
            "input": input,
        });
        for (key, value) in more.as_object().unwrap() {
            request[key] = value.clone();
        }
        let result = self
            .dispatcher
            .handle(&self.session, request.to_string().as_bytes());
        result.validate().unwrap();
        let bytes = serde_json::to_vec(&result).unwrap().len() as u64;
        assert!(bytes <= TOOL_ANSWER_BYTES, "{bytes} bytes");
        result
    }

    fn run(&self, input: Value) -> OperationResult {
        self.send(input, json!({}))
    }

    /// Asserts `result` is a refusal that names `field` in its message and details, and that the
    /// tool never ran.
    fn refused(&self, result: &OperationResult, code: ErrorCode, field: &str, reason: &str) {
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        let error = &result.errors[0];
        assert_eq!(error.code, code, "{error:?}");
        assert!(error.message.contains(&format!("`{field}`")), "{error:?}");
        let details = error.details.as_ref().unwrap();
        assert_eq!(details["field"], field, "{error:?}");
        let said = details["reason"].as_str().unwrap();
        assert!(said.contains(reason), "{reason}: {error:?}");
        assert_eq!(self.ran.load(Ordering::SeqCst), 0);
    }
}

use ErrorCode::{InvalidRequest, PathOutsideProject, PermissionDenied};

#[test]
fn a_tool_says_what_it_needs_changes_and_may_use() {
    let world = World::new();
    let listed = world.dispatcher.registry().list();
    let d = &listed[0];
    assert_eq!((d.name.as_str(), d.version.get()), ("test.letters", 3));
    assert_eq!(d.side_effects, SideEffects::ReadOnly);
    assert!(d.needs_editor, "it needs Studio");
    assert_eq!(d.deadline_seconds, Some(125));
    let tool = d.tool.as_ref().unwrap();
    let names = |facts: &[ToolFact]| facts.iter().map(|f| f.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&tool.needs), ["studio"]);
    assert_eq!(names(&tool.changes), ["undo_step", "saved_answers"]);
    assert_eq!(tool.limits.time_seconds, 120);
    assert_eq!(tool.limits.file_bytes, Some(8));
    assert_eq!(tool.limits.answer_bytes, 32_768);
    // The output schema covers both ways an answer comes.
    let output = &d.output_schema["properties"];
    assert!(output["answer"].is_object() && output["saved"].is_object());
    // An operation that isn't a tool says nothing new.
    for d in Registry::builtin().list() {
        assert!(d.tool.is_none(), "{}", d.name);
        assert!(serde_json::to_value(&d).unwrap().get("tool").is_none());
    }
}

#[test]
#[should_panic(expected = "1 to 120 seconds")]
fn no_tool_may_take_longer_than_two_minutes() {
    struct Slow;
    impl Tool for Slow {
        type Input = Input;
        type Output = Answer;
        fn info(&self) -> ToolInfo {
            ToolInfo {
                time_seconds: 121,
                ..info()
            }
        }
        fn run(&self, _: &ToolRun<'_>, _: Input) -> Result<Answer, OperationError> {
            unreachable!()
        }
    }
    Registry::new().add_tool(Slow);
}

#[test]
fn input_that_doesnt_fit_is_refused_by_field() {
    let world = World::new();
    for (input, field, reason) in [
        (json!({ "leters": 1 }), "leters", "unknown field"),
        (json!({ "letters": "many" }), "letters", "invalid type"),
        (json!({ "letters": -1 }), "letters", "invalid value"),
        (json!({ "letters": 13 }), "letters", "bad_value"),
        (json!({ "camera": {} }), "camera.height", "missing field"),
        (
            json!({ "camera": { "height": 1, "tilt": 2 } }),
            "camera.tilt",
            "unknown field",
        ),
        (
            json!({ "camera": { "height": "secret" } }),
            "camera.height",
            "invalid type",
        ),
    ] {
        let result = world.run(input);
        world.refused(&result, InvalidRequest, field, reason);
        assert!(!result.errors[0].message.contains("secret"));
    }
}

#[test]
fn a_file_the_tool_may_not_read_is_refused_by_field() {
    let world = World::new();
    let root = world.dir.path();
    std::fs::write(root.join("big.bin"), "123456789").unwrap();
    let outside = root.join("src/../..").join("elsewhere");
    let elsewhere = tempfile::NamedTempFile::new().unwrap();
    for (path, code, reason) in [
        ("../elsewhere", PathOutsideProject, "traversal"),
        ("src/../../elsewhere", PathOutsideProject, "traversal"),
        (outside.to_str().unwrap(), PathOutsideProject, "traversal"),
        (
            elsewhere.path().to_str().unwrap(),
            PathOutsideProject,
            "outside_roots",
        ),
        ("", InvalidRequest, "empty"),
        ("src/none.luau", InvalidRequest, "not_found"),
        ("src", InvalidRequest, "not_a_file"),
        ("big.bin", InvalidRequest, "too_large"),
    ] {
        world.refused(&world.run(json!({ "file": path })), code, "file", reason);
    }
    let fine = world.run(json!({ "file": "src/main.luau" }));
    assert_eq!(fine.status, Status::Succeeded, "{fine:#?}");

    let scoped = World::scoped(vec![file("other")]);
    let result = scoped.run(json!({ "file": "src/main.luau" }));
    scoped.refused(&result, PermissionDenied, "file", "outside_scope");
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_project_is_refused() {
    let world = World::new();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("f"), "1").unwrap();
    let link = |to: &std::path::Path, name| {
        std::os::unix::fs::symlink(to, world.dir.path().join(name)).unwrap()
    };
    link(&elsewhere.path().join("f"), "file-link");
    link(elsewhere.path(), "folder-link");
    for path in ["file-link", "folder-link/f"] {
        let result = world.run(json!({ "file": path }));
        world.refused(&result, PathOutsideProject, "file", "outside_roots");
    }
}

#[test]
fn a_dry_run_checks_and_runs_nothing() {
    let world = World::new();
    let dry = json!({ "dry_run": true });
    let result = world.send(json!({ "file": "../x" }), dry.clone());
    world.refused(&result, PathOutsideProject, "file", "traversal");
    let result = world.send(json!({ "letters": 5 }), dry);
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.output.is_none());
    assert_eq!(result.warnings.len(), 1);
    assert_eq!(world.ran.load(Ordering::SeqCst), 0);
}

/// Either would give an agent an answer from before something changed, or let it think it can't
/// get one.
#[test]
fn a_tool_takes_no_revision_and_no_key() {
    for field in ["expected_revision", "idempotency_key"] {
        let world = World::new();
        let result = world.send(json!({}), json!({ field: "abc" }));
        world.refused(&result, InvalidRequest, field, "not_taken");
    }
}

#[test]
fn an_answer_is_given_whole_or_saved_whole() {
    let world = World::new();
    let answers = world.dir.path().join(".betterstudio/answers");
    let small = world.run(json!({ "letters": 30_000 }));
    let output = small.output.unwrap();
    assert_eq!(output["answer"]["text"].as_str().unwrap().len(), 30_000);
    assert!(output.get("saved").is_none());
    assert!(!answers.exists());

    // Around the limit each result still fits, which `send` checks.
    for letters in (31_000..33_500).step_by(100) {
        world.run(json!({ "letters": letters }));
    }
    let big = world.run(json!({ "letters": 1_000_000, "warnings": 50 }));
    assert_eq!(big.status, Status::Succeeded);
    let output = big.output.unwrap();
    assert!(output.get("answer").is_none());
    let saved = &output["saved"];
    let path = saved["path"].as_str().unwrap();
    assert!(path.starts_with(".betterstudio/answers/test.letters-"));
    let bytes = std::fs::read(world.dir.path().join(path)).unwrap();
    assert_eq!(saved["bytes"], bytes.len() as u64);
    assert_eq!(saved["sha256"], sha256_hex(&bytes));
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["text"].as_str().unwrap().len(), 1_000_000);

    // The same answer again is the same file, and a damaged one is replaced.
    let count = || std::fs::read_dir(&answers).unwrap().count();
    let before = count();
    std::fs::write(world.dir.path().join(path), "damaged").unwrap();
    let again = world.run(json!({ "letters": 1_000_000 }));
    assert_eq!(&again.output.unwrap()["saved"], saved);
    assert_eq!(count(), before);
    assert_eq!(std::fs::read(world.dir.path().join(path)).unwrap(), bytes);
}

#[test]
fn a_refusal_that_quotes_a_huge_input_still_fits() {
    let world = World::new();
    let huge = "\u{1}é".repeat(100_000);
    // Without the control character, which Windows refuses in a path for its own reason.
    let path = format!("../{}", "é".repeat(100_000));
    let result = world.run(json!({ "file": path }));
    assert_eq!(result.errors[0].code, PathOutsideProject);
    let result = world.run(json!({ "letters": huge }));
    world.refused(&result, InvalidRequest, "letters", "invalid type");
    let result = world.run(json!({ huge.as_str(): 1 }));
    assert_eq!(result.errors[0].code, InvalidRequest);
}

#[cfg(unix)]
#[test]
fn an_answer_is_never_saved_through_a_link() {
    let world = World::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let answers = world.dir.path().join(".betterstudio/answers");
    std::os::unix::fs::symlink(elsewhere.path(), &answers).unwrap();
    let result = world.run(json!({ "letters": 100_000 }));
    assert_eq!(result.status, Status::Failed);
    assert_eq!(
        result.errors[0].details,
        Some(json!({ "reason": "not_saved" }))
    );
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}
