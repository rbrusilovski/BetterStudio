//! `studio.capture` in the real daemon, against the fake Studio (roadmap 2A): the picture that is
//! saved and what is said of it, every picture that isn't one, and several agents at once. How the
//! camera is moved and put back is tested in the Studio adapter
//! (`adapters/studio/tests/adapter/capture.rs`), and what the fake does is in its
//! `tests/support/fake_capture.rs`.

mod support;

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::capture::MARK_SETTLES;
use betterstudio_protocol::digest::sha256_hex;
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::Client;
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

const STUDIO: &str = "<studio-id-1>";
const HOME: &str = "camera 8.0, 12.0, 40.0";
const ANSWERS: &str = ".betterstudio/answers";

/// A daemon whose Studio is the fake, and a project that lets nobody change anything.
struct World {
    address: TestAddress,
    log: FakeLog,
    project: TempDir,
    server: OsString,
    daemon: Daemon,
}

impl World {
    async fn new(scenario: &str) -> Self {
        let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
        Self::with_server(fake.into(), scenario).await
    }

    async fn with_server(server: OsString, scenario: &str) -> Self {
        let address = TestAddress::new();
        let log = FakeLog::new();
        let project = project_dir(AccessLevel::ReadOnly);
        let daemon = Self::start(&address, &log, &server, scenario).await;
        Self {
            address,
            log,
            project,
            server,
            daemon,
        }
    }

    /// The fake's world is in a file beside its log, so Studio outlives the daemon and its server.
    async fn start(
        address: &TestAddress,
        log: &FakeLog,
        server: &OsString,
        scenario: &str,
    ) -> Daemon {
        let studio = log.path().with_extension("world").into_os_string();
        let env = [
            ("BETTERSTUDIO_STUDIO_MCP", server.clone()),
            ("BETTERSTUDIO_FAKE_SCENARIO", OsString::from(scenario)),
            ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
            ("BETTERSTUDIO_FAKE_STATE", studio),
        ];
        Daemon::start_with_env(address, &env).await
    }

    /// Starts another daemon after a kill, with Studio as the last one left it.
    async fn restart(&mut self, scenario: &str) {
        self.daemon = Self::start(&self.address, &self.log, &self.server, scenario).await;
    }

    async fn agent(&self) -> Client {
        let agent = connect(&self.address, &self.project, AccessLevel::ReadOnly).await;
        agent.unwrap()
    }

    async fn capture(&self, input: Value) -> OperationResult {
        call(&mut self.agent().await, "studio.capture", input).await
    }

    /// The pictures and answers saved so far.
    fn saved(&self) -> usize {
        std::fs::read_dir(self.project.path().join(ANSWERS)).map_or(0, Iterator::count)
    }

    async fn logged(&self, line: &str, n: usize) {
        let until = Instant::now() + Duration::from_secs(20);
        while self.log.count(line) < n {
            assert!(Instant::now() < until, "{line}: {:?}", self.log.lines());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn camera_is_back(&self) -> bool {
        let lines = self.log.lines();
        let last = lines.iter().rfind(|l| l.starts_with("camera "));
        last.is_some_and(|l| l == HOME)
    }
}

fn here() -> Value {
    json!({ "studio_id": STUDIO })
}

fn aside() -> Value {
    json!({
        "studio_id": STUDIO,
        "camera": { "position": [100, 50, 0], "look_at": [0, 5, 0] },
    })
}

fn answer(result: &OperationResult) -> &Value {
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    &result.output.as_ref().unwrap()["answer"]
}

/// The code and reason `result` failed with.
fn failure(result: &OperationResult) -> (ErrorCode, String) {
    assert_eq!(result.status, Status::Failed, "{result:?}");
    assert!(result.output.is_none(), "{result:?}");
    let error = &result.errors[0];
    let reason = error.details.as_ref().map(|d| d["reason"].clone());
    let reason = reason.as_ref().and_then(Value::as_str).unwrap_or_default();
    (error.code, reason.to_string())
}

/// The warnings, without the one that every picture gets where the mark isn't proven.
fn warnings(result: &OperationResult) -> Vec<&str> {
    let all = result.warnings.iter().map(|w| w.message.as_str());
    let (alone, other): (Vec<_>, Vec<_>) = all.partition(|w| w.contains("by the picture alone"));
    assert_eq!(alone.is_empty(), MARK_SETTLES, "{result:?}");
    other
}

fn fixture(name: &str) -> Vec<u8> {
    let pictures = "../adapters/studio/tests/fixtures/pictures";
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(pictures);
    std::fs::read(folder.join(name)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_names_everything_and_the_saved_picture_is_studios() {
    let world = World::new("normal").await;
    let result = world.capture(here()).await;
    let got = answer(&result);
    assert!(warnings(&result).is_empty(), "{result:?}");
    assert_eq!(got["studio_id"], STUDIO);
    assert_eq!(got["studio_build"], "0.751.0.7511598");
    assert_eq!(got["place"], json!({ "name": "fixture-run-a.rbxlx" }));
    assert_eq!(got["mode"], "edit");
    assert_eq!(got["camera"]["position"], json!([8.0, 12.0, 40.0]));
    assert_eq!(got["camera"]["direction"], json!([0.0, 0.0, -1.0]));
    assert_eq!(got["camera"]["field_of_view_degrees"], 70.0);
    assert_eq!(got["viewport"], json!({ "width": 1280.0, "height": 720.0 }));
    assert!(got["taken_at"].as_str().unwrap().ends_with('Z'));

    let picture = &got["picture"];
    assert_eq!(
        (&picture["width"], &picture["height"]),
        (&json!(640), &json!(360))
    );
    assert_eq!(picture["format"], "jpeg");
    let path = picture["file"]["path"].as_str().unwrap();
    assert!(
        path.starts_with(ANSWERS) && path.ends_with(".jpg"),
        "{path}"
    );
    let bytes = std::fs::read(world.project.path().join(path)).unwrap();
    assert_eq!(bytes, fixture("scene.jpg"));
    assert_eq!(picture["file"]["sha256"], sha256_hex(&bytes));
    assert_eq!(picture["file"]["bytes"], bytes.len());
    // Nothing else came into the project.
    assert_eq!(world.saved(), 1);
    let project = std::fs::read_dir(world.project.path()).unwrap();
    assert_eq!(project.count(), 1);

    // From another camera, and it says so.
    let result = world.capture(aside()).await;
    let got = answer(&result);
    assert_eq!(got["camera"]["position"], json!([100.0, 50.0, 0.0]));
    let path = got["picture"]["file"]["path"].as_str().unwrap();
    let bytes = std::fs::read(world.project.path().join(path)).unwrap();
    assert_eq!(bytes, fixture("elsewhere.jpg"));
    assert!(world.camera_is_back());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playtest_and_a_png_are_named_as_what_they_are() {
    let world = World::new("playtest=already,capture=png,capture=other_viewport").await;
    let result = world.capture(here()).await;
    let got = answer(&result);
    assert_eq!(got["mode"], "play");
    assert_eq!(got["picture"]["format"], "png");
    let path = got["picture"]["file"]["path"].as_str().unwrap();
    assert!(path.ends_with(".png"), "{path}");
    // The view is square and the picture isn't.
    assert_eq!(warnings(&result).len(), 1, "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_from_real_studio_is_a_finished_capture() {
    let world = World::new("capture=real").await;
    let result = world.capture(here()).await;
    let path = answer(&result)["picture"]["file"]["path"].as_str().unwrap();
    let bytes = std::fs::read(world.project.path().join(path)).unwrap();
    assert_eq!(bytes, fixture("real.jpg"));
}

/// Where the mark is proven, a true picture of the night is one, and the answer says how plain it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_true_night_is_a_finished_capture_with_a_warning() {
    let world = World::new("capture=night").await;
    let result = world.capture(here()).await;
    if MARK_SETTLES {
        assert_eq!(world.saved(), 1, "{result:?}");
        assert!(warnings(&result)[0].contains("dark place"), "{result:?}");
    } else {
        assert_eq!(failure(&result).1, "blank_picture");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_that_the_mark_cant_settle_says_so() {
    let world = World::new("capture=real,capture=no_mark").await;
    let result = world.capture(here()).await;
    assert_eq!(world.saved(), 1, "{result:?}");
    let warned = &result.warnings[0].message;
    assert!(warned.contains("by the picture alone"), "{warned}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_that_shows_nothing_is_never_a_finished_capture() {
    for (what, why) in [
        ("blank,capture=no_mark", "blank_picture"),
        ("hidden,capture=no_mark", "blank_picture"),
        ("hidden", "view_hidden"),
        ("hidden_notice", "view_hidden"),
        ("menu_hidden", "view_hidden"),
        ("truncated", "unreadable_picture"),
        ("garbage", "unreadable_picture"),
        ("bad_base64", "unreadable_picture"),
        ("none", "no_picture"),
    ] {
        let world = World::new(&format!("capture={what}")).await;
        let result = world.capture(aside()).await;
        let expected = (ErrorCode::Internal, why.to_string());
        assert_eq!(failure(&result), expected, "{what}: {result:?}");
        assert_eq!(world.saved(), 0, "{what}");
        assert!(world.camera_is_back(), "{what}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_studio_it_says_so() {
    let world = World::new("no_studios").await;
    let result = world.capture(here()).await;
    assert_eq!(first_error(&result), ErrorCode::NotConnected, "{result:?}");
    assert_eq!(world.saved(), 0);

    // Studio isn't installed.
    let world = World::with_server("/nowhere/StudioMCP".into(), "normal").await;
    let result = world.capture(here()).await;
    let code = first_error(&result);
    let refused = [ErrorCode::NotConnected, ErrorCode::CapabilityUnavailable];
    assert!(refused.contains(&code), "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_that_cant_be_is_refused_before_studio_is_asked() {
    let world = World::new("normal").await;
    let camera = |position: Value, look_at: Value| json!({ "studio_id": STUDIO, "camera": { "position": position, "look_at": look_at } });
    for (input, field) in [
        (json!({ "studio_id": "" }), "studio_id"),
        (json!({ "studio_id": "a\nb" }), "studio_id"),
        (camera(json!([1, 2, 3]), json!([1, 2, 3])), "camera.look_at"),
        (
            camera(json!([1e9, 0, 0]), json!([0, 0, 0])),
            "camera.position",
        ),
        (camera(json!([1, 2]), json!([0, 0, 0])), ""),
        (json!({ "studio_id": STUDIO, "camra": null }), ""),
        (json!({}), ""),
    ] {
        let result = world.capture(input.clone()).await;
        let error = &result.errors[0];
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{input}: {result:?}");
        if !field.is_empty() {
            assert_eq!(error.details.as_ref().unwrap()["field"], field, "{input}");
        }
    }
    assert_eq!(world.log.lines().len(), 0, "{:?}", world.log.lines());
}

/// Runs `studio.capture` for a client of its own, cancelled `after` the fake logged `line`.
async fn cancelled_after(world: &World, line: &str) -> (OperationResult, Duration) {
    cancelled_when(world, world.logged(line, 1)).await
}

/// The same, cancelled when `ready` ends. `ready` starts once the capture is asked for.
async fn cancelled_when(
    world: &World,
    ready: impl Future<Output = ()>,
) -> (OperationResult, Duration) {
    let mut agent = world.agent().await;
    let request = agent.request("studio.capture", 1, aside());
    let asked = std::cell::Cell::new(None);
    let cancel = async {
        ready.await;
        asked.set(Some(Instant::now()));
    };
    let raw = agent.call_raw_until(&request, Duration::from_secs(70), cancel);
    let result = raw.await.unwrap().result;
    (result, asked.get().expect("it was cancelled").elapsed())
}

#[tokio::test(flavor = "multi_thread")]
async fn one_agents_cancel_puts_the_camera_back_and_the_next_agent_gets_its_picture() {
    let world = World::new("never_answer=1:screen_capture").await;
    let next = async {
        world.logged("tools/call screen_capture", 1).await;
        world.capture(aside()).await
    };
    let first = cancelled_after(&world, "tools/call screen_capture");
    let ((first, took), next) = tokio::join!(first, next);
    assert_eq!(first_error(&first), ErrorCode::Cancelled, "{first:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    let camera = first.errors[0].details.as_ref().map(|d| &d["camera"]);
    assert!(camera.is_none_or(Value::is_null), "{first:?}");
    // One at a time: the second moved the camera only once it was back.
    answer(&next);
    let lines = world.log.lines();
    let moves: Vec<_> = lines.iter().filter(|l| l.starts_with("camera ")).collect();
    assert_eq!(moves.len(), 4, "{lines:?}");
    assert_eq!((moves[1], moves[3]), (&HOME.to_string(), &HOME.to_string()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_capture_cancelled_in_line_never_touches_studio() {
    let world = World::new("answer_late=1:screen_capture:2500").await;
    let first = world.capture(here());
    // It waits behind the first, whose picture is still coming.
    let second = async {
        world.logged("tools/call screen_capture", 1).await;
        cancelled_when(&world, tokio::time::sleep(Duration::from_millis(200))).await
    };
    let (first, (second, took)) = tokio::join!(first, second);
    answer(&first);
    assert_eq!(first_error(&second), ErrorCode::Cancelled, "{second:?}");
    assert!(took < Duration::from_secs(2), "{took:?}");
    assert_eq!(world.log.count("tools/call screen_capture"), 1);
    assert_eq!(world.log.count("luau capture aim"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_that_loses_the_camera_says_so() {
    // While it is put back: neither try gets an answer.
    let silent = "never_answer=4:execute_luau,never_answer=5:execute_luau";
    let world = World::new(silent).await;
    let (result, took) = cancelled_after(&world, "luau capture done").await;
    assert!(took < Duration::from_secs(5), "{took:?}");
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::Cancelled, "{result:?}");
    assert_eq!(error.details.as_ref().unwrap()["camera"], "maybe_moved");
    assert!(error.message.contains("couldn't confirm"), "{result:?}");
}

/// The daemon is killed while the camera is moved. The next one's first capture, from another
/// camera, still ends with the person's.
#[tokio::test(flavor = "multi_thread")]
async fn a_killed_daemons_camera_is_put_back_by_the_next_ones_capture() {
    let mut world = World::new("never_answer=3:execute_luau").await;
    let mut agent = world.agent().await;
    let request = agent.request("studio.capture", 1, aside());
    let lost = tokio::spawn(async move { agent.call(&request).await.is_err() });
    world.logged("luau capture look", 2).await;
    world.daemon.kill();
    assert!(lost.await.unwrap());
    assert!(!world.camera_is_back());

    world.restart("normal").await;
    let elsewhere = json!({ "position": [0, 90, 0], "look_at": [0, 0, 0] });
    let input = json!({ "studio_id": STUDIO, "camera": elsewhere });
    let result = world.capture(input).await;
    assert_eq!(
        answer(&result)["camera"]["position"],
        json!([0.0, 90.0, 0.0])
    );
    assert_eq!(warnings(&result).len(), 1, "it says so: {result:?}");
    assert!(world.camera_is_back(), "{:?}", world.log.lines());
}
