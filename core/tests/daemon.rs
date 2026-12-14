//! The real `betterstudio-daemon` binary, driven through `betterstudio_sdk::client` (roadmap
//! 1.2, decision 0006 rules 2–5 and 8).
//!
//! - `lifecycle_*`: starting, refusing a second daemon, replacing a stale socket, stopping (from a
//!   control connection, or from a `read_write` session only while it is the only one open).
//! - `e2e_*`: two clients on one daemon at once, each with its own session.
//!
//! Every daemon a test starts is killed when its [`Daemon`] guard drops, even if the test fails,
//! and every wait has a deadline, so a broken daemon fails a test instead of hanging CI.
//! Every result is read with `OperationResult::from_json`, which runs `validate()`.

use std::io::Read;
#[cfg(unix)]
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use betterstudio_core::project::{InitOptions, Project};
use betterstudio_protocol::channel::{ADDRESS_ENV, Address, ClientName, Hello};
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::{Client, ClientError, Connection, ControlClient};
use serde_json::{Value, json};
use tempfile::TempDir;

/// The longest any single wait in these tests may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The daemon's exit code when another daemon already answers (decision 0006 rule 5).
const EXIT_ALREADY_RUNNING: i32 = 3;

/// A throwaway address: a short socket path under `/tmp` (macOS's `sun_path` is 104 bytes and
/// its `TMPDIR` is long), or a unique pipe name.
struct TestAddress {
    address: Address,
    _dir: Option<TempDir>,
}

impl TestAddress {
    fn new() -> Self {
        #[cfg(unix)]
        {
            let dir = tempfile::Builder::new()
                .prefix("bs")
                .tempdir_in("/tmp")
                .unwrap();
            let path = dir.path().join("d").join("s.sock");
            Self {
                address: Address::Socket(path.into_os_string()),
                _dir: Some(dir),
            }
        }
        #[cfg(windows)]
        {
            let name = format!(
                r"\\.\pipe\betterstudio-test-{}",
                uuid::Uuid::new_v4().simple()
            );
            Self {
                address: Address::Pipe(name),
                _dir: None,
            }
        }
    }

    fn env_value(&self) -> std::ffi::OsString {
        match &self.address {
            Address::Socket(path) => path.clone(),
            Address::Pipe(name) => name.into(),
        }
    }

    #[cfg(unix)]
    fn socket_path(&self) -> &Path {
        match &self.address {
            Address::Socket(path) => Path::new(path),
            Address::Pipe(_) => unreachable!(),
        }
    }
}

/// A running `betterstudio-daemon run`. Killed on drop if it is still running.
struct Daemon {
    child: Child,
    stderr: Arc<Mutex<String>>,
    /// The thread copying the daemon's stderr into `stderr`; joined once the daemon has exited,
    /// so everything it wrote is there before a test reads it.
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Daemon {
    /// Starts the daemon on `address` without waiting for it.
    fn spawn(address: &TestAddress) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_betterstudio-daemon"))
            .arg("run")
            .env(ADDRESS_ENV, address.env_value())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the daemon binary starts");
        let stderr = Arc::new(Mutex::new(String::new()));
        let mut pipe = child.stderr.take().unwrap();
        let sink = Arc::clone(&stderr);
        let reader = std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            while let Ok(n) = pipe.read(&mut buffer) {
                if n == 0 {
                    break;
                }
                sink.lock()
                    .unwrap()
                    .push_str(&String::from_utf8_lossy(&buffer[..n]));
            }
        });
        Self {
            child,
            stderr,
            reader: Some(reader),
        }
    }

    /// Starts the daemon and waits until it answers a hello. The probe's hello is refused (its
    /// project root isn't absolute), so it never opens a session: a test that counts sessions
    /// can't see a probe session that hasn't closed yet.
    async fn start(address: &TestAddress) -> Self {
        let mut daemon = Self::spawn(address);
        let deadline = Instant::now() + TIMEOUT;
        let probe = Hello::new(
            ClientName {
                name: "daemon-test-probe".into(),
                version: "0.0.0".into(),
            },
            "not-absolute",
            AccessLevel::ReadOnly,
        );
        loop {
            if let Ok(connection) = Connection::open(&address.address, TIMEOUT).await
                && let Err(ClientError::Refused(err)) = connection.handshake(&probe).await
            {
                assert_eq!(err.code, ErrorCode::InvalidRequest, "{err:?}");
                return daemon;
            }
            if let Some(status) = daemon.child.try_wait().unwrap() {
                daemon.join_reader();
                panic!("the daemon exited early with {status}: {}", daemon.stderr());
            }
            assert!(
                Instant::now() < deadline,
                "the daemon didn't answer within {TIMEOUT:?}: {}",
                daemon.stderr()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Waits for the daemon to exit on its own, at most [`TIMEOUT`], then for its stderr to be
    /// read to the end.
    async fn exited(&mut self) -> ExitStatus {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                self.join_reader();
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the daemon didn't exit within {TIMEOUT:?}: {}",
                self.stderr()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Waits for the stderr reader to finish. Only once the daemon has exited: then its end of
    /// the pipe is closed and the reader stops at once.
    fn join_reader(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.join().expect("the stderr reader doesn't panic");
        }
    }

    /// What the daemon has written to stderr so far. While it runs, a line may not have
    /// arrived yet: use [`Daemon::wait_for_log`] for that.
    fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// Waits, at most [`TIMEOUT`], until the running daemon's stderr holds `needle`.
    async fn wait_for_log(&self, needle: &str) -> String {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let log = self.stderr();
            if log.contains(needle) {
                return log;
            }
            assert!(
                Instant::now() < deadline,
                "the log never said {needle:?}: {log}"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// A project folder with a project file.
fn project_dir(max_access: AccessLevel) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let options = InitOptions {
        roots: Vec::new(),
        max_access,
    };
    Project::init(dir.path(), options).unwrap();
    dir
}

fn hello(project: &TempDir, access: AccessLevel) -> Hello {
    let client = ClientName {
        name: "daemon-test".into(),
        version: "0.0.0".into(),
    };
    Hello::new(client, project.path().to_str().unwrap(), access)
}

async fn connect(
    address: &TestAddress,
    project: &TempDir,
    access: AccessLevel,
) -> Result<Client, ClientError> {
    Client::connect(&address.address, &hello(project, access), TIMEOUT).await
}

/// A control connection, as the CLI's `daemon stop` (1.4) will open one.
async fn connect_control(address: &TestAddress) -> Result<ControlClient, ClientError> {
    let client = ClientName {
        name: "daemon-test-control".into(),
        version: "0.0.0".into(),
    };
    Client::connect_control(&address.address, client, TIMEOUT).await
}

async fn call(client: &mut Client, name: &str, input: Value) -> OperationResult {
    let request = client.request(name, 1, input);
    client.call(&request).await.unwrap()
}

fn first_error(result: &OperationResult) -> ErrorCode {
    assert_eq!(result.status, Status::Failed, "{result:?}");
    result.errors[0].code
}

// ---------------------------------------------------------------------------------------------
// Lifecycle (decision 0006 rule 5)
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_start_then_connect_works() {
    let address = TestAddress::new();
    let daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let result = call(&mut client, "daemon.status", json!({})).await;
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let output = result.output.unwrap();
    assert_eq!(output["envelope_version"], json!(1));
    assert_eq!(output["sessions"], json!(1));

    // The log names the address without a full home path.
    let log = daemon.wait_for_log("listening on").await;
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"))
        && home.len() > 1
    {
        assert!(!log.contains(&home), "the log holds the home path: {log}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_second_start_exits_already_running() {
    let address = TestAddress::new();
    let mut first = Daemon::start(&address).await;
    let started = Instant::now();
    let mut second = Daemon::spawn(&address);
    let status = second.exited().await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(
        status.code(),
        Some(EXIT_ALREADY_RUNNING),
        "{}",
        second.stderr()
    );
    assert!(second.stderr().contains("already running"));
    assert!(first.is_running(), "the first daemon keeps running");
    let project = project_dir(AccessLevel::ReadWrite);
    assert!(
        connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_ok()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_a_control_connection_exits_0_with_sessions_open() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let _reader = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut control = connect_control(&address).await.unwrap();
    let request = control.request("daemon.shutdown", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.output.unwrap()["stopping"], json!(true));

    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    #[cfg(unix)]
    assert!(
        !address.socket_path().exists(),
        "the socket file is removed"
    );
    assert!(matches!(
        writer.connection().read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
    assert!(
        connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_err(),
        "nothing answers any more"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_the_only_read_write_session_exits_0() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let result = call(&mut client, "daemon.shutdown", json!({})).await;
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(result.output.unwrap()["stopping"], json!(true));

    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    #[cfg(unix)]
    assert!(
        !address.socket_path().exists(),
        "the socket file is removed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_read_write_with_another_session_open_is_denied() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut writer = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let other_project = project_dir(AccessLevel::ReadWrite);
    let mut other = connect(&address, &other_project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let result = call(&mut writer, "daemon.shutdown", json!({})).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
    assert!(
        result.errors[0].message.contains("other session"),
        "{result:?}"
    );

    // Still running: the second session still works, and so does the first.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(daemon.is_running());
    let info = call(&mut other, "project.info", json!({})).await;
    assert_eq!(info.status, Status::Succeeded, "{info:?}");
    let status = call(&mut writer, "daemon.status", json!({})).await;
    assert_eq!(status.output.unwrap()["sessions"], json!(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_control_connection_may_run_only_daemon_operations() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let mut control = connect_control(&address).await.unwrap();
    let request = control.request("project.info", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
    let request = control.request("daemon.status", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    assert_eq!(
        result.output.unwrap()["sessions"],
        json!(0),
        "a control connection isn't a session"
    );
    assert!(daemon.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_from_read_only_is_denied() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let result = call(&mut client, "daemon.shutdown", json!({})).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);

    // Still running and still answering, on the same connection and a new one.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(daemon.is_running());
    let status = call(&mut client, "daemon.status", json!({})).await;
    assert_eq!(status.status, Status::Succeeded);
    assert!(
        connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_ok()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_bad_arguments_exit_1_and_help_exits_0() {
    let binary = env!("CARGO_BIN_EXE_betterstudio-daemon");
    let help = Command::new(binary).arg("--help").output().unwrap();
    assert_eq!(help.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&help.stdout).contains("betterstudio-daemon run"));
    for args in [&[][..], &["start"], &["run", "extra"]] {
        let out = Command::new(binary).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_concurrent_starts_leave_exactly_one_daemon() {
    for round in 0..3 {
        let address = TestAddress::new();
        let mut daemons: Vec<Daemon> = (0..6).map(|_| Daemon::spawn(&address)).collect();
        let deadline = Instant::now() + TIMEOUT;
        let mut exits = Vec::new();
        loop {
            exits.clear();
            for daemon in &mut daemons {
                if let Some(status) = daemon.child.try_wait().unwrap() {
                    exits.push(status.code());
                }
            }
            if exits.len() >= daemons.len() - 1 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "round {round}: only {} of the extra daemons exited",
                exits.len()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(
            exits,
            vec![Some(EXIT_ALREADY_RUNNING); daemons.len() - 1],
            "round {round}"
        );
        // The one left answers, and keeps running.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let running = daemons
            .iter_mut()
            .map(Daemon::is_running)
            .filter(|r| *r)
            .count();
        assert_eq!(running, 1, "round {round}");
        let project = project_dir(AccessLevel::ReadOnly);
        let deadline = Instant::now() + TIMEOUT;
        while connect(&address, &project, AccessLevel::ReadOnly)
            .await
            .is_err()
        {
            assert!(
                Instant::now() < deadline,
                "round {round}: the winner answers"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_stale_socket_is_replaced() {
    let address = TestAddress::new();
    let mut crashed = Daemon::start(&address).await;
    // SIGKILL: the daemon gets no chance to remove its socket file.
    crashed.child.kill().unwrap();
    crashed.child.wait().unwrap();
    assert!(address.socket_path().exists(), "a crash leaves the file");

    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    assert_eq!(
        call(&mut client, "project.info", json!({})).await.status,
        Status::Succeeded
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_sigterm_stops_cleanly() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut client = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();

    // std can't send SIGTERM without unsafe code; the `kill` command can.
    let sent = Command::new("kill")
        .args(["-TERM", &daemon.child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    assert!(daemon.stderr().contains("SIGTERM"), "{}", daemon.stderr());
    assert!(
        !address.socket_path().exists(),
        "the socket file is removed"
    );
    assert!(matches!(
        client.connection().read_frame().await,
        Err(ClientError::Closed | ClientError::Io(_))
    ));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_unsafe_socket_folder_exits_1() {
    use std::os::unix::fs::PermissionsExt;
    let address = TestAddress::new();
    let folder = address.socket_path().parent().unwrap();
    std::fs::create_dir(folder).unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut daemon = Daemon::spawn(&address);
    let status = daemon.exited().await;
    assert_eq!(status.code(), Some(1), "{}", daemon.stderr());
    assert!(daemon.stderr().contains("mode 755"), "{}", daemon.stderr());
}

// ---------------------------------------------------------------------------------------------
// End to end: two clients, one daemon (the Phase 1 gate's first half, without Studio)
// ---------------------------------------------------------------------------------------------

/// `project.info`'s output without the fields that are the asking session's own.
fn project_view(result: &OperationResult) -> Value {
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let mut output = result.output.clone().unwrap();
    output.as_object_mut().unwrap().remove("session");
    output
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_two_clients_get_their_own_sessions_on_one_project() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let a = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    assert_ne!(a.session(), b.session(), "each gets its own session");
    assert_eq!(a.project(), b.project(), "both see the same project");
    let status = call(&mut b, "daemon.status", json!({})).await;
    assert_eq!(status.output.unwrap()["sessions"], json!(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_both_clients_read_the_same_project_info() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut a = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    // Both at once.
    let request_a = a.request("project.info", 1, json!({}));
    let request_b = b.request("project.info", 1, json!({}));
    let (ra, rb) = tokio::join!(a.call(&request_a), b.call(&request_b));
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    assert_eq!(project_view(&ra), project_view(&rb));
    assert_eq!(ra.output.as_ref().unwrap()["session"], json!(a.session()));
    assert_eq!(rb.output.as_ref().unwrap()["session"], json!(b.session()));
    assert_eq!(project_view(&ra)["project"], json!(a.project()));
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_read_only_is_refused_a_changing_operation_that_read_write_may_run() {
    let address = TestAddress::new();
    let mut daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut reader = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut writer = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    assert_eq!(reader.welcome().access, AccessLevel::ReadOnly);
    assert_eq!(writer.welcome().access, AccessLevel::ReadWrite);

    // daemon.shutdown is the one changing operation in 1.2; as a dry run it stops nothing.
    let mut request = reader.request("daemon.shutdown", 1, json!({}));
    request.dry_run = true;
    let refused = reader.call(&request).await.unwrap();
    assert_eq!(first_error(&refused), ErrorCode::PermissionDenied);
    assert!(
        refused.errors[0].message.contains("read-only"),
        "{refused:?}"
    );

    // The writer may run it only while it is the only session open.
    let mut request = writer.request("daemon.shutdown", 1, json!({}));
    request.dry_run = true;
    let not_alone = writer.call(&request).await.unwrap();
    assert_eq!(first_error(&not_alone), ErrorCode::PermissionDenied);
    assert!(
        not_alone.errors[0].message.contains("other session"),
        "{not_alone:?}"
    );

    drop(reader);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let allowed = writer.call(&request).await.unwrap();
        if allowed.status == Status::Succeeded {
            assert!(allowed.dry_run);
            assert_eq!(allowed.output.unwrap()["stopping"], json!(false));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the reader's session ends: {allowed:?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(daemon.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_closing_one_client_leaves_the_other_working() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let a = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadOnly)
        .await
        .unwrap();
    drop(a);

    // The daemon ends a's session; b carries on.
    let mut sessions = Value::Null;
    let deadline = Instant::now() + TIMEOUT;
    while sessions != json!(1) {
        assert!(Instant::now() < deadline, "a's session ends: {sessions}");
        let status = call(&mut b, "daemon.status", json!({})).await;
        sessions = status.output.unwrap()["sessions"].clone();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let info = call(&mut b, "project.info", json!({})).await;
    assert_eq!(info.status, Status::Succeeded);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_a_request_with_the_other_clients_session_is_denied() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let a = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let mut b = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    let mut request = b.request("project.info", 1, json!({}));
    request.session = a.session().clone();
    let result = b.call(&request).await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);

    // A project the connection didn't open is denied too.
    let other = project_dir(AccessLevel::ReadWrite);
    let c = connect(&address, &other, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let mut request = b.request("project.info", 1, json!({}));
    request.project = c.project().clone();
    let result = b.call(&request).await.unwrap();
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_project_max_access_caps_the_session() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let project = project_dir(AccessLevel::ReadOnly);
    let mut client = connect(&address, &project, AccessLevel::ReadWrite)
        .await
        .unwrap();
    assert_eq!(client.welcome().access, AccessLevel::ReadOnly);
    let result = call(&mut client, "daemon.shutdown", json!({})).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_a_copied_project_folder_is_refused_while_the_original_is_open() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;
    let original = project_dir(AccessLevel::ReadWrite);
    let copy = tempfile::tempdir().unwrap();
    std::fs::create_dir(copy.path().join(".betterstudio")).unwrap();
    std::fs::copy(
        original.path().join(".betterstudio").join("project.json"),
        copy.path().join(".betterstudio").join("project.json"),
    )
    .unwrap();
    let _open = connect(&address, &original, AccessLevel::ReadOnly)
        .await
        .unwrap();
    let err = connect(&address, &copy, AccessLevel::ReadOnly)
        .await
        .unwrap_err();
    let ClientError::Refused(err) = err else {
        panic!("expected a refusal, got {err}");
    };
    assert_eq!(err.code, ErrorCode::InvalidRequest);
    assert!(err.message.contains("copy"), "{err:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_the_welcome_lists_roots_outside_the_project_folder() {
    let address = TestAddress::new();
    let _daemon = Daemon::start(&address).await;

    // No extra roots: nothing to show.
    let plain = project_dir(AccessLevel::ReadWrite);
    let client = connect(&address, &plain, AccessLevel::ReadOnly)
        .await
        .unwrap();
    assert!(client.welcome().roots_outside_project.is_empty());

    // One root inside the folder, one beside it: only the one beside it is listed.
    let outer = tempfile::tempdir().unwrap();
    let game = outer.path().join("game");
    std::fs::create_dir_all(game.join("art")).unwrap();
    std::fs::create_dir(outer.path().join("shared")).unwrap();
    let options = InitOptions {
        roots: vec!["art".to_string(), "../shared".to_string()],
        max_access: AccessLevel::ReadWrite,
    };
    Project::init(&game, options).unwrap();
    let client = Client::connect(
        &address.address,
        &Hello::new(
            ClientName {
                name: "daemon-test".into(),
                version: "0.0.0".into(),
            },
            game.to_str().unwrap(),
            AccessLevel::ReadOnly,
        ),
        TIMEOUT,
    )
    .await
    .unwrap();
    let outside = &client.welcome().roots_outside_project;
    assert_eq!(outside.len(), 1, "{outside:?}");
    let shared = std::fs::canonicalize(outer.path().join("shared")).unwrap();
    let shared_name = shared.file_name().unwrap().to_str().unwrap();
    assert!(
        outside[0].ends_with(shared_name) && !outside[0].starts_with(r"\\?\"),
        "{outside:?}"
    );
}
