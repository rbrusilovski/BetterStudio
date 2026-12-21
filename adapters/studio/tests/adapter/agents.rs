//! What each agent is told, and what its edits are checked against, when several work on one
//! instance (decision 0014 rules 3 and 6 to 8). Two agents are two [`AgentRevisions`] here; core
//! keeps one per session.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::agent::AgentRevisions;
use betterstudio_adapter_studio::luau::{PropertyValue, TypedValue};
use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_adapter_studio::write::ConflictScope;
use betterstudio_adapter_studio::{
    ReadOutput, ReadRequest, SetPropertiesRequest, StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, ErrorCode, Revision, Status,
};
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

/// Waits until the fake has logged `line` `n` times.
async fn logged(log: &LogDir, line: &str, n: usize) {
    let until = Instant::now() + Duration::from_secs(10);
    while log.count(line) < n {
        assert!(Instant::now() < until, "{line}: {:?}", log.lines());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Waits until the fake has got `n` `inspect_instance` calls.
async fn inspects(log: &LogDir, n: usize) {
    logged(log, INSPECT, n).await;
}

fn history(a: &StudioAdapter) -> Vec<Revision> {
    a.revisions().history(STUDIO, &key())
}

#[tokio::test]
async fn agents_one_that_starts_over_reads_first() {
    // Rule 11: an agent whose session was replaced had read things that this session doesn't know
    // of. An edit that names no revision, of an instance it hasn't read since, is refused, even
    // though another agent has read it. One that names a revision is checked from that, as ever.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let current = read(&a, &AgentRevisions::new()).await.revision;
    let one = AgentRevisions::new();
    one.start_over();
    let refused = write(&a, &one, &transparency(0.5), None).await;
    assert_eq!(conflict(&refused).reason, ConflictReason::NoBaseline);
    landed(&write(&a, &one, &transparency(0.5), Some(&current)).await);
    // That edit told it the instance's revision.
    landed(&write(&a, &one, &transparency(0.75), None).await);

    // Its first read says that it can't tell what changed, whatever properties it asks for: the
    // agent may have seen others before. That is said once.
    let three = AgentRevisions::new();
    three.start_over();
    let request = ReadRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: Some(vec!["Reflectance".into()]),
        since_revision: None,
    };
    for unknown in [true, false] {
        let seen = a
            .read_for(&request, &three)
            .await
            .expect("the read works")
            .0;
        assert_eq!(seen.changed_since_last_read, unknown, "{seen:?}");
        assert_eq!(seen.since_revision_unknown, unknown);
        assert!(changed(&seen).is_empty());
    }
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_read_overtaken_by_a_write_looks_again() {
    // Rule 3: agent A's inspect sees Transparency 0, and its answer is late. Meanwhile agent B sets
    // it to 0.5, and that is recorded. What A saw is now older than what is recorded: taken as it
    // is, it would look like someone set Transparency back. A looks again.
    let log = LogDir::new();
    let a = adapter("normal,answer_late=2:inspect_instance:cue", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let first = read(&a, &two).await.revision;
    let edit = async {
        inspects(&log, 2).await;
        let edited = landed(&write(&a, &two, &transparency(0.5), None).await);
        log.cue();
        edited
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
    let late = [2, 5, 8].map(|n| format!("answer_late={n}:inspect_instance:cue"));
    let a = adapter(&format!("normal,{}", late.join(",")), &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &two).await;
    let edits = async {
        let mut last = None;
        for (n, t) in [(2, 0.25), (5, 0.5), (8, 0.75)] {
            inspects(&log, n).await;
            last = Some(landed(&write(&a, &two, &transparency(t), None).await));
            log.cue();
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
    // Rule 8: agents A and B read Transparency 0, then a person sets it to 0.5. A's edit meets
    // that, and the conflict drops the baseline (0007 rule 9), and the history with it. So neither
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

#[tokio::test]
async fn agents_an_edits_readback_that_a_read_overtook_is_made_again() {
    // Rule 3, for an edit: A's edit lands, and its readback (the 4th inspect) sees the old Color.
    // Before that answer arrives, a person changes Color and agent B's read records it. The
    // readback is the older of the two: recorded over B's read, it would look like someone had
    // changed Color back, and B's edit of Color would be refused with a value Studio doesn't have.
    let log = LogDir::new();
    let scenario = format!(
        "normal,answer_late=4:inspect_instance:cue,person_edit_at=5:{ROUND_TRIP}:Color=1;0;0"
    );
    let a = adapter(&scenario, &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    let edit = transparency(0.5);
    let beside = async {
        inspects(&log, 4).await;
        let seen = read(&a, &two).await;
        log.cue();
        seen
    };
    let (edited, seen) = tokio::join!(write(&a, &one, &edit, None), beside);
    assert_eq!(changed(&seen)[0].0, "Color");
    assert_eq!(log.count(INSPECT), 6, "A looked again");
    let after = landed(&edited);
    let kept = a.revisions().current(STUDIO, &key()).unwrap().clone();
    assert_eq!(kept.revision, after);
    assert_eq!(kept.baseline["Color"], json!("1, 0, 0"), "as B saw it");
    assert_eq!(kept.baseline["Transparency"], json!(0.5));
    let recolour = PropertyValue::Typed(TypedValue::Color3 {
        r: 0.0,
        g: 0.0,
        b: 1.0,
    });
    landed(&write(&a, &two, &super::agents::edit("Color", recolour), None).await);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_edit_whose_readbacks_are_all_overtaken_records_only_what_it_wrote() {
    // Rule 3, for an edit: each of its three readbacks is overtaken by a read of agent B's that
    // finds another Color. The edit looks no further. It landed and gets its revision, and the
    // Color recorded stays the one B saw last.
    let log = LogDir::new();
    let late = [4, 6, 8].map(|n| format!("answer_late={n}:inspect_instance:cue"));
    let colours = [(5, "1;0;0"), (7, "0;1;0"), (9, "0;0;1")]
        .map(|(n, c)| format!("person_edit_at={n}:{ROUND_TRIP}:Color={c}"));
    let scenario = format!("normal,{},{}", late.join(","), colours.join(","));
    let a = adapter(&scenario, &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    let edit = transparency(0.5);
    let beside = async {
        for n in [4, 6, 8] {
            inspects(&log, n).await;
            read(&a, &two).await;
            log.cue();
        }
    };
    let (edited, ()) = tokio::join!(write(&a, &one, &edit, None), beside);
    let after = landed(&edited);
    let kept = a.revisions().current(STUDIO, &key()).unwrap().clone();
    assert_eq!(kept.revision, after);
    assert_eq!(kept.baseline["Color"], json!("0, 0, 1"), "as B saw it last");
    assert_eq!(kept.baseline["Transparency"], json!(0.5));
    assert_eq!(log.count(INSPECT), 9, "never a fourth look");
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_cut_off_edits_readback_that_a_read_overtook_isnt_recorded() {
    // Rule 3, for a recovery (0010 rule 12): A's edit lands, but its answer never comes. A's
    // readback, on a new server, finds it there, and is answered late. Meanwhile a person changes
    // Color, and agent B's read records that, which settles A's edit too. A's readback is the older
    // of the two: A hears that its edit landed, without a revision, and what B saw stays.
    use betterstudio_adapter_studio::connection::deadline;
    let log = LogDir::new();
    // Each server counts from 1: only the new one gets as far as a third inspect.
    let scenario = format!(
        "write_applies_then_hangs,restart_same_id,answer_late=1:inspect_instance:cue,\
         person_edit_at=3:{ROUND_TRIP}:Color=1;0;0"
    );
    let mut config = world_config(&scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    config.recovery_budget = Duration::from_secs(4);
    let a = StudioAdapter::new(config);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    log.cue();
    read(&a, &one).await;
    log.take_cues_back();
    let edit = transparency(0.5);
    let end = Instant::now() + Duration::from_secs(6);
    let beside = async {
        inspects(&log, 3).await;
        assert!(read(&a, &two).await.settled.is_some(), "A's edit landed");
        let seen = read(&a, &two).await;
        log.cue();
        seen
    };
    let (cut, seen) = tokio::join!(deadline::within(end, write(&a, &one, &edit, None)), beside);
    assert_eq!(changed(&seen)[0].0, "Color");
    assert_eq!(cut.changes[0].state, ChangeState::Verified, "{cut:#?}");
    assert_eq!(cut.revision_after, None, "{cut:#?}");
    assert_eq!(cut.warnings.len(), 1, "it says to read again: {cut:#?}");
    let kept = a.revisions().current(STUDIO, &key()).unwrap().clone();
    assert_eq!(kept.revision, seen.revision);
    assert_eq!(kept.baseline["Color"], json!("1, 0, 0"), "as B saw it");
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_conflict_the_template_finds_keeps_what_a_read_recorded_since() {
    // Rule 3, for an edit: A's template is out when a person changes Transparency and agent B's
    // read records it. Then Studio gets to the template, which finds the change: A is refused. What
    // B has just read is newer than what A was refused for, so it stays, and B can edit.
    let log = LogDir::new();
    let scenario = format!(
        "normal,work_late=1:execute_luau:cue,person_edit_at=4:{ROUND_TRIP}:Transparency=0.5"
    );
    let a = adapter(&scenario, &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    let edit = transparency(0.75);
    let beside = async {
        logged(&log, "tools/call execute_luau", 1).await;
        let seen = read(&a, &two).await;
        log.cue();
        seen
    };
    let (refused, seen) = tokio::join!(write(&a, &one, &edit, None), beside);
    assert_eq!(seen.properties["Transparency"], json!(0.5));
    let report = conflict(&refused);
    assert_eq!(report.reason, ConflictReason::ValuesChanged);
    assert_eq!(report.current_revision.as_ref(), Some(&seen.revision));
    landed(&write(&a, &two, &transparency(0.25), None).await);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_look_from_before_an_edit_doesnt_say_what_became_of_it() {
    // Rule 3, for settling (0010 rule 10): a person sets Transparency to 0.5 for a moment, and
    // agent B's read sees that. Its second call is answered late. Meanwhile A sends the same 0.5,
    // which Studio doesn't get to before A runs out of time. B's look began before A's edit was cut
    // off, so that it saw 0.5 doesn't mean A's edit landed. B looks again, on a new server, and
    // finds the old value, too soon after to settle anything.
    //
    // The same when everything known of the Studio was dropped meanwhile (the 15th call says that
    // no Studio is connected): then nothing tells B's look that it was overtaken, and A's edit
    // waits on the lost list for a read to settle it.
    for dropped in [false, true] {
        a_look_from_before_an_edit(dropped).await;
    }
}

async fn a_look_from_before_an_edit(dropped: bool) {
    use betterstudio_adapter_studio::connection::deadline;
    let log = LogDir::new();
    // The 6th and 7th inspect, so that the new server, which counts from 1, never gets there.
    let mut scenario = format!(
        "normal,person_edit_at=6:{ROUND_TRIP}:Transparency=0.5,\
         person_edit_at=7:{ROUND_TRIP}:Transparency=0,\
         answer_late=6:search_game_tree:cue,work_late=1:execute_luau:cue"
    );
    if dropped {
        scenario.push_str(",no_studio_connected_on_call=15");
    }
    let mut config = world_config(&scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    config.recovery_budget = Duration::from_secs(1);
    let a = StudioAdapter::new(config);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    for _ in 0..5 {
        read(&a, &one).await;
    }
    let edit = transparency(0.5);
    let request = ReadRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: None,
        since_revision: None,
    };
    let beside = async {
        logged(&log, "tools/call search_game_tree", 6).await;
        let end = Instant::now() + Duration::from_secs(3);
        let gone = async {
            if dropped {
                logged(&log, "tools/call execute_luau", 1).await;
                a.read_for(&request, &one).await.unwrap_err();
            }
        };
        let write = deadline::within(end, write(&a, &one, &edit, None));
        let (cut, ()) = tokio::join!(write, gone);
        log.cue();
        cut
    };
    let (seen, cut) = tokio::join!(a.read_for(&request, &two), beside);
    assert_eq!(cut.changes[0].state, ChangeState::Unknown, "{cut:#?}");
    let (seen, warnings) = seen.expect("the read works");
    assert!(seen.settled.is_none(), "{:?}", seen.settled);
    if !dropped {
        assert_eq!(seen.properties["Transparency"].as_f64(), Some(0.0));
    }
    assert_eq!(warnings.len(), 1, "still in doubt: {warnings:?}");
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_look_at_a_part_that_was_made_again_doesnt_bring_the_old_one_back() {
    // Rule 3: agent A's look finds a part and is answered late. Meanwhile the part is deleted and
    // made again, and agent B reads the new one at that path. A's look is the older of the two:
    // recorded, it would make BetterStudio forget the part that is there.
    let log = LogDir::new();
    let a = adapter("write_recreated,answer_late=1:inspect_instance:cue", &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let beside = async {
        inspects(&log, 1).await;
        let new = read(&a, &two).await;
        log.cue();
        new
    };
    let (seen, new) = tokio::join!(read(&a, &one), beside);
    assert_eq!(seen.unique_id, new.unique_id, "A looked again");
    assert_eq!(seen.revision, new.revision);
    landed(&write(&a, &two, &transparency(0.5), None).await);
    assert_eq!(a.revisions().len(), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_a_look_that_saw_a_value_taken_back_since_looks_again() {
    // Rule 3: a person tries another Transparency while agent A looks, and takes it back. Agent B's
    // later look finds what is recorded already. A's is the older one all the same: recorded, it
    // would be a change that isn't there any more, and B's next edit would be refused for it.
    let log = LogDir::new();
    let scenario = format!(
        "normal,answer_late=2:inspect_instance:cue,person_edit_at=2:{ROUND_TRIP}:Transparency=0.7,\
         person_edit_at=3:{ROUND_TRIP}:Transparency=0"
    );
    let a = adapter(&scenario, &log);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    let first = read(&a, &two).await.revision;
    let beside = async {
        inspects(&log, 2).await;
        read(&a, &two).await;
        log.cue();
    };
    let (seen, ()) = tokio::join!(read(&a, &one), beside);
    assert_eq!(seen.properties["Transparency"].as_f64(), Some(0.0));
    assert_eq!(history(&a), [first], "no revision for the other value");
    assert_eq!(log.count(INSPECT), 4, "A looked again");
    landed(&write(&a, &two, &transparency(0.5), None).await);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_edits_readback_whose_server_goes_away_is_made_again() {
    // Rule 2: calls share the server, so another agent's call can take it down under an edit's
    // readback, too. The edit looks once more, on a new one, and is verified after all.
    let log = LogDir::new();
    // Calls 1 and 2: the read. 3: the edit's check. 4: its template. 5: its readback.
    let config = world_config("normal,die_on_call=5", &log, Duration::from_secs(5));
    let a = StudioAdapter::new(config);
    let one = AgentRevisions::new();
    read(&a, &one).await;
    let edited = write(&a, &one, &transparency(0.5), None).await;
    landed(&edited);
    assert_eq!(edited.changes[0].state, ChangeState::Verified);
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_edit_whose_readback_is_lost_leaves_what_a_read_found_since() {
    // Rule 3, for an edit: A's edit lands, and its readback never comes. Meanwhile a person sets the
    // same property again, and agent B's read records that. What A wrote is older. A's result has no
    // revision and says to read; recorded, it would be a value that Studio doesn't have.
    use betterstudio_adapter_studio::connection::deadline;
    let log = LogDir::new();
    let scenario = format!(
        "normal,never_answer=4:inspect_instance,person_edit_at=5:{ROUND_TRIP}:Transparency=0.9"
    );
    let mut config = world_config(&scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    config.recovery_budget = Duration::from_secs(1);
    let a = StudioAdapter::new(config);
    let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
    read(&a, &one).await;
    read(&a, &two).await;
    let edit = transparency(0.5);
    let end = Instant::now() + Duration::from_secs(3);
    let beside = async {
        inspects(&log, 4).await;
        read(&a, &two).await
    };
    let (edited, seen) = tokio::join!(deadline::within(end, write(&a, &one, &edit, None)), beside);
    assert_eq!(seen.properties["Transparency"], json!(0.9));
    assert_eq!(edited.changes[0].state, ChangeState::Synced, "{edited:#?}");
    assert_eq!(edited.revision_after, None, "{edited:#?}");
    let kept = a.revisions().current(STUDIO, &key()).unwrap().clone();
    assert_eq!(kept.revision, seen.revision);
    assert_eq!(kept.baseline["Transparency"], json!(0.9), "as B saw it");
    // A hasn't seen 0.9, so an edit that names no revision stops there.
    let report = conflict(&write(&a, &one, &transparency(0.25), None).await);
    assert_eq!(report.properties[0].live, Some(json!(0.9)));
    a.shutdown().await;
}

#[tokio::test]
async fn agents_an_edit_of_a_part_that_moved_forgets_nothing_that_was_read_since() {
    // Rule 3, for an edit: a person renames the part while A's edit looks at it, or while its
    // template is on its way, and agent B reads it under its new name. Then nothing is found at the
    // old path. What B has read is newer than that, so it stays, and B can edit.
    const RENAMED: &str = "Workspace.FixtureLab.Renamed";
    for (late, sent, cause) in [
        ("2:inspect_instance", INSPECT, "instance_gone"),
        ("1:execute_luau", "tools/call execute_luau", "not_found"),
    ] {
        let log = LogDir::new();
        let scenario = format!("normal,work_late={late}:cue,renamed={ROUND_TRIP}:{RENAMED}");
        let a = adapter(&scenario, &log);
        let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
        read(&a, &one).await;
        let edit = transparency(0.5);
        let beside = async {
            logged(&log, sent, if sent == INSPECT { 2 } else { 1 }).await;
            let seen = read_at(&a, &two, RENAMED).await;
            log.cue();
            seen
        };
        let (refused, seen) = tokio::join!(write(&a, &one, &edit, None), beside);
        let report = conflict(&refused);
        assert_eq!(report.reason, ConflictReason::InstanceReplaced);
        assert_eq!(report.cause.as_deref(), Some(cause));
        let request = SetPropertiesRequest {
            path: RENAMED.into(),
            ..transparency(0.25)
        };
        let arrival = a.arrive(STUDIO, RENAMED, &two);
        let theirs = a.set_properties_for(&request, Some(&seen.revision), &arrival, false);
        landed(&theirs.await);
        a.shutdown().await;
    }
}

#[tokio::test]
async fn agents_an_edits_look_that_saw_a_value_taken_back_since_looks_again() {
    // Rule 3, for the look an edit makes before it sends. A person tries another Transparency while
    // agent A's edit looks, and takes it back; agent B's later read finds what is recorded already.
    // A's look is the older one, so the edit looks again and goes ahead: if it sets that property,
    // and if it sets another and stops at any change to the instance.
    let reflectance = edit("Reflectance", PropertyValue::Number(0.5));
    let whole = SetPropertiesRequest {
        conflict_scope: Some(ConflictScope::Instance),
        ..reflectance
    };
    for edit in [transparency(0.5), whole] {
        let log = LogDir::new();
        let scenario = format!(
            "normal,answer_late=2:inspect_instance:cue,\
             person_edit_at=2:{ROUND_TRIP}:Transparency=0.7,\
             person_edit_at=3:{ROUND_TRIP}:Transparency=0"
        );
        let a = adapter(&scenario, &log);
        let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
        let first = read(&a, &one).await.revision;
        let beside = async {
            inspects(&log, 2).await;
            read(&a, &two).await;
            log.cue();
        };
        let (edited, ()) = tokio::join!(write(&a, &one, &edit, None), beside);
        let written = landed(&edited);
        assert!(edited.warnings.is_empty(), "{edited:#?}");
        assert_eq!(history(&a), [first, written], "and nothing in between");
        a.shutdown().await;
    }
}

#[tokio::test]
async fn agents_an_edits_look_that_is_overtaken_every_time_changes_nothing_on_record() {
    // The same, three times in a row: each of A's looks sees the other value, and B's read after it
    // finds it taken back. What B saw stays. An edit of another property goes ahead on it; one of
    // Transparency stops, since it can't be sure, and B can go on.
    for (edit, lands) in [
        (edit("Reflectance", PropertyValue::Number(0.5)), true),
        (transparency(0.5), false),
    ] {
        let log = LogDir::new();
        let tried: String = (1..=3)
            .map(|look| {
                let (his, hers) = (2 * look, 2 * look + 1);
                format!(
                    ",answer_late={his}:inspect_instance:cue,\
                     person_edit_at={his}:{ROUND_TRIP}:Transparency=0.7,\
                     person_edit_at={hers}:{ROUND_TRIP}:Transparency=0"
                )
            })
            .collect();
        let a = adapter(&format!("normal{tried}"), &log);
        let (one, two) = (AgentRevisions::new(), AgentRevisions::new());
        let first = read(&a, &one).await.revision;
        let beside = async {
            for look in 1..=3 {
                inspects(&log, 2 * look).await;
                read(&a, &two).await;
                log.cue();
            }
        };
        let (edited, ()) = tokio::join!(write(&a, &one, &edit, None), beside);
        if lands {
            assert_eq!(history(&a), [first, landed(&edited)]);
        } else {
            let report = conflict(&edited);
            assert_eq!(report.cause.as_deref(), Some("inspect"), "{report:#?}");
            assert_eq!(history(&a), [first]);
            landed(&write(&a, &two, &transparency(0.25), None).await);
        }
        a.shutdown().await;
    }
}
