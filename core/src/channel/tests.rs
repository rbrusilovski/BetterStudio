//! The connection loop, end to end in one process: a real socket or named pipe, the real
//! dispatcher, and `betterstudio_sdk::client` on the other side.

use std::sync::Arc;
use std::time::Duration;

use betterstudio_protocol::channel::{Address, ClientName, Hello, MAX_FRAME_BYTES};
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::{Client, ClientError, Connection, ControlClient};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::task::JoinHandle;

use super::{ChannelOptions, bind, serve};
use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher, UNREADABLE_OPERATION};
use crate::project::{InitOptions, Project};
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::session::SessionTable;

mod cancel;

/// Every read in these tests gives up after this, so a broken daemon fails a test instead of
/// hanging it.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A server running in this process on a throwaway address. Dropping it stops the server.
pub(crate) struct TestServer {
    pub(crate) address: Address,
    pub(crate) dispatcher: Arc<Dispatcher>,
    task: Option<JoinHandle<Duration>>,
    _dir: Option<TempDir>,
}

impl TestServer {
    pub(crate) async fn start() -> Self {
        Self::start_with(Registry::builtin(), ChannelOptions::default()).await
    }

    /// A server with its own registry and options.
    pub(crate) async fn start_with(registry: Registry, options: ChannelOptions) -> Self {
        let (address, dir) = test_address();
        let listener = bind(&address).await.unwrap();
        let dispatcher = Arc::new(Dispatcher::new(
            registry,
            Arc::new(SessionTable::new()),
            DEFAULT_IDEMPOTENCY_CAP,
        ));
        let task = tokio::spawn(serve(listener, Arc::clone(&dispatcher), options));
        Self {
            address,
            dispatcher,
            task: Some(task),
            _dir: dir,
        }
    }

    /// Whether `serve` has returned.
    fn has_stopped(&self) -> bool {
        self.task.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Waits for the server to stop on its own, at most [`TIMEOUT`]. What `serve` returned.
    pub(crate) async fn stopped(&mut self) -> Duration {
        let task = self.task.take().expect("still running");
        tokio::time::timeout(TIMEOUT, task)
            .await
            .expect("the server stops")
            .unwrap()
    }

    fn sessions(&self) -> usize {
        self.dispatcher.state().sessions().len()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.dispatcher.state().shutdown().request();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

#[cfg(unix)]
fn test_address() -> (Address, Option<TempDir>) {
    // Under /tmp, so the path fits macOS's 104-byte sun_path whatever TMPDIR is.
    let dir = tempfile::Builder::new()
        .prefix("bs")
        .tempdir_in("/tmp")
        .unwrap();
    let path = dir.path().join("d").join("s.sock");
    (Address::Socket(path.into_os_string()), Some(dir))
}

#[cfg(windows)]
fn test_address() -> (Address, Option<TempDir>) {
    let name = format!(
        r"\\.\pipe\betterstudio-test-{}",
        uuid::Uuid::new_v4().simple()
    );
    (Address::Pipe(name), None)
}

/// A project folder with a project file.
pub(crate) fn project_dir(max_access: AccessLevel) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let options = InitOptions {
        roots: Vec::new(),
        max_access,
    };
    Project::init(dir.path(), options).unwrap();
    dir
}

pub(crate) fn hello(project: &TempDir, access: AccessLevel) -> Hello {
    let client = ClientName {
        name: "channel-test".into(),
        version: "0.0.0".into(),
    };
    Hello::new(client, project.path().to_str().unwrap(), access)
}

async fn connect(server: &TestServer, hello: &Hello) -> Result<Client, ClientError> {
    Client::connect(&server.address, hello, TIMEOUT).await
}

async fn connect_control(server: &TestServer) -> Result<ControlClient, ClientError> {
    let client = ClientName {
        name: "channel-test-control".into(),
        version: "0.0.0".into(),
    };
    Client::connect_control(&server.address, client, TIMEOUT).await
}

async fn raw(server: &TestServer) -> Connection {
    Connection::open(&server.address, TIMEOUT).await.unwrap()
}

fn first_error(result: &OperationResult) -> ErrorCode {
    assert_eq!(result.status, Status::Failed, "{result:?}");
    result.errors[0].code
}

/// A `project.info` request for `client`, padded with spaces after the JSON so its frame is
/// exactly `len` bytes.
fn padded_request(client: &Client, len: usize) -> Vec<u8> {
    let request = client.request("project.info", 1, json!({}));
    let mut bytes = serde_json::to_vec(&request).unwrap();
    assert!(bytes.len() <= len);
    bytes.resize(len, b' ');
    bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn handshake_opens_a_session_that_runs_project_info() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let welcome = client.welcome().clone();
    assert_eq!(welcome.protocol_version, 1);
    assert_eq!(welcome.access, AccessLevel::ReadOnly);
    assert_eq!(welcome.max_frame_bytes, MAX_FRAME_BYTES as u64);
    assert!(welcome.roots_outside_project.is_empty());
    assert_eq!(server.sessions(), 1);

    let request = client.request("project.info", 1, json!({}));
    let result = client.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let output = result.output.unwrap();
    assert_eq!(output["session"], json!(welcome.session.as_str()));
    assert_eq!(output["project"], json!(welcome.project.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_before_hello_is_refused_and_the_connection_closed() {
    let server = TestServer::start().await;
    let mut connection = raw(&server).await;
    let request = json!({
        "envelope_version": 1,
        "project": "p",
        "session": "s",
        "operation": { "name": "project.info", "version": 1 }
    });
    connection
        .send_frame(request.to_string().as_bytes())
        .await
        .unwrap();
    let reply: Value = serde_json::from_slice(&connection.read_frame().await.unwrap()).unwrap();
    assert_eq!(reply["type"], "refused");
    assert_eq!(reply["error"]["code"], "invalid_request");
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("must be a hello"),
        "{reply}"
    );
    assert!(matches!(
        connection.read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
    assert_eq!(server.sessions(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_without_a_project_file_is_refused() {
    let server = TestServer::start().await;
    let empty = tempfile::tempdir().unwrap();
    let err = connect(&server, &hello(&empty, AccessLevel::ReadOnly))
        .await
        .unwrap_err();
    let ClientError::Refused(err) = err else {
        panic!("expected a refusal, got {err}");
    };
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert!(err.message.contains("project.json is missing"), "{err:?}");
    assert!(
        !err.message.contains(empty.path().to_str().unwrap()),
        "no full path in the message"
    );
    assert!(
        !empty.path().join(".betterstudio").exists(),
        "never initialised silently"
    );
    assert_eq!(server.sessions(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relative_project_root_or_another_protocol_version_is_refused() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);

    let mut relative = hello(&project, AccessLevel::ReadOnly);
    relative.project_root = "my-game".into();
    let Err(ClientError::Refused(err)) = connect(&server, &relative).await else {
        panic!("a relative root must be refused");
    };
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert!(err.message.contains("absolute"), "{err:?}");

    let mut future = hello(&project, AccessLevel::ReadOnly);
    future.protocol_version = 2;
    let Err(ClientError::Refused(err)) = connect(&server, &future).await else {
        panic!("protocol version 2 must be refused");
    };
    assert_eq!(err.code, ErrorCode::UnsupportedVersion);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_sends_no_hello_in_time_is_refused_and_closed() {
    let options = ChannelOptions {
        hello_timeout: Duration::from_millis(200),
        ..ChannelOptions::default()
    };
    let server = TestServer::start_with(Registry::builtin(), options).await;
    let mut connection = raw(&server).await;
    let reply: Value = serde_json::from_slice(&connection.read_frame().await.unwrap()).unwrap();
    assert_eq!(reply["type"], "refused");
    assert_eq!(reply["error"]["code"], "invalid_request");
    assert!(
        reply["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no hello"),
        "{reply}"
    );
    assert!(matches!(
        connection.read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
    assert_eq!(server.sessions(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_of_exactly_the_cap_is_read() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let frame = padded_request(&client, MAX_FRAME_BYTES);
    client.connection().send_frame(&frame).await.unwrap();
    let result = client.connection().read_result().await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");

    // The connection still works.
    let request = client.request("project.info", 1, json!({}));
    assert_eq!(
        client.call(&request).await.unwrap().status,
        Status::Succeeded
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_of_cap_plus_one_is_refused_and_the_connection_closed() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let frame = padded_request(&client, MAX_FRAME_BYTES + 1);
    client.connection().send_frame(&frame).await.unwrap();
    let result = client.connection().read_result().await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::InvalidRequest);
    assert_eq!(result.operation.name.as_str(), UNREADABLE_OPERATION);
    assert!(matches!(
        client.connection().read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
    // The session ended with the connection.
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while server.sessions() != 0 {
        assert!(tokio::time::Instant::now() < deadline, "the session ends");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hello_over_the_cap_is_refused() {
    let server = TestServer::start().await;
    let mut connection = raw(&server).await;
    let mut frame = vec![b' '; MAX_FRAME_BYTES + 1];
    frame.push(b'\n');
    connection.send_bytes(&frame).await.unwrap();
    let reply: Value = serde_json::from_slice(&connection.read_frame().await.unwrap()).unwrap();
    assert_eq!(reply["type"], "refused");
    assert_eq!(reply["error"]["code"], "invalid_request");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_line_gets_invalid_request_and_the_next_request_works() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    for bad in [&b"{not json"[..], b"", b"[1,2]", b"\xff\xfe"] {
        client.connection().send_frame(bad).await.unwrap();
        let result = client.connection().read_result().await.unwrap();
        assert_eq!(first_error(&result), ErrorCode::InvalidRequest, "{bad:?}");
        assert_eq!(result.operation.name.as_str(), UNREADABLE_OPERATION);
    }
    let request = client.request("project.info", 1, json!({}));
    assert_eq!(
        client.call(&request).await.unwrap().status,
        Status::Succeeded
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn results_come_back_in_request_order() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let info = serde_json::to_vec(&client.request("project.info", 1, json!({}))).unwrap();
    let status = serde_json::to_vec(&client.request("daemon.status", 1, json!({}))).unwrap();
    let mut both = info.clone();
    both.push(b'\n');
    both.extend_from_slice(&status);
    both.push(b'\n');
    client.connection().send_bytes(&both).await.unwrap();
    let first = client.connection().read_result().await.unwrap();
    let second = client.connection().read_result().await.unwrap();
    assert_eq!(first.operation.name.as_str(), "project.info");
    assert_eq!(second.operation.name.as_str(), "daemon.status");
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_connection_ends_the_session() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let client = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    assert_eq!(server.sessions(), 1);
    drop(client);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    while server.sessions() != 0 {
        assert!(tokio::time::Instant::now() < deadline, "the session ends");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn daemon_shutdown_from_a_control_connection_stops_the_server_with_sessions_open() {
    let mut server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap();
    let mut idle = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let mut control = connect_control(&server).await.unwrap();
    assert_eq!(server.sessions(), 2, "a control connection isn't a session");

    let request = control.request("daemon.shutdown", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.output.unwrap()["stopping"], json!(true));

    server.stopped().await;
    assert_eq!(server.sessions(), 0, "every session ended");
    for client in [&mut writer, &mut idle] {
        assert!(matches!(
            client.connection().read_frame().await,
            Err(ClientError::Closed | ClientError::Io(_))
        ));
    }
    #[cfg(unix)]
    {
        let Address::Socket(path) = &server.address else {
            unreachable!()
        };
        assert!(
            !std::path::Path::new(path).exists(),
            "the socket file is removed"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_control_hello_gets_a_control_welcome_and_only_daemon_operations() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let _session = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap();
    let mut control = connect_control(&server).await.unwrap();
    let welcome = control.welcome().clone();
    assert_eq!(welcome.max_frame_bytes, MAX_FRAME_BYTES as u64);
    assert!(uuid::Uuid::parse_str(welcome.connection.as_str()).is_ok());

    let status = control
        .call(&control.request("daemon.status", 1, json!({})))
        .await
        .unwrap();
    assert_eq!(status.status, Status::Succeeded, "{status:?}");
    assert_eq!(status.output.unwrap()["sessions"], json!(1));

    let info = control
        .call(&control.request("project.info", 1, json!({})))
        .await
        .unwrap();
    assert_eq!(first_error(&info), ErrorCode::PermissionDenied);
    // The connection stays open after a refusal.
    let status = control
        .call(&control.request("daemon.status", 1, json!({})))
        .await
        .unwrap();
    assert_eq!(status.status, Status::Succeeded);
    assert!(!server.dispatcher.state().shutdown().is_requested());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_only_read_write_session_may_stop_the_server() {
    let mut server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap();
    let result = writer
        .call(&writer.request("daemon.shutdown", 1, json!({})))
        .await
        .unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    server.stopped().await;
    assert_eq!(server.sessions(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_write_session_with_another_open_is_denied_and_the_other_keeps_working() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap();
    let mut other = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let result = writer
        .call(&writer.request("daemon.shutdown", 1, json!({})))
        .await
        .unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
    assert!(
        result.errors[0].message.contains("1 other session is open"),
        "{result:?}"
    );
    assert!(!server.dispatcher.state().shutdown().is_requested());
    assert!(!server.has_stopped());
    let info = other
        .call(&other.request("project.info", 1, json!({})))
        .await
        .unwrap();
    assert_eq!(info.status, Status::Succeeded);
    // New connections still open.
    assert!(
        connect(&server, &hello(&project, AccessLevel::ReadOnly))
            .await
            .is_ok()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn once_the_daemon_is_stopping_new_hellos_are_refused() {
    let server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    // The latch the shutdown sets, without the server's own stop racing the hellos.
    server.dispatcher.state().sessions().stop();
    let err = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap_err();
    let ClientError::Refused(err) = err else {
        panic!("expected a refusal, got {err}");
    };
    assert_eq!(err.code, ErrorCode::NotConnected);
    assert!(err.message.contains("stopping"), "{err:?}");
    let err = connect_control(&server).await.unwrap_err();
    assert!(
        matches!(&err, ClientError::Refused(e) if e.code == ErrorCode::NotConnected),
        "{err}"
    );
    assert_eq!(server.sessions(), 0);
}

// ---------------------------------------------------------------------------------------------
// Draining at shutdown (decision 0006 rule 5)
// ---------------------------------------------------------------------------------------------

/// Holds `test.block` inside its handler until the test lets it go. Lets go on drop, so a test
/// that fails never leaves a blocking thread waiting.
#[derive(Default)]
struct Gate {
    /// (handlers that entered, released)
    state: std::sync::Mutex<(usize, bool)>,
    changed: std::sync::Condvar,
}

impl Gate {
    /// Counts a handler that entered, without holding it.
    fn count(&self) {
        self.state.lock().unwrap().0 += 1;
    }

    fn enter(&self) {
        self.count();
        let mut state = self.state.lock().unwrap();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }

    /// Waits, at most [`TIMEOUT`], until a handler has entered.
    async fn wait_entered(&self) {
        self.wait_entries(1).await;
    }

    /// As [`Self::wait_entered`], for `n` handlers.
    async fn wait_entries(&self, n: usize) {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        while self.state.lock().unwrap().0 < n {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the handler started"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// As [`Self::wait_entered`], but holds the thread, so that no other task on it runs meanwhile.
    fn wait_entered_blocking(&self) {
        let started = std::time::Instant::now();
        while self.state.lock().unwrap().0 == 0 {
            assert!(started.elapsed() < TIMEOUT, "the handler started");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

/// Releases the gate when the test ends, however it ends.
struct ReleaseOnDrop(Arc<Gate>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// `test.block`: read-only, waits at its gate, then succeeds. Registered only in these tests.
struct Block(Arc<Gate>);

impl Handler for Block {
    type Input = Empty;
    type Output = ();

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "test.block",
            version: 1,
            description: "Waits until the test lets it go.",
            side_effects: betterstudio_protocol::SideEffects::ReadOnly,
            duration: betterstudio_protocol::DurationClass::Seconds,
            cost: "none",
            needs_editor: false,
            deadline_seconds: Some(10),
        }
    }

    fn run(
        &self,
        _: &Context<'_>,
        _: Empty,
    ) -> Result<Outcome<()>, betterstudio_protocol::OperationError> {
        self.0.enter();
        Ok(Outcome::empty())
    }
}

/// `test.change`: as `test.block`, but it can change something and gives its caller time to stop the
/// daemon while it works.
struct SlowChange(Arc<Gate>);

impl Handler for SlowChange {
    type Input = Empty;
    type Output = ();

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "test.change",
            side_effects: betterstudio_protocol::SideEffects::ChangesProject,
            ..Block(Arc::clone(&self.0)).info()
        }
    }

    fn run(
        &self,
        _: &Context<'_>,
        _: Empty,
    ) -> Result<Outcome<()>, betterstudio_protocol::OperationError> {
        self.0.enter();
        Ok(Outcome::empty())
    }
}

/// `test.save_slowly`: says what it did, then waits at its gate, as a change does whose evidence a
/// slow disk still saves.
struct SaveSlowly(Arc<Gate>);

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Did {
    /// How many bytes the output of its early answer has.
    #[serde(default)]
    bytes: usize,
}

impl Handler for SaveSlowly {
    type Input = Did;
    type Output = ();

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "test.save_slowly",
            ..Block(Arc::clone(&self.0)).info()
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        did: Did,
    ) -> Result<Outcome<()>, betterstudio_protocol::OperationError> {
        let mut done = crate::dispatch::unreadable_request(ErrorCode::Timeout, "what it did");
        done.operation = ctx.request().operation.clone();
        done.output = Some(json!("a".repeat(did.bytes)));
        ctx.early.offer(done);
        self.0.enter();
        Ok(Outcome::empty())
    }
}

async fn blocking_server(drain_timeout: Duration) -> (TestServer, Arc<Gate>, ReleaseOnDrop) {
    let options = ChannelOptions {
        drain_timeout,
        ..ChannelOptions::default()
    };
    blocking_server_with(options).await
}

async fn blocking_server_with(options: ChannelOptions) -> (TestServer, Arc<Gate>, ReleaseOnDrop) {
    let gate = Arc::new(Gate::default());
    let mut registry = Registry::builtin();
    registry.add(Block(Arc::clone(&gate)));
    registry.add(SaveSlowly(Arc::clone(&gate)));
    registry.add(SlowChange(Arc::clone(&gate)));
    let server = TestServer::start_with(registry, options).await;
    let release = ReleaseOnDrop(Arc::clone(&gate));
    (server, gate, release)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_in_flight_at_shutdown_still_gets_its_answer() {
    let (mut server, gate, _release) = blocking_server(TIMEOUT).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut busy = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let request = busy.request("test.block", 1, json!({}));
    let in_flight = tokio::spawn(async move { busy.call(&request).await });
    gate.wait_entered().await;

    server.dispatcher.state().shutdown().request();
    // The server waits for the request instead of stopping.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!server.has_stopped(), "stopped before the request finished");

    gate.release();
    let result = tokio::time::timeout(TIMEOUT, in_flight)
        .await
        .expect("the request is answered")
        .unwrap()
        .unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.operation.name.as_str(), "test.block");
    server.stopped().await;
    assert_eq!(server.sessions(), 0);
}

/// A server whose requests have 1 s once it stops, and whose clients then have longer than any test
/// waits to read what they are told: a test that ends has seen that nobody waited for that.
fn patient() -> ChannelOptions {
    ChannelOptions {
        drain_timeout: Duration::from_secs(1),
        last_words: TIMEOUT * 3,
        ..ChannelOptions::default()
    }
}

/// A request that did its work, but isn't through with the disk when the time is up, is answered with
/// what it did (decision 0006 rule 5), and not before: until then its evidence may still be saved.
/// A client that keeps its connection open, as the MCP server does, makes the stop no longer.
#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_still_saves_when_time_is_up_is_answered() {
    let stopped_after_the_answer = || async {
        let options = patient();
        let (mut server, gate, _release) = blocking_server_with(options).await;
        let project = project_dir(AccessLevel::ReadWrite);
        let mut saving = connect(&server, &hello(&project, AccessLevel::ReadOnly))
            .await
            .unwrap();
        let request = saving.request("test.save_slowly", 1, json!({}));
        let in_flight = tokio::spawn(async move { (saving.call(&request).await, saving) });
        gate.wait_entered().await;

        let asked = std::time::Instant::now();
        server.dispatcher.state().shutdown().request();
        let (result, _still_open) = tokio::time::timeout(TIMEOUT, in_flight)
            .await
            .expect("the request is answered")
            .unwrap();
        let result = result.unwrap();
        let took = asked.elapsed();
        assert!(took >= options.drain_timeout, "given up on after {took:?}");
        assert_eq!(result.errors[0].message, "what it did", "{result:?}");
        let talked_on = server.stopped().await;
        assert_eq!(server.sessions(), 0);
        talked_on
    };
    // A machine that stands still can make it slow once, but not three times.
    for _ in 0..3 {
        if stopped_after_the_answer().await < Duration::from_millis(300) {
            return;
        }
    }
    panic!("the daemon waits for a client that has its answer to close its connection");
}

/// The answer that comes when the time is up reaches a client that reads it late, and that sent more
/// which nobody read, although the daemon closes the connection as soon as it can.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_reads_late_still_gets_what_it_is_told_when_time_is_up() {
    let (server, gate, _release) = blocking_server_with(patient()).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut late = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let request = late.request("test.save_slowly", 1, json!({}));
    let request = serde_json::to_vec(&request).unwrap();
    late.connection().send_frame(&request).await.unwrap();
    gate.wait_entered().await;
    late.connection().send_frame(&request).await.unwrap();

    server.dispatcher.state().shutdown().request();
    // On Unix the daemon is through by then. On Windows it waits until the client has read.
    tokio::time::sleep(patient().drain_timeout + Duration::from_millis(500)).await;
    let answer = late.connection().read_frame().await.expect("the answer");
    let answer: OperationResult = serde_json::from_slice(&answer).unwrap();
    assert_eq!(answer.errors[0].message, "what it did", "{answer:?}");
}

/// A client that doesn't read what it is told holds up neither the end of Studio's server nor that of
/// the socket file, and `serve` says how long it was waited for: that comes off the time that work
/// which still goes on then has, so the stop takes no longer.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_doesnt_read_holds_up_only_the_very_end() {
    let (mut server, gate, _release) = blocking_server_with(patient()).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut deaf = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    // More than a connection holds.
    let request = deaf.request("test.save_slowly", 1, json!({ "bytes": 8 * 1024 * 1024 }));
    let bytes = serde_json::to_vec(&request).unwrap();
    deaf.connection().send_frame(&bytes).await.unwrap();
    gate.wait_entered().await;

    server.dispatcher.state().shutdown().request();
    tokio::time::sleep(patient().drain_timeout).await;
    #[cfg(unix)]
    if let Address::Socket(path) = &server.address {
        let deadline = std::time::Instant::now() + TIMEOUT;
        // The last thing that a stop does for others, after it ended Studio's server.
        while std::path::Path::new(path).exists() {
            assert!(std::time::Instant::now() < deadline, "the socket file");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    let waited = Duration::from_millis(300);
    tokio::time::sleep(waited).await;
    assert!(!server.has_stopped(), "the client can still read");
    drop(deaf);
    let talked_on = server.stopped().await;
    assert!(talked_on >= waited / 2, "{talked_on:?}");
}

/// While an operation works, nobody can say what became of it: never that it hadn't started. So its
/// client gets no answer, also if it could have been told that a moment before.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_that_still_works_when_time_is_up_is_never_called_unstarted() {
    let (mut server, gate, _release) = blocking_server(Duration::from_millis(300)).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut stuck = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap();
    let request = stuck.request("test.change", 1, json!({}));
    let in_flight = tokio::spawn(async move { stuck.call(&request).await });
    gate.wait_entered().await;

    server.dispatcher.state().shutdown().request();
    server.stopped().await;
    let answer = tokio::time::timeout(TIMEOUT, in_flight)
        .await
        .expect("the client sees the connection close")
        .unwrap();
    assert!(
        matches!(answer, Err(ClientError::Closed | ClientError::Io(_))),
        "{answer:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn serve_gives_up_on_a_request_after_the_drain_timeout() {
    let drain = Duration::from_millis(300);
    let (mut server, gate, _release) = blocking_server(drain).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut stuck = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();
    let request = stuck.request("test.block", 1, json!({}));
    let in_flight = tokio::spawn(async move { stuck.call(&request).await });
    gate.wait_entered().await;

    let asked = std::time::Instant::now();
    server.dispatcher.state().shutdown().request();
    server.stopped().await;
    let took = asked.elapsed();
    assert!(
        took >= drain,
        "stopped after {took:?}, before the drain timeout"
    );
    assert!(
        took < drain + Duration::from_secs(3),
        "stopped after {took:?}, long after the drain timeout"
    );
    assert_eq!(server.sessions(), 0, "every session ended");

    // The handler never finished, so its client gets no answer: the connection closes.
    let answer = tokio::time::timeout(TIMEOUT, in_flight)
        .await
        .expect("the client sees the connection close")
        .unwrap();
    assert!(
        matches!(answer, Err(ClientError::Closed | ClientError::Io(_))),
        "{answer:?}"
    );
}
