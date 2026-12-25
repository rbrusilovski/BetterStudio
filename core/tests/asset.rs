//! `asset.import` and `asset.check` through the dispatcher (roadmap 2E, decision 0018), with the
//! real templates run against a stand-in for Studio's objects (`mock_studio.rs`). What each kind of
//! trouble in Studio leads to is in the adapter's `tests/adapter/import.rs`.

#[path = "../../adapters/studio/tests/support/glb.rs"]
mod glb;
#[path = "../../adapters/studio/tests/support/mock_studio.rs"]
mod mock_studio;
mod support;

use std::ffi::OsString;
use std::time::{Duration, Instant};

use betterstudio_core::dispatch::last_handler;
use betterstudio_protocol::{
    AccessLevel, Acknowledgement, ChangeKind, ChangeState, ErrorCode, EvidenceResult,
    OperationResult, Status,
};
use betterstudio_toolkit::process::Stop;
use mock_studio::{MockStudio, Then};
use serde_json::{Value, json};
use support::harness::{FRONT_DOOR_MARGIN, Harness, Options, ROUND_TRIP, STUDIO, stored};
use support::{Daemon, FakeLog, TestAddress, connect, project_dir};

/// How long after a cancel something was done.
#[derive(Debug)]
struct Took {
    /// The operation's own work. After it the dispatcher only uses the evidence store, whose forced
    /// writes take as long as the disk does (decision 0012 rule 8).
    handler: Duration,
    /// The whole answer, those writes included.
    answer: Duration,
}

struct Setup {
    studio: MockStudio,
    h: Harness,
}

impl Setup {
    fn new() -> Self {
        Self::with(&[])
    }

    fn with(deadlines: &[(&str, Duration)]) -> Self {
        Self::with_server(deadlines, "")
    }

    /// With more options for the fake server.
    fn with_server(deadlines: &[(&str, Duration)], more: &str) -> Self {
        let studio = MockStudio::open();
        let h = Harness::with(Options {
            scenario: &(studio.scenario() + more),
            deadlines,
            configure: |config| {
                config.settle_after = Duration::from_millis(400);
                config.recovery_budget = Duration::from_secs(3);
            },
            ..Options::default()
        });
        std::fs::create_dir(h.folder().join("props")).unwrap();
        for name in ["multi_material_prop", "nested_parents"] {
            let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/glb");
            let to = h.folder().join(format!("props/{name}.glb"));
            std::fs::copy(format!("{fixtures}/{name}.glb"), to).unwrap();
        }
        Self { studio, h }
    }

    fn run(&self, operation: &str, input: Value) -> OperationResult {
        self.h.run(operation, input).0
    }

    /// Runs `operation`, and cancels it once `when` says so.
    fn cancel(
        &self,
        operation: &str,
        name: &str,
        when: impl Fn() -> bool + Sync,
    ) -> (OperationResult, Took) {
        let stop = Stop::default();
        let request = json!({
            "envelope_version": 1,
            "operation": { "name": operation, "version": 1 },
            "project": self.h.session.project_id(),
            "session": self.h.session.id(),
            "input": crate_as(name),
        });
        std::thread::scope(|scope| {
            let run = scope.spawn(|| {
                let bytes = request.to_string();
                let result =
                    (self.h.dispatcher).handle_until(&self.h.session, bytes.as_bytes(), &stop);
                let answered = Instant::now();
                let (ran, started, took) = last_handler().expect("its handler ran");
                assert_eq!(ran, operation);
                (result, started + took, answered)
            });
            while !when() {
                assert!(!run.is_finished(), "it ended before it could be cancelled");
                std::thread::sleep(Duration::from_millis(1));
            }
            let asked = Instant::now();
            stop.ask("cancel_requested");
            let (result, handled, answered) = run.join().unwrap();
            let took = Took {
                handler: handled.saturating_duration_since(asked),
                answer: answered.saturating_duration_since(asked),
            };
            (result, took)
        })
    }

    fn import(&self, name: &str) -> OperationResult {
        self.run("asset.import", crate_as(name))
    }

    fn there(&self, name: &str) -> usize {
        self.studio.person(&format!(
            "local n = 0 for _, c in workspace:GetChildren() do if c.Name == {name:?} then n += 1 end end return n"
        ))
    }
}

fn crate_as(name: &str) -> Value {
    json!({ "studio_id": STUDIO, "file": "props/multi_material_prop.glb", "name": name })
}

#[track_caller]
fn output(result: &OperationResult) -> &Value {
    result.output.as_ref().expect("an output")
}

#[track_caller]
fn reason(result: &OperationResult) -> (ErrorCode, &str) {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let error = &result.errors[0];
    let details = error.details.as_ref().unwrap();
    (error.code, details["reason"].as_str().unwrap_or_default())
}

#[test]
fn an_import_is_one_verified_change_with_evidence() {
    let s = Setup::new();
    let result = s.import("Crate");
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.acknowledgement, Acknowledgement::Readback);
    let [change] = &result.changes[..] else {
        panic!("{result:#?}")
    };
    assert_eq!(
        (change.kind, change.state),
        (ChangeKind::Created, ChangeState::Verified)
    );
    assert!(change.resource.id.as_str().contains("Workspace.Crate"));
    let out = output(&result);
    assert_eq!(
        (&out["result"], &out["state"]),
        (&json!("matches"), &json!("verified"))
    );
    assert_eq!(out["path"], "Workspace.Crate");
    assert_eq!(out["needs"]["triangles"], 12);
    assert_eq!(out["local_build"]["uploaded"], false);
    assert_eq!(out["local_build"]["roblox_asset_id"], Value::Null);

    let record = stored(&s.h, &change.evidence_ids[0]).record;
    assert_eq!(record.result, EvidenceResult::Pass);
    let names: Vec<&str> = record.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "names_and_parents",
            "positions",
            "sizes",
            "triangles",
            "collision",
            "materials"
        ]
    );

    let check = s.run("asset.check", crate_as("Crate"));
    assert_eq!(check.status, Status::Succeeded, "{check:#?}");
    assert!(check.changes.is_empty());
    let answer = &output(&check)["answer"];
    assert_eq!(answer["result"], "matches");
    assert_eq!(answer.get("state"), None);

    // After the place was saved and opened again, only the shells are left.
    s.studio.person::<()>("reopen()");
    let check = s.run("asset.check", crate_as("Crate"));
    assert_eq!(output(&check)["answer"]["result"], "empty");
    s.h.finish();
}

#[test]
fn a_model_that_doesnt_match_is_never_called_done() {
    let s = Setup::new();
    s.studio.before(
        "import_read",
        1,
        "for _, d in workspace.Crate:GetDescendants() do if d:IsA('MeshPart') then d:Destroy() break end end",
    );
    let result = s.import("Crate");
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Synced);
    let out = output(&result);
    assert_eq!(
        (&out["result"], &out["state"]),
        (&json!("differs"), &json!("synced"))
    );
    assert_eq!(out["differences"]["first"][0]["what"], "missing");
    let record = stored(&s.h, &result.changes[0].evidence_ids[0]).record;
    assert_eq!(record.result, EvidenceResult::Fail);
    s.h.finish();
}

#[test]
fn what_can_be_refused_first_never_reaches_studio() {
    let s = Setup::new();
    let props = s.h.folder().join("props");
    let one = [("A".to_string(), [0.0; 3])];
    let fine = glb::glb(&one, &glb::TRIANGLE, &vec![[0, 1, 2]; 20_001]);
    std::fs::write(props.join("fine.glb"), fine).unwrap();
    std::fs::write(props.join("broken.glb"), b"glTF and no more").unwrap();
    let with = |field: &str, value: Value| {
        let mut input = crate_as("Crate");
        input[field] = value;
        s.run("asset.import", input)
    };
    let fine = with("file", json!("props/fine.glb"));
    assert_eq!(reason(&fine), (ErrorCode::InvalidRequest, "mesh_too_big"));
    let said = &fine.errors[0].message;
    assert!(
        said.contains("Much too fine") && said.contains("20001"),
        "{said}"
    );
    let broken = with("file", json!("props/broken.glb"));
    assert_eq!(broken.errors[0].code, ErrorCode::InvalidRequest);
    let outside = with("file", json!("../elsewhere.glb"));
    assert_eq!(outside.errors[0].code, ErrorCode::PathOutsideProject);
    let unknown = with("upload", json!(true));
    assert_eq!(unknown.errors[0].code, ErrorCode::InvalidRequest);
    let nameless = with("name", json!(" "));
    assert_eq!(nameless.errors[0].code, ErrorCode::InvalidRequest);
    let revision = json!({ "input": crate_as("Crate"), "expected_revision": "r1" });
    let (revision, _) = s.h.run_with("asset.import", revision);
    assert_eq!(reason(&revision), (ErrorCode::InvalidRequest, "not_taken"));

    let dry = json!({ "input": crate_as("Crate"), "dry_run": true });
    let (dry, _) = s.h.run_with("asset.import", dry);
    assert_eq!(dry.status, Status::Succeeded, "{dry:#?}");
    assert_eq!(dry.changes[0].state, ChangeState::Planned);
    assert_eq!(output(&dry)["result"], "planned");
    assert!(s.h.log.lines().is_empty(), "{:?}", s.h.log.lines());
    assert!(s.studio.ran().is_empty());
    s.h.finish();
}

#[test]
fn a_repeat_with_the_same_key_builds_nothing_more() {
    let s = Setup::new();
    let request = json!({ "input": crate_as("Crate"), "idempotency_key": "k1" });
    let (first, _) = s.h.run_with("asset.import", request.clone());
    let (again, _) = s.h.run_with("asset.import", request);
    assert_eq!(first.status, Status::Succeeded);
    assert_eq!(first.changes, again.changes);
    let without = s.import("Crate");
    assert_eq!(reason(&without), (ErrorCode::InvalidRequest, "name_taken"));
    assert_eq!((s.there("Crate"), s.studio.count("import_add")), (1, 1));
    s.h.finish();
}

#[test]
fn two_agents_at_once_take_turns() {
    let s = Setup::new();
    let other = s.h.another_session();
    let as_other = |name: &str| {
        let extra = json!({ "input": crate_as(name) });
        s.h.run_as(&other, "asset.import", extra).0
    };
    for (one, two, both) in [("A", "B", true), ("Same", "Same", false)] {
        let (a, b) = std::thread::scope(|scope| {
            let b = scope.spawn(|| as_other(two));
            (s.import(one), b.join().unwrap())
        });
        let done = |r: &OperationResult| r.status == Status::Succeeded;
        assert_eq!(done(&a) && done(&b), both, "{a:#?}\n{b:#?}");
        assert!(done(&a) || done(&b));
        assert_eq!((s.there(one), s.there(two)), (1, 1));
    }
    // One import's calls are never between another's: each begins right after the last one's reads.
    let ran = s.studio.ran();
    let begins = (1..ran.len()).filter(|i| ran[*i].step == "begin");
    let after: Vec<&str> = begins.map(|i| ran[i - 1].template.as_str()).collect();
    assert_eq!(after, ["import_read"; 3]);
    s.h.finish();
}

/// Decision 0017 rule 4: only a tool can be cancelled. An edit behind one on its connection waits on
/// for its turn, whatever cancel came for the tool.
#[test]
fn a_cancel_never_ends_an_edit_that_waits_for_its_turn() {
    let h = Harness::new("normal", &[]);
    let input = json!({ "studio_id": STUDIO, "path": ROUND_TRIP });
    assert_eq!(h.run("studio.read", input).0.status, Status::Succeeded);
    let turns = h.dispatcher.state().edit_turns();
    let held = turns.take(STUDIO.to_string(), None).unwrap();
    let edit = json!({
        "envelope_version": 1,
        "operation": { "name": "studio.set_properties", "version": h.version("studio.set_properties") },
        "project": h.session.project_id(),
        "session": h.session.id(),
        "input": { "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } },
    });
    let stop = Stop::default();
    let result = std::thread::scope(|scope| {
        let run = scope.spawn(|| {
            let edit = edit.to_string();
            (h.dispatcher).handle_until(&h.session, edit.as_bytes(), &stop)
        });
        while turns.in_line(&STUDIO.to_string()) < 2 {
            assert!(!run.is_finished(), "it ended before it could be cancelled");
            std::thread::sleep(Duration::from_millis(1));
        }
        stop.ask("cancel_requested");
        // A tool that waits looks every 50 ms whether it was cancelled.
        std::thread::sleep(Duration::from_millis(500));
        assert!(!run.is_finished(), "{:#?}", run.join().unwrap());
        drop(held);
        run.join().unwrap()
    });
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    h.finish();
}

#[test]
fn an_import_that_runs_out_of_time_adds_nothing() {
    // 35 s of the time are kept for the add and the read back, so 1.5 s are left to prepare.
    let s = Setup::with(&[("asset.import", Duration::from_millis(36_500))]);
    s.studio.then("import_prepare", 2, Then::Never);
    let started = Instant::now();
    let result = s.import("Crate");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(reason(&result), (ErrorCode::Timeout, "time_limit"));
    let said = &result.errors[0].message;
    assert!(
        said.contains("was not added") && said.contains("smaller file"),
        "{said}"
    );
    assert!(result.changes.is_empty());
    assert_eq!((s.there("Crate"), s.studio.count("import_add")), (0, 0));
    assert_eq!(
        s.import("Crate").status,
        Status::Succeeded,
        "the next one starts clean"
    );
    s.h.finish();
}

/// Decision 0017: `cancelled`, soon, while it waits for the edit turn and while it prepares. That the
/// answer comes within 5 s even from a disk that is slow is the channel's work (its `tests/cancel.rs`).
#[test]
fn a_cancelled_import_says_so_soon_and_adds_nothing() {
    let s = Setup::new();
    let turns = s.h.dispatcher.state().edit_turns();
    let is_cancelled = |(result, took): (OperationResult, Took)| {
        assert!(took.handler < Duration::from_secs(4), "{took:?}");
        assert!(took.answer < FRONT_DOOR_MARGIN, "{took:?}");
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        assert_eq!(result.envelope_version, 2);
        assert_eq!(reason(&result), (ErrorCode::Cancelled, "cancel_requested"));
        assert!(result.changes.is_empty());
        assert_eq!(turns.in_line(&STUDIO.to_string()), 0, "its turn is free");
        assert_eq!(s.there("Crate"), 0);
        result
    };
    let held = turns.take(STUDIO.to_string(), None).unwrap();
    let waits = || turns.in_line(&STUDIO.to_string()) == 2;
    for operation in ["asset.import", "asset.check"] {
        let (result, took) = s.cancel(operation, "Crate", waits);
        assert_eq!(result.errors[0].code, ErrorCode::Cancelled, "{result:#?}");
        assert!(took.handler < Duration::from_secs(1), "{took:?}");
        // A check has no running note to take back, so the disk has no part in its answer.
        let most = match operation {
            "asset.import" => FRONT_DOOR_MARGIN,
            _ => Duration::from_secs(1),
        };
        assert!(took.answer < most, "{took:?}");
        if operation == "asset.import" {
            let said = &result.errors[0].message;
            assert!(
                said.ends_with(". Nothing was added to the place."),
                "{said}"
            );
        }
    }
    assert!(s.studio.ran().is_empty(), "nothing was sent");
    drop(held);

    s.studio.then("import_prepare", 2, Then::Never);
    let begun = || s.studio.times_asked("import_prepare") == 2;
    let result = is_cancelled(s.cancel("asset.import", "Crate", begun));
    assert_eq!(output(&result)["result"], "not_there");
    assert_eq!(s.studio.count("import_add"), 0);
    assert_eq!(s.import("Crate").status, Status::Succeeded);
    assert_eq!(s.there("Crate"), 1);
    s.h.finish();
}

/// The answer to a cancel names a server that was starting for the tool and hasn't gone.
#[test]
fn a_cancelled_tool_names_the_server_it_leaves_running() {
    for operation in ["asset.import", "asset.check"] {
        let s = Setup::with_server(&[], ",slow_start_ms=60000");
        // It stays until the answer is here, however slow the machine is.
        s.h.linger(Duration::from_secs(60));
        let starts = || s.h.log.count("initialize") == 1;
        let (result, took) = s.cancel(operation, "Crate", starts);
        assert_eq!(result.errors[0].code, ErrorCode::Cancelled, "{result:#?}");
        let pid = format!("(process {})", s.h.log.pids()[0]);
        let named = |w: &betterstudio_protocol::Warning| w.message.contains(&pid);
        assert!(result.warnings.iter().any(named), "{took:?}: {result:#?}");
        s.h.linger_no_more();
        s.h.finish();
    }
}

/// A cancel that comes too late changes nothing (decision 0017 rule 6), and the answer says why.
#[test]
fn a_cancel_after_the_add_leaves_a_finished_import() {
    let s = Setup::new();
    s.studio.then("import_add", 1, Then::Exit);
    let adding = || s.studio.count("import_add") == 1;
    let (result, _) = s.cancel("asset.import", "Crate", adding);
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.envelope_version, 1);
    assert_eq!(result.changes[0].state, ChangeState::Verified);
    let mut said = result.warnings.iter().map(|w| &w.message);
    assert!(said.any(|w| w.contains("cancel came too late") && w.contains("One undo in Studio")));
    assert_eq!(s.there("Crate"), 1);

    // Where it is gone again, an undo would take back something else.
    s.studio.then("import_add", 2, Then::Exit);
    let next_read = s.studio.times_asked("import_read") + 1;
    s.studio.before("import_read", next_read, "undo()");
    let adding = || s.studio.count("import_add") == 2;
    let (result, _) = s.cancel("asset.import", "Box", adding);
    assert_eq!(output(&result)["result"], "not_there", "{result:#?}");
    let mut said = result.warnings.iter().map(|w| &w.message);
    let late = said.find(|w| w.contains("cancel came too late"));
    assert!(!late.expect("it says so").contains("undo"), "{late:?}");
    assert_eq!(s.there("Box"), 0);
    s.h.finish();
}

/// Through a real daemon. It gives other cancelled tools up after 5 s, but not an import that has
/// sent its add: `cancelled` would then say that nothing was added while the model lands.
#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_waits_for_an_import_that_is_adding() {
    let studio = MockStudio::open();
    let busy = "local over = os.clock() + 7 while os.clock() < over do end";
    studio.before("import_add", 1, busy);
    let (address, log) = (TestAddress::new(), FakeLog::new());
    let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
    let env = [
        ("BETTERSTUDIO_STUDIO_MCP", OsString::from(fake)),
        ("BETTERSTUDIO_FAKE_SCENARIO", studio.scenario().into()),
        ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
    ];
    let _daemon = Daemon::start_with_env(&address, &env).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/glb/multi_material_prop.glb"
    );
    std::fs::copy(file, project.path().join("prop.glb")).unwrap();
    let mut client = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let input = json!({ "studio_id": STUDIO, "file": "prop.glb", "name": "Crate" });
    let request = client.request("asset.import", 1, input);
    let cancelled = std::cell::Cell::new(None);
    let adding = async {
        while studio.times_asked("import_add") == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        cancelled.set(Some(Instant::now()));
    };
    let answer = client.call_raw_until(&request, Duration::from_secs(60), adding);
    let result = answer.await.unwrap().result;
    let took = cancelled.get().expect("it was cancelled").elapsed();
    assert!(took > Duration::from_secs(6), "{took:?}");
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Verified);
    let mut said = result.warnings.iter().map(|w| &w.message);
    assert!(said.any(|w| w.contains("cancel came too late")));
}

#[test]
fn an_import_nobody_can_settle_is_unknown_and_shown_until_it_is() {
    let s = Setup::with(&[("asset.import", Duration::from_secs(60))]);
    s.studio.then("import_add", 1, Then::Later);
    let dead = |then: Then| (1..=9).for_each(|nth| s.studio.then("import_read", nth, then));
    dead(Then::Exit);
    let result = s.import("Crate");
    assert_eq!(result.changes[0].state, ChangeState::Unknown, "{result:#?}");
    assert_eq!(output(&result)["result"], "unknown");
    assert!(!result.errors[0].retriable);
    let record = stored(&s.h, &result.changes[0].evidence_ids[0]).record;
    assert_eq!(record.result, EvidenceResult::Inconclusive);
    let shown = |status: OperationResult| {
        let mut said = status.warnings.iter().map(|w| w.message.clone());
        said.any(|w| w.contains("asset.import") && w.contains("asset.check"))
    };
    assert!(shown(s.run("sync.status", json!({}))));

    s.studio.do_the_rest();
    dead(Then::Answer);
    let check = s.run("asset.check", crate_as("Crate"));
    assert_eq!(output(&check)["answer"]["result"], "matches", "{check:#?}");
    assert!(
        check
            .warnings
            .iter()
            .any(|w| w.message.contains("was added after all"))
    );
    assert!(!shown(s.run("sync.status", json!({}))));
    assert_eq!(s.there("Crate"), 1);
    s.h.finish();
}

#[test]
fn a_long_report_is_saved_and_the_answer_still_says_how_it_ended() {
    let s = Setup::new();
    let parts: Vec<(String, [f32; 3])> = (0..250)
        .map(|i| (format!("Part number {i} of many"), [i as f32, 0.0, 0.0]))
        .collect();
    let many = glb::glb(&parts, &glb::TRIANGLE, &[[0, 1, 2]]);
    std::fs::write(s.h.folder().join("props/many.glb"), many).unwrap();
    let input = json!({ "studio_id": STUDIO, "file": "props/many.glb" });
    for operation in ["asset.import", "asset.check"] {
        let result = s.run(operation, input.clone());
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert!(serde_json::to_string(&result).unwrap().len() <= 32 * 1024);
        let out = output(&result);
        let out = out.get("answer").unwrap_or(out);
        assert_eq!(
            (&out["result"], &out["name"]),
            (&json!("matches"), &json!("many"))
        );
        assert_eq!(out.get("objects"), None);
        let saved = s.h.folder().join(out["saved"]["path"].as_str().unwrap());
        let whole: Value = serde_json::from_slice(&std::fs::read(saved).unwrap()).unwrap();
        assert_eq!(whole["objects"].as_array().unwrap().len(), 251);
    }
    s.h.finish();
}

/// The JSON of a .glb file, changed by `change`.
fn edited(file: &[u8], change: impl Fn(&mut Value)) -> Vec<u8> {
    let long = u32::from_le_bytes(file[12..16].try_into().unwrap()) as usize;
    let mut json: Value = serde_json::from_slice(&file[20..20 + long]).unwrap();
    change(&mut json);
    let mut text = json.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let rest = &file[20 + long..];
    let whole = (20 + text.len() + rest.len()) as u32;
    let mut out = file[..8].to_vec();
    out.extend(whole.to_le_bytes());
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(b"JSON");
    out.extend(text);
    out.extend(rest);
    out
}

/// However many things differ or are left out, each can be read by name: in the saved file, which
/// the shortened list names.
#[test]
fn every_difference_and_every_left_out_thing_can_be_read_by_name() {
    let s = Setup::new();
    let parts: Vec<(String, [f32; 3])> = (0..60)
        .map(|i| (format!("Plank {i}"), [i as f32, 0.0, 0.0]))
        .collect();
    let many = edited(&glb::glb(&parts, &glb::TRIANGLE, &[[0, 1, 2]]), |json| {
        // Each is flat, which is on the list too.
        for i in 0..25 {
            json["nodes"][i]["extras"] = json!({ "made": i });
        }
    });
    std::fs::write(s.h.folder().join("props/many.glb"), many).unwrap();
    s.studio.before(
        "import_read",
        1,
        "for _, d in workspace.many:GetDescendants() do \
           if d:IsA('MeshPart') then d.Color = Color3.fromRGB(1, 2, 3) end end",
    );
    let input = json!({ "studio_id": STUDIO, "file": "props/many.glb" });
    for operation in ["asset.import", "asset.check"] {
        let result = s.run(operation, input.clone());
        assert!(serde_json::to_string(&result).unwrap().len() <= 32 * 1024);
        let out = output(&result);
        let out = out.get("answer").unwrap_or(out);
        assert_eq!(out["result"], "differs");
        let saved = &out["saved"]["path"];
        let file = s.h.folder().join(saved.as_str().unwrap());
        let whole: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        for (list, total, named) in [("differences", 60, "object"), ("left_out", 85, "name")] {
            assert_eq!(out[list]["total"], total, "{list}");
            assert_eq!(out[list]["first"].as_array().unwrap().len(), 20);
            assert_eq!(&out[list]["all_in"], saved, "{list}");
            let all = whole[list]["first"].as_array().unwrap();
            assert_eq!(all.len(), total);
            for i in 0..60 {
                let name = format!("Plank {i}");
                assert!(
                    all.iter().any(|item| item[named] == *name),
                    "{list}: {name}"
                );
            }
        }
    }
    s.h.finish();
}

/// A person can move the model anywhere, under names as long as they like.
#[test]
fn an_answer_stays_short_wherever_the_model_is() {
    let s = Setup::new();
    s.studio.before(
        "import_read",
        1,
        "local at = workspace for i = 1, 400 do local m = Instance.new('Model') \
         m.Name = string.rep('LONG NAME ', 9) m.Parent = at at = m end \
         workspace.Crate.Parent = at",
    );
    let result = s.import("Crate");
    assert!(serde_json::to_string(&result).unwrap().len() <= 32 * 1024);
    let out = output(&result);
    assert!(out["path"].as_str().unwrap().chars().count() <= 301);
    let file = s.h.folder().join(out["saved"]["path"].as_str().unwrap());
    let whole: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(whole["path"].as_str().unwrap().ends_with(".Crate"));
    s.h.finish();
}

/// An import reads a whole file and holds it, so it takes one of the places every tool shares.
#[test]
fn imports_count_among_the_tools_that_run_at_once() {
    let s = Setup::new();
    let turns = s.h.dispatcher.state().edit_turns();
    let held = turns.take(STUDIO.to_string(), None).unwrap();
    let names: Vec<String> = (0..8).map(|i| format!("Crate {i}")).collect();
    std::thread::scope(|scope| {
        let runs: Vec<_> = (names.iter())
            .map(|name| scope.spawn(|| s.import(name)))
            .collect();
        while turns.in_line(&STUDIO.to_string()) < 9 {
            std::thread::sleep(Duration::from_millis(1));
        }
        for operation in ["asset.import", "asset.check"] {
            let refused = s.run(operation, crate_as("One more"));
            let expected = (ErrorCode::CapabilityUnavailable, "too_many_runs");
            assert_eq!(reason(&refused), expected);
            assert!(refused.errors[0].retriable);
        }
        drop(held);
        for run in runs {
            assert_eq!(run.join().unwrap().status, Status::Succeeded);
        }
    });
    assert_eq!(s.import("One more").status, Status::Succeeded);
    s.h.finish();
}

/// Characters that can't be seen are part of ordinary names in some languages, and the resource an
/// import reports can't hold them.
#[test]
fn a_file_whose_name_has_a_joiner_needs_a_name_for_the_model() {
    let s = Setup::new();
    let file = "props/\u{645}\u{6cc}\u{200c}\u{62e}.glb";
    let from = s.h.folder().join("props/nested_parents.glb");
    std::fs::copy(from, s.h.folder().join(file)).unwrap();
    let input = json!({ "studio_id": STUDIO, "file": file });
    let refused = s.run("asset.import", input.clone());
    assert_eq!(refused.errors[0].code, ErrorCode::InvalidRequest);
    let said = &refused.errors[0].message;
    assert!(said.contains("another name in `name`"), "{said}");
    let mut named = input;
    named["name"] = json!("Prop");
    assert_eq!(s.run("asset.import", named).status, Status::Succeeded);
    s.h.finish();
}
