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

/// A choice between forms, as `studio.capture`'s camera will be.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[allow(dead_code)]
enum Aim {
    /// From a point.
    From {
        point: Camera,
        #[serde(default)]
        zoom: Option<u8>,
    },
    /// Along an axis.
    Along { axis: Axis },
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Axis {
    /// Up.
    Y,
    /// Ahead.
    Z,
}

/// Rust's default kind of choice.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[allow(dead_code)]
enum Part {
    /// With a note.
    All,
    Nothing,
    None,
    /// Some of it.
    Named {
        name: String,
        from: u32,
    },
    Near(Camera),
}

/// A choice nothing marks, with a field that several forms have, and a choice inside it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum Size {
    Height(Camera),
    Both(Both),
    Named(Part),
    Many(Vec<f64>),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Both {
    height: f64,
    width: f64,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Input {
    #[allow(dead_code)]
    size: Option<Size>,
    #[allow(dead_code)]
    part: Option<Part>,
    #[allow(dead_code)]
    aim: Option<Aim>,
    #[allow(dead_code)]
    points: Vec<Camera>,
    /// How long to work without looking at the clock.
    work_ms: u64,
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
struct Letters(Arc<AtomicUsize>, ToolInfo);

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
        self.1.clone()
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
        std::thread::sleep(Duration::from_millis(input.work_ms));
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
        Self::with(scope, info())
    }

    fn with(scope: Vec<ResourceRef>, info: ToolInfo) -> Self {
        // `src/main.luau` in it is 8 bytes.
        let (dir, project) = project(AccessLevel::ReadOnly);
        let sessions = Arc::new(SessionTable::new());
        let session = sessions
            .open(project, AccessLevel::ReadOnly, scope, client())
            .unwrap();
        let ran = Arc::new(AtomicUsize::new(0));
        let mut registry = Registry::new();
        registry.add_tool(Letters(Arc::clone(&ran), info));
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
    // An operation that isn't a tool says nothing new, but for the two that run one for a skill.
    for d in Registry::builtin().list() {
        let is_tool = d.name.as_str().starts_with("asset.") || d.name.as_str() == "knowledge.check";
        assert_eq!(d.is_a_tool(), is_tool, "{}", d.name);
        let runs_one = ["skills.run", "skills.run_change"].contains(&d.name.as_str());
        let listed = serde_json::to_value(&d).unwrap();
        assert_eq!(listed.get("tool").is_some(), is_tool || runs_one);
    }
}

/// A tool with this description and input, which never runs.
struct Said<I>(ToolInfo, std::marker::PhantomData<fn() -> I>);

impl<I: serde::de::DeserializeOwned + JsonSchema + 'static> Tool for Said<I> {
    type Input = I;
    type Output = Answer;
    fn info(&self) -> ToolInfo {
        self.0.clone()
    }
    fn run(&self, _: &ToolRun<'_>, _: I) -> Result<Answer, OperationError> {
        unreachable!()
    }
}

/// Why the daemon wouldn't start with this tool.
fn unfit<I: serde::de::DeserializeOwned + JsonSchema + 'static>(info: ToolInfo) -> String {
    let add = || Registry::new().add_tool(Said::<I>(info, std::marker::PhantomData));
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(add)).unwrap_err();
    panic.downcast_ref::<String>().unwrap().clone()
}

#[test]
fn a_tool_that_describes_itself_wrongly_is_never_offered() {
    const NAME: &[(&str, &str)] = &[("Bad Name!", "It.")];
    const TWICE: &[(&str, &str)] = &[("disk", "It."), ("disk", "It again.")];
    const OURS: &[(&str, &str)] = &[(SAVED_ANSWERS, "It.")];
    const SILENT: &[(&str, &str)] = &[("disk", " ")];
    let cases = [
        (
            ToolInfo {
                time_seconds: 121,
                ..info()
            },
            "1 to 120 seconds",
        ),
        (
            ToolInfo {
                time_seconds: 0,
                ..info()
            },
            "1 to 120 seconds",
        ),
        (
            ToolInfo {
                file_bytes: Some(0),
                ..info()
            },
            "file_bytes",
        ),
        (
            ToolInfo {
                description: "",
                ..info()
            },
            "a description",
        ),
        (
            ToolInfo {
                needs: NAME,
                ..info()
            },
            "isn't snake_case",
        ),
        (
            ToolInfo {
                needs: TWICE,
                ..info()
            },
            "given twice",
        ),
        (
            ToolInfo {
                changes: OURS,
                ..info()
            },
            "given twice",
        ),
        (
            ToolInfo {
                changes: SILENT,
                ..info()
            },
            "needs a description",
        ),
    ];
    for (info, why) in cases {
        let said = unfit::<Input>(info);
        assert!(said.contains(why), "{why}: {said}");
    }
}

/// serde ignores a misspelled field in a type that doesn't refuse it, so such a type is refused.
#[test]
fn every_type_in_an_input_refuses_unknown_fields() {
    #[derive(Deserialize, JsonSchema)]
    #[allow(dead_code)]
    struct Loose {
        height: f64,
    }
    #[derive(Deserialize, JsonSchema)]
    #[serde(tag = "kind")]
    #[allow(dead_code)]
    enum LooseChoice {
        One { height: f64 },
    }
    #[derive(Deserialize, JsonSchema)]
    struct Empty {}
    /// Checking a wrong one could take twice as long with each level.
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct Endless {
        next: Option<Box<Endless>>,
    }
    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct Holds<T> {
        inner: Vec<Option<T>>,
    }
    for said in [
        unfit::<Holds<Loose>>(info()),
        unfit::<Holds<LooseChoice>>(info()),
        unfit::<Holds<Empty>>(info()),
    ] {
        assert!(said.contains("deny_unknown_fields"), "{said}");
    }
    let endless = unfit::<Holds<Endless>>(info());
    assert!(endless.contains("contains itself"), "{endless}");
}

#[test]
fn input_that_doesnt_fit_is_refused_by_field() {
    let world = World::new();
    let aim = |aim: Value| json!({ "aim": aim });
    for (input, field, reason) in [
        (json!({ "leters": 1 }), "leters", "unknown_field"),
        (json!({ "letters": "many" }), "letters", "wrong_type"),
        (json!({ "letters": 1.5 }), "letters", "wrong_type"),
        (json!({ "letters": -1 }), "letters", "bad_value"),
        (json!({ "letters": 13 }), "letters", "bad_value"),
        (json!({ "camera": {} }), "camera.height", "missing"),
        (
            json!({ "camera": { "height": 1, "tilt": 2 } }),
            "camera.tilt",
            "unknown_field",
        ),
        (
            json!({ "camera": { "height": "secret" } }),
            "camera.height",
            "wrong_type",
        ),
        // serde would take a list for an object.
        (json!({ "camera": [1.0] }), "camera", "wrong_type"),
        (
            json!({ "points": [{ "height": 1 }, { "heigth": 2 }] }),
            "points[1].heigth",
            "unknown_field",
        ),
        // Inside a choice, serde can't say which field it is.
        (aim(json!({})), "aim.kind", "missing"),
        (aim(json!({ "kind": "secret" })), "aim.kind", "bad_value"),
        (aim(json!([])), "aim", "wrong_type"),
        (aim(json!({ "kind": "from" })), "aim.point", "missing"),
        (
            aim(json!({ "kind": "from", "point": { "height": true } })),
            "aim.point.height",
            "wrong_type",
        ),
        (
            aim(json!({ "kind": "from", "point": { "height": 1 }, "zoom": 256 })),
            "aim.zoom",
            "bad_value",
        ),
        (
            aim(json!({ "kind": "along", "axis": "secret" })),
            "aim.axis",
            "bad_value",
        ),
        (
            json!({ "part": { "named": { "name": 1, "from": 1 } } }),
            "part.named.name",
            "wrong_type",
        ),
        (
            json!({ "part": { "named": { "name": "a", "from": 4294967296u64 } } }),
            "part.named.from",
            "bad_value",
        ),
        (
            json!({ "part": { "near": { "heigth": 1 } } }),
            "part.near.heigth",
            "unknown_field",
        ),
        (
            json!({ "size": { "height": 1, "width": "secret" } }),
            "size.width",
            "wrong_type",
        ),
        (
            json!({ "size": { "height": 1, "widht": 2 } }),
            "size.widht",
            "unknown_field",
        ),
        (json!({ "size": { "secret": 1 } }), "size", "bad_value"),
        (json!({ "part": "secret" }), "part", "bad_value"),
        (json!({ "part": { "secret": 1 } }), "part", "bad_value"),
        (json!({ "part": 5 }), "part", "bad_value"),
        (
            aim(json!({ "kind": "along", "axis": "y", "zoom": 1 })),
            "aim.zoom",
            "unknown_field",
        ),
    ] {
        let result = world.run(input);
        world.refused(&result, InvalidRequest, field, reason);
        let message = &result.errors[0].message;
        assert!(!message.contains("secret"), "{message}");
        assert!(!message.contains("details"), "it says it itself: {message}");
    }
    let which = world.run(json!({ "part": "some" }));
    let message = &which.errors[0].message;
    for allowed in ["\"all\"", "\"nothing\"", "\"none\"", "{\"named\": …}"] {
        assert!(message.contains(allowed), "{allowed}: {message}");
    }
    let which = world.run(json!({ "size": true }));
    let message = &which.errors[0].message;
    assert!(
        message.contains("\"nothing\""),
        "the inner forms: {message}"
    );
    for fine in [
        json!({ "size": { "height": 1 } }),
        json!({ "size": { "height": 1, "width": 2 } }),
        json!({ "size": { "near": { "height": 1 } } }),
        json!({ "size": [1, 2.5] }),
        json!({ "size": null }),
        json!({ "part": "nothing" }),
        json!({ "part": "all" }),
        json!({ "part": { "near": { "height": 1 } } }),
        json!({ "part": { "named": { "name": "a", "from": 4294967295u32 } } }),
        aim(Value::Null),
        aim(json!({ "kind": "from", "point": { "height": 1.5 }, "zoom": null })),
        aim(json!({ "kind": "along", "axis": "z" })),
        json!({ "points": [], "camera": { "height": 3 } }),
    ] {
        let result = world.run(fine);
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    }
}

/// How `result` ended badly: its code and `details.reason`.
fn failed(result: &OperationResult) -> (ErrorCode, &str) {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert!(result.output.is_none(), "{result:#?}");
    let error = &result.errors[0];
    let reason = error.details.as_ref().unwrap()["reason"].as_str();
    (error.code, reason.unwrap())
}

#[test]
fn work_that_ends_after_the_limit_is_never_a_success() {
    let world = World::with(
        vec![],
        ToolInfo {
            time_seconds: 1,
            ..info()
        },
    );
    let late = world.run(json!({ "work_ms": 1200, "letters": 100_000 }));
    assert_eq!(failed(&late), (ErrorCode::Timeout, "time_limit"));
    let message = &late.errors[0].message;
    assert!(
        !message.contains("stopped"),
        "nothing stopped it: {message}"
    );
    let answers = world.dir.path().join(".betterstudio/answers");
    assert!(!answers.exists(), "a late answer isn't saved either");
    let in_time = world.run(json!({ "work_ms": 10 }));
    assert_eq!(in_time.status, Status::Succeeded, "{in_time:#?}");
}

#[test]
fn one_run_too_many_is_refused_until_another_ends() {
    let world = World::new();
    std::thread::scope(|scope| {
        for _ in 0..MOST_RUNS {
            scope.spawn(|| world.run(json!({ "work_ms": 1500 })));
        }
        while world.ran.load(Ordering::SeqCst) < MOST_RUNS {
            std::thread::sleep(Duration::from_millis(5));
        }
        let refused = world.run(json!({}));
        let expected = (ErrorCode::CapabilityUnavailable, "too_many_runs");
        assert_eq!(failed(&refused), expected);
        assert!(refused.errors[0].retriable);
    });
    let after = world.run(json!({}));
    assert_eq!(after.status, Status::Succeeded, "{after:#?}");
}

#[test]
fn runs_that_never_end_only_hold_up_their_own_project() {
    let runs = Runs::default();
    let [stuck, other] = ["prj_1", "prj_2"].map(|id| ProjectId::parse(id).unwrap());
    let now = Instant::now();
    let past = now - Duration::from_secs(u64::from(STOP_SECONDS) + 1);
    let refusal = |project, ends| {
        let refused = runs.take(project, ends, &Stop::default()).err()?;
        assert!(refused.retriable);
        Some(refused.details.unwrap()["reason"].clone())
    };
    let mut places: Vec<_> = (0..MOST_STUCK)
        .map(|_| runs.take(&stuck, past, &Stop::default()).unwrap())
        .collect();
    assert_eq!(refusal(&stuck, now), Some(json!("runs_never_ended")));
    // The other project still has all the places.
    let taken: Vec<_> = (0..MOST_RUNS)
        .map(|_| runs.take(&other, now, &Stop::default()).unwrap())
        .collect();
    assert_eq!(refusal(&other, now), Some(json!("too_many_runs")));
    drop(taken);
    places.pop();
    assert_eq!(refusal(&stuck, now), None);
}

/// Trying again only helps if other tools had a part in it.
#[test]
fn a_program_that_is_too_much_by_itself_isnt_told_to_try_again() {
    let found = |over| too_much_even_alone(over, 8, 4).map(|(most, _)| most);
    assert_eq!(found(Over::Own), Some(8));
    assert_eq!(found(Over::Alone), Some(4));
    assert_eq!(found(Over::Shared), None);
}

/// Then it needn't reach its time limit first.
#[test]
fn a_cancelled_run_that_goes_on_soon_holds_up_only_its_own_project() {
    let [stuck, other] = ["prj_1", "prj_2"].map(|id| ProjectId::parse(id).unwrap());
    let now = Instant::now();
    let going = Going {
        project: stuck.clone(),
        ends: now + Duration::from_secs(120),
        stop: Stop::default(),
    };
    let later = |seconds| Instant::now() + Duration::from_secs(seconds);
    let given_up = u64::from(STOP_SECONDS);
    assert!(!going.is_given_up(later(100)));
    assert!(going.is_given_up(later(121 + given_up)));
    going.stop.ask(CANCEL_REQUESTED);
    // It is given a moment to stop.
    assert!(!going.is_given_up(later(given_up - 1)));
    assert!(going.is_given_up(later(given_up)));
    // The run's own stop is the one that counts.
    let runs = Runs::default();
    let stop = Stop::default();
    let _places: Vec<_> = (0..MOST_RUNS)
        .map(|_| runs.take(&stuck, going.ends, &stop).unwrap())
        .collect();
    stop.ask(CANCEL_REQUESTED);
    assert!(
        runs.all()
            .iter()
            .all(|run| run.is_given_up(later(given_up)))
    );
    assert!(runs.take(&other, now, &stop).is_err(), "not yet");
}

#[test]
fn a_tool_that_forgot_its_file_limit_breaks_without_a_crash() {
    let info = ToolInfo {
        file_bytes: None,
        ..info()
    };
    let result = World::with(vec![], info).run(json!({ "file": "src/main.luau" }));
    assert_eq!(failed(&result), (ErrorCode::Internal, "no_file_limit"));
}

#[test]
fn an_answer_far_too_big_to_save_isnt_saved() {
    let world = World::new();
    let result = world.run(json!({ "letters": answer::MOST_SAVED }));
    assert_eq!(failed(&result), (ErrorCode::Internal, "not_saved"));
    assert!(!world.dir.path().join(".betterstudio/answers").exists());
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
    let mut as_long = bytes.clone();
    as_long[500_000] ^= 1;
    for damaged in [&b"damaged"[..], &as_long] {
        std::fs::write(world.dir.path().join(path), damaged).unwrap();
        let again = world.run(json!({ "letters": 1_000_000 }));
        assert_eq!(&again.output.unwrap()["saved"], saved);
        assert_eq!(count(), before);
        assert!(std::fs::read(world.dir.path().join(path)).unwrap() == bytes);
    }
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
    world.refused(&result, InvalidRequest, "letters", "wrong_type");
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

/// A tool that says which earlier version it still fits.
struct Later(Option<u32>);

impl Tool for Later {
    type Input = Input;
    type Output = Answer;
    fn info(&self) -> ToolInfo {
        info()
    }
    fn fits_since(&self) -> Option<u32> {
        self.0
    }
    fn run(&self, _: &ToolRun<'_>, _: Input) -> Result<Answer, OperationError> {
        unreachable!()
    }
}

#[test]
fn a_tool_fits_only_an_earlier_version_of_itself() {
    let fits = |since| {
        let mut registry = Registry::new();
        registry.add_tool(Later(since));
        let fits = registry.fits_since().iter();
        fits.map(|((name, version), since)| (name.to_string(), version.get(), since.get()))
            .collect::<Vec<_>>()
    };
    assert_eq!(fits(None), []);
    assert_eq!(fits(Some(2)), [("test.letters".to_string(), 3, 2)]);
    for wrong in [0, 3, 4] {
        assert!(std::panic::catch_unwind(|| fits(Some(wrong))).is_err());
    }
}

/// Whoever answers for a run says whether its Blender was in a sandbox, however long the rest is.
#[test]
fn an_error_says_which_sandbox_blender_ran_in_whoever_gives_it() {
    let world = World::new();
    let request = json!({
        "envelope_version": 1,
        "project": world.session.project_id(),
        "session": world.session.id(),
        "operation": { "name": "test.letters", "version": 3 },
        "input": { "letters": 1 },
    });
    let request = request.to_string();
    let given_up = |sandbox| {
        let call = world.dispatcher.tool_run(request.as_bytes()).unwrap();
        call.gate.label(sandbox);
        world.dispatcher.given_up(call, &Stop::default())
    };
    let details = |result: &OperationResult| result.errors[0].details.clone().unwrap();
    let without = given_up(None);
    assert_eq!(details(&without).get("sandbox"), None);
    assert_eq!(without.warnings, []);
    let without = given_up(Some(SandboxLabel::NOT_ON_THIS_SYSTEM));
    assert_eq!(without.warnings, [warning(NO_SANDBOX)]);
    let mut result = given_up(Some(SandboxLabel::NOT_CONFIRMED));
    let label = json!({ "on": false, "reason": "not_confirmed" });
    assert_eq!(details(&result)["sandbox"], label);

    let many = vec!["x"; TOOL_ANSWER_BYTES as usize];
    result.errors[0].details.as_mut().unwrap()["many"] = json!(many);
    let expected = json!({ "reason": "details_too_big", "sandbox": label });
    assert_eq!(details(&fit(result)), expected);
}
