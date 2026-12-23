//! `rig.inspect` in the real daemon, against the fake Studio (roadmap 2A): the whole answer, what it
//! refuses before Studio is asked, and cancelling. What Studio may answer is tested in the adapter
//! (`adapters/studio/tests/adapter/rig.rs`), and the faults in `toolkit/src/rig/tests.rs`.

mod support;

use std::ffi::OsString;
use std::time::{Duration, Instant};

use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::Client;
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

const STUDIO: &str = "<studio-id-1>";
const RIGS: &str = "Workspace.BetterStudioTestRigs";

/// A daemon whose Studio is the fake, and a project that lets nobody change anything.
struct World {
    address: TestAddress,
    log: FakeLog,
    project: TempDir,
    _daemon: Daemon,
}

impl World {
    async fn new(scenario: &str) -> Self {
        let address = TestAddress::new();
        let log = FakeLog::new();
        let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
        let env = [
            ("BETTERSTUDIO_STUDIO_MCP", OsString::from(fake)),
            ("BETTERSTUDIO_FAKE_SCENARIO", OsString::from(scenario)),
            ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
        ];
        let daemon = Daemon::start_with_env(&address, &env).await;
        Self {
            address,
            log,
            project: project_dir(AccessLevel::ReadOnly),
            _daemon: daemon,
        }
    }

    async fn agent(&self) -> Client {
        let agent = connect(&self.address, &self.project, AccessLevel::ReadOnly).await;
        agent.unwrap()
    }

    async fn inspect(&self, rig: &str) -> OperationResult {
        call(&mut self.agent().await, "rig.inspect", named(rig)).await
    }
}

fn named(rig: &str) -> Value {
    json!({ "studio_id": STUDIO, "path": format!("{RIGS}.{rig}") })
}

fn answer(result: &OperationResult) -> &Value {
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    &result.output.as_ref().unwrap()["answer"]
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_names_the_place_the_joints_and_the_faults() {
    let world = World::new("normal").await;
    let result = world.inspect("Läufer One").await;
    let got = answer(&result);
    assert!(result.warnings.is_empty(), "{result:?}");
    assert_eq!(got["studio_id"], STUDIO);
    assert_eq!(got["place"], json!({ "name": "fixture-run-a.rbxlx" }));
    assert_eq!(got["path"], format!("{RIGS}.Läufer One"));
    assert_eq!(got["class_name"], "Model");
    assert!(got["read_at"].as_str().unwrap().ends_with('Z'));
    assert_eq!(got["is_rig"], true);
    assert_eq!(
        got["counts"],
        json!({ "motor6d": 15, "bone": 2, "animation_constraint": 0 })
    );
    let part = |path: &str| json!({ "path": path, "class_name": "Part" });
    let root = json!({
        "name": "Root", "path": "LowerTorso.Root", "type": "Motor6D", "enabled": true,
        "parent": part("HumanoidRootPart"), "child": part("LowerTorso"),
    });
    assert!(got["joints"].as_array().unwrap().contains(&root), "{got}");
    assert_eq!(got["faults"], json!([]));

    let result = world.inspect("Broken.wrong_parts").await;
    let faults = answer(&result)["faults"].as_array().unwrap();
    assert!(
        faults.iter().any(|f| f["kind"] == "wrong_parts"),
        "{faults:?}"
    );

    let result = world.inspect("Crate").await;
    let got = answer(&result);
    assert_eq!(got["is_rig"], false);
    assert_eq!(got["not_a_rig"]["reason"], "no_joints");
    // Asked again, Studio is asked again.
    world.inspect("Crate").await;
    assert_eq!(world.log.count("luau inspect_rig"), 4);
    // Nothing came into the project.
    let project = std::fs::read_dir(world.project.path()).unwrap();
    assert_eq!(project.count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_playtest_gives_a_warning() {
    let world = World::new("playtest=already").await;
    let result = world.inspect("Läufer One").await;
    answer(&result);
    assert_eq!(result.warnings.len(), 1, "{result:?}");
    assert!(result.warnings[0].message.contains("playtest"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_input_is_refused_before_studio_is_asked() {
    let world = World::new("normal").await;
    let path = |path: &str| json!({ "studio_id": STUDIO, "path": path });
    for (input, field) in [
        (path(""), "path"),
        (path("Workspace\n"), "path"),
        (path(&"a".repeat(1025)), "path"),
        (
            json!({ "studio_id": "", "path": "Workspace.A" }),
            "studio_id",
        ),
        (json!({ "studio_id": STUDIO, "path": "A", "pth": 1 }), ""),
        (json!({ "studio_id": STUDIO }), ""),
    ] {
        let result = call(&mut world.agent().await, "rig.inspect", input.clone()).await;
        let error = &result.errors[0];
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{input}: {result:?}");
        if !field.is_empty() {
            assert_eq!(error.details.as_ref().unwrap()["field"], field, "{input}");
        }
    }
    assert_eq!(world.log.lines().len(), 0, "{:?}", world.log.lines());
}

#[tokio::test(flavor = "multi_thread")]
async fn without_studio_it_says_so() {
    let world = World::new("no_studios").await;
    let result = world.inspect("Läufer One").await;
    assert_eq!(first_error(&result), ErrorCode::NotConnected, "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_ends_it_and_the_next_agent_gets_its_answer() {
    let world = World::new("never_answer=1:execute_luau").await;
    let mut agent = world.agent().await;
    let request = agent.request("rig.inspect", 1, named("Läufer One"));
    let asked = std::cell::Cell::new(None);
    let cancel = async {
        let until = Instant::now() + Duration::from_secs(20);
        while world.log.count("luau inspect_rig") == 0 {
            assert!(Instant::now() < until, "{:?}", world.log.lines());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        asked.set(Some(Instant::now()));
    };
    let raw = agent.call_raw_until(&request, Duration::from_secs(70), cancel);
    let result = raw.await.unwrap().result;
    assert_eq!(first_error(&result), ErrorCode::Cancelled, "{result:?}");
    let took = asked.get().expect("it was cancelled").elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    answer(&world.inspect("Läufer One").await);
}

/// Judging as much as it takes: that holds nobody else up, and a cancel still ends it in time.
#[tokio::test(flavor = "multi_thread")]
async fn a_huge_rig_ends_soon_after_a_cancel_and_holds_nobody_up() {
    let world = World::new("rig=huge").await;
    let (mut first, mut second) = (world.agent().await, world.agent().await);
    let request = first.request("rig.inspect", 1, named("Läufer One"));
    let started = Instant::now();
    let asked = std::cell::Cell::new(None);
    // Studio has answered by the time the second agent's turn there comes.
    let cancel = async {
        while world.log.count("luau inspect_rig") < 2 {
            assert!(started.elapsed() < Duration::from_secs(20));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        asked.set(Some(Instant::now()));
    };
    let first = async {
        let raw = first.call_raw_until(&request, Duration::from_secs(70), cancel);
        let result = raw.await.unwrap().result;
        (result, Instant::now())
    };
    let second = async {
        while world.log.count("luau inspect_rig") < 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        call(&mut second, "rig.inspect", named("Läufer One")).await
    };
    let ((first, ended), second) = tokio::join!(first, second);
    // It may have finished just before the cancel came.
    if first.status != Status::Succeeded {
        assert_eq!(first_error(&first), ErrorCode::Cancelled, "{first:?}");
    }
    if let Some(asked) = asked.get() {
        let took = ended - asked;
        eprintln!(
            "cancelled after {:?}, ended {took:?} later",
            asked - started
        );
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
    assert_eq!(second.status, Status::Succeeded, "{:?}", second.errors);
    eprintln!("both done in {:?}", started.elapsed());
}

/// The description is all that warns an agent before it runs the tool.
#[test]
fn the_description_says_what_the_tool_cant_tell() {
    let all = betterstudio_core::daemon::registry().list();
    let tool = all.iter().find(|d| d.name.as_str() == "rig.inspect");
    let said = &tool.unwrap().description;
    for limit in [
        "`may_be_several`",
        "It doesn't see a joint kept outside the inspected model",
        "only stands beside something anchored is called `not_connected` too: don't weld or anchor it",
        "It doesn't judge where joints sit",
    ] {
        assert!(said.contains(limit), "{limit}: {said}");
    }
}
