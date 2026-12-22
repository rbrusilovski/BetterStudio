//! The fake server's cut-off writes and restarts (roadmap 1.7 plan, Phase 4.1): its world file,
//! the scenarios that cut a write off, and the options that change what a new process finds.
//! These test the fake itself, through a bare connection (no adapter logic in between), and each
//! ends by checking that every fake process it started has exited.

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::CallError;
use betterstudio_adapter_studio::luau::{self, Params, PropertyValue, Step};
use betterstudio_adapter_studio::test_support::call;
use betterstudio_adapter_studio::{Connection, StudioTool};
use serde_json::{Map, Value, json};

use crate::support::{LogDir, STUDIO, world_config};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
const NO_STUDIO: &str = "No Roblox Studio instances are connected.";

fn connection(scenario: &str, log: &LogDir) -> Connection {
    Connection::new(world_config(scenario, log, Duration::from_secs(2)))
}

fn args(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// RoundTrip as `inspect_instance` answers it in `studio_id`.
async fn inspect_in(c: &Connection, studio_id: &str) -> Result<(bool, Value), CallError> {
    let reply = call(
        c,
        StudioTool::InspectInstance,
        args(&[
            ("studio_id", json!(studio_id)),
            ("datamodel_type", json!("Edit")),
            ("path", json!(ROUND_TRIP)),
        ]),
    )
    .await?;
    let value = serde_json::from_str(&reply.text).unwrap_or(Value::String(reply.text));
    Ok((reply.is_error, value))
}

async fn inspect(c: &Connection) -> Value {
    let (is_error, value) = inspect_in(c, STUDIO).await.expect("inspect answers");
    assert!(!is_error, "{value}");
    value
}

async fn transparency(c: &Connection) -> f64 {
    inspect(c).await["properties"]["Transparency"]
        .as_f64()
        .unwrap()
}

/// Sends the write template setting RoundTrip's Transparency from `baseline` to `value`.
async fn write(c: &Connection, value: f64, baseline: f64) -> Result<Value, CallError> {
    let code = luau::fill(&Params {
        path: ROUND_TRIP.into(),
        class_name: "Part".into(),
        steps: vec![Step {
            property: "Transparency".into(),
            value: PropertyValue::Number(value),
            baseline: Some(json!(baseline)),
        }],
    })
    .unwrap();
    let reply = call(
        c,
        StudioTool::ExecuteLuau,
        args(&[
            ("studio_id", json!(STUDIO)),
            ("datamodel_type", json!("Edit")),
            ("code", json!(code)),
        ]),
    )
    .await?;
    Ok(serde_json::from_str(&reply.text).unwrap_or(Value::String(reply.text)))
}

async fn listed_ids(c: &Connection) -> Vec<String> {
    let reply = call(c, StudioTool::ListRobloxStudios, Map::new())
        .await
        .unwrap();
    let v: Value = serde_json::from_str(&reply.text).unwrap();
    v["studios"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect()
}

async fn stop(c: Connection, log: &LogDir) {
    c.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn fake_world_file_survives_a_restart() {
    let log = LogDir::new();
    let first = connection("normal", &log);
    let before = transparency(&first).await;
    let answer = write(&first, 0.5, before).await.unwrap();
    assert_eq!(answer["steps"][0]["status"], "applied", "{answer}");
    stop(first, &log).await;

    let second = connection("normal", &log);
    let now = inspect(&second).await;
    assert_eq!(now["properties"]["Transparency"], json!(0.5));
    assert_eq!(now["uniqueId"], ROUND_TRIP_ID);
    stop(second, &log).await;
    assert_eq!(log.count("generation 1"), 1);
    assert_eq!(log.count("generation 2"), 1);
}

#[tokio::test]
async fn fake_write_applies_then_hangs() {
    let log = LogDir::new();
    let c = connection("write_applies_then_hangs", &log);
    let before = transparency(&c).await;
    let cut = write(&c, 0.5, before).await.unwrap_err();
    assert!(matches!(cut, CallError::Timeout { .. }), "{cut:?}");
    // The next call starts a new process, which finds the write applied and answers normally.
    assert_eq!(transparency(&c).await, 0.5);
    assert_eq!(log.count("luau set_properties"), 1);
    assert_eq!(log.count("generation 2"), 1);
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_write_applies_then_dies() {
    let log = LogDir::new();
    let c = connection("write_applies_then_dies", &log);
    let before = transparency(&c).await;
    let cut = write(&c, 0.5, before).await.unwrap_err();
    assert!(matches!(cut, CallError::Disconnected { .. }), "{cut:?}");
    assert_eq!(transparency(&c).await, 0.5);
    assert_eq!(log.count("luau set_properties"), 1);
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_write_dies_before_apply() {
    let log = LogDir::new();
    let c = connection("write_dies_before_apply", &log);
    let before = transparency(&c).await;
    let cut = write(&c, 0.5, before).await.unwrap_err();
    assert!(matches!(cut, CallError::Disconnected { .. }), "{cut:?}");
    assert_eq!(transparency(&c).await, before, "nothing applied");
    // Only the first process cuts writes off; the second applies them.
    let answer = write(&c, 0.5, before).await.unwrap();
    assert_eq!(answer["steps"][0]["status"], "applied", "{answer}");
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_write_lands_late() {
    let log = LogDir::new();
    let c = connection("write_lands_late", &log);
    let before = transparency(&c).await;
    assert!(write(&c, 0.5, before).await.is_err());
    // The new process's first read still shows the baseline; its second shows the write.
    assert_eq!(transparency(&c).await, before);
    assert_eq!(transparency(&c).await, 0.5);
    assert_eq!(log.count("late write landed"), 1);
    assert_eq!(log.count("luau set_properties"), 1);
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_restart_same_id() {
    let log = LogDir::new();
    let first = connection("normal,restart_same_id", &log);
    assert_eq!(listed_ids(&first).await, [STUDIO]);
    stop(first, &log).await;
    let second = connection("normal,restart_same_id", &log);
    assert_eq!(listed_ids(&second).await, [STUDIO]);
    assert_eq!(inspect(&second).await["uniqueId"], ROUND_TRIP_ID);
    stop(second, &log).await;
}

#[tokio::test]
async fn fake_restart_new_id() {
    let log = LogDir::new();
    let first = connection("normal,restart_new_id", &log);
    assert_eq!(listed_ids(&first).await, [STUDIO]);
    stop(first, &log).await;
    let second = connection("normal,restart_new_id", &log);
    assert_eq!(listed_ids(&second).await, ["<studio-id-2>"]);
    // The old id is "not connected"; the new one has the same uniqueIds (a reopened place).
    let (is_error, old) = inspect_in(&second, STUDIO).await.unwrap();
    assert!(is_error);
    assert!(
        old.as_str()
            .unwrap()
            .starts_with("The requested `studio_id` is not connected")
    );
    let (is_error, new) = inspect_in(&second, "<studio-id-2>").await.unwrap();
    assert!(!is_error);
    assert_eq!(new["uniqueId"], ROUND_TRIP_ID);
    stop(second, &log).await;
}

#[tokio::test]
async fn fake_restart_new_unique_id() {
    let log = LogDir::new();
    let first = connection("normal,restart_new_unique_id", &log);
    assert_eq!(inspect(&first).await["uniqueId"], ROUND_TRIP_ID);
    stop(first, &log).await;
    let second = connection("normal,restart_new_unique_id", &log);
    assert_eq!(listed_ids(&second).await, [STUDIO]);
    let now = inspect(&second).await;
    assert_ne!(now["uniqueId"], ROUND_TRIP_ID);
    assert_eq!(now["className"], "Part");
    stop(second, &log).await;
}

#[tokio::test]
async fn fake_edit_during_recovery() {
    let log = LogDir::new();
    let c = connection("write_dies_before_apply,edit_during_recovery", &log);
    let before = transparency(&c).await;
    assert!(write(&c, 0.5, before).await.is_err());
    // A person's value landed before the next process answered anything.
    assert_eq!(transparency(&c).await, 0.875);
    assert_eq!(log.count("luau set_properties"), 1);
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_slow_reply_ms() {
    let log = LogDir::new();
    let c = connection("normal,slow_reply_ms=600", &log);
    // Start the server first, so only the call itself is timed.
    c.contract().await.unwrap();
    let asked = Instant::now();
    inspect(&c).await;
    assert!(asked.elapsed() >= Duration::from_millis(600));
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_no_studio_connected() {
    let log = LogDir::new();
    let c = connection("normal,no_studio_connected", &log);
    assert!(listed_ids(&c).await.is_empty());
    let (is_error, text) = inspect_in(&c, STUDIO).await.unwrap();
    assert!(is_error);
    assert!(text.as_str().unwrap().starts_with(NO_STUDIO), "{text}");
    stop(c, &log).await;

    // Only in the second process: the server was turned off, then on again.
    let log = LogDir::new();
    let c = connection("write_applies_then_dies,no_studio_connected_in=2", &log);
    let before = transparency(&c).await;
    assert!(write(&c, 0.5, before).await.is_err());
    assert!(listed_ids(&c).await.is_empty());
    stop(c, &log).await;
    let c = connection("write_applies_then_dies,no_studio_connected_in=2", &log);
    assert_eq!(listed_ids(&c).await, [STUDIO]);
    assert_eq!(transparency(&c).await, 0.5);
    stop(c, &log).await;
}

#[tokio::test]
async fn fake_down_in() {
    let log = LogDir::new();
    let c = connection("write_applies_then_dies,down_in=2", &log);
    let before = transparency(&c).await;
    assert!(write(&c, 0.5, before).await.is_err());
    // The second process ends before initialize: Studio is still gone.
    let gone = c.contract().await.unwrap_err();
    assert!(matches!(gone, CallError::Disconnected { .. }), "{gone:?}");
    assert_eq!(log.count("down"), 1);
    // The third answers, with the world as the first left it.
    assert_eq!(transparency(&c).await, 0.5);
    stop(c, &log).await;
    assert_eq!(log.pids().len(), 3);
}

#[tokio::test]
async fn fake_die_on_call() {
    let log = LogDir::new();
    let c = connection("normal,die_on_call=2", &log);
    inspect(&c).await;
    let died = inspect_in(&c, STUDIO).await.unwrap_err();
    assert!(matches!(died, CallError::Disconnected { .. }), "{died:?}");
    // Once only: the next process answers every call.
    inspect(&c).await;
    inspect(&c).await;
    assert_eq!(log.count("died"), 1);
    stop(c, &log).await;
}
