//! Cancelling a tool over the channel (decision 0017), with a tool that runs no program. That the
//! programs of a cancelled tool are gone is tested in `sdk/cli/tests/tools.rs`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use betterstudio_protocol::{DurationClass, OperationError};

use super::*;
use crate::tools::{STOP_SECONDS, Tool, ToolInfo, ToolRun};

/// How the tool takes a cancel.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Manner {
    /// Is done at once.
    Quick,
    /// Runs until it is cancelled, and stops.
    Heeds,
    /// Runs until it is cancelled, and is finished in that very moment.
    Finishes,
    /// Runs until the gate opens, without looking.
    Deaf,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    manner: Manner,
}

/// Enters its gate when it starts to run, and counts the runs that ended.
struct Long(Arc<Gate>, Arc<AtomicUsize>);

impl Tool for Long {
    type Input = Input;
    type Output = String;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "test.long",
            version: 1,
            description: "Runs until it is cancelled.",
            duration: DurationClass::Seconds,
            cost: "None.",
            needs: &[],
            changes: &[],
            time_seconds: 60,
            file_bytes: None,
        }
    }

    fn run(&self, run: &ToolRun<'_>, input: Input) -> Result<String, OperationError> {
        match input.manner {
            Manner::Quick => {}
            Manner::Deaf => self.0.enter(),
            Manner::Heeds | Manner::Finishes => {
                self.0.count();
                loop {
                    match run.check_time() {
                        Ok(()) => std::thread::sleep(Duration::from_millis(5)),
                        Err(err) => {
                            self.1.fetch_add(1, Ordering::SeqCst);
                            if input.manner == Manner::Heeds {
                                return Err(err);
                            }
                            break;
                        }
                    }
                }
            }
        }
        Ok("done".into())
    }
}

/// A server with the tool and `test.block`.
struct Scene {
    server: TestServer,
    project: TempDir,
    gate: Arc<Gate>,
    ended: Arc<AtomicUsize>,
    _release: ReleaseOnDrop,
}

impl Scene {
    async fn start() -> Self {
        let gate = Arc::new(Gate::default());
        let ended = Arc::new(AtomicUsize::new(0));
        let mut registry = Registry::builtin();
        registry.add_tool(Long(Arc::clone(&gate), Arc::clone(&ended)));
        registry.add(Block(Arc::clone(&gate)));
        Self {
            server: TestServer::start_with(registry, ChannelOptions::default()).await,
            project: project_dir(AccessLevel::ReadOnly),
            _release: ReleaseOnDrop(Arc::clone(&gate)),
            gate,
            ended,
        }
    }

    async fn client(&self) -> Client {
        connect(&self.server, &hello(&self.project, AccessLevel::ReadOnly))
            .await
            .unwrap()
    }
}

fn run(client: &Client, manner: &str) -> Value {
    serde_json::to_value(client.request("test.long", 1, json!({ "manner": manner }))).unwrap()
}

fn cancel() -> Value {
    json!({ "type": "cancel" })
}

/// Sends all of `frames` in one go.
async fn send(client: &mut Client, frames: &[Value]) {
    let lines: String = frames.iter().map(|frame| format!("{frame}\n")).collect();
    let sent = client.connection().send_bytes(lines.as_bytes()).await;
    sent.unwrap();
}

async fn answer(client: &mut Client) -> OperationResult {
    client.connection().read_result().await.unwrap()
}

/// Asserts `result` is a run cancelled for `reason`.
fn cancelled(result: &OperationResult, reason: &str, all_gone: bool) {
    assert_eq!(first_error(result), ErrorCode::Cancelled, "{result:?}");
    assert_eq!(result.envelope_version, 2);
    let error = &result.errors[0];
    let details = json!({ "reason": reason, "all_gone": all_gone });
    assert_eq!(serde_json::to_value(&error.details).unwrap(), details);
    assert_eq!(error.retriable, reason == "daemon_stopping");
}

fn succeeded(result: &OperationResult) {
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.envelope_version, 1, "nothing else changed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_ends_the_run_and_the_connection_goes_on() {
    let world = Scene::start().await;
    let (mut client, mut other) = (world.client().await, world.client().await);
    let long = run(&client, "heeds");
    send(&mut client, &[long]).await;
    world.gate.wait_entered().await;
    // Another agent isn't held up, and its cancel is only about its own runs.
    let quick = run(&other, "quick");
    send(&mut other, &[cancel(), quick]).await;
    succeeded(&answer(&mut other).await);
    send(&mut other, &[cancel()]).await;
    assert_eq!(world.ended.load(Ordering::SeqCst), 0, "it still runs");
    let started = Instant::now();
    send(&mut client, &[cancel()]).await;
    cancelled(&answer(&mut client).await, "cancel_requested", true);
    assert!(started.elapsed() < Duration::from_secs(2));
    let quick = run(&client, "quick");
    send(&mut client, &[quick]).await;
    succeeded(&answer(&mut client).await);
}

/// One ending, and it is the true one.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_finishes_as_it_is_cancelled_has_finished() {
    let world = Scene::start().await;
    let mut client = world.client().await;
    let long = run(&client, "finishes");
    send(&mut client, &[long]).await;
    world.gate.wait_entered().await;
    // The second comes when nothing runs any longer, and gets no answer of its own.
    send(&mut client, &[cancel()]).await;
    succeeded(&answer(&mut client).await);
    let quick = run(&client, "quick");
    send(&mut client, &[cancel(), quick]).await;
    succeeded(&answer(&mut client).await);
    let info = client.request("project.info", 1, json!({}));
    let result = client.call(&info).await.unwrap();
    assert_eq!(result.operation.name.as_str(), "project.info");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_is_for_every_tool_sent_before_it_and_for_nothing_else() {
    let world = Scene::start().await;
    let mut client = world.client().await;
    let (long, quick) = (run(&client, "heeds"), run(&client, "quick"));
    let info = client.request("project.info", 1, json!({}));
    let info = serde_json::to_value(info).unwrap();
    let all = [long, info, quick.clone(), cancel(), quick];
    send(&mut client, &all).await;
    cancelled(&answer(&mut client).await, "cancel_requested", true);
    // Not a tool, so it runs.
    succeeded(&answer(&mut client).await);
    cancelled(&answer(&mut client).await, "cancel_requested", true);
    // Sent after the cancel.
    succeeded(&answer(&mut client).await);
}

/// What might be changing something is never stopped halfway.
#[tokio::test(flavor = "multi_thread")]
async fn an_operation_that_isnt_a_tool_runs_to_its_end() {
    let world = Scene::start().await;
    let mut client = world.client().await;
    let block = client.request("test.block", 1, json!({}));
    let block = serde_json::to_value(block).unwrap();
    send(&mut client, &[block, cancel()]).await;
    world.gate.wait_entered().await;
    world.gate.release();
    succeeded(&answer(&mut client).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_never_looks_up_is_given_up() {
    let world = Scene::start().await;
    let mut client = world.client().await;
    let deaf = run(&client, "deaf");
    send(&mut client, &[deaf]).await;
    world.gate.wait_entered().await;
    let started = Instant::now();
    send(&mut client, &[cancel()]).await;
    let result = client.connection().read_frame_within(TIMEOUT).await;
    let text = String::from_utf8(result.unwrap()).unwrap();
    cancelled(
        &OperationResult::from_json(&text).unwrap(),
        "cancel_requested",
        false,
    );
    let took = started.elapsed();
    let most = Duration::from_secs(STOP_SECONDS.into());
    assert!(took < most + Duration::from_secs(1), "{took:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_goes_away_cancels_its_run() {
    let world = Scene::start().await;
    let mut client = world.client().await;
    let long = run(&client, "heeds");
    send(&mut client, &[long]).await;
    world.gate.wait_entered().await;
    let started = Instant::now();
    drop(client);
    // The session ends once its run has, long before the tool's 60 s.
    while world.server.sessions() != 0 {
        assert!(started.elapsed() < Duration::from_secs(2), "it still runs");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_told_to_stop_cancels_every_run() {
    let mut world = Scene::start().await;
    let mut clients = [world.client().await, world.client().await];
    for (n, client) in clients.iter_mut().enumerate() {
        let long = run(client, "heeds");
        send(client, &[long]).await;
        world.gate.wait_entries(n + 1).await;
    }
    let started = Instant::now();
    world.server.dispatcher.state().shutdown().request();
    for client in &mut clients {
        cancelled(&answer(client).await, "daemon_stopping", true);
    }
    world.server.stopped().await;
    assert!(started.elapsed() < Duration::from_secs(2));
}
