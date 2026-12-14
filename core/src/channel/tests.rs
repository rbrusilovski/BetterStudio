//! The connection loop, end to end in one process: a real socket or named pipe, the real
//! dispatcher, and `betterstudio_sdk::client` on the other side.

use std::sync::Arc;
use std::time::Duration;

use betterstudio_protocol::channel::{Address, ClientName, Hello, MAX_FRAME_BYTES};
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::{Client, ClientError, Connection};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::task::JoinHandle;

use super::{ChannelOptions, Listener, serve};
use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher, UNREADABLE_OPERATION};
use crate::project::{InitOptions, Project};
use crate::registry::Registry;
use crate::session::SessionTable;

/// Every read in these tests gives up after this, so a broken daemon fails a test instead of
/// hanging it.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A server running in this process on a throwaway address. Dropping it stops the server.
pub(crate) struct TestServer {
    pub(crate) address: Address,
    pub(crate) dispatcher: Arc<Dispatcher>,
    task: Option<JoinHandle<()>>,
    _dir: Option<TempDir>,
}

impl TestServer {
    pub(crate) async fn start() -> Self {
        let (address, dir) = test_address();
        let listener = match &address {
            #[cfg(unix)]
            Address::Socket(path) => Listener::bind(std::path::Path::new(path)).await.unwrap(),
            #[cfg(windows)]
            Address::Pipe(name) => Listener::bind(name).await.unwrap(),
            #[allow(unreachable_patterns)]
            _ => unreachable!("test_address picks this OS's kind"),
        };
        let dispatcher = Arc::new(Dispatcher::new(
            Registry::builtin(),
            Arc::new(SessionTable::new()),
            DEFAULT_IDEMPOTENCY_CAP,
        ));
        let task = tokio::spawn(serve(
            listener,
            Arc::clone(&dispatcher),
            ChannelOptions::default(),
        ));
        Self {
            address,
            dispatcher,
            task: Some(task),
            _dir: dir,
        }
    }

    /// Waits for the server to stop on its own, at most [`TIMEOUT`].
    pub(crate) async fn stopped(&mut self) {
        let task = self.task.take().expect("still running");
        tokio::time::timeout(TIMEOUT, task)
            .await
            .expect("the server stops")
            .unwrap();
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
async fn daemon_shutdown_answers_then_stops_the_server() {
    let mut server = TestServer::start().await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&server, &hello(&project, AccessLevel::ReadWrite))
        .await
        .unwrap();
    let mut idle = connect(&server, &hello(&project, AccessLevel::ReadOnly))
        .await
        .unwrap();

    let request = writer.request("daemon.shutdown", 1, json!({}));
    let result = writer.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.output.unwrap()["stopping"], json!(true));

    server.stopped().await;
    assert_eq!(server.sessions(), 0, "every session ended");
    assert!(matches!(
        idle.connection().read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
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
