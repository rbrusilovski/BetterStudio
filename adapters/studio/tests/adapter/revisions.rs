//! Phase 3.3: revisions across a Studio dropping out, and across adapter runs. Roadmap 1.8
//! (decision 0012 rule 11): `still_at`, whether an instance is still as it was at a revision,
//! read with at most one `inspect_instance` and changing nothing the adapter keeps.

use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};

use betterstudio_adapter_studio::revisions::{InDoubt, InstanceKey};
use betterstudio_adapter_studio::test_support::kill_server;
use betterstudio_adapter_studio::{ReadRequest, StillAt, StudioAdapter};
use betterstudio_protocol::{ErrorCode, OperationError, Revision};
use serde_json::{Map, Value, json};

use crate::support::{LogDir, STUDIO, adapter, world_config};

fn baseplate() -> ReadRequest {
    ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: "Workspace.Baseplate".into(),
        properties: None,
    }
}

#[tokio::test]
async fn a_studio_dropped_from_the_list_loses_its_baselines() {
    let log = LogDir::new();
    // The fake lists its Studio, then lists nothing once (0.2 case A), then lists it again.
    let a = adapter("studio_toggle", &log);
    let key = InstanceKey::UniqueId("54312ab6-a00e-6fc0-0b30-90f9000003ec".into());
    let mut seen = HashSet::new();

    assert_eq!(a.probe(None).await.instances.value.unwrap().len(), 1);
    let first = a.read(&baseplate()).await.unwrap();
    seen.insert(first.revision.clone());
    assert!(a.revisions().current(STUDIO, &key).is_some());

    assert!(a.probe(None).await.instances.value.unwrap().is_empty());
    assert!(
        a.revisions().current(STUDIO, &key).is_none(),
        "baseline dropped"
    );

    assert_eq!(a.probe(None).await.instances.value.unwrap().len(), 1);
    let back = a.read(&baseplate()).await.unwrap();
    assert!(!back.changed_since_last_read, "nothing to compare with");
    assert!(
        seen.insert(back.revision.clone()),
        "a revision it never had before"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn a_not_connected_reply_drops_the_studio_s_baselines() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    a.read(&baseplate()).await.unwrap();
    assert_eq!(a.revisions().len(), 1);
    a.revisions().observe(
        "<studio-id-gone>",
        InstanceKey::UniqueId("x".into()),
        "Workspace.X",
        "Part",
        Default::default(),
    );
    let mut gone = baseplate();
    gone.studio_id = "<studio-id-gone>".into();
    a.read(&gone).await.unwrap_err();
    assert_eq!(
        a.revisions().len(),
        1,
        "only the unconnected Studio's baseline went"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn two_adapter_runs_never_share_a_revision() {
    let (log1, log2) = (LogDir::new(), LogDir::new());
    let (a, b) = (adapter("normal", &log1), adapter("normal", &log2));
    let ra = a.read(&baseplate()).await.unwrap().revision;
    let rb = b.read(&baseplate()).await.unwrap().revision;
    assert_ne!(ra, rb);
    assert_ne!(a.run_id(), b.run_id());
    for r in [&ra, &rb] {
        assert!(Revision::parse(r.as_str()).is_ok());
    }
    a.shutdown().await;
    b.shutdown().await;
}

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
const INSPECT: &str = "tools/call inspect_instance";

fn round_trip() -> ReadRequest {
    ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: None,
    }
}

fn key() -> InstanceKey {
    InstanceKey::UniqueId(ROUND_TRIP_ID.into())
}

/// An adapter on the fake in `scenario` with a world file, so a person's edit can be made in it.
fn world(scenario: &str, log: &LogDir) -> StudioAdapter {
    StudioAdapter::new(world_config(scenario, log, Duration::from_secs(5)))
}

/// A person's edit in Studio: the fake stopped (so it can't save over it), its world file
/// changed, and the next fake loads it.
async fn person_edits(a: &StudioAdapter, log: &LogDir, edit: impl FnOnce(&mut Map<String, Value>)) {
    kill_server(a).await;
    let text = std::fs::read_to_string(log.state()).unwrap();
    let mut saved: Value = serde_json::from_str(&text).unwrap();
    edit(saved["world"].as_object_mut().unwrap());
    std::fs::write(log.state(), saved.to_string()).unwrap();
}

/// Everything the adapter keeps about one instance: revision, baseline, history and whether it
/// is in doubt.
type Kept = (Revision, Map<String, Value>, Vec<Revision>, bool);

/// What the adapter keeps about RoundTrip.
fn kept(a: &StudioAdapter) -> Option<Kept> {
    let revisions = a.revisions();
    let t = revisions.current(STUDIO, &key())?;
    Some((
        t.revision.clone(),
        Map::clone(&t.baseline),
        revisions.history(STUDIO, &key()),
        t.in_doubt.is_some(),
    ))
}

/// A write to RoundTrip that was cut off just now.
fn cut_off() -> InDoubt {
    InDoubt {
        operation: "studio.set_properties".into(),
        properties: Vec::new(),
        error: OperationError {
            code: ErrorCode::Timeout,
            message: "cut off".into(),
            resource: None,
            details: None,
            retriable: true,
        },
        since: SystemTime::now(),
        cut_off: Instant::now(),
    }
}

async fn still_at(a: &StudioAdapter, revision: &Revision) -> StillAt {
    a.still_at(STUDIO, ROUND_TRIP, ROUND_TRIP_ID, revision)
        .await
}

#[tokio::test]
async fn still_at_the_same_values_is_same_with_one_inspect_and_nothing_changed() {
    let log = LogDir::new();
    let a = world("normal", &log);
    let read = a.read(&round_trip()).await.unwrap();
    let before = kept(&a);
    let (inspects, searches) = (log.count(INSPECT), log.count("tools/call search_game_tree"));
    assert_eq!(still_at(&a, &read.revision).await, StillAt::Same);
    assert_eq!(log.count(INSPECT), inspects + 1, "one inspect_instance");
    assert_eq!(log.count("tools/call search_game_tree"), searches);
    assert_eq!(log.count("tools/call execute_luau"), 0);
    assert_eq!(kept(&a), before);
    a.shutdown().await;
}

#[tokio::test]
async fn still_at_finds_a_persons_edit_and_a_missing_instance_and_keeps_the_baseline() {
    let log = LogDir::new();
    let a = world("normal", &log);
    let read = a.read(&round_trip()).await.unwrap();
    let before = kept(&a);

    person_edits(&a, &log, |world| {
        world[ROUND_TRIP][0]["properties"]["Transparency"] = json!(0.875);
    })
    .await;
    assert_eq!(still_at(&a, &read.revision).await, StillAt::Moved);
    assert_eq!(kept(&a), before, "the baseline and revision stay");
    // So the next read still sees the change.
    let again = a.read(&round_trip()).await.unwrap();
    assert!(again.changed_since_last_read);
    // The old revision is in the history: moved, without asking Studio.
    let inspects = log.count(INSPECT);
    assert_eq!(still_at(&a, &read.revision).await, StillAt::Moved);
    assert_eq!(log.count(INSPECT), inspects);
    assert_eq!(still_at(&a, &again.revision).await, StillAt::Same);

    // Another instance at its path, then nothing there.
    person_edits(&a, &log, |world| {
        world[ROUND_TRIP][0]["unique_id"] = json!("54312ab6-a00e-6fc0-0b30-90f9000fffff");
    })
    .await;
    assert_eq!(still_at(&a, &again.revision).await, StillAt::Gone);
    person_edits(&a, &log, |world| {
        world.remove(ROUND_TRIP);
    })
    .await;
    assert_eq!(still_at(&a, &again.revision).await, StillAt::Gone);
    assert_eq!(
        kept(&a).unwrap().0,
        again.revision,
        "still tracked as it was"
    );
    assert_eq!(log.count("tools/call execute_luau"), 0);
    a.shutdown().await;
}

/// An ID of zeros names no instance (the running game gave one to a read that named no data
/// model), so it can't show the instance is gone.
#[tokio::test]
async fn still_at_an_all_zero_unique_id_is_unreadable_not_gone() {
    let log = LogDir::new();
    let a = world("normal", &log);
    let read = a.read(&round_trip()).await.unwrap();
    let before = kept(&a);
    person_edits(&a, &log, |world| {
        world[ROUND_TRIP][0]["unique_id"] = json!("00000000-0000-0000-0000-000000000000");
    })
    .await;
    let found = still_at(&a, &read.revision).await;
    assert!(matches!(found, StillAt::Unreadable(_)), "{found:?}");
    assert_eq!(kept(&a), before);
    a.shutdown().await;
}

/// A write that is cut off, or lands, while Studio's answer is on its way: what `still_at` saw
/// may be from before it, so it goes by what is recorded now.
#[tokio::test]
async fn still_at_looks_at_what_is_recorded_again_after_the_call() {
    for (lands, expected) in [(false, StillAt::InDoubt), (true, StillAt::Moved)] {
        let log = LogDir::new();
        let a = world("normal,answer_late=2:inspect_instance:cue", &log);
        let read = a.read(&round_trip()).await.unwrap();
        assert_eq!(log.count(INSPECT), 1, "so still_at sends the second");
        let meanwhile = async {
            let until = Instant::now() + Duration::from_secs(5);
            while log.count(INSPECT) < 2 {
                assert!(Instant::now() < until, "still_at never asked Studio");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            if lands {
                let mut values = kept(&a).unwrap().1;
                values.insert("Transparency".into(), json!(0.5));
                a.revisions()
                    .observe(STUDIO, key(), ROUND_TRIP, "Part", values);
            } else {
                assert!(a.revisions().mark_in_doubt(STUDIO, &key(), cut_off()));
            }
            log.cue();
        };
        let (found, ()) = tokio::join!(still_at(&a, &read.revision), meanwhile);
        assert_eq!(found, expected);
        a.shutdown().await;
    }
}

#[tokio::test]
async fn still_at_answers_from_memory_for_another_run_an_untracked_instance_or_one_in_doubt() {
    let log = LogDir::new();
    let a = world("normal", &log);
    let other_run = Revision::parse("studio:0123456789abcdef0123456789abcdef:1").unwrap();
    assert_ne!(a.run_id(), "0123456789abcdef0123456789abcdef");
    assert_eq!(still_at(&a, &other_run).await, StillAt::DaemonRestarted);
    let never = Revision::parse(format!("studio:{}:1", a.run_id())).unwrap();
    assert_eq!(still_at(&a, &never).await, StillAt::NotTracked);
    assert_eq!(a.server_starts(), 0, "Studio wasn't asked");

    let read = a.read(&round_trip()).await.unwrap();
    assert!(a.revisions().mark_in_doubt(STUDIO, &key(), cut_off()));
    let before = kept(&a);
    let inspects = log.count(INSPECT);
    assert_eq!(still_at(&a, &read.revision).await, StillAt::InDoubt);
    assert_eq!(
        log.count(INSPECT),
        inspects,
        "an instance in doubt isn't read"
    );
    assert_eq!(kept(&a), before, "the mark stays");
    a.shutdown().await;
}

#[tokio::test]
async fn still_at_a_studio_that_isnt_connected_is_unreadable_and_drops_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let gone = InstanceKey::UniqueId("x".into());
    let revision = a
        .revisions()
        .observe(
            "<studio-id-gone>",
            gone.clone(),
            "Workspace.X",
            "Part",
            Map::new(),
        )
        .revision;
    let found = a
        .still_at("<studio-id-gone>", "Workspace.X", "x", &revision)
        .await;
    let StillAt::Unreadable(error) = found else {
        panic!("{found:?}");
    };
    assert_eq!(error.code, ErrorCode::NotConnected, "{error:?}");
    assert!(
        a.revisions().current("<studio-id-gone>", &gone).is_some(),
        "unlike a read, still_at drops no baseline"
    );
    a.shutdown().await;
}
