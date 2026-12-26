//! Several agents at once (roadmap 1.10, decision 0014), through the daemon: live edits and test
//! runs in one Studio take turns in the order they came, reads wait only for a test run, and what
//! one agent changed is never overwritten by another that hasn't heard of it. One session per agent, against the
//! fake Studio MCP server, which keeps an edit running until the test gives its cue
//! (`answer_late=1:execute_luau:cue`): by then the test has seen who is in line.
//!
//! [`one_at_a_time`] proves from the fake's log how many write templates were sent and that no two
//! overlapped. Every fake a test started is gone when it ends ([`Harness::finish`]).
//!
//! Run them with `cargo test -p betterstudio-core --locked --test several_agents`.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread::{Scope, ScopedJoinHandle};
use std::time::{Duration, Instant};

use betterstudio_core::dispatch::last_handler;
use betterstudio_core::session::Session;
use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, ErrorCode, EvidenceResult, NextOperation,
    OperationResult, Revision, Status,
};
use serde_json::{Value, json};
use support::harness::{
    FRONT_DOOR_MARGIN, Harness, LOGIC_SOURCE, Options, ROUND_TRIP, SCRIPT, STUDIO,
};

/// The line the fake logs for each write template it gets, and when it answers a held one.
const TEMPLATE: &str = "luau set_properties";
const ANSWERED: &str = "answered late execute_luau";
/// The line it logs for every call that runs Luau.
const LUAU: &str = "tools/call execute_luau";

/// One agent: its own session on the shared project and Studio.
struct Agent<'a> {
    h: &'a Harness,
    session: Arc<Session>,
}

impl<'a> Agent<'a> {
    fn new(h: &'a Harness) -> Self {
        let session = h.another_session();
        Self { h, session }
    }

    fn run(&self, name: &str, extra: Value) -> (OperationResult, Duration) {
        self.h.run_as(&self.session, name, extra)
    }

    /// Reads RoundTrip; its revision.
    fn read(&self) -> Revision {
        let output = self.read_output();
        Revision::parse(output["revision"].as_str().unwrap()).unwrap()
    }

    fn read_output(&self) -> Value {
        let input = json!({ "input": { "studio_id": STUDIO, "path": ROUND_TRIP } });
        let (result, _) = self.run("studio.read", input);
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        result.output.unwrap()
    }

    fn edit(&self, properties: Value, expected: Option<&Revision>) -> (OperationResult, Duration) {
        self.edit_with(properties, expected, false)
    }

    fn edit_with(
        &self,
        properties: Value,
        expected: Option<&Revision>,
        dry_run: bool,
    ) -> (OperationResult, Duration) {
        let input = json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": properties });
        let mut extra = json!({ "input": input, "dry_run": dry_run });
        if let Some(expected) = expected {
            extra["expected_revision"] = json!(expected);
        }
        self.run("studio.set_properties", extra)
    }
}

impl Agent<'_> {
    /// Runs the place's own tests (`studio.run_tests`, roadmap 1.9).
    fn test(&self, dry_run: bool) -> OperationResult {
        let input = json!({ "studio_id": STUDIO });
        let extra = json!({ "input": input, "dry_run": dry_run });
        self.run("studio.run_tests", extra).0
    }
}

/// Waits until `so`, for at most 20 s.
fn wait_until(h: &Harness, what: &str, so: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !so() {
        assert!(Instant::now() < until, "never {what}: {:#?}", h.log.lines());
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits until the fake has logged `line` `n` times.
fn logged(h: &Harness, line: &str, n: usize) {
    wait_until(h, line, || h.log.count(line) >= n);
}

/// Waits until `n` are in line to edit, the one whose turn it is included.
fn in_line(h: &Harness, n: usize) {
    let turns = h.dispatcher.state().edit_turns();
    wait_until(h, "in line", || turns.in_line(&STUDIO.to_string()) == n);
}

/// A harness whose first write template is answered on the test's cue, and every other one a
/// moment late, so that two that overlapped would show.
fn first_edit_held() -> Harness {
    let held = "answer_late=1:execute_luau:cue,answer_late=*:execute_luau:20";
    Harness::new(&format!("normal,{held}"), &[])
}

/// The time an edit gets in the tests where Studio hangs on it while others wait for their turn. It
/// is cut off a second before its time is up. The others wait 4 s at most, so even when a slow
/// machine takes 7 s to get them in line, their turn doesn't come.
const HUNG_EDIT: Duration = Duration::from_secs(12);

/// Starts an edit and returns once its write template is out. It then runs until the cue.
fn hold<'s, 'e: 's>(
    scope: &'s Scope<'s, 'e>,
    agent: &'e Agent<'e>,
    properties: Value,
    expected: Option<&'e Revision>,
) -> ScopedJoinHandle<'s, OperationResult> {
    let sent = agent.h.log.count(TEMPLATE);
    let edit = scope.spawn(move || agent.edit(properties, expected).0);
    logged(agent.h, TEMPLATE, sent + 1);
    edit
}

fn landed(result: &OperationResult) -> Revision {
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let verified = |c: &betterstudio_protocol::Change| c.state == ChangeState::Verified;
    assert!(result.changes.iter().all(verified), "{result:#?}");
    result.revision_after.clone().expect("a new revision")
}

/// What an edit that landed says when `evidence.db` was in use for all of the 2 s it waits.
const UNSAVED: &str = "The evidence for this change couldn't be saved (.betterstudio/evidence.db is \
                       busy: something else was using it for the 2 s this call waits), so nothing \
                       here is reported as verified. The change itself was made.";

/// [`landed`], but the edit's evidence may not have been saved, which leaves it `synced`: on a slow
/// disk a use of `evidence.db` can wait over 2 s for its turn, and the change still stands
/// (decision 0012 rules 7 and 8). For edits that run while another agent's call uses the store too,
/// in tests that aren't about evidence. The readback must still have found what was written: when it
/// didn't, the edit is `synced` as well, but a warning says so.
fn landed_maybe_unsaved(result: &OperationResult) -> Revision {
    if !result.warnings.iter().any(|w| w.message == UNSAVED) {
        return landed(result);
    }
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let synced = |c: &betterstudio_protocol::Change| c.state == ChangeState::Synced;
    assert!(!result.changes.is_empty(), "{result:#?}");
    assert!(result.changes.iter().all(synced), "{result:#?}");
    assert!(result.evidence_ids.is_empty(), "{result:#?}");
    for unlike in [" was written, but ", "The independent read of "] {
        assert!(warned(result, unlike).is_empty(), "{result:#?}");
    }
    result.revision_after.clone().expect("a new revision")
}

/// The conflict report of an edit refused because a property it sets changed.
fn stopped(result: &OperationResult) -> ConflictReport {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let report = ConflictReport::of_error(&result.errors[0]).expect("a conflict report");
    assert_eq!(report.reason, ConflictReason::RevisionMoved, "{report:#?}");
    assert_eq!(report.cause.as_deref(), Some("properties_changed"));
    report
}

/// An edit refused because its turn never came: nothing sent, safe to send again.
fn no_turn(result: &OperationResult, code: ErrorCode) {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let error = &result.errors[0];
    assert_eq!(error.code, code, "{result:#?}");
    assert!(error.retriable && result.changes.is_empty(), "{result:#?}");
    assert_eq!(error.details.as_ref().unwrap()["reason"], "edit_turn");
}

fn warned<'r>(result: &'r OperationResult, about: &str) -> Vec<&'r str> {
    let messages = result.warnings.iter().map(|w| w.message.as_str());
    messages.filter(|m| m.contains(about)).collect()
}

/// The fake got `n` write templates, and answered each before it got the next. It must answer
/// every one late, or an overlap wouldn't show.
fn one_at_a_time(h: &Harness, n: usize) {
    let lines = h.log.lines();
    let marks = lines.iter().map(String::as_str);
    let marks: Vec<&str> = marks.filter(|l| [TEMPLATE, ANSWERED].contains(l)).collect();
    assert_eq!(marks, [TEMPLATE, ANSWERED].repeat(n), "{lines:#?}");
}

/// The tests ran, and passed.
fn passed(result: &OperationResult) {
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let output = result.output.as_ref().unwrap();
    assert_eq!(output["outcome"], "pass", "{result:#?}");
    assert_eq!(output["playtest"], "stopped", "{result:#?}");
}

/// `n` playtests ran, one after the other, and from its start until it had stopped Studio got no
/// call but the test run's own.
fn alone(h: &Harness, n: usize) {
    let own = [
        "tools/call list_roblox_studios",
        "tools/call execute_luau",
        "tools/call start_stop_play",
    ];
    let lines = h.log.lines();
    let (mut playing, mut runs) = (false, 0);
    for line in lines.iter().map(String::as_str) {
        let foreign = line == TEMPLATE || line.starts_with("tools/call ") && !own.contains(&line);
        assert!(!playing || !foreign, "{line} in a playtest: {lines:#?}");
        match line {
            "asked to start" => {
                assert!(!playing, "two at once: {lines:#?}");
                playing = true;
            }
            "play stopped" => {
                playing = false;
                runs += 1;
            }
            _ => {}
        }
    }
    assert_eq!((playing, runs), (false, n), "{lines:#?}");
}

fn size() -> Value {
    json!({ "Size": { "type": "Vector3", "x": 4, "y": 1, "z": 2 } })
}

/// Rule 4: two agents read one instance and set different properties at the same moment. Both land:
/// the second waits for the first, then goes ahead on what the first left and says what changed.
#[test]
fn edits_to_different_properties_at_once_both_land_in_turn() {
    let h = first_edit_held();
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let shared = a.read();
    assert_eq!(b.read(), shared);
    let (first, second) = std::thread::scope(|s| {
        let first = hold(s, &a, size(), Some(&shared));
        let set = json!({ "Transparency": 0.5 });
        let second = s.spawn(|| b.edit(set, Some(&shared)).0);
        in_line(&h, 2);
        std::thread::sleep(Duration::from_millis(1100));
        h.log.cue();
        (first.join().unwrap(), second.join().unwrap())
    });
    let left = landed_maybe_unsaved(&first);
    landed_maybe_unsaved(&second);
    assert_eq!(second.revision_before, Some(left), "it started from there");
    let output = second.output.as_ref().unwrap();
    assert_eq!(output["rebased_from"], json!(shared));
    assert_eq!(warned(&second, "Size").len(), 1, "{second:#?}");
    // It waited more than a second, and says so.
    assert_eq!(warned(&second, "waited").len(), 1, "{second:#?}");
    assert!(warned(&first, "waited").is_empty(), "{first:#?}");
    one_at_a_time(&h, 2);
    h.finish();
}

/// Rule 4: the same property. The first lands; the second, whose turn comes after, is told what
/// the first made of it, and is never sent.
#[test]
fn edits_to_one_property_at_once_end_in_one_edit_and_one_conflict() {
    let h = first_edit_held();
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let shared = a.read();
    b.read();
    let (first, second) = std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.25 }), Some(&shared));
        let set = json!({ "Transparency": 0.75 });
        let second = s.spawn(|| b.edit(set, Some(&shared)).0);
        in_line(&h, 2);
        h.log.cue();
        (first.join().unwrap(), second.join().unwrap())
    });
    let left = landed_maybe_unsaved(&first);
    let report = stopped(&second);
    assert_eq!(report.current_revision, Some(left));
    assert_eq!(report.properties[0].baseline, Some(json!(0)));
    assert_eq!(report.properties[0].live, Some(json!(0.25)));
    one_at_a_time(&h, 1);
    h.finish();
}

/// Rule 7: neither agent names a revision. The second must still hear of the first's change
/// instead of overwriting it, whether it had read the instance or not.
#[test]
fn edits_that_name_no_revision_dont_overwrite_each_other() {
    for reads in [true, false] {
        let h = first_edit_held();
        let (a, b) = (Agent::new(&h), Agent::new(&h));
        a.read();
        if reads {
            b.read();
        }
        let (first, second) = std::thread::scope(|s| {
            let first = hold(s, &a, json!({ "Transparency": 0.25 }), None);
            let set = json!({ "Transparency": 0.75 });
            let second = s.spawn(|| b.edit(set, None).0);
            in_line(&h, 2);
            h.log.cue();
            (first.join().unwrap(), second.join().unwrap())
        });
        landed_maybe_unsaved(&first);
        assert_eq!(stopped(&second).properties[0].live, Some(json!(0.25)));
        one_at_a_time(&h, 1);
        // Long after the first edit, too: B only knows what it was told.
        if reads {
            stopped(&b.edit(json!({ "Transparency": 0.5 }), None).0);
        }
        // Once it has read, it can go on.
        b.read();
        landed(&b.edit(json!({ "Transparency": 0.5 }), None).0);
        h.finish();
    }
}

/// Rule 1: an agent that looks doesn't wait for one that edits, even at the same instance. The
/// edit ends only once the read has: a read that waited for it would leave it cut off.
#[test]
fn reads_dont_wait_for_an_edit() {
    let h = first_edit_held();
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let (edited, seen) = std::thread::scope(|s| {
        let edited = hold(s, &a, json!({ "Transparency": 0.25 }), None);
        let seen = b.read_output();
        h.log.cue();
        (edited.join().unwrap(), seen)
    });
    // Studio had already applied the edit when B looked, so B knows that value and may change it.
    assert_eq!(seen["properties"]["Transparency"], json!(0.25));
    landed(&edited);
    landed(&b.edit(json!({ "Transparency": 0.5 }), None).0);
    one_at_a_time(&h, 2);
    h.finish();
}

/// Rule 4: first come, first served. Four edits arrive while the first runs, to properties of
/// their own, so all land; the revisions they leave are in the order they came. Five edits queue for
/// the evidence store, so on a slow disk one may not be saved in time; Studio is read at the end to
/// show that each landed all the same.
#[test]
fn edits_run_in_the_order_they_came() {
    let h = first_edit_held();
    let sets = [
        json!({ "Transparency": 0.5 }),
        json!({ "Reflectance": 0.5 }),
        size(),
        json!({ "MaterialVariant": "Rust" }),
        json!({ "Color": { "type": "Color3", "r": 0, "g": 0, "b": 1 } }),
    ];
    let agents = sets.each_ref().map(|_| Agent::new(&h));
    for agent in &agents {
        agent.read();
    }
    let numbers: Vec<u64> = std::thread::scope(|s| {
        let mut edits = Vec::new();
        for (agent, set) in agents.iter().zip(sets) {
            edits.push(s.spawn(move || agent.edit(set, None).0));
            in_line(&h, edits.len());
        }
        logged(&h, TEMPLATE, 1);
        h.log.cue();
        let results = edits.into_iter().map(|e| e.join().unwrap());
        results
            .map(|r| number(&json!(landed_maybe_unsaved(&r))))
            .collect()
    });
    assert!(numbers.is_sorted(), "{numbers:?}");
    one_at_a_time(&h, 5);
    let now = &agents[0].read_output()["properties"];
    for (property, value) in [
        ("Transparency", json!(0.5)),
        ("Reflectance", json!(0.5)),
        ("Size", json!("4.0, 1.0, 2.0")),
        ("MaterialVariant", json!("Rust")),
        ("Color", json!("0.0, 0.0, 1.0")),
    ] {
        assert_eq!(now[property], value, "{property}");
    }
    h.finish();
}

/// Rule 5: Studio hangs on the first edit while two more are in line. Only the first is left
/// uncertain. The others give up after a third of their time, on time, with nothing sent.
#[test]
fn a_hung_studio_leaves_one_edit_uncertain_and_the_rest_unsent() {
    let deadline = HUNG_EDIT;
    let h = Harness::new("write_hang", &[("studio.set_properties", deadline)]);
    let agents = [Agent::new(&h), Agent::new(&h), Agent::new(&h)];
    agents[0].read();
    let (first, waited) = std::thread::scope(|s| {
        let first = hold(s, &agents[0], json!({ "Transparency": 0.5 }), None);
        let set = json!({ "Reflectance": 0.5 });
        let waiting = [1, 2].map(|n| {
            let (agent, set) = (&agents[n], set.clone());
            s.spawn(move || agent.edit(set, None))
        });
        let waited = waiting.map(|w| w.join().unwrap());
        (first.join().unwrap(), waited)
    });
    assert_eq!(first.changes[0].state, ChangeState::Unknown, "{first:#?}");
    for (result, took) in &waited {
        no_turn(result, ErrorCode::Timeout);
        assert!(*took >= deadline / 3, "{took:?}");
        assert!(*took < deadline, "with time left to run in: {took:?}");
    }
    assert_eq!(h.log.count(TEMPLATE), 1);
    h.finish();
}

/// Rule 4: a dry run waits its turn too, so what it says is what the write would get. It still
/// calls nothing.
#[test]
fn a_dry_run_waits_its_turn_and_decides_on_what_is_there_then() {
    let h = first_edit_held();
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let shared = a.read();
    b.read();
    let (first, dry) = std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.25 }), Some(&shared));
        let set = json!({ "Transparency": 0.75 });
        let dry = s.spawn(|| b.edit_with(set, Some(&shared), true).0);
        in_line(&h, 2);
        h.log.cue();
        (first.join().unwrap(), dry.join().unwrap())
    });
    landed(&first);
    assert!(dry.dry_run);
    stopped(&dry);
    let calls = h.log.count("tools/call inspect_instance");
    assert_eq!(calls, 4, "two reads and the edit's own two");
    h.finish();
}

/// Rule 4: a probe that names a Studio runs Luau there, so it waits its turn; one that doesn't
/// name one answers at once. If its turn doesn't come, only that part of its report fails (rule 5).
#[test]
fn a_probe_that_runs_luau_waits_its_turn() {
    let h = first_edit_held();
    let (a, b, c) = (Agent::new(&h), Agent::new(&h), Agent::new(&h));
    a.read();
    let probe =
        |agent: &Agent<'_>, input: Value| agent.run("studio.probe", json!({ "input": input })).0;
    let (named, plain) = std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        let named = s.spawn(|| probe(&b, json!({ "studio_id": STUDIO })));
        in_line(&h, 2);
        let plain = probe(&c, json!({}));
        h.log.cue();
        landed(&first.join().unwrap());
        (named.join().unwrap(), plain)
    });
    assert_eq!(plain.status, Status::Succeeded);
    let studio = &named.output.as_ref().unwrap()["studio"];
    assert_eq!(
        studio["value"]["fixture_version"], "fixture-place/1",
        "{named:#?}"
    );
    let lines = h.log.lines();
    let answered = lines.iter().position(|l| l == ANSWERED).unwrap();
    let luau = lines.iter().rposition(|l| l == LUAU);
    assert!(answered < luau.unwrap(), "{lines:#?}");
    h.finish();

    // It takes the turn for that one call only: while it still waits for the list of Studios, an
    // edit goes ahead.
    let h = Harness::new("normal,answer_late=1:list_roblox_studios:cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let report = std::thread::scope(|s| {
        let probe = s.spawn(|| probe(&b, json!({ "studio_id": STUDIO })));
        logged(&h, "tools/call list_roblox_studios", 1);
        landed(&a.edit(json!({ "Transparency": 0.5 }), None).0);
        h.log.cue();
        probe.join().unwrap()
    });
    let studio = &report.output.as_ref().unwrap()["studio"]["value"];
    assert_eq!(studio["fixture_version"], "fixture-place/1", "{report:#?}");
    h.finish();

    let deadlines = [
        ("studio.probe", Duration::from_secs(3)),
        ("studio.set_properties", HUNG_EDIT),
    ];
    let h = Harness::new("write_hang", &deadlines);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let report = std::thread::scope(|s| {
        hold(s, &a, json!({ "Transparency": 0.5 }), None);
        probe(&b, json!({ "studio_id": STUDIO }))
    });
    let output = report.output.as_ref().unwrap();
    assert_eq!(output["studio"]["error"]["code"], "timeout", "{report:#?}");
    assert_eq!(output["studio"]["error"]["details"]["reason"], "edit_turn");
    assert_eq!(output["instances"]["value"][0]["studio_id"], STUDIO);
    assert_eq!(output["operations"][1]["status"], "ready");
    h.finish();
}

/// The fixture's marker shows only once the place's own Luau is read, which takes the turn: a place
/// that just took a copy's name is no place to run tests in (0013 rule 3).
#[test]
fn a_probe_that_has_read_the_place_says_whether_tests_can_run_there() {
    let h = Harness::new("normal,marker=my-game/1", &[]);
    let tests = |input: Value| {
        let (report, _) = h.run("studio.probe", input);
        report.output.unwrap()["operations"][3].clone()
    };
    assert_eq!(tests(json!({}))["status"], "ready");
    let named = tests(json!({ "studio_id": STUDIO }));
    assert_eq!(named["operation"], "studio.run_tests");
    assert_eq!(named["reason"], "not_a_fixture", "{named}");
    h.finish();
}

/// Rule 5: once the daemon is stopping, an edit still in line is refused at once, and so is a test
/// run, which says so in its own words (0013 rule 4). The one that has the turn finishes.
#[test]
fn stopping_the_daemon_refuses_the_edits_still_in_line() {
    let h = first_edit_held();
    let (a, b, c) = (Agent::new(&h), Agent::new(&h), Agent::new(&h));
    a.read();
    let (first, second, tests) = std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        let second = s.spawn(|| b.edit(json!({ "Reflectance": 0.5 }), None).0);
        let tests = s.spawn(|| c.test(false));
        in_line(&h, 3);
        h.dispatcher.state().shutdown().request();
        // They answer while the first still runs.
        let (second, tests) = (second.join().unwrap(), tests.join().unwrap());
        h.log.cue();
        (first.join().unwrap(), second, tests)
    });
    no_turn(&second, ErrorCode::NotConnected);
    let error = &tests.errors[0];
    assert_eq!(error.code, ErrorCode::CapabilityUnavailable, "{tests:#?}");
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "daemon_stopping", "{tests:#?}");
    let says = "didn't start the tests";
    assert!(tests.errors[0].message.contains(says), "{tests:#?}");
    landed(&first);
    one_at_a_time(&h, 1);
    alone(&h, 0);
    h.finish();
}

/// Rule 4: a test run waits its turn like an edit, and then has Studio to itself until its playtest
/// is over. A dry run starts nothing, so it waits for nobody.
#[test]
fn a_test_run_takes_its_turn_and_then_has_studio_to_itself() {
    let h = Harness::new(
        "normal,start_ms=300,answer_late=1:execute_luau:cue,answer_late=*:execute_luau:20",
        &[],
    );
    let [a, b, c, d] = [(); 4].map(|()| Agent::new(&h));
    a.read();
    c.read();
    let (first, tests, last, seen) = std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        let planned = d.test(true);
        assert_eq!(planned.output.unwrap()["outcome"], "not_run");
        let tests = s.spawn(|| b.test(false));
        in_line(&h, 2);
        let last = s.spawn(|| c.edit(json!({ "Reflectance": 0.5 }), None).0);
        in_line(&h, 3);
        assert_eq!(
            h.log.count(LUAU),
            1,
            "the run has sent nothing that runs there"
        );
        h.log.cue();
        logged(&h, "asked to start", 1);
        let seen = d.read_output();
        let [first, tests, last] = [first, tests, last].map(|t| t.join().unwrap());
        (first, tests, last, seen)
    });
    landed_maybe_unsaved(&first);
    passed(&tests);
    landed_maybe_unsaved(&last);
    assert_eq!(seen["properties"]["Transparency"], 0.5);
    alone(&h, 1);
    let lines = h.log.lines();
    let edits: Vec<usize> = (0..lines.len()).filter(|n| lines[*n] == TEMPLATE).collect();
    let started = lines.iter().position(|l| l == "asked to start").unwrap();
    assert_eq!(edits.len(), 2);
    assert!(edits[0] < started && started < edits[1], "{lines:#?}");
    h.finish();
}

/// Rule 4: two agents that run the tests at the same moment both get their answer, one after the
/// other. The playtest of one is never taken for a person's, nor stopped by the other.
#[test]
fn two_test_runs_at_once_go_one_after_the_other() {
    let h = first_edit_held();
    let (a, b, c) = (Agent::new(&h), Agent::new(&h), Agent::new(&h));
    a.read();
    std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        let runs = [&b, &c].map(|agent| s.spawn(|| agent.test(false)));
        in_line(&h, 3);
        h.log.cue();
        landed_maybe_unsaved(&first.join().unwrap());
        for run in runs {
            passed(&run.join().unwrap());
        }
    });
    alone(&h, 2);
    h.finish();
}

/// Rule 4: where no tests can run, a run hears so before it waits for its turn, so it holds nobody
/// up either: in a place that is no fixture copy, and in a Studio that isn't open.
#[test]
fn a_test_run_that_can_only_be_refused_doesnt_wait() {
    let h = Harness::new("not_fixture,answer_late=1:execute_luau:cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        let refused = b.test(false);
        assert_eq!(refused.errors[0].code, ErrorCode::PermissionDenied);
        let gone = json!({ "input": { "studio_id": "no-such-studio" } });
        let gone = b.run("studio.run_tests", gone).0;
        assert_eq!(gone.errors[0].code, ErrorCode::NotConnected, "{gone:#?}");
        assert_eq!(h.log.count(ANSWERED), 0, "the edit still has its turn");
        h.log.cue();
        landed(&first.join().unwrap());
    });
    alone(&h, 0);
    h.finish();
}

/// Rule 5: a test run whose turn doesn't come is refused like an edit, and starts nothing.
#[test]
fn a_test_run_whose_turn_doesnt_come_starts_nothing() {
    let deadlines = [
        ("studio.run_tests", Duration::from_secs(3)),
        ("studio.set_properties", HUNG_EDIT),
    ];
    let h = Harness::new("write_hang", &deadlines);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let tests = std::thread::scope(|s| {
        hold(s, &a, json!({ "Transparency": 0.5 }), None);
        b.test(false)
    });
    no_turn(&tests, ErrorCode::Timeout);
    alone(&h, 0);
    h.finish();
}

/// Rule 4: an edit that can only be refused, whatever Studio holds, needs no turn: while another
/// edit runs, one of a script's `Source` hears at once what to do instead (0009 rule 15), and one
/// with nothing in it that it is malformed. Neither is told to send it again.
#[test]
fn an_edit_that_can_only_be_refused_doesnt_wait() {
    let h = first_edit_held();
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let (first, refused) = std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        let refused = [json!({ "Source": "return 1" }), json!({})].map(|set| b.edit(set, None).0);
        h.log.cue();
        (first.join().unwrap(), refused)
    });
    landed(&first);
    for (result, code) in refused
        .iter()
        .zip([ErrorCode::PermissionDenied, ErrorCode::InvalidRequest])
    {
        assert_eq!(result.errors[0].code, code, "{result:#?}");
        assert!(!result.errors[0].retriable, "{result:#?}");
        assert!(result.warnings.is_empty(), "{result:#?}");
    }
    one_at_a_time(&h, 1);
    h.finish();
}

/// Rule 4: turns are taken per Studio, so an edit in another one doesn't wait.
#[test]
fn an_edit_in_another_studio_doesnt_wait() {
    let h = Harness::new("normal,two_studios,answer_late=1:execute_luau:cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let mut input = json!({ "studio_id": "<studio-id-2>", "path": "Workspace.Baseplate" });
    let read = b.run("studio.read", json!({ "input": input })).0;
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    input["properties"] = json!({ "Transparency": 0.25 });
    std::thread::scope(|s| {
        let first = hold(s, &a, json!({ "Transparency": 0.5 }), None);
        landed(&b.run("studio.set_properties", json!({ "input": input })).0);
        assert_eq!(h.log.count(ANSWERED), 0, "the first still ran");
        h.log.cue();
        landed(&first.join().unwrap());
    });
    h.finish();
}

// ----- Script files (rules 9 and 10) -----

/// A script file's revision for this text.
fn revision_of(text: &str) -> Revision {
    betterstudio_adapter_filesystem::file_revision(text.as_bytes())
}

impl Agent<'_> {
    fn write_script(
        &self,
        path: &str,
        content: &str,
        expected: Option<&str>,
        wait: u32,
    ) -> (OperationResult, Duration) {
        let mut extra = json!({ "input": {
            "studio_id": STUDIO, "path": path, "content": content, "wait_seconds": wait,
        } });
        if let Some(text) = expected {
            extra["expected_revision"] = json!(revision_of(text));
        }
        self.run("sync.write_script", extra)
    }
}

/// A harness whose project's sync tool carries [`SCRIPT`] into Studio.
fn synced(scenario: &str, deadlines: &[(&str, Duration)]) -> Harness {
    Harness::with(Options {
        scenario,
        deadlines,
        sync: true,
        ..Options::default()
    })
}

fn on_disk(h: &Harness, path: &str) -> String {
    std::fs::read_to_string(h.folder().join(path)).unwrap()
}

/// Rule 9: while one agent's script write waits for Studio to answer its check, another agent
/// writes another file of the same project without waiting for it. The check is answered only once
/// the other write is done.
#[test]
fn script_writes_to_different_files_dont_wait_for_each_other() {
    const OTHER: &str = "scripts/ServerScriptService/Other.luau";
    let h = synced("normal,answer_late=1:script_read:cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let (slow, quick) = std::thread::scope(|s| {
        let text = format!("-- A\n{LOGIC_SOURCE}");
        let slow = s.spawn(move || a.write_script(SCRIPT, &text, Some(LOGIC_SOURCE), 5).0);
        logged(&h, "tools/call script_read", 1);
        let quick = b.write_script(OTHER, "return 1\n", None, 0).0;
        h.log.cue();
        (slow.join().unwrap(), quick)
    });
    assert_eq!(quick.changes[0].state, ChangeState::Written, "{quick:#?}");
    assert_eq!(on_disk(&h, OTHER), "return 1\n");
    assert_eq!(slow.changes[0].state, ChangeState::Integrated, "{slow:#?}");
    h.finish();
}

/// Rule 9: two agents write one file at the same moment, from the same text. The second waits for
/// the first, and is then checked on what that one left: it is refused, and nothing is lost.
#[test]
fn a_script_write_in_line_is_checked_on_what_the_first_one_left() {
    let h = synced("normal,answer_late=1:script_read:cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let mine = format!("-- A\n{LOGIC_SOURCE}");
    let (first, second) = std::thread::scope(|s| {
        let first = s.spawn(|| a.write_script(SCRIPT, &mine, Some(LOGIC_SOURCE), 0).0);
        logged(&h, "tools/call script_read", 1);
        let second = s.spawn(|| b.write_script(SCRIPT, "-- B\n", Some(LOGIC_SOURCE), 0).0);
        let scripts = h.dispatcher.state().scripts();
        let project = b.session.project_id();
        wait_until(&h, "in line", || scripts.in_line(project, SCRIPT) == 2);
        // It has seconds to wait, not moments.
        std::thread::sleep(Duration::from_millis(700));
        h.log.cue();
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_eq!(first.status, Status::Succeeded, "{first:#?}");
    assert_eq!(second.status, Status::Failed, "{second:#?}");
    let report = ConflictReport::of_error(&second.errors[0]).expect("not a timeout");
    assert_eq!(report.reason, ConflictReason::FileChanged, "{report:#?}");
    assert_eq!(report.current_revision, Some(revision_of(&mine)));
    assert_eq!(on_disk(&h, SCRIPT), mine);
    h.finish();
}

/// Rule 9: the same file, by either spelling. The write that has the turn hangs on Studio; the
/// other gives up on time with nothing written, and may be sent again.
#[test]
fn a_script_write_whose_turn_doesnt_come_writes_nothing() {
    let deadlines = [("sync.write_script", Duration::from_secs(6))];
    let h = synced("normal,never_answer=1:script_read", &deadlines);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let spelled = if cfg!(any(windows, target_os = "macos")) {
        SCRIPT.to_uppercase().replace(".LUAU", ".luau")
    } else {
        SCRIPT.to_string()
    };
    let ((held, _), (refused, handler, answer)) = std::thread::scope(|s| {
        let refused = s.spawn(|| {
            logged(&h, "tools/call script_read", 1);
            let (refused, answer) = b.write_script(&spelled, "-- B\n", Some(LOGIC_SOURCE), 0);
            let (_, _, handler) = last_handler().expect("its handler ran");
            (refused, handler, answer)
        });
        let held = a.write_script(SCRIPT, "-- A\n", Some(LOGIC_SOURCE), 0);
        (held, refused.join().unwrap())
    });
    let error = &refused.errors[0];
    assert_eq!(error.code, ErrorCode::Timeout, "{refused:#?}");
    assert_eq!(error.details.as_ref().unwrap()["reason"], "file_turn");
    assert!(
        error.retriable && refused.changes.is_empty(),
        "{refused:#?}"
    );
    assert!(
        handler >= Duration::from_secs(2),
        "a third of 6 s: {handler:?}"
    );
    assert!(handler < Duration::from_secs(6), "{handler:?}");
    // The whole answer has the evidence store's time too, which a slow disk makes long (0012 rule 8).
    assert!(
        answer < Duration::from_secs(6) + FRONT_DOOR_MARGIN,
        "{answer:?}"
    );
    assert_eq!(held.changes[0].state, ChangeState::Written, "{held:#?}");
    assert_eq!(on_disk(&h, SCRIPT), "-- A\n");
    h.finish();
}

/// Rule 9: once the daemon is stopping, a script write still in line is refused at once, and
/// nothing is written. The one that has the turn finishes.
#[test]
fn stopping_the_daemon_refuses_the_script_writes_still_in_line() {
    let h = synced("normal,answer_late=1:script_read:cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let mine = format!("-- A\n{LOGIC_SOURCE}");
    let (first, second) = std::thread::scope(|s| {
        let first = s.spawn(|| a.write_script(SCRIPT, &mine, Some(LOGIC_SOURCE), 0).0);
        logged(&h, "tools/call script_read", 1);
        let second = s.spawn(|| b.write_script(SCRIPT, "-- B\n", Some(LOGIC_SOURCE), 0).0);
        let scripts = h.dispatcher.state().scripts();
        let project = b.session.project_id();
        wait_until(&h, "in line", || scripts.in_line(project, SCRIPT) == 2);
        h.dispatcher.state().shutdown().request();
        // It answers while the first still waits for Studio.
        let second = second.join().unwrap();
        h.log.cue();
        (first.join().unwrap(), second)
    });
    let error = &second.errors[0];
    assert_eq!(error.code, ErrorCode::NotConnected, "{second:#?}");
    assert_eq!(error.details.as_ref().unwrap()["reason"], "file_turn");
    assert!(error.retriable && second.changes.is_empty(), "{second:#?}");
    assert_eq!(first.status, Status::Succeeded, "{first:#?}");
    assert_eq!(on_disk(&h, SCRIPT), mine);
    h.finish();
}

/// Rule 1: calls share the server, so another agent's call can take it down under a script write's
/// check of Studio (0009 rule 9 step 3). The write looks once more, on a new server, instead of
/// going ahead unchecked: a person has edited the script in Studio, and that still stops it.
#[test]
fn a_script_write_whose_check_is_cut_off_checks_again() {
    // tools/call 1-3: B's check, whose last answer is held back; 4: A's read, which the server dies
    // of.
    let edited = "studio_edit=ServerScriptService.FixtureDoorLogic";
    let h = synced(
        &format!("normal,{edited},answer_late=1:script_read:cue,die_on_call=4"),
        &[],
    );
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let refused = std::thread::scope(|s| {
        let write = s.spawn(|| b.write_script(SCRIPT, "-- B\n", Some(LOGIC_SOURCE), 0).0);
        logged(&h, "tools/call script_read", 1);
        let input = json!({ "input": { "studio_id": STUDIO, "path": ROUND_TRIP } });
        assert_eq!(a.run("studio.read", input).0.status, Status::Failed);
        // The next server holds its first `script_read` too.
        h.log.cue();
        write.join().unwrap()
    });
    assert_eq!(refused.status, Status::Failed, "{refused:#?}");
    let report = ConflictReport::of_error(&refused.errors[0]).unwrap();
    assert_eq!(report.reason, ConflictReason::StudioDiffers, "{report:#?}");
    assert_eq!(on_disk(&h, SCRIPT), LOGIC_SOURCE, "untouched");
    h.finish();
}

/// Rule 2: so do the two reads of a script. One lost server doesn't leave an agent without Studio's
/// side of it, or a check without all the files after it.
#[test]
fn a_read_or_a_check_of_a_script_whose_server_goes_away_looks_again() {
    let run = |name: &str, input: Value| {
        // The server dies of the look's second call.
        let h = synced("normal,die_on_call=2", &[]);
        let result = Agent::new(&h).run(name, json!({ "input": input })).0;
        assert_eq!(h.log.count("died"), 1);
        let unread = |w: &betterstudio_protocol::Warning| w.message.contains("Studio couldn't");
        assert!(!result.warnings.iter().any(unread), "{result:#?}");
        h.finish();
        result.output.unwrap()
    };
    let read = run(
        "sync.read_script",
        json!({ "studio_id": STUDIO, "path": SCRIPT }),
    );
    assert_eq!(read["studio"]["state"], "read", "{read:#}");
    let check = run(
        "sync.check",
        json!({ "studio_id": STUDIO, "paths": [SCRIPT] }),
    );
    assert_eq!(check["files"][0]["state"], "integrated", "{check:#}");
}

/// `sync.check` beside a write (0009 rules 8 and 11): agent B's check has read the file, and waits
/// for Studio, when agent A's write replaces it. What Studio then shows matches what B had read,
/// not what A wrote, so the check must not count A's text as delivered: agent C's write, made from
/// A's revision before the sync tool has caught up, would hear that a person edited the script.
#[test]
fn a_check_beside_a_write_doesnt_count_it_as_delivered() {
    let h = synced("normal,sync_never,answer_late=1:script_read:cue", &[]);
    let (a, b, c) = (Agent::new(&h), Agent::new(&h), Agent::new(&h));
    let mine = format!("-- A\n{LOGIC_SOURCE}");
    std::thread::scope(|s| {
        let input = json!({ "input": { "studio_id": STUDIO, "paths": [SCRIPT] } });
        let check = s.spawn(move || b.run("sync.check", input).0);
        logged(&h, "tools/call script_read", 1);
        let written = a.write_script(SCRIPT, &mine, Some(LOGIC_SOURCE), 0).0;
        assert_eq!(written.changes[0].state, ChangeState::Written);
        h.log.cue();
        assert_eq!(check.join().unwrap().status, Status::Succeeded);
    });
    let next = format!("-- C\n{LOGIC_SOURCE}");
    let result = c.write_script(SCRIPT, &next, Some(&mine), 0).0;
    assert_eq!(result.changes[0].state, ChangeState::Written, "{result:#?}");
    assert_eq!(on_disk(&h, SCRIPT), next);
    h.finish();
}

/// What the one saved evidence record of a script write says of Studio's copy (decision 0012 rule
/// 5).
fn studio_text(h: &Harness, write: &OperationResult) -> EvidenceResult {
    let project = h.session.project();
    let store = h.dispatcher.state().evidence(project.as_ref());
    let [id] = &write.evidence_ids[..] else {
        panic!("not one record: {write:#?}");
    };
    let record = store.get(id).unwrap().expect("a saved record").record;
    assert_eq!(record.checks.len(), 1, "no integration check: {record:#?}");
    assert_eq!(record.checks[0].name, "studio_text");
    assert_eq!(record.result, record.checks[0].result);
    record.result
}

/// Rule 10: agent A's text is on disk and waiting for the sync tool when agent B, which read it
/// there, writes its own. Studio only ever gets B's. A is told that the file moved on, not that a
/// person edited the script in Studio, and A's late answer doesn't hide what B's write reached.
#[test]
fn a_script_write_replaced_while_it_waits_says_the_file_moved_on() {
    let h = synced("normal,sync_on_cue", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let (mine, theirs) = (
        format!("-- A\n{LOGIC_SOURCE}"),
        format!("-- B\n{LOGIC_SOURCE}"),
    );
    let ((replaced, took), last) = std::thread::scope(|s| {
        let replaced = s.spawn(|| a.write_script(SCRIPT, &mine, Some(LOGIC_SOURCE), 20));
        wait_until(&h, "written", || on_disk(&h, SCRIPT) == mine);
        let last = s.spawn(|| b.write_script(SCRIPT, &theirs, Some(&mine), 20).0);
        // A's answer comes while Studio still has the text from before both: there is no use in
        // waiting for a text that will never arrive.
        let replaced = replaced.join().unwrap();
        h.log.cue();
        (replaced, last.join().unwrap())
    });
    assert_eq!(last.changes[0].state, ChangeState::Integrated, "{last:#?}");
    assert!(
        took < Duration::from_secs(15),
        "not after its 20 s: {took:?}"
    );
    assert_eq!(replaced.status, Status::PartiallyApplied, "{replaced:#?}");
    assert_eq!(replaced.changes[0].state, ChangeState::Written);
    let report = ConflictReport::of_error(&replaced.errors[0]).unwrap();
    assert_eq!(report.reason, ConflictReason::FileChanged, "{report:#?}");
    assert_eq!(report.cause.as_deref(), Some("while_waiting"));
    assert_eq!(report.expected_revision, Some(revision_of(&mine)));
    assert_eq!(report.current_revision, Some(revision_of(&theirs)));
    assert_eq!(report.next.operation, NextOperation::SyncReadScript);
    // Studio still had the text from before both.
    assert_eq!(studio_text(&h, &replaced), EvidenceResult::Inconclusive);
    assert!(
        !replaced.errors[0]
            .message
            .contains("edited the script in Studio")
    );
    let (status, _) = b.run("sync.status", json!({ "input": {} }));
    let files = &status.output.as_ref().unwrap()["scripts"]["files"];
    let script = files
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == SCRIPT);
    assert_eq!(script.unwrap()["last_state"], "integrated", "{status:#?}");
    h.finish();
}

/// Rule 10, for a script that Studio doesn't have yet: agent A creates it, and agent B replaces it
/// before the sync tool has delivered anything. A hears at once, too.
#[test]
fn a_new_script_replaced_while_it_waits_says_so_at_once() {
    const NEW: &str = "scripts/ServerScriptService/New.luau";
    let h = synced("normal,sync_never", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let ((replaced, took), theirs) = std::thread::scope(|s| {
        let replaced = s.spawn(|| a.write_script(NEW, "return 1\n", None, 20));
        wait_until(&h, "written", || h.folder().join(NEW).exists());
        let theirs = b.write_script(NEW, "return 2\n", Some("return 1\n"), 0).0;
        (replaced.join().unwrap(), theirs)
    });
    assert_eq!(theirs.changes[0].state, ChangeState::Written, "{theirs:#?}");
    let report = ConflictReport::of_error(&replaced.errors[0]).unwrap();
    assert_eq!(report.reason, ConflictReason::FileChanged, "{report:#?}");
    assert!(
        took < Duration::from_secs(15),
        "not after its 20 s: {took:?}"
    );
    assert_eq!(studio_text(&h, &replaced), EvidenceResult::Inconclusive);
    h.finish();
}

// ----- The storm -----

#[test]
fn an_edit_whose_evidence_cant_be_saved_still_counts_as_landed_in_the_storm() {
    let h = Harness::new("normal", &[]);
    let agent = Agent::new(&h);
    agent.read_output();
    let first = landed(&agent.edit(json!({ "Transparency": 0.25 }), None).0);
    // Another connection holds the store's write lock for longer than the 2 s a use waits.
    let holder = rusqlite::Connection::open(h.folder().join(".betterstudio/evidence.db")).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (unsaved, _) = agent.edit(json!({ "Transparency": 0.5 }), None);
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);
    assert_eq!(
        unsaved.changes[0].state,
        ChangeState::Synced,
        "{unsaved:#?}"
    );
    let second = landed_maybe_unsaved(&unsaved);
    assert!(number(&json!(second)) > number(&json!(first)));
    h.finish();
}

/// What one agent did that counts, in the storm: a read, or an edit that landed.
enum Event {
    Read {
        revision: u64,
        values: Values,
    },
    Edit {
        revision: u64,
        property: &'static str,
        value: Value,
        /// The value the agent last saw there; `None` if it was told that it had changed since.
        believed: Option<Value>,
    },
}

type Values = BTreeMap<&'static str, Value>;

const PROPERTIES: [&str; 3] = ["Transparency", "Reflectance", "MaterialVariant"];

fn number(revision: &Value) -> u64 {
    let last = revision.as_str().unwrap().rsplit(':').next().unwrap();
    last.parse().unwrap()
}

/// One agent's part in the storm: `steps` reads and edits picked by `seed`, never naming a
/// revision. Every value it writes is its own (`first`, `first + 1`, …), so an edit can be
/// recognised. After a conflict it reads, as the report tells it to. Returns what it did, and how
/// many edits were refused.
fn rampage(agent: &Agent<'_>, steps: usize, seed: u64, first: usize) -> (Vec<Event>, usize) {
    let mut state = seed;
    let mut pick = |n: usize| {
        // xorshift64
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    let look = |known: &mut BTreeMap<&'static str, Option<Value>>| {
        let seen = agent.read_output();
        let values: Values = PROPERTIES
            .map(|p| (p, seen["properties"][p].clone()))
            .into();
        *known = values.iter().map(|(p, v)| (*p, Some(v.clone()))).collect();
        let revision = number(&seen["revision"]);
        Event::Read { revision, values }
    };
    let mut known = BTreeMap::new();
    let (mut events, mut refused) = (vec![look(&mut known)], 0);
    for step in first..first + steps {
        if pick(4) == 0 {
            events.push(look(&mut known));
            continue;
        }
        let property = PROPERTIES[pick(3)];
        let value = match property {
            "MaterialVariant" => json!(format!("m{step}")),
            _ => json!(step as f64 / 1024.0),
        };
        let (result, _) = agent.edit(json!({ property: value }), None);
        if result.status == Status::Failed {
            stopped(&result);
            refused += 1;
            events.push(look(&mut known));
            continue;
        }
        let revision = number(&json!(landed_maybe_unsaved(&result)));
        let believed = known.insert(property, Some(value.clone())).unwrap();
        for other in PROPERTIES {
            if other != property && !warned(&result, other).is_empty() {
                known.insert(other, None);
            }
        }
        events.push(Event::Edit {
            revision,
            property,
            value,
            believed,
        });
    }
    (events, refused)
}

/// One storm: four agents, each with its own session, read and edit one instance at random, all at
/// once, while a fifth runs the place's tests. Then every edit is replayed in the order of its
/// revision. Returns how many edits landed and how many were refused.
fn storm(seed: u64) -> (usize, usize) {
    const AGENTS: usize = 4;
    const STEPS: usize = 12;
    const RUNS: usize = 3;
    // Slow enough that edits land between a read's two calls, and reads while an edit runs.
    let slow = "normal,answer_late=*:execute_luau:4,answer_late=*:search_game_tree:6";
    let h = Harness::new(slow, &[]);
    let looks_on = Agent::new(&h);
    let before = looks_on.read_output();
    let done = std::thread::scope(|s| {
        let h = &h;
        let agents = (0..AGENTS).map(|n| {
            s.spawn(move || {
                let seed = seed * 0x9E37_79B9 + n as u64 + 1;
                rampage(&Agent::new(h), STEPS, seed, 1 + n * STEPS)
            })
        });
        let agents: Vec<_> = agents.collect();
        let tester = Agent::new(h);
        (0..RUNS).for_each(|_| passed(&tester.test(false)));
        let done = agents.into_iter().map(|a| a.join().unwrap());
        done.collect::<Vec<_>>()
    });
    let refused = done.iter().map(|(_, refused)| refused).sum();
    let events: Vec<Event> = done.into_iter().flat_map(|(events, _)| events).collect();

    let mut edits = BTreeMap::new();
    for event in &events {
        if let Event::Edit { revision, .. } = event {
            assert!(edits.insert(*revision, event).is_none(), "seed {seed}");
        }
    }
    // The instance after no edit, after the first, after the first two, …
    let first: Values = PROPERTIES
        .map(|p| (p, before["properties"][p].clone()))
        .into();
    let mut states = vec![first];
    for edit in edits.values() {
        let Event::Edit {
            property,
            value,
            believed,
            ..
        } = edit
        else {
            unreachable!()
        };
        let mut state = states.last().unwrap().clone();
        let replaced = state.insert(*property, value.clone());
        assert!(
            believed.is_none() || *believed == replaced,
            "seed {seed}: {property} was {replaced:?}, its agent believed {believed:?}, and it \
             overwrote it without being told"
        );
        states.push(state);
    }
    for event in &events {
        if let Event::Read { revision, values } = event {
            let done = edits.range(..=revision).count();
            let running = states.get(done + 1);
            assert!(
                states[done] == *values || running == Some(values),
                "seed {seed}: revision {revision} read as {values:?}, but it was {:?}",
                states[done]
            );
        }
    }
    let now = looks_on.read_output();
    for (property, value) in states.last().unwrap() {
        assert_eq!(now["properties"][property], *value, "seed {seed}");
    }
    let sent = h.log.count(TEMPLATE);
    assert_eq!(sent, edits.len(), "seed {seed}: each sent once");
    // No two calls that run Luau overlap, the test runs' own included.
    let lines = h.log.lines();
    let marks = lines.iter().map(String::as_str);
    let marks: Vec<&str> = marks.filter(|l| [LUAU, ANSWERED].contains(l)).collect();
    let in_turn = |pair: &[&str]| pair == [LUAU, ANSWERED];
    assert!(marks.chunks(2).all(in_turn), "seed {seed}: two overlapped");
    alone(&h, RUNS);
    h.finish();
    (edits.len(), refused)
}

/// Rules 1, 3, 4 and 7 under load: four agents read and edit one instance at random, all at once,
/// none ever naming a revision, and a fifth runs the place's tests.
///
/// - No edit replaces a value its agent hadn't seen, unless it had been told that it changed.
/// - Every read shows the instance as it was at the revision it gives, or with the edit then
///   running: never half of one and half of another, never an old value under a new revision.
/// - Every edit that lands is sent once, no two at a time, and the last ones are what is there.
/// - Every test run passes, and nothing else reaches Studio while its playtest is on.
///
/// `BETTERSTUDIO_STORM_SEED` runs one storm with a seed of your own.
#[test]
fn a_storm_of_agents_loses_no_edit_and_overwrites_nothing_unheard() {
    let seeds = match std::env::var("BETTERSTUDIO_STORM_SEED") {
        Ok(seed) => vec![seed.parse().expect("a number above 0")],
        Err(_) => vec![1, 2, 3],
    };
    let done: Vec<(usize, usize)> = std::thread::scope(|s| {
        let storms: Vec<_> = seeds
            .iter()
            .map(|&seed| s.spawn(move || storm(seed)))
            .collect();
        storms.into_iter().map(|s| s.join().unwrap()).collect()
    });
    println!("edits landed and refused, per storm: {done:?}");
    assert!(done.iter().all(|(landed, _)| *landed > 0), "{done:?}");
    // Which agents meet depends on the threads. With a hundred edits of three properties some do.
    assert!(
        done.iter().any(|(_, refused)| *refused > 0),
        "no storm made two agents meet, so this run proved nothing about conflicts: {done:?}"
    );
}
