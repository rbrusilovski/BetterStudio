//! Several agents at once (roadmap 1.10, decision 0014), through the daemon: live edits in one
//! Studio take turns in the order they came, reads don't wait for them, and what one agent changed
//! is never overwritten by another that hasn't heard of it. One session per agent, against the
//! fake Studio MCP server, whose `answer_late` keeps an edit running while others arrive.
//!
//! Every test proves from the fake's log how many write templates were sent, and that no two
//! overlapped. Every fake a test started is gone when it ends ([`Harness::finish`]).
//!
//! Run them with `cargo test -p betterstudio-core --locked --test several_agents`.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread::{Scope, ScopedJoinHandle};
use std::time::{Duration, Instant};

use betterstudio_core::session::Session;
use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, ErrorCode, NextOperation, OperationResult,
    Revision, Status,
};
use serde_json::{Value, json};
use support::harness::{Harness, LOGIC_SOURCE, Options, ROUND_TRIP, SCRIPT, STUDIO};

/// The line the fake logs for each write template it gets, and when it answers a held one.
const TEMPLATE: &str = "luau set_properties";
const ANSWERED: &str = "answered late execute_luau";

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

/// Waits until the fake has logged `line` `n` times.
fn logged(h: &Harness, line: &str, n: usize) {
    let until = Instant::now() + Duration::from_secs(10);
    while h.log.count(line) < n {
        assert!(Instant::now() < until, "{line}: {:#?}", h.log.lines());
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Starts `work` on its own thread once the first write template is out.
fn while_editing<'s, 'e: 's, T: Send + 's>(
    scope: &'s Scope<'s, 'e>,
    h: &'e Harness,
    work: impl FnOnce() -> T + Send + 's,
) -> ScopedJoinHandle<'s, T> {
    scope.spawn(move || {
        logged(h, TEMPLATE, 1);
        work()
    })
}

fn landed(result: &OperationResult) -> Revision {
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let verified = |c: &betterstudio_protocol::Change| c.state == ChangeState::Verified;
    assert!(result.changes.iter().all(verified), "{result:#?}");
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

/// The fake got `n` write templates, and answered each before it got the next.
fn one_at_a_time(h: &Harness, n: usize) {
    let lines = h.log.lines();
    let marks: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|l| [TEMPLATE, ANSWERED].contains(l))
        .collect();
    assert_eq!(h.log.count(TEMPLATE), n, "{lines:#?}");
    assert_eq!(marks[..2], [TEMPLATE, ANSWERED], "overlapped: {lines:#?}");
}

fn size() -> Value {
    json!({ "Size": { "type": "Vector3", "x": 4, "y": 1, "z": 2 } })
}

/// A harness whose first write template is answered `ms` late.
fn slow_first_edit(ms: u64) -> Harness {
    Harness::new(&format!("normal,answer_late=1:execute_luau:{ms}"), &[])
}

/// Rule 4: two agents read one instance and set different properties at the same moment. Both land:
/// the second waits for the first, then goes ahead on what the first left and says what changed.
#[test]
fn edits_to_different_properties_at_once_both_land_in_turn() {
    let h = slow_first_edit(1200);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let shared = a.read();
    assert_eq!(b.read(), shared);
    let ((first, _), (second, took)) = std::thread::scope(|s| {
        let second = while_editing(s, &h, || {
            b.edit(json!({ "Transparency": 0.5 }), Some(&shared))
        });
        (a.edit(size(), Some(&shared)), second.join().unwrap())
    });
    let left = landed(&first);
    landed(&second);
    assert_eq!(second.revision_before, Some(left), "it started from there");
    let output = second.output.as_ref().unwrap();
    assert_eq!(output["rebased_from"], json!(shared));
    assert_eq!(warned(&second, "Size").len(), 1, "{second:#?}");
    // It waited more than a second, and says so.
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert_eq!(warned(&second, "waited").len(), 1, "{second:#?}");
    assert!(warned(&first, "waited").is_empty(), "{first:#?}");
    one_at_a_time(&h, 2);
    h.finish();
}

/// Rule 4: the same property. The first lands; the second, whose turn comes after, is told what
/// the first made of it, and is never sent.
#[test]
fn edits_to_one_property_at_once_end_in_one_edit_and_one_conflict() {
    let h = slow_first_edit(400);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let shared = a.read();
    b.read();
    let ((first, _), (second, _)) = std::thread::scope(|s| {
        let set = json!({ "Transparency": 0.75 });
        let second = while_editing(s, &h, || b.edit(set, Some(&shared)));
        let first = a.edit(json!({ "Transparency": 0.25 }), Some(&shared));
        (first, second.join().unwrap())
    });
    let left = landed(&first);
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
        let h = slow_first_edit(400);
        let (a, b) = (Agent::new(&h), Agent::new(&h));
        a.read();
        if reads {
            b.read();
        }
        let ((first, _), (second, _)) = std::thread::scope(|s| {
            let set = json!({ "Transparency": 0.75 });
            let second = while_editing(s, &h, || b.edit(set, None));
            let first = a.edit(json!({ "Transparency": 0.25 }), None);
            (first, second.join().unwrap())
        });
        landed(&first);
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

/// Rule 1: an agent that looks doesn't wait for one that edits, even at the same instance.
#[test]
fn reads_dont_wait_for_an_edit() {
    let h = slow_first_edit(1500);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let ((edited, _), (seen, took)) = std::thread::scope(|s| {
        let reader = while_editing(s, &h, || {
            let started = Instant::now();
            (b.read_output(), started.elapsed())
        });
        (
            a.edit(json!({ "Transparency": 0.25 }), None),
            reader.join().unwrap(),
        )
    });
    assert!(took < Duration::from_secs(1), "it waited: {took:?}");
    // Studio had already applied the edit when B looked, so B knows that value and may change it.
    assert_eq!(seen["properties"]["Transparency"], json!(0.25));
    landed(&edited);
    landed(&b.edit(json!({ "Transparency": 0.5 }), None).0);
    one_at_a_time(&h, 2);
    h.finish();
}

/// Rule 4: first come, first served. Four edits arrive while the first runs, to properties of
/// their own, so all land; the revisions they leave are in the order they came.
#[test]
fn edits_run_in_the_order_they_came() {
    let h = slow_first_edit(900);
    let first = Agent::new(&h);
    first.read();
    let sets = [
        json!({ "Reflectance": 0.5 }),
        size(),
        json!({ "MaterialVariant": "Rust" }),
        json!({ "Color": { "type": "Color3", "r": 0, "g": 0, "b": 1 } }),
    ];
    let numbers: Vec<u64> = std::thread::scope(|s| {
        let h = &h;
        let waiting: Vec<_> = (0..)
            .zip(sets)
            .map(|(place, set)| {
                while_editing(s, h, move || {
                    let agent = Agent::new(h);
                    agent.read();
                    std::thread::sleep(Duration::from_millis(100 * place));
                    agent.edit(set, None).0
                })
            })
            .collect();
        let mut results = vec![first.edit(json!({ "Transparency": 0.5 }), None).0];
        results.extend(waiting.into_iter().map(|w| w.join().unwrap()));
        let number = |r: &OperationResult| {
            let revision = landed(r).to_string();
            revision.rsplit(':').next().unwrap().parse().unwrap()
        };
        results.iter().map(number).collect()
    });
    assert!(numbers.is_sorted(), "{numbers:?}");
    one_at_a_time(&h, 5);
    h.finish();
}

/// Rule 5: Studio hangs on the first edit while two more are in line. Only the first is left
/// uncertain. The others give up after a third of their time, on time, with nothing sent.
#[test]
fn a_hung_studio_leaves_one_edit_uncertain_and_the_rest_unsent() {
    let deadline = Duration::from_secs(3);
    let h = Harness::new("write_hang", &[("studio.set_properties", deadline)]);
    let agents = [Agent::new(&h), Agent::new(&h), Agent::new(&h)];
    agents[0].read();
    let (first, waited) = std::thread::scope(|s| {
        let waiting: Vec<_> = agents[1..]
            .iter()
            .map(|a| while_editing(s, &h, || a.edit(json!({ "Reflectance": 0.5 }), None)))
            .collect();
        let first = agents[0].edit(json!({ "Transparency": 0.5 }), None).0;
        let waited: Vec<_> = waiting.into_iter().map(|w| w.join().unwrap()).collect();
        (first, waited)
    });
    assert_eq!(first.changes[0].state, ChangeState::Unknown, "{first:#?}");
    for (result, took) in &waited {
        no_turn(result, ErrorCode::Timeout);
        let third = deadline / 3;
        assert!(*took >= third, "{took:?}");
        assert!(*took < third + Duration::from_millis(700), "{took:?}");
    }
    assert_eq!(h.log.count(TEMPLATE), 1);
    h.finish();
}

/// Rule 4: a dry run waits its turn too, so what it says is what the write would get. It still
/// calls nothing.
#[test]
fn a_dry_run_waits_its_turn_and_decides_on_what_is_there_then() {
    let h = slow_first_edit(400);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let shared = a.read();
    b.read();
    let ((first, _), (dry, _)) = std::thread::scope(|s| {
        let set = json!({ "Transparency": 0.75 });
        let dry = while_editing(s, &h, || b.edit_with(set, Some(&shared), true));
        let first = a.edit(json!({ "Transparency": 0.25 }), Some(&shared));
        (first, dry.join().unwrap())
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
    let h = slow_first_edit(900);
    let (a, b, c) = (Agent::new(&h), Agent::new(&h), Agent::new(&h));
    a.read();
    let probe =
        |agent: &Agent<'_>, input: Value| agent.run("studio.probe", json!({ "input": input }));
    let ((named, named_took), (plain, plain_took)) = std::thread::scope(|s| {
        let named = while_editing(s, &h, || probe(&b, json!({ "studio_id": STUDIO })));
        let plain = while_editing(s, &h, || probe(&c, json!({})));
        landed(&a.edit(json!({ "Transparency": 0.5 }), None).0);
        (named.join().unwrap(), plain.join().unwrap())
    });
    assert!(plain_took < Duration::from_millis(600), "{plain_took:?}");
    assert_eq!(plain.status, Status::Succeeded);
    assert!(named_took >= Duration::from_millis(600), "{named_took:?}");
    let studio = &named.output.as_ref().unwrap()["studio"];
    assert_eq!(
        studio["value"]["fixture_version"], "fixture-place/1",
        "{named:#?}"
    );
    let lines = h.log.lines();
    let at = |line: &str| lines.iter().rposition(|l| l == line).unwrap();
    assert!(at(ANSWERED) < at("tools/call execute_luau"), "{lines:#?}");
    h.finish();

    let deadlines = [
        ("studio.probe", Duration::from_secs(3)),
        ("studio.set_properties", Duration::from_secs(3)),
    ];
    let h = Harness::new("write_hang", &deadlines);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let (report, _) = std::thread::scope(|s| {
        let probe = while_editing(s, &h, || probe(&b, json!({ "studio_id": STUDIO })));
        a.edit(json!({ "Transparency": 0.5 }), None);
        probe.join().unwrap()
    });
    let output = report.output.as_ref().unwrap();
    assert_eq!(output["studio"]["error"]["code"], "timeout", "{report:#?}");
    assert_eq!(output["studio"]["error"]["details"]["reason"], "edit_turn");
    assert_eq!(output["instances"]["value"][0]["studio_id"], STUDIO);
    assert_eq!(output["operations"][1]["status"], "ready");
    h.finish();
}

/// Rule 5: once the daemon is stopping, an edit still in line is refused at once, and the one that
/// has the turn finishes.
#[test]
fn stopping_the_daemon_refuses_the_edits_still_in_line() {
    let h = slow_first_edit(1500);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    a.read();
    let ((first, _), (second, stopped_after)) = std::thread::scope(|s| {
        let second = while_editing(s, &h, || {
            let waiting = s.spawn(|| b.edit(json!({ "Reflectance": 0.5 }), None).0);
            std::thread::sleep(Duration::from_millis(300));
            assert!(!waiting.is_finished(), "in line");
            let asked = Instant::now();
            h.dispatcher.state().shutdown().request();
            (waiting.join().unwrap(), asked.elapsed())
        });
        let first = a.edit(json!({ "Transparency": 0.5 }), None);
        (first, second.join().unwrap())
    });
    no_turn(&second, ErrorCode::NotConnected);
    assert!(
        stopped_after < Duration::from_millis(500),
        "{stopped_after:?}"
    );
    landed(&first);
    one_at_a_time(&h, 1);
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
/// writes another file of the same project without waiting for it.
#[test]
fn script_writes_to_different_files_dont_wait_for_each_other() {
    const OTHER: &str = "scripts/ServerScriptService/Other.luau";
    let h = synced("normal,answer_late=1:script_read:1500", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let ((slow, _), (quick, took)) = std::thread::scope(|s| {
        let other = s.spawn(|| {
            logged(&h, "tools/call script_read", 1);
            b.write_script(OTHER, "return 1\n", None, 0)
        });
        let text = format!("-- A\n{LOGIC_SOURCE}");
        let slow = a.write_script(SCRIPT, &text, Some(LOGIC_SOURCE), 5);
        (slow, other.join().unwrap())
    });
    assert_eq!(quick.changes[0].state, ChangeState::Written, "{quick:#?}");
    assert_eq!(on_disk(&h, OTHER), "return 1\n");
    assert!(took < Duration::from_secs(1), "it waited: {took:?}");
    assert_eq!(slow.changes[0].state, ChangeState::Integrated, "{slow:#?}");
    h.finish();
}

/// Rule 9: the same file, by either spelling. The write that has the turn hangs on Studio; the
/// other gives up on time with nothing written, and may be sent again.
#[test]
fn a_script_write_whose_turn_doesnt_come_writes_nothing() {
    let deadlines = [("sync.write_script", Duration::from_secs(3))];
    let h = synced("normal,never_answer=1:script_read", &deadlines);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let spelled = if cfg!(any(windows, target_os = "macos")) {
        SCRIPT.to_uppercase().replace(".LUAU", ".luau")
    } else {
        SCRIPT.to_string()
    };
    let ((held, _), (refused, took)) = std::thread::scope(|s| {
        let refused = s.spawn(|| {
            logged(&h, "tools/call script_read", 1);
            b.write_script(&spelled, "-- B\n", Some(LOGIC_SOURCE), 0)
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
    assert!(took >= Duration::from_secs(1), "a third of 3 s: {took:?}");
    assert!(took < Duration::from_millis(1700), "{took:?}");
    assert_eq!(held.changes[0].state, ChangeState::Written, "{held:#?}");
    assert_eq!(on_disk(&h, SCRIPT), "-- A\n");
    h.finish();
}

/// Rule 10: agent A's text is on disk and waiting for the sync tool when agent B, which read it
/// there, writes its own. Studio only ever gets B's. A is told that the file moved on, not that a
/// person edited the script in Studio, and A's late answer doesn't hide what B's write reached.
#[test]
fn a_script_write_replaced_while_it_waits_says_the_file_moved_on() {
    let h = synced("normal,sync_delay_ms=700", &[]);
    let (a, b) = (Agent::new(&h), Agent::new(&h));
    let (mine, theirs) = (
        format!("-- A\n{LOGIC_SOURCE}"),
        format!("-- B\n{LOGIC_SOURCE}"),
    );
    let ((replaced, took), (last, _)) = std::thread::scope(|s| {
        let last = s.spawn(|| {
            while on_disk(&h, SCRIPT) != mine {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(100));
            b.write_script(SCRIPT, &theirs, Some(&mine), 10)
        });
        let replaced = a.write_script(SCRIPT, &mine, Some(LOGIC_SOURCE), 10);
        (replaced, last.join().unwrap())
    });
    assert_eq!(last.changes[0].state, ChangeState::Integrated, "{last:#?}");
    assert_eq!(replaced.status, Status::PartiallyApplied, "{replaced:#?}");
    assert_eq!(replaced.changes[0].state, ChangeState::Written);
    let report = ConflictReport::of_error(&replaced.errors[0]).unwrap();
    assert_eq!(report.reason, ConflictReason::FileChanged, "{report:#?}");
    assert_eq!(report.cause.as_deref(), Some("while_waiting"));
    assert_eq!(report.expected_revision, Some(revision_of(&mine)));
    assert_eq!(report.current_revision, Some(revision_of(&theirs)));
    assert_eq!(report.next.operation, NextOperation::SyncReadScript);
    assert!(
        !replaced.errors[0]
            .message
            .contains("edited the script in Studio")
    );
    assert!(took < Duration::from_secs(5), "no use waiting on: {took:?}");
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

// ----- The storm -----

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
        let revision = number(&json!(landed(&result)));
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
/// once. Then every edit is replayed in the order of its revision. Returns how many edits landed
/// and how many were refused.
fn storm(seed: u64) -> (usize, usize) {
    const AGENTS: usize = 4;
    const STEPS: usize = 12;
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
    let lines = h.log.lines();
    let marks: Vec<&String> = lines
        .iter()
        .filter(|l| [TEMPLATE, ANSWERED].contains(&l.as_str()))
        .collect();
    assert_eq!(marks.len(), 2 * edits.len(), "seed {seed}: each sent once");
    let in_turn = |pair: &[&String]| pair[0] == TEMPLATE && pair[1] == ANSWERED;
    assert!(marks.chunks(2).all(in_turn), "seed {seed}: two overlapped");
    h.finish();
    (edits.len(), refused)
}

/// Rules 1, 3, 4 and 7 under load: four agents read and edit one instance at random, all at once,
/// none ever naming a revision.
///
/// - No edit replaces a value its agent hadn't seen, unless it had been told that it changed.
/// - Every read shows the instance as it was at the revision it gives, or with the edit then
///   running: never half of one and half of another, never an old value under a new revision.
/// - Every edit that lands is sent once, no two at a time, and the last ones are what is there.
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
    assert!(done.iter().any(|(_, refused)| *refused > 0), "{done:?}");
}
