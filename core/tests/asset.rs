//! `asset.import` and `asset.check` through the dispatcher (roadmap 2E, decision 0018), with the
//! real templates run against a stand-in for Studio's objects (`mock_studio.rs`). What each kind of
//! trouble in Studio leads to is in the adapter's `tests/adapter/import.rs`.

#[path = "../../adapters/studio/tests/support/glb.rs"]
mod glb;
#[path = "../../adapters/studio/tests/support/mock_studio.rs"]
mod mock_studio;
mod support;

use std::time::{Duration, Instant};

use betterstudio_protocol::{
    Acknowledgement, ChangeKind, ChangeState, ErrorCode, EvidenceResult, OperationResult, Status,
};
use betterstudio_toolkit::process::Stop;
use mock_studio::{MockStudio, Then};
use serde_json::{Value, json};
use support::harness::{Harness, Options, STUDIO, stored};

struct Setup {
    studio: MockStudio,
    h: Harness,
}

impl Setup {
    fn new() -> Self {
        Self::with(&[])
    }

    fn with(deadlines: &[(&str, Duration)]) -> Self {
        let studio = MockStudio::open();
        let h = Harness::with(Options {
            scenario: &studio.scenario(),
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
    ) -> (OperationResult, Duration) {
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
                (self.h.dispatcher).handle_until(&self.h.session, bytes.as_bytes(), &stop)
            });
            while !when() {
                assert!(!run.is_finished(), "it ended before it could be cancelled");
                std::thread::sleep(Duration::from_millis(1));
            }
            let asked = Instant::now();
            stop.ask("cancel_requested");
            (run.join().unwrap(), asked.elapsed())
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

#[test]
fn an_import_that_runs_out_of_time_adds_nothing() {
    // 35 s of the time are kept for the add and the read back, so 1.5 s are left to prepare.
    let s = Setup::with(&[("asset.import", Duration::from_millis(36_500))]);
    s.studio.then("import_prepare", 2, Then::Never);
    let started = Instant::now();
    let result = s.import("Crate");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::Timeout);
    assert!(result.errors[0].message.contains("was not added"));
    assert!(result.changes.is_empty());
    assert_eq!((s.there("Crate"), s.studio.count("import_add")), (0, 0));
    assert_eq!(
        s.import("Crate").status,
        Status::Succeeded,
        "the next one starts clean"
    );
    s.h.finish();
}

/// Decision 0017: `cancelled`, within 5 s, while it waits for the edit turn and while it prepares.
#[test]
fn a_cancelled_import_says_so_soon_and_adds_nothing() {
    let s = Setup::new();
    let turns = s.h.dispatcher.state().edit_turns();
    let is_cancelled = |(result, took): (OperationResult, Duration)| {
        assert!(took < Duration::from_secs(4), "{took:?}");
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
        assert!(took < Duration::from_secs(1), "{took:?}");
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
    assert!(said.any(|w| w.contains("cancel came too late")));
    assert_eq!(s.there("Crate"), 1);
    s.h.finish();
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
