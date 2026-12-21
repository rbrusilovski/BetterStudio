//! What each agent is told, and what its edits are checked against, when several work on one
//! instance (decision 0014 rules 3 and 6 to 8). Two agents are two [`AgentRevisions`] here; core
//! keeps one per session.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::agent::AgentRevisions;
use betterstudio_adapter_studio::luau::PropertyValue;
use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_adapter_studio::write::ConflictScope;
use betterstudio_adapter_studio::{
    ReadOutput, ReadRequest, SetPropertiesRequest, StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{ConflictReason, ConflictReport, ErrorCode, Revision, Status};
use serde_json::{Value, json};

use crate::support::{LogDir, STUDIO, adapter, world_config};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
const LUAU_WRITE: &str = "luau set_properties";
const INSPECT: &str = "tools/call inspect_instance";

fn key() -> InstanceKey {
    InstanceKey::UniqueId(ROUND_TRIP_ID.into())
}

async fn read(a: &StudioAdapter, agent: &AgentRevisions) -> ReadOutput {
    read_at(a, agent, ROUND_TRIP).await
}

async fn read_at(a: &StudioAdapter, agent: &AgentRevisions, path: &str) -> ReadOutput {
    let request = ReadRequest {
        studio_id: STUDIO.into(),
        path: path.into(),
        properties: None,
        since_revision: None,
    };
    a.read_for(&request, agent).await.expect("the read works").0
}

fn edit(property: &str, value: PropertyValue) -> SetPropertiesRequest {
    SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: BTreeMap::from([(property.to_string(), value)]),
        conflict_scope: None,
    }
}

fn transparency(t: f64) -> SetPropertiesRequest {
    edit("Transparency", PropertyValue::Number(t))
}

fn material(text: &str) -> SetPropertiesRequest {
    edit("MaterialVariant", PropertyValue::String(text.into()))
}

/// An edit that arrives and runs at once.
async fn write(
    a: &StudioAdapter,
    agent: &AgentRevisions,
    request: &SetPropertiesRequest,
    expected: Option<&Revision>,
) -> WriteOutcome {
    let arrival = a.arrive(STUDIO, ROUND_TRIP, agent);
    a.set_properties_for(request, expected, &arrival, false)
        .await
}

fn landed(outcome: &WriteOutcome) -> Revision {
    assert_eq!(outcome.status(), Status::Succeeded, "{outcome:#?}");
    outcome.revision_after.clone().expect("a new revision")
}

fn conflict(outcome: &WriteOutcome) -> ConflictReport {
    assert_eq!(outcome.status(), Status::Failed, "{outcome:#?}");
    assert_eq!(outcome.errors[0].code, ErrorCode::StaleRevision);
    ConflictReport::of_error(&outcome.errors[0]).expect("a conflict report")
}

/// Waits until the fake has got `n` `inspect_instance` calls.
async fn inspects(log: &LogDir, n: usize) {
    let until = Instant::now() + Duration::from_secs(5);
    while log.count(INSPECT) < n {
        assert!(Instant::now() < until, "{:?}", log.lines());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn history(a: &StudioAdapter) -> Vec<Revision> {
    a.revisions().history(STUDIO, &key())
}

#[tokio::test]
async fn agents_a_read_overtaken_by_a_write_looks_again() {
    // Rule 3: agent A's inspect sees Transparency 0 and is answered 0.8 s late. Meanwhile agent B
    // sets it to 0.5, and that is recorded. What A saw is now older than what is recorded: taken
    // as it is, it would look like someone set Transparency back. A looks again.
    let log = LogDir::new();
    let a = adapter("normal,answer_late=2:inspect_instance:800", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let first = read(&a, &two).await.revision;
    let edit = async {
        inspects(&log, 2).await;
        landed(&write(&a, &two, &transparency(0.5), None).await)
    };
    let (seen, edited) = tokio::join!(read(&a, &one), edit);
    assert_eq!(seen.properties["Transparency"], json!(0.5));
    assert_eq!(seen.revision, edited);
    assert_eq!(
        history(&a),
        [first, edited],
        "no revision for the old value"
    );
    assert_eq!(
        log.count(INSPECT),
        5,
        "read, late, write's two, looked again"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_read_overtaken_every_time_answers_with_what_was_recorded_last() {
    // Rule 3: three looks, each overtaken by another edit. The read doesn't go on for ever: it
    // answers with what the last edit left, at its revision.
    let log = LogDir::new();
    let late = [2, 5, 8].map(|n| format!("answer_late={n}:inspect_instance:400"));
    let a = adapter(&format!("normal,{}", late.join(",")), &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &two).await;
    let edits = async {
        let mut last = None;
        for (n, t) in [(2, 0.25), (5, 0.5), (8, 0.75)] {
            inspects(&log, n).await;
            last = Some(landed(&write(&a, &two, &transparency(t), None).await));
        }
        last.unwrap()
    };
    let (seen, last) = tokio::join!(read(&a, &one), edits);
    assert_eq!(seen.properties["Transparency"], json!(0.75));
    assert_eq!(seen.revision, last);
    assert_eq!(history(&a).len(), 4, "the first read and three edits");
    assert_eq!(log.count(INSPECT), 10, "never a fourth look");
    a.shutdown().await;
}

fn changed(output: &ReadOutput) -> Vec<(&str, Option<&Value>, Option<&Value>)> {
    output
        .changed_properties
        .iter()
        .flatten()
        .map(|p| (p.property.as_str(), p.before.as_ref(), p.after.as_ref()))
        .collect()
}

#[tokio::test]
async fn agents_a_read_says_what_changed_since_this_agent_last_saw_it() {
    // Rule 8: both agents read Color; a person changes it; agent B's read sees that and records
    // it. Agent A's next read finds what is already recorded, but it is news to A.
    let log = LogDir::new();
    let scenario = format!("normal,person_edit_at=3:{ROUND_TRIP}:Color=1;0;0");
    let a = adapter(&scenario, &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let then = read(&a, &one).await;
    assert!(!then.changed_since_last_read);
    assert!(!read(&a, &two).await.changed_since_last_read);
    let news = read(&a, &two).await;
    assert!(news.changed_since_last_read);

    let seen = read(&a, &one).await;
    assert_eq!(seen.revision, news.revision, "nothing new to record");
    assert!(seen.changed_since_last_read, "A last saw another Color");
    assert_eq!(
        changed(&seen),
        [(
            "Color",
            Some(&then.properties["Color"]),
            Some(&json!("1, 0, 0"))
        )]
    );
    let again = read(&a, &one).await;
    assert!(!again.changed_since_last_read, "and now A has seen it");
    assert!(changed(&again).is_empty());
    // An agent's own edit is no news to it, and is to the other.
    landed(&write(&a, &one, &transparency(0.5), None).await);
    assert!(!read(&a, &one).await.changed_since_last_read);
    assert_eq!(changed(&read(&a, &two).await)[0].0, "Transparency");
    // An agent that never saw it has nothing to compare with.
    let first = read(&a, &AgentRevisions::new()).await;
    assert!(!first.changed_since_last_read);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_read_says_so_when_it_cant_tell_what_changed() {
    // Rule 8: 16 edits later the history no longer holds what agent A last saw. It has changed,
    // and what changed can't be listed.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    for n in 1..=16 {
        landed(&write(&a, &two, &transparency(f64::from(n) / 32.0), None).await);
    }
    let seen = read(&a, &one).await;
    assert!(seen.changed_since_last_read);
    assert!(seen.since_revision_unknown);
    assert_eq!(seen.changed_properties, None);
    let again = read(&a, &one).await;
    assert!(!again.changed_since_last_read && !again.since_revision_unknown);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_read_after_a_conflict_says_that_something_changed() {
    // Rule 8: agents A and B read Transparency 0, then a person sets it to 0.5. A's edit meets that,
    // and the conflict drops the baseline (0007 rule 9), and the history with it. So neither
    // agent's next read can say what changed, but both say that something did.
    let log = LogDir::new();
    let scenario = format!("normal,person_edit_at=3:{ROUND_TRIP}:Transparency=0.5");
    let a = adapter(&scenario, &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    let report = conflict(&write(&a, &one, &transparency(0.75), None).await);
    assert_eq!(report.reason, ConflictReason::ValuesChanged);
    for agent in [&one, &two] {
        let seen = read(&a, agent).await;
        assert_eq!(seen.properties["Transparency"], json!(0.5));
        assert!(seen.changed_since_last_read);
        assert!(seen.since_revision_unknown);
        assert_eq!(seen.changed_properties, None);
        let again = read(&a, agent).await;
        assert!(!again.changed_since_last_read && !again.since_revision_unknown);
    }
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_new_agents_first_read_compares_with_what_is_recorded() {
    // Rule 8, last sentence: an agent that was given nothing hears what changed since anybody's
    // last read, as 0011 rule 11 says: here a person's new Color.
    let log = LogDir::new();
    let scenario = format!("normal,person_edit_at=2:{ROUND_TRIP}:Color=1;0;0");
    let a = adapter(&scenario, &log);
    read(&a, &AgentRevisions::new()).await;
    let first = read(&a, &AgentRevisions::new()).await;
    assert!(first.changed_since_last_read);
    assert_eq!(changed(&first)[0].0, "Color");
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_write_without_expected_revision_stops_at_another_agents_change() {
    // Rule 7: agents A and B read Transparency 0; B sets it to 0.25; A, which never heard, sets it
    // to 0.75 and names no revision. Checked against the daemon's baseline this overwrote B's
    // change without a word. It is a conflict, with the value A saw and the value there now.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let first = read(&a, &one).await.revision;
    read(&a, &two).await;
    let theirs = landed(&write(&a, &two, &transparency(0.25), None).await);

    for request in [
        transparency(0.75),
        // Whatever the scope: nothing changed "since I looked" is what `instance` asks for.
        SetPropertiesRequest {
            conflict_scope: Some(ConflictScope::Instance),
            ..material("Rust")
        },
    ] {
        let report = conflict(&write(&a, &one, &request, None).await);
        assert_eq!(report.reason, ConflictReason::RevisionMoved);
        assert_eq!(report.expected_revision.as_ref(), Some(&first));
        assert_eq!(report.current_revision.as_ref(), Some(&theirs));
        if request.conflict_scope.is_none() {
            assert_eq!(report.cause.as_deref(), Some("properties_changed"));
            let p = &report.properties[0];
            assert_eq!(p.property, "Transparency");
            assert_eq!(p.baseline, Some(json!(0)));
            assert_eq!(p.live, Some(json!(0.25)));
        }
    }
    assert_eq!(log.count(LUAU_WRITE), 1, "A's was never sent");
    // Told what is there now, A can go on.
    let now = read(&a, &one).await;
    assert_eq!(now.properties["Transparency"], json!(0.25));
    landed(&write(&a, &one, &transparency(0.75), None).await);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_write_without_expected_revision_goes_ahead_past_an_unrelated_change() {
    // Rule 7, with 0011 rule 6's per-property check: B changed something A doesn't write. A's edit
    // lands, and a warning names what changed. Nothing is echoed that A never sent.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    landed(&write(&a, &two, &material("Rust"), None).await);
    let mine = write(&a, &one, &transparency(0.75), None).await;
    landed(&mine);
    assert_eq!(mine.output.rebased_from, None);
    let named = |w: &&betterstudio_protocol::Warning| w.message.contains("MaterialVariant");
    assert_eq!(mine.warnings.iter().filter(named).count(), 1, "{mine:#?}");
    // A's own edits never conflict with A.
    landed(&write(&a, &one, &transparency(0.5), None).await);
    assert_eq!(log.count(LUAU_WRITE), 3);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_change_that_was_taken_back_is_no_news() {
    // Rules 7 and 8: B sets Transparency and puts it back. The instance is at a newer revision,
    // but nothing differs from what A last saw, so A's read and A's edit say nothing about it. An
    // agent that names its old revision is still told that it was old (0011 rule 8).
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let first = read(&a, &one).await.revision;
    read(&a, &two).await;
    for t in [0.25, 0.0] {
        landed(&write(&a, &two, &transparency(t), None).await);
    }
    let quiet = write(&a, &one, &transparency(0.0), None).await;
    landed(&quiet);
    assert!(quiet.warnings.is_empty(), "{quiet:#?}");
    assert!(!read(&a, &one).await.changed_since_last_read);
    let named = write(&a, &one, &transparency(0.0), Some(&first)).await;
    assert_eq!(named.output.rebased_from, Some(first));
    assert_eq!(named.warnings.len(), 1, "{named:#?}");
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_named_expected_revision_wins() {
    // Rule 7: A read an old revision, then learned the current one another way (a conflict report,
    // a person) and names it. The request's word counts, not what A was last given.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let first = read(&a, &one).await.revision;
    read(&a, &two).await;
    let theirs = landed(&write(&a, &two, &transparency(0.25), None).await);
    landed(&write(&a, &one, &transparency(0.75), Some(&theirs)).await);
    // And the other way round: B was last given its own revision, but names the first.
    let report = conflict(&write(&a, &two, &transparency(0.5), Some(&first)).await);
    assert_eq!(report.expected_revision.as_ref(), Some(&first));
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_agent_given_nothing_is_checked_from_when_its_write_arrived() {
    // Rule 7, for an agent whose session never read the instance (a CLI command): its write
    // arrives, and before its turn another agent's lands. Same property: refused, as today's
    // `write_in_flight` refusal did. Another property: goes ahead.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let two = AgentRevisions::new();
    read(&a, &two).await;
    for (request, refused) in [(transparency(0.75), true), (material("Rust"), false)] {
        let nobody = AgentRevisions::new();
        let arrival = a.arrive(STUDIO, ROUND_TRIP, &nobody);
        let t = if refused { 0.25 } else { 0.5 };
        landed(&write(&a, &two, &transparency(t), None).await);
        let mine = a.set_properties_for(&request, None, &arrival, false).await;
        if refused {
            assert_eq!(
                conflict(&mine).cause.as_deref(),
                Some("properties_changed"),
                "{mine:#?}"
            );
        } else {
            landed(&mine);
        }
    }
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_write_to_an_instance_someone_replaced_is_refused() {
    // Rule 7: A read the part at the path. It is deleted and made again, and B reads the new one.
    // A's edit, which names no revision, was meant for the old one: refused, and nothing B relies
    // on is dropped.
    let log = LogDir::new();
    let a = adapter("write_recreated", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let old = read(&a, &one).await;
    let new = read(&a, &two).await;
    assert_ne!(old.unique_id, new.unique_id);
    let report = conflict(&write(&a, &one, &transparency(0.75), None).await);
    assert_eq!(report.reason, ConflictReason::InstanceReplaced);
    assert_eq!(report.cause.as_deref(), Some("unique_id_changed"));
    assert_eq!(log.count(LUAU_WRITE), 0);
    landed(&write(&a, &two, &transparency(0.25), None).await);
    // A's next read is of an instance A never saw: nothing to compare with.
    let seen = read(&a, &one).await;
    assert_eq!(seen.unique_id, new.unique_id);
    assert!(!seen.changed_since_last_read);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_instance_that_was_made_again_can_be_edited() {
    // Decision 0011 rule 3: a part is deleted and made again between one agent's two reads. The
    // agent has read the new one, so its edits go there, with and without a revision. The old one,
    // read at the same path, is forgotten: while it was kept, it was found instead in about every
    // other run, and the agent's edits were refused for good. Hence the repeats.
    for _ in 0..12 {
        let log = LogDir::new();
        let a = adapter("write_recreated", &log);
        let one = AgentRevisions::new();
        let old = read(&a, &one).await;
        let new = read(&a, &one).await;
        assert_ne!(old.unique_id, new.unique_id);
        assert!(!new.changed_since_last_read, "another instance");
        let after = landed(&write(&a, &one, &transparency(0.25), None).await);
        landed(&write(&a, &one, &transparency(0.5), Some(&after)).await);
        assert_eq!(a.revisions().len(), 1, "the old one is forgotten");
        a.shutdown().await;
    }
}

#[tokio::test]
async fn agents_an_instance_that_moved_can_be_edited_where_it_is_now() {
    // A part is renamed and nothing else about it changes. A read at its new path finds the same
    // instance (0007 rule 8) with the same values, so its revision stays, and edits there go
    // through: BetterStudio knows an instance by where it was last found.
    const RENAMED: &str = "Workspace.FixtureLab.Renamed";
    let log = LogDir::new();
    let a = StudioAdapter::new(world_config("normal", &log, Duration::from_secs(5)));
    let one = AgentRevisions::new();
    let before = read(&a, &one).await;
    // The fake keeps its world in a file, so the rename is made there while no server runs.
    betterstudio_adapter_studio::test_support::kill_server(&a).await;
    let saved = std::fs::read_to_string(log.state()).unwrap();
    let mut saved: Value = serde_json::from_str(&saved).unwrap();
    let world = saved["world"].as_object_mut().unwrap();
    let part = world.remove(ROUND_TRIP).unwrap();
    world.insert(RENAMED.into(), part);
    std::fs::write(log.state(), saved.to_string()).unwrap();

    let now = read_at(&a, &one, RENAMED).await;
    assert_eq!(now.unique_id, before.unique_id);
    assert_eq!(now.revision, before.revision);
    let request = SetPropertiesRequest {
        path: RENAMED.into(),
        ..transparency(0.25)
    };
    let arrival = a.arrive(STUDIO, RENAMED, &one);
    let edited = a.set_properties_for(&request, None, &arrival, false).await;
    landed(&edited);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_edit_of_an_instance_nobody_had_read_is_refused_at_its_turn() {
    // Rule 7: agent A's edit arrives before anybody has read the part, so nothing says what A
    // expects there. While it waits in line, agent B reads the part. A knows no more than before:
    // `no_baseline`, as without the wait. An edit that names a revision says what it expects.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let arrival = a.arrive(STUDIO, ROUND_TRIP, &one);
    let theirs = read(&a, &two).await.revision;
    let edit = transparency(0.75);
    let report = conflict(&a.set_properties_for(&edit, None, &arrival, false).await);
    assert_eq!(report.reason, ConflictReason::NoBaseline);
    assert_eq!(log.count(LUAU_WRITE), 0);
    let named = a.set_properties_for(&edit, Some(&theirs), &arrival, false);
    landed(&named.await);
    a.shutdown().await;
}
