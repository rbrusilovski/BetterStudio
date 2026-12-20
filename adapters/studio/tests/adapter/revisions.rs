//! Phase 3.3: revisions across a Studio dropping out, and across adapter runs.

use std::collections::HashSet;

use betterstudio_adapter_studio::ReadRequest;
use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_protocol::Revision;

use crate::support::{LogDir, STUDIO, adapter};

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
