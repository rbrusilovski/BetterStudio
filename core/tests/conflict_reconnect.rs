//! The adapter-and-daemon half of Phase 1's "disconnect and conflict tests" (roadmap 1.7, stage
//! 5; decision 0010 rule 23, cases C1–C6 and R1–R10). The front doors' half (F1–F8) is
//! `sdk/cli/tests/reconnect.rs`.
//!
//! Each test is one row of 0010's gate-suite table, named after it, and runs the daemon's
//! dispatcher in this process ([`support::harness`]) against the fake Studio MCP server with its
//! 1.7 scenarios: a world file that survives the fake's own restarts, writes cut off before or
//! after Studio applied them, a Studio that comes back with the same or a new `studio_id`, a
//! person's edit. The adapter's timings are shortened through its `ConnectionConfig`, never
//! through the environment: the tests on a world file ([`world`]) use a 5 s call cap, a 10 s
//! recovery budget, a 100 ms pause before a second readback and `not_landed` from 300 ms after
//! a cut-off (instead of 30 s, 20 s, 3 s and 5 s); the others keep the harness's 1 s recovery
//! budget and 100 ms pause, with the adapter's 30 s call cap.
//!
//! Every test that cuts a write off checks, from the fake's log, that the write template was
//! sent once and that nothing after it called a tool other than the read-only ones a recovery
//! may use (decision 0010 rule 22); every script test checks the file by digest. Every fake a
//! test started is gone when it ends ([`Harness::finish`]).
//!
//! Run them with `cargo test --workspace --locked --test conflict_reconnect`.

mod support;

use std::time::Duration;

use betterstudio_adapter_filesystem::{file_revision, studio_text_revision};
use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, ErrorCode, NextOperation, OperationResult,
    Revision, Status,
};
use serde_json::{Value, json};
use support::harness::{Harness, LOGIC_SOURCE, Options, ROUND_TRIP, SCRIPT, SCRIPT_STUDIO, STUDIO};

/// What the write template's line in the fake's log looks like.
const LUAU_WRITE: &str = "luau set_properties";
/// What the fake's person types at the top of a script (`studio_edit`).
const PERSON_LINE: &str = "-- edited in Studio by a person";
const BASEPLATE: &str = "Workspace.Baseplate";

/// A harness on the fake in `scenario` with a world file, and the timings the adapter's own
/// recovery tests use.
fn world(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        world: true,
        configure: |config| {
            config.call_timeout = Duration::from_secs(5);
            config.recovery_budget = Duration::from_secs(10);
            config.second_readback_after = Duration::from_millis(100);
            config.settle_after = Duration::from_millis(300);
        },
        ..Options::default()
    })
}

/// A harness whose fake has the sync tool on for [`SCRIPT`], which holds the fixture's source.
fn scripts(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        sync: true,
        ..Options::default()
    })
}

fn read(h: &Harness, path: &str) -> OperationResult {
    h.run("studio.read", json!({ "studio_id": STUDIO, "path": path }))
        .0
}

fn revision_of(read: &OperationResult) -> Revision {
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    Revision::parse(read.output.as_ref().unwrap()["revision"].as_str().unwrap()).unwrap()
}

/// Writes Transparency `t` to `path`, with `expected` if given.
fn set(h: &Harness, path: &str, t: f64, expected: Option<&Revision>) -> OperationResult {
    let mut extra = json!({
        "input": { "studio_id": STUDIO, "path": path, "properties": { "Transparency": t } }
    });
    if let Some(expected) = expected {
        extra["expected_revision"] = json!(expected.as_str());
    }
    h.run_with("studio.set_properties", extra).0
}

fn states(result: &OperationResult) -> Vec<ChangeState> {
    result.changes.iter().map(|c| c.state).collect()
}

/// The one `stale_revision` error's conflict report, checked: nothing applied, not retriable,
/// `next` a read-only operation.
fn conflict(result: &OperationResult, reason: ConflictReason) -> ConflictReport {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::StaleRevision, "{result:#?}");
    assert!(!error.retriable);
    assert!(
        result.changes.iter().all(|c| !c.state.is_applied()),
        "{result:#?}"
    );
    let report = ConflictReport::of_error(error).expect("a conflict report");
    assert_eq!(report.reason, reason, "{report:#?}");
    report
}

/// The `recovery` object of a cut-off write's first error (decision 0010 rule 13).
fn recovery(result: &OperationResult) -> &Value {
    &result.errors[0].details.as_ref().expect("details")["recovery"]
}

/// The write template went out once, and nothing after it called anything but the read-only
/// tools a recovery may use (decision 0010 rules 12 and 22).
fn sent_once_and_read_only_after(h: &Harness) {
    let lines = h.log.lines();
    assert_eq!(h.log.count(LUAU_WRITE), 1, "never sent twice: {lines:#?}");
    let cut = lines.iter().position(|l| l == LUAU_WRITE).unwrap();
    for line in &lines[cut + 1..] {
        if let Some(tool) = line.strip_prefix("tools/call ") {
            assert!(
                matches!(
                    tool,
                    "list_roblox_studios" | "inspect_instance" | "search_game_tree"
                ),
                "the recovery called {tool}: {lines:#?}"
            );
        }
    }
}

/// The `settled` outcome of a read that settled an in-doubt write (decision 0010 rule 10).
fn settled_outcome(read: &OperationResult) -> String {
    let output = read.output.as_ref().unwrap();
    output["settled"]["properties"][0]["outcome"]
        .as_str()
        .unwrap_or_else(|| panic!("no settled outcome: {output:#}"))
        .to_string()
}

fn sync_status(h: &Harness) -> Value {
    let (result, _) = h.run("sync.status", json!({}));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result.output.unwrap()
}

fn digest(h: &Harness) -> Revision {
    file_revision(&std::fs::read(h.folder().join(SCRIPT)).unwrap())
}

fn write_script(h: &Harness, input: Value, expected: &Revision) -> OperationResult {
    let mut input = input;
    input["studio_id"] = json!(STUDIO);
    input["path"] = json!(SCRIPT);
    h.run_with(
        "sync.write_script",
        json!({ "input": input, "expected_revision": expected.as_str() }),
    )
    .0
}

// ---------------------------------------------------------------------------------------------
// Conflicts (decision 0010 rules 1–8)
// ---------------------------------------------------------------------------------------------

/// C1 (§13.6 "stop the mutation and present a conflict"; §23 "stop stale agent mutations"): a
/// person's edit between the read and the write stops it with `values_changed`, naming the
/// property with its baseline and live value, and `next` a `studio.read`; nothing is applied.
/// Following `next` and writing with its revision goes through.
#[test]
fn c1_a_persons_edit_between_read_and_write_is_values_changed() {
    // The fake's Baseplate reads Transparency 0.5 from its second inspect on.
    let h = Harness::new("changing_values", &[]);
    let first = read(&h, BASEPLATE);
    let baseline = first.output.as_ref().unwrap()["properties"]["Transparency"].clone();
    let result = set(&h, BASEPLATE, 0.25, Some(&revision_of(&first)));
    let report = conflict(&result, ConflictReason::ValuesChanged);
    assert_eq!(report.properties.len(), 1, "only the property written");
    let p = &report.properties[0];
    assert_eq!(p.property, "Transparency");
    assert_eq!(p.baseline.as_ref(), Some(&baseline));
    assert_eq!(p.live, Some(json!(0.5)));
    assert_eq!(report.next.operation, NextOperation::StudioRead);
    assert_eq!(report.next.input.path, BASEPLATE);
    assert_eq!(states(&result), [ChangeState::Planned]);
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing applied");
    // The read `next` names, then the write with its revision.
    let (next, _) = h.run(
        report.next.operation.as_str(),
        serde_json::to_value(&report.next.input).unwrap(),
    );
    let again = set(&h, BASEPLATE, 0.25, Some(&revision_of(&next)));
    assert_eq!(again.status, Status::Succeeded, "{again:#?}");
    h.finish();
}

/// C2 (§23 "check conflicts before mutation"): an `expected_revision` from before a daemon
/// restart is `daemon_restarted`: the new run knows nothing from then. Nothing is sent.
#[test]
fn c2_a_revision_from_before_a_restart_is_daemon_restarted() {
    let before = Harness::new("normal", &[]);
    let old = revision_of(&read(&before, ROUND_TRIP));
    let old_run = before.daemon_run();
    before.finish();
    // A new daemon run: a new dispatcher, adapter and run.
    let h = Harness::new("normal", &[]);
    assert_ne!(h.daemon_run(), old_run);
    let result = set(&h, ROUND_TRIP, 0.5, Some(&old));
    let report = conflict(&result, ConflictReason::DaemonRestarted);
    assert_eq!(report.expected_revision.as_ref(), Some(&old));
    assert_eq!(report.next.operation, NextOperation::StudioRead);
    // After a read in this run, the read's revision names this run and the write goes through.
    let current = revision_of(&read(&h, ROUND_TRIP));
    assert!(current.as_str().contains(&h.daemon_run()), "{current:?}");
    let result = set(&h, ROUND_TRIP, 0.5, Some(&old));
    let report = conflict(&result, ConflictReason::DaemonRestarted);
    assert_eq!(report.current_revision.as_ref(), Some(&current));
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    let ok = set(&h, ROUND_TRIP, 0.5, Some(&current));
    assert_eq!(ok.status, Status::Succeeded, "{ok:#?}");
    h.finish();
}

/// C3 (§23 "check conflicts before mutation"): a write with no read is `no_baseline`; a moved
/// revision is `revision_moved`, with the current one.
#[test]
fn c3_no_read_is_no_baseline_and_a_moved_revision_is_revision_moved() {
    let h = Harness::new("normal", &[]);
    let result = set(&h, ROUND_TRIP, 0.5, None);
    let report = conflict(&result, ConflictReason::NoBaseline);
    assert_eq!(report.current_revision, None);
    let current = revision_of(&read(&h, ROUND_TRIP));
    let moved = Revision::parse(format!("studio:{}:999", h.daemon_run())).unwrap();
    let result = set(&h, ROUND_TRIP, 0.5, Some(&moved));
    let report = conflict(&result, ConflictReason::RevisionMoved);
    assert_eq!(report.expected_revision.as_ref(), Some(&moved));
    assert_eq!(report.current_revision.as_ref(), Some(&current));
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    h.finish();
}

/// C4 (§23 "detect deletion, recreation and ambiguous matches; require resolution"): the
/// instance deleted, or recreated with another `uniqueId`, is `instance_replaced`; nothing is
/// sent, and the agent must read it again.
#[test]
fn c4_a_deleted_or_recreated_instance_is_instance_replaced() {
    for (scenario, cause) in [
        ("write_instance_gone", "instance_gone"),
        ("write_recreated", "unique_id_changed"),
    ] {
        let h = Harness::new(scenario, &[]);
        let current = revision_of(&read(&h, ROUND_TRIP));
        let result = set(&h, ROUND_TRIP, 0.5, Some(&current));
        let report = conflict(&result, ConflictReason::InstanceReplaced);
        assert_eq!(report.cause.as_deref(), Some(cause), "{scenario}");
        assert_eq!(report.next.operation, NextOperation::StudioRead);
        assert_eq!(h.log.count(LUAU_WRITE), 0, "{scenario}: nothing sent");
        h.finish();
    }
}

/// C5 (§23 "require resolution rather than assuming identity"): a script a person edited in
/// Studio stops a write with `studio_differs`, a report with both revisions and no text, and
/// `next` `sync.read_script`; that read shows both sides; a write naming the Studio text it saw
/// (`expected_studio_revision`) goes through and reaches `integrated`; with a stale one it is
/// refused and nothing is written.
#[test]
fn c5_a_script_edited_in_studio_is_studio_differs_and_resolves_on_purpose() {
    let h = scripts(&format!("normal,studio_edit={SCRIPT_STUDIO}"));
    let before = digest(&h);
    let mine = format!("{LOGIC_SOURCE}-- the agent's line\n");
    let result = write_script(&h, json!({ "content": mine, "wait_seconds": 0 }), &before);
    let report = conflict(&result, ConflictReason::StudioDiffers);
    assert_eq!(report.next.operation, NextOperation::SyncReadScript);
    let script = report.script.as_ref().expect("the script");
    let seen = script
        .studio_revision
        .clone()
        .expect("Studio's text revision");
    assert_eq!(report.current_revision.as_ref(), Some(&before));
    let serialised = result.errors[0].details.as_ref().unwrap().to_string();
    for line in [PERSON_LINE, "the agent's line", "Logic.Speed"] {
        assert!(
            !serialised.contains(line),
            "text in the report: {serialised}"
        );
    }
    assert_eq!(digest(&h), before, "nothing written");

    // Both sides, through the read `next` names.
    let (both, _) = h.run(
        report.next.operation.as_str(),
        serde_json::to_value(&report.next.input).unwrap(),
    );
    let both = both.output.unwrap();
    assert_eq!(both["comparison"], "differs", "{both:#}");
    assert_eq!(both["file"]["revision"], before.as_str());
    assert_eq!(both["studio"]["revision"], seen.as_str());
    let studio_text = both["studio"]["text"].as_str().unwrap().to_string();
    assert!(studio_text.starts_with(PERSON_LINE), "{studio_text:?}");
    assert_eq!(studio_text_revision(&studio_text), seen);

    // A stale Studio revision is refused; nothing is written.
    let stale = studio_text_revision("-- some other text\n");
    let result = write_script(
        &h,
        json!({ "content": studio_text, "expected_studio_revision": stale.as_str() }),
        &before,
    );
    conflict(&result, ConflictReason::StudioDiffers);
    assert_eq!(digest(&h), before, "nothing written");

    // Keeping the person's line, on purpose: integrated.
    let result = write_script(
        &h,
        json!({ "content": studio_text, "expected_studio_revision": seen.as_str() }),
        &before,
    );
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Integrated]);
    assert_eq!(digest(&h), file_revision(studio_text.as_bytes()));
    assert_eq!(
        h.log.count("tools/call execute_luau"),
        0,
        "Studio never written"
    );
    h.finish();
}

/// C6 (§23 "for filesystem conflicts, use normal Git workflows"): a file changed under the agent
/// is `file_changed`; BetterStudio reports it and never merges: the file is left as it is.
#[test]
fn c6_a_file_changed_under_the_agent_is_file_changed_and_never_merged() {
    let h = scripts("normal");
    let before = digest(&h);
    // Someone else changes the file after the agent's check.
    let theirs = format!("{LOGIC_SOURCE}-- someone else\n");
    std::fs::write(h.folder().join(SCRIPT), &theirs).unwrap();
    let result = write_script(&h, json!({ "content": "return 2\n" }), &before);
    let report = conflict(&result, ConflictReason::FileChanged);
    assert_eq!(report.expected_revision.as_ref(), Some(&before));
    assert_eq!(
        report.current_revision,
        Some(file_revision(theirs.as_bytes()))
    );
    assert_eq!(report.next.operation, NextOperation::SyncReadScript);
    assert_eq!(
        std::fs::read_to_string(h.folder().join(SCRIPT)).unwrap(),
        theirs,
        "left as it is"
    );
    h.finish();
}

// ---------------------------------------------------------------------------------------------
// Reconnect and read back (decision 0010 rules 9–16)
// ---------------------------------------------------------------------------------------------

/// The recovery of a write whose answer never came, after Studio applied it: the readback
/// settles it (`verified`, `settled`, a new revision), and the write was sent once.
fn settled_after(scenario: &str, code: ErrorCode, restarted: bool) {
    let h = world(scenario);
    let first = revision_of(&read(&h, ROUND_TRIP));
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    assert_eq!(states(&result), [ChangeState::Verified], "{result:#?}");
    assert_eq!(result.status, Status::PartiallyApplied);
    assert_eq!(result.errors[0].code, code, "the original error is kept");
    assert!(!result.errors[0].retriable);
    let rec = recovery(&result);
    assert_eq!(rec["state"], "settled", "{rec}");
    assert_eq!(rec["server_restarted"], restarted, "{rec}");
    let after = result.revision_after.clone().expect("revision_after");
    assert_ne!(after, first);
    sent_once_and_read_only_after(&h);
    // Not in doubt: the next write builds on the new revision.
    let again = set(&h, ROUND_TRIP, 0.25, Some(&after));
    assert_eq!(again.status, Status::Succeeded, "{again:#?}");
    assert_eq!(h.log.count(LUAU_WRITE), 2, "the first once, the next once");
    h.finish();
}

/// R1 (§13.6 "reconnect and read back actual state"): a write that applies and then hangs.
#[test]
fn r1_a_write_that_applies_then_hangs_is_read_back_and_settled() {
    settled_after(
        "write_applies_then_hangs,restart_same_id",
        ErrorCode::Timeout,
        true,
    );
}

/// R2: a write that applies and then the server dies: the same, on a new server.
#[test]
fn r2_a_write_that_applies_then_dies_is_settled_on_a_new_server() {
    settled_after(
        "write_applies_then_dies,restart_same_id",
        ErrorCode::NotConnected,
        true,
    );
}

/// R3: a write cut off after sending and before applying stays `unknown` (two readbacks at the
/// baseline prove nothing, D4), `in_doubt` with `not_landed_yet`, not retriable, never resent;
/// a read after the settle time settles `not_landed`, and the same request then succeeds. A
/// write that fails before sending is `planned`, retriable, with nothing to recover.
#[test]
fn r3_a_write_cut_off_before_applying_stays_unknown_until_a_read_settles_it() {
    let h = world("write_dies_before_apply,restart_same_id");
    let first = revision_of(&read(&h, ROUND_TRIP));
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    assert_eq!(states(&result), [ChangeState::Unknown], "{result:#?}");
    assert_eq!(result.status, Status::Failed);
    assert!(!result.errors[0].retriable);
    let rec = recovery(&result);
    assert_eq!(rec["state"], "in_doubt", "{rec}");
    assert_eq!(rec["reason"], "not_landed_yet", "{rec}");
    assert_eq!(result.revision_after, None);
    sent_once_and_read_only_after(&h);
    std::thread::sleep(Duration::from_millis(400));
    let back = read(&h, ROUND_TRIP);
    assert_eq!(settled_outcome(&back), "not_landed");
    let again = set(&h, ROUND_TRIP, 0.5, Some(&revision_of(&back)));
    assert_eq!(again.status, Status::Succeeded, "{again:#?}");
    assert_eq!(
        h.log.count(LUAU_WRITE),
        2,
        "the first once, the second once"
    );
    h.finish();

    // Fails before sending: the server dies on the write's first tool call (its check before
    // sending; the read made the first two), and every later server dies at once.
    let h = world("normal,die_on_call=3,down_in=2");
    let first = revision_of(&read(&h, ROUND_TRIP));
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    assert_eq!(states(&result), [ChangeState::Planned], "{result:#?}");
    assert_eq!(result.status, Status::Failed);
    assert!(result.errors[0].retriable, "{result:#?}");
    let details = result.errors[0].details.clone().unwrap_or_default();
    assert!(details.get("recovery").is_none(), "{details}");
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    h.finish();
}

/// R4 (§13.6 "preserve the latest known revision and any partial effects"): Studio still gone
/// during the recovery: the instance stays in doubt with its revision kept; the next write is
/// refused `in_doubt`; a read once Studio is back settles `landed`.
#[test]
fn r4_studio_gone_during_the_recovery_keeps_the_instance_in_doubt() {
    let h = world("write_applies_then_hangs,down_in=2");
    let first = revision_of(&read(&h, ROUND_TRIP));
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    assert_eq!(states(&result), [ChangeState::Unknown], "{result:#?}");
    let rec = recovery(&result);
    assert_eq!(rec["state"], "not_attempted", "{rec}");
    assert_eq!(rec["reason"], "not_connected", "{rec}");
    let status = sync_status(&h);
    assert_eq!(status["in_doubt"][0]["revision"], first.as_str(), "kept");
    let refused = set(&h, ROUND_TRIP, 0.25, Some(&first));
    let report = conflict(&refused, ConflictReason::InDoubt);
    assert_eq!(report.current_revision.as_ref(), Some(&first));
    assert_eq!(report.properties[0].sent, Some(json!(0.5)));
    let back = read(&h, ROUND_TRIP);
    assert_eq!(settled_outcome(&back), "landed");
    sent_once_and_read_only_after(&h);
    assert_eq!(sync_status(&h)["in_doubt"], json!([]));
    h.finish();
}

/// R5: a person's edit lands between the cut-off and the readback: the change stays `unknown`,
/// a second error `values_changed` (cause `recovery`) shows the sent, baseline and live values,
/// the instance is in doubt, and a read settles `changed_by_someone_else`.
#[test]
fn r5_a_persons_edit_during_the_recovery_is_values_changed_and_in_doubt() {
    let h = world("write_dies_before_apply,edit_during_recovery");
    let first = read(&h, ROUND_TRIP);
    let baseline = first.output.as_ref().unwrap()["properties"]["Transparency"].clone();
    let result = set(&h, ROUND_TRIP, 0.5, Some(&revision_of(&first)));
    assert_eq!(states(&result), [ChangeState::Unknown], "{result:#?}");
    assert_eq!(recovery(&result)["reason"], "values_changed");
    assert_eq!(result.errors.len(), 2, "{:#?}", result.errors);
    let report = ConflictReport::of_error(&result.errors[1]).expect("a conflict report");
    assert_eq!(report.reason, ConflictReason::ValuesChanged);
    assert_eq!(report.cause.as_deref(), Some("recovery"));
    let p = &report.properties[0];
    assert_eq!(p.sent, Some(json!(0.5)));
    assert_eq!(p.live, Some(json!(0.875)));
    assert_eq!(p.baseline.as_ref(), Some(&baseline));
    assert_eq!(sync_status(&h)["in_doubt"].as_array().unwrap().len(), 1);
    let back = read(&h, ROUND_TRIP);
    assert_eq!(settled_outcome(&back), "changed_by_someone_else");
    sent_once_and_read_only_after(&h);
    h.finish();
}

/// R6: Studio comes back with a new `studio_id` (a reopened place, D3): the record goes to the
/// lost list, `sync.status` shows it, and the new Studio has no baseline.
#[test]
fn r6_a_reopened_place_moves_the_record_to_the_lost_list() {
    let h = world("write_applies_then_hangs,restart_new_id");
    let first = revision_of(&read(&h, ROUND_TRIP));
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    assert_eq!(states(&result), [ChangeState::Unknown], "{result:#?}");
    assert_eq!(recovery(&result)["reason"], "studio_gone");
    let status = sync_status(&h);
    let lost = status["lost"].as_array().unwrap();
    assert_eq!(lost.len(), 1, "{status:#}");
    assert_eq!(lost[0]["studio_id"], STUDIO);
    assert_eq!(lost[0]["reason"], "studio_gone");
    assert_eq!(lost[0]["properties"], json!(["Transparency"]));
    assert_eq!(status["in_doubt"], json!([]));
    // The reopened place is a new Studio with nothing read yet.
    let (new_write, _) = h.run(
        "studio.set_properties",
        json!({ "studio_id": "<studio-id-2>", "path": ROUND_TRIP,
                "properties": { "Transparency": 0.25 } }),
    );
    conflict(&new_write, ConflictReason::NoBaseline);
    sent_once_and_read_only_after(&h);
    h.finish();
}

/// R7: the instance's `uniqueId` changes across the restart: nothing is settled
/// (`instance_replaced`), and the instance stays in doubt.
#[test]
fn r7_another_unique_id_after_the_restart_is_instance_replaced_and_in_doubt() {
    let h = world("write_applies_then_hangs,restart_new_unique_id");
    let first = revision_of(&read(&h, ROUND_TRIP));
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    assert_eq!(states(&result), [ChangeState::Unknown], "{result:#?}");
    let rec = recovery(&result);
    assert_eq!(rec["state"], "in_doubt", "{rec}");
    assert_eq!(rec["reason"], "instance_replaced", "{rec}");
    assert_eq!(result.revision_after, None);
    assert_eq!(sync_status(&h)["in_doubt"].as_array().unwrap().len(), 1);
    sent_once_and_read_only_after(&h);
    h.finish();
}

/// R8 (decision 0010 rule 16): against a hung Studio, `studio.set_properties` answers within its
/// deadline (shortened to 3 s here) with what it knows, and the write was sent once.
#[test]
fn r8_a_hung_studio_still_gets_the_daemons_answer_within_the_deadline() {
    let deadline = Duration::from_secs(3);
    let h = Harness::new("write_hang", &[("studio.set_properties", deadline)]);
    let first = revision_of(&read(&h, ROUND_TRIP));
    let started = std::time::Instant::now();
    let result = set(&h, ROUND_TRIP, 0.5, Some(&first));
    let took = started.elapsed();
    h.in_time("studio.set_properties", took, deadline);
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Unknown]);
    assert!(recovery(&result)["state"].is_string());
    sent_once_and_read_only_after(&h);
    h.finish();
}

/// R9 (decision 0010 rule 15): a script write whose server dies mid-wait keeps waiting: the
/// next poll starts a new server and the change reaches `integrated`; the file is written once.
#[test]
fn r9_a_script_wait_survives_a_dead_server_and_writes_the_file_once() {
    // tools/call 1-3: the write's Studio check; 4 on: the wait's polls. The 5th dies.
    let h = scripts("normal,sync_delay_ms=1200,die_on_call=5");
    let before = digest(&h);
    let content = format!("{LOGIC_SOURCE}-- after a dead server\n");
    let file = h.folder().join(SCRIPT);
    // Watch the file while the write runs: its modification time once the new text is there,
    // so a second write of the same text (which no digest can see) shows at the end.
    let (result, written) = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while std::fs::read(&file).unwrap() != content.as_bytes() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the file was never written"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            std::fs::metadata(&file).unwrap().modified().unwrap()
        });
        let result = write_script(
            &h,
            json!({ "content": content, "wait_seconds": 10 }),
            &before,
        );
        (result, watcher.join().unwrap())
    });
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Integrated]);
    assert_eq!(digest(&h), file_revision(content.as_bytes()));
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        written,
        "the file was written once"
    );
    let lines = h.log.lines();
    let died = lines
        .iter()
        .position(|l| l == "died")
        .expect("the fake died");
    assert!(lines[died..].iter().any(|l| l == "started"), "{lines:#?}");
    // One write: the sync tool delivered one new text, never a second.
    let delivered = lines
        .iter()
        .filter(|l| l.starts_with("sync delivered"))
        .count();
    assert!(
        delivered <= 2,
        "start sync plus at most one delivery: {lines:#?}"
    );
    h.finish();
}

/// R10 (§13.6 "keep read-only functions working"): while Studio is gone, `sync.status`,
/// `sync.check` and `sync.read_script` still answer, saying what they couldn't check.
#[test]
fn r10_read_only_operations_answer_while_studio_is_gone() {
    let h = scripts("no_studio_connected");
    let status = sync_status(&h);
    assert_eq!(status["scripts"]["files"][0]["path"], SCRIPT);
    let (check, _) = h.run(
        "sync.check",
        json!({ "studio_id": STUDIO, "paths": [SCRIPT] }),
    );
    assert_eq!(check.status, Status::Succeeded, "{check:#?}");
    let (both, _) = h.run(
        "sync.read_script",
        json!({ "studio_id": STUDIO, "path": SCRIPT }),
    );
    assert_eq!(both.status, Status::Succeeded, "{both:#?}");
    let both = both.output.unwrap();
    assert_eq!(both["studio"]["state"], "not_checked", "{both:#}");
    assert_eq!(both["comparison"], "not_checked");
    assert_eq!(both["file"]["text"], LOGIC_SOURCE);
    h.finish();
}
