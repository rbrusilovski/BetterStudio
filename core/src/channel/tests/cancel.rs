//! Cancelling a tool over the channel (decision 0017), with a tool that runs no program. That the
//! programs of a cancelled tool are gone is tested in `sdk/cli/tests/tools.rs`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use betterstudio_adapter_studio::test_support::note_slow_to_exit;
use betterstudio_protocol::{DurationClass, OperationError};

use super::super::MOST_WAITING;
use super::*;
use crate::session::ClientInfo;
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
        Self::start_with(ChannelOptions::default()).await
    }

    async fn start_with(options: ChannelOptions) -> Self {
        let gate = Arc::new(Gate::default());
        let ended = Arc::new(AtomicUsize::new(0));
        let mut registry = Registry::builtin();
        registry.add_tool(Long(Arc::clone(&gate), Arc::clone(&ended)));
        registry.add(Block(Arc::clone(&gate)));
        Self {
            server: TestServer::start_with(registry, options).await,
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
    // Its answer warns of a Studio server that may still be running, as every other does.
    let adapter = world.server.dispatcher.state().studio().adapter();
    note_slow_to_exit(adapter, 4_294_967_000);
    let started = Instant::now();
    send(&mut client, &[cancel()]).await;
    let result = client.connection().read_frame_within(TIMEOUT).await;
    let text = String::from_utf8(result.unwrap()).unwrap();
    let result = OperationResult::from_json(&text).unwrap();
    cancelled(&result, "cancel_requested", false);
    let warned = result
        .warnings
        .iter()
        .any(|w| w.message.contains("4294967000"));
    assert!(warned, "{result:?}");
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

/// The time limit of [`Changes`]: more than a slow machine needs to get to its gate.
const CHANGES_SECONDS: u32 = 60;

/// A tool that changes something, and is deaf to a cancel until its gate opens: once its change is
/// sent, or before that. It notes whether it could send it.
struct Changes {
    gate: Arc<Gate>,
    sends_first: bool,
    sent: Arc<Mutex<Vec<bool>>>,
}

impl Handler for Changes {
    type Input = Empty;
    type Output = ();

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "test.changes",
            version: 1,
            description: "Finishes what it began.",
            side_effects: betterstudio_protocol::SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "None.",
            needs_editor: false,
            deadline_seconds: Some(CHANGES_SECONDS),
        }
    }

    fn tool(&self) -> Option<betterstudio_protocol::ToolFacts> {
        let tool = Long(Arc::clone(&self.gate), Arc::default());
        Some(tool.info().facts())
    }

    fn run(&self, ctx: &Context<'_>, _: Empty) -> Result<Outcome<()>, OperationError> {
        if !self.sends_first {
            self.gate.enter();
        }
        let may = ctx.sends_change();
        self.sent.lock().unwrap().push(may.is_ok());
        may?;
        if self.sends_first {
            self.gate.enter();
        }
        Ok(Outcome::empty())
    }
}

/// Runs `test.changes` as its own work, as `skills.run_change` runs a tool, once its gate opens. It
/// has longer itself.
struct ForASkill(Arc<Gate>);

/// How `test.changes` is run.
#[derive(Debug, Clone, Copy, PartialEq)]
enum By {
    Itself,
    ASkill,
}

impl Handler for ForASkill {
    type Input = Empty;
    type Output = Value;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "test.for_a_skill",
            version: 1,
            description: "Runs another tool.",
            side_effects: betterstudio_protocol::SideEffects::ChangesProject,
            duration: DurationClass::Minutes,
            cost: "None.",
            needs_editor: false,
            deadline_seconds: Some(10 * CHANGES_SECONDS),
        }
    }

    fn tool(&self) -> Option<betterstudio_protocol::ToolFacts> {
        let tool = Long(Arc::default(), Arc::default());
        Some(tool.info().facts())
    }

    fn run(&self, ctx: &Context<'_>, _: Empty) -> Result<Outcome<Value>, OperationError> {
        self.0.enter();
        let operation = serde_json::from_value(json!({ "name": "test.changes", "version": 1 }));
        ctx.run_another(operation.unwrap(), json!({}), json!({ "for": "a skill" }))
    }
}

/// A client whose `test.changes` is at its gate.
struct AtItsGate {
    client: Client,
    gate: Arc<Gate>,
    sent: Arc<Mutex<Vec<bool>>>,
    server: TestServer,
    project: TempDir,
    by: By,
    _release: ReleaseOnDrop,
}

impl AtItsGate {
    async fn start(sends_first: bool, by: By) -> Self {
        let gate = Arc::new(Gate::default());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mut registry = Registry::builtin();
        registry.add(Changes {
            gate: Arc::clone(&gate),
            sends_first,
            sent: Arc::clone(&sent),
        });
        let before = Arc::new(Gate::default());
        let _release_before = ReleaseOnDrop(Arc::clone(&before));
        registry.add(ForASkill(Arc::clone(&before)));
        let server = TestServer::start_with(registry, ChannelOptions::default()).await;
        let project = project_dir(AccessLevel::ReadWrite);
        let mut client = connect(&server, &hello(&project, AccessLevel::ReadWrite))
            .await
            .unwrap();
        let name = match by {
            By::Itself => "test.changes",
            By::ASkill => "test.for_a_skill",
        };
        let request = client.request(name, 1, json!({}));
        send(&mut client, &[serde_json::to_value(request).unwrap()]).await;
        if by == By::ASkill {
            // The tool starts while this thread is held. So where the test has one thread, the
            // channel always hears of the start after the test has moved the clock.
            before.wait_entered().await;
            before.release();
            gate.wait_entered_blocking();
        } else {
            gate.wait_entered().await;
        }
        Self {
            client,
            _release: ReleaseOnDrop(Arc::clone(&gate)),
            gate,
            sent,
            server,
            project,
            by,
        }
    }

    /// Asserts that the run's own answer is the one that comes, once its gate opens.
    async fn answers_for_itself(mut self) {
        self.gate.release();
        succeeded(&answer(&mut self.client).await);
        assert_eq!(*self.sent.lock().unwrap(), [true]);
    }

    /// Asserts that the run is given up for `code` while its gate is shut, and that its change isn't
    /// sent once it opens.
    async fn gives_up(mut self, code: ErrorCode) {
        let result = self.client.connection().read_frame_within(TIMEOUT).await;
        let result = String::from_utf8(result.expect("an answer")).unwrap();
        let result = OperationResult::from_json(&result).unwrap();
        assert_eq!(first_error(&result), code, "{result:?}");
        let message = &result.errors[0].message;
        assert!(message.contains("changed nothing"));
        // Whoever ran it hears of the tool and its limit.
        assert!(message.starts_with("test.changes "), "{message}");
        assert!(code == ErrorCode::Cancelled || message.contains(" 60 s limit"));
        let output = (self.by == By::ASkill).then(|| json!({ "for": "a skill" }));
        assert_eq!(result.output, output);
        self.gate.release();
        let started = Instant::now();
        while self.sent.lock().unwrap().is_empty() {
            assert!(started.elapsed() < TIMEOUT, "it never ended");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(*self.sent.lock().unwrap(), [false], "not any more");
    }
}

/// Once its change is sent, only its own answer says what became of it, so nobody answers in its
/// place when it is cancelled. Before that it is given up as any tool is, and then its change is
/// never sent.
#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_tool_is_given_up_only_before_it_sends_its_change() {
    // The cancel comes once the tool is at its gate. Sent with the request, it could end the run
    // before a slow machine got there.
    let one = async |by| {
        let mut run = AtItsGate::start(true, by).await;
        send(&mut run.client, &[cancel()]).await;
        let most = Duration::from_secs(u64::from(STOP_SECONDS) + 1);
        let early = run.client.connection().read_result();
        let early = tokio::time::timeout(most, early).await;
        assert!(early.is_err(), "it is still at work: {by:?}");
        run.answers_for_itself().await;

        let mut run = AtItsGate::start(false, by).await;
        send(&mut run.client, &[cancel()]).await;
        run.gives_up(ErrorCode::Cancelled).await;
    };
    tokio::join!(one(By::Itself), one(By::ASkill));
}

/// Stops tokio's clock and moves it to when `test.changes`, which is at its gate, is late. The clock
/// stands still until the gate opens. In the end it does by itself, so that no test hangs.
async fn make_late(run: &AtItsGate) {
    let gate = Arc::clone(&run.gate);
    std::thread::spawn(move || {
        std::thread::sleep(TIMEOUT);
        gate.release();
    });
    tokio::time::pause();
    // A little more, because the clock counts in whole milliseconds.
    // For a skill, the time is that of any tool: its limit, and what it gets to stop in.
    let more = if run.by == By::ASkill {
        STOP_SECONDS
    } else {
        0
    };
    let limit = Duration::from_secs((CHANGES_SECONDS + more).into());
    tokio::time::advance(limit + Duration::from_millis(100)).await;
}

/// The same at its time limit, and no later than that. The test moves the clock itself, so it
/// doesn't matter how slow the machine is.
#[tokio::test]
async fn a_late_tool_is_given_up_only_before_it_sends_its_change() {
    for by in [By::Itself, By::ASkill] {
        let run = AtItsGate::start(true, by).await;
        let hello = hello(&run.project, AccessLevel::ReadOnly);
        let mut other = connect(&run.server, &hello).await.unwrap();
        make_late(&run).await;
        // By the time another client has its answer, the daemon has seen that the run is late.
        let info = other.request("project.info", 1, json!({}));
        other.call(&info).await.unwrap();
        tokio::time::resume();
        run.answers_for_itself().await;

        let run = AtItsGate::start(false, by).await;
        // If it isn't given up, its own answer comes in the end, and fails the test.
        make_late(&run).await;
        run.gives_up(ErrorCode::Timeout).await;
        tokio::time::resume();
    }
}

/// The dispatcher doesn't answer in its place either, however long it really took.
#[test]
fn a_tool_that_sent_its_change_and_ran_past_its_limit_answers_for_itself() {
    let gate = Arc::new(Gate::default());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut registry = Registry::builtin();
    registry.add(Changes {
        gate: Arc::clone(&gate),
        sends_first: true,
        sent: Arc::clone(&sent),
    });
    let sessions = Arc::new(SessionTable::new());
    let folder = project_dir(AccessLevel::ReadWrite);
    let project = Arc::new(Project::open(folder.path()).unwrap());
    let client = ClientInfo {
        name: "channel-test".into(),
        version: "0.0.0".into(),
    };
    let session = sessions
        .open(project, AccessLevel::ReadWrite, vec![], client)
        .unwrap();
    let dispatcher = Dispatcher::new(registry, sessions, DEFAULT_IDEMPOTENCY_CAP)
        .with_deadline("test.changes", Duration::ZERO);
    let request = json!({
        "envelope_version": 1,
        "project": session.project_id(),
        "session": session.id(),
        "operation": { "name": "test.changes", "version": 1 },
    });
    std::thread::spawn(move || {
        gate.wait_entered_blocking();
        // More than the 0.5 s that no run is called late for.
        std::thread::sleep(Duration::from_millis(600));
        gate.release();
    });
    succeeded(&dispatcher.handle(&session, request.to_string().as_bytes()));
    assert_eq!(*sent.lock().unwrap(), [true]);
}

/// Whatever a client sends while its tool runs, little of it is kept, and it can't keep the tool
/// going: the connection is over, and what was sent before that is still answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_sends_too_much_meanwhile_is_cut_off() {
    let cap = 2000;
    let info = |client: &Client| client.request("project.info", 1, json!({}));
    for case in ["blank lines", "requests", "one long line"] {
        let scene = Scene::start_with(ChannelOptions {
            max_frame_bytes: cap,
            ..ChannelOptions::default()
        })
        .await;
        let (mut client, mut other) = (scene.client().await, scene.client().await);
        let long = run(&client, "heeds");
        send(&mut client, &[long]).await;
        scene.gate.wait_entered().await;
        let line = serde_json::to_string(&info(&client)).unwrap();
        // What is sent, how many of those are answered, and why the rest isn't.
        let (sent, answered, why) = match case {
            "blank lines" => ("\n".repeat(MOST_WAITING + 1), MOST_WAITING, "1000 requests"),
            "requests" => {
                let fit = cap / line.len();
                (format!("{line}\n").repeat(fit + 1), fit, "2000 bytes came")
            }
            _ => ("x".repeat(cap + 1), 0, "longer than 2000 bytes"),
        };
        let connection = client.connection();
        connection.send_bytes(sent.as_bytes()).await.unwrap();
        let started = Instant::now();
        cancelled(&answer(&mut client).await, "cancel_requested", true);
        assert!(started.elapsed() < Duration::from_secs(2), "{case}");
        for _ in 0..answered {
            let result = answer(&mut client).await;
            assert_eq!(result.status == Status::Succeeded, case == "requests");
        }
        let last = answer(&mut client).await;
        assert_eq!(first_error(&last), ErrorCode::InvalidRequest);
        assert!(last.errors[0].message.contains(why), "{case}: {last:?}");
        assert!(client.connection().read_frame().await.is_err(), "{case}");

        let request = info(&other);
        succeeded(&other.call(&request).await.unwrap());
    }
}

/// A client can close only its sending side: it is gone, so its tools don't run, but what else it
/// sent before that is done.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_sending_side_cancels_the_tools_that_wait_too() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let scene = Scene::start().await;
    let Address::Socket(path) = &scene.server.address else {
        unreachable!()
    };
    let stream = tokio::net::UnixStream::connect(path).await.unwrap();
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let hello = serde_json::to_value(hello(&scene.project, AccessLevel::ReadOnly)).unwrap();
    write
        .write_all(format!("{hello}\n").as_bytes())
        .await
        .unwrap();
    let welcome = lines.next_line().await.unwrap().unwrap();
    let welcome: Value = serde_json::from_str(&welcome).unwrap();
    let request = |name: &str, input: Value| {
        json!({
            "envelope_version": 1, "project": welcome["project"], "session": welcome["session"],
            "operation": { "name": name, "version": 1 }, "input": input,
        })
    };
    let long = request("test.long", json!({ "manner": "heeds" }));
    let quick = request("test.long", json!({ "manner": "quick" }));
    let info = request("project.info", json!({}));
    let all = format!("{long}\n{quick}\n{info}\n");
    write.write_all(all.as_bytes()).await.unwrap();
    scene.gate.wait_entered().await;
    drop(write);
    let mut results = Vec::new();
    while let Some(line) = lines.next_line().await.unwrap() {
        results.push(OperationResult::from_json(&line).unwrap());
    }
    assert_eq!(results.len(), 3, "{results:?}");
    cancelled(&results[0], "cancel_requested", true);
    cancelled(&results[1], "cancel_requested", true);
    succeeded(&results[2]);
}
