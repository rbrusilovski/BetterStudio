//! Phase 3.3: reads, baselines, revisions and ambiguity against the fake server.

use betterstudio_adapter_studio::ReadRequest;
use betterstudio_protocol::{ErrorCode, Revision};

use crate::support::{LogDir, STUDIO, adapter};

fn request(path: &str) -> ReadRequest {
    ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: path.into(),
        properties: None,
    }
}

#[tokio::test]
async fn a_first_read_gives_a_revision_and_the_same_values_keep_it() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let first = a.read(&request("Workspace.Baseplate")).await.unwrap();
    assert_eq!(first.class_name, "Part");
    assert_eq!(
        first.unique_id.as_deref(),
        Some("54312ab6-a00e-6fc0-0b30-90f9000003ec")
    );
    assert_eq!(first.properties["Transparency"], 0);
    assert!(!first.changed_since_last_read);
    assert_eq!(first.resource.kind.as_str(), "studio_instance");
    assert_eq!(
        first.resource.id.as_str(),
        "<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000003ec"
    );
    assert!(Revision::parse(first.revision.as_str()).is_ok());
    assert!(
        first
            .revision
            .as_str()
            .starts_with(&format!("studio:{}:", a.run_id()))
    );
    let again = a.read(&request("Workspace.Baseplate")).await.unwrap();
    assert_eq!(again.revision, first.revision);
    assert!(!again.changed_since_last_read);
    assert_eq!(log.count("tools/call inspect_instance"), 2);
    assert_eq!(log.count("tools/call search_game_tree"), 2);
    assert_eq!(
        log.count("tools/call execute_luau"),
        0,
        "reads add no undo waypoint"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn changed_values_move_the_revision_and_say_so() {
    let log = LogDir::new();
    // The fake's Baseplate reads Transparency 0.5 from its second read on.
    let a = adapter("changing_values", &log);
    let first = a.read(&request("Workspace.Baseplate")).await.unwrap();
    let second = a.read(&request("Workspace.Baseplate")).await.unwrap();
    assert_ne!(second.revision, first.revision);
    assert!(second.changed_since_last_read);
    assert_eq!(second.properties["Transparency"], 0.5);
    a.shutdown().await;
}

#[tokio::test]
async fn the_twins_are_refused_as_ambiguous_by_the_tree_search() {
    // If a path read returned only one of the Twins, the tree search under the parent would
    // still find both. (Studio returns every match; see the next test.)
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let err = a
        .read(&request("Workspace.FixtureLab.Twins.Twin"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    let details = err.details.unwrap();
    assert_eq!(details["reason"], "ambiguous_path");
    assert_eq!(details["matches"].as_array().unwrap().len(), 2);
    assert_eq!(
        details["matches"][0]["path"],
        "Workspace.FixtureLab.Twins.Twin"
    );
    assert_eq!(
        details["unique_ids"],
        serde_json::json!(["54312ab6-a00e-6fc0-0b30-90f9000008e6"])
    );
    assert_eq!(log.count("tools/call search_game_tree"), 1);
    assert!(
        a.revisions().is_empty(),
        "nothing tracked for an ambiguous path"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn several_instances_from_one_path_read_name_both_ids() {
    // Studio answers a path read of the Twins with both matches and their uniqueIds (macOS
    // run 1); the fake's twins_matches scenario gives that shape.
    let log = LogDir::new();
    let a = adapter("twins_matches", &log);
    let err = a
        .read(&request("Workspace.FixtureLab.Twins.Twin"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    let details = err.details.unwrap();
    assert_eq!(details["reason"], "ambiguous_path");
    assert_eq!(details["matches"].as_array().unwrap().len(), 2);
    assert_eq!(details["matches"][1]["class_name"], "Part");
    assert_eq!(
        details["matches"][1]["unique_id"],
        "54312ab6-a00e-6fc0-0b30-90f9000008e7"
    );
    assert_eq!(log.count("tools/call search_game_tree"), 0);
    assert!(a.revisions().is_empty());
    assert_eq!(
        details["unique_ids"],
        serde_json::json!([
            "54312ab6-a00e-6fc0-0b30-90f9000008e6",
            "54312ab6-a00e-6fc0-0b30-90f9000008e7"
        ])
    );
    a.shutdown().await;
}

#[tokio::test]
async fn a_unique_path_is_confirmed_with_the_tree_search() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let out = a
        .read(&request("Workspace.FixtureLab.RoundTrip"))
        .await
        .unwrap();
    assert_eq!(
        out.unique_id.as_deref(),
        Some("54312ab6-a00e-6fc0-0b30-90f9000008e3")
    );
    // A top-level path isn't searched.
    a.read(&request("Workspace")).await.unwrap();
    assert_eq!(log.count("tools/call search_game_tree"), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn missing_paths_properties_and_studios_are_named_errors() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let err = a
        .read(&request("Workspace.DoesNotExist_0_2_Spike"))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert_eq!(err.details.unwrap()["reply"], "instance_not_found");

    let mut wanted = request("Workspace.Baseplate");
    wanted.properties = Some(vec!["Transparency".into(), "NotARealProperty".into()]);
    let err = a.read(&wanted).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert_eq!(err.details.unwrap()["property"], "NotARealProperty");

    wanted.properties = Some(vec!["Transparency".into()]);
    let out = a.read(&wanted).await.unwrap();
    assert_eq!(out.properties.len(), 1);

    let mut other = request("Workspace.Baseplate");
    other.studio_id = "00000000-0000-0000-0000-000000000000".into();
    let err = a.read(&other).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotConnected);
    assert!(err.retriable);

    let mut bad = request("Workspace.Baseplate");
    bad.path = "Workspace.\u{7}".into();
    assert_eq!(
        a.read(&bad).await.unwrap_err().code,
        ErrorCode::InvalidRequest
    );
    a.shutdown().await;
}

#[tokio::test]
async fn a_changed_inspect_instance_turns_reads_off() {
    let log = LogDir::new();
    let a = adapter("tools_changed", &log);
    let err = a.read(&request("Workspace.Baseplate")).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert!(
        err.message.contains("Update Studio and restart it once")
            && !err.message.contains("no longer offers"),
        "{}",
        err.message
    );
    assert_eq!(err.details.unwrap()["reason"], "contract");
    assert_eq!(log.count("tools/call inspect_instance"), 0);
    a.shutdown().await;
}
