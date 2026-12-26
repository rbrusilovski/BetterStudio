//! Helpers shared by the daemon's integration tests (`daemon.rs`, `studio.rs`): a throwaway
//! address, the real `betterstudio-daemon` binary behind a drop guard, project folders and
//! clients. Moved here from `daemon.rs` unchanged, except for `pub`. [`harness`] runs a
//! dispatcher in the test's own process instead, for short deadlines and adapter timings.

#![allow(dead_code)]

pub mod harness;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use betterstudio_core::project::{InitOptions, Project};
use betterstudio_protocol::channel::{ADDRESS_ENV, Address, ClientName, Hello};
use betterstudio_protocol::{AccessLevel, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::{Client, ClientError, Connection, ControlClient};
use betterstudio_toolkit::blender::{choice_file, installed, read_choice};
use betterstudio_toolkit::process::one_at_a_time;
use serde_json::Value;
use tempfile::TempDir;

/// The longest any single wait in these tests may take.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// How long a request to a daemon that is asked to stop is waited for, and then the daemon: more than
/// the 10 s that the daemon gives its requests (decision 0006 rule 5). The front doors wait longer
/// still, for an operation's deadline and 10 s (decision 0010 rule 18).
pub const STOPPING: Duration = Duration::from_secs(30);

/// The daemon's exit code when another daemon already answers (decision 0006 rule 5).
pub const EXIT_ALREADY_RUNNING: i32 = 3;

/// A throwaway address: a short socket path under `/tmp` (macOS's `sun_path` is 104 bytes and
/// its `TMPDIR` is long), or a unique pipe name.
pub struct TestAddress {
    pub address: Address,
    _dir: Option<TempDir>,
}

impl TestAddress {
    pub fn new() -> Self {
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

    pub fn env_value(&self) -> std::ffi::OsString {
        match &self.address {
            Address::Socket(path) => path.clone(),
            Address::Pipe(name) => name.into(),
        }
    }

    #[cfg(unix)]
    pub fn socket_path(&self) -> &Path {
        match &self.address {
            Address::Socket(path) => Path::new(path),
            Address::Pipe(_) => unreachable!(),
        }
    }
}

/// A running `betterstudio-daemon run`. Killed on drop if it is still running.
pub struct Daemon {
    pub child: Child,
    stderr: Arc<Mutex<String>>,
    /// The thread copying the daemon's stderr into `stderr`; joined once the daemon has exited,
    /// so everything it wrote is there before a test reads it.
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Daemon {
    /// Starts the daemon on `address` without waiting for it.
    pub fn spawn(address: &TestAddress) -> Self {
        Self::spawn_with_env(address, &[])
    }

    /// As [`Daemon::spawn`], with these extra environment variables.
    pub fn spawn_with_env(address: &TestAddress, env: &[(&str, std::ffi::OsString)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio-daemon"));
        command
            .arg("run")
            .env(ADDRESS_ENV, address.env_value())
            .envs(env.iter().map(|(k, v)| (*k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = one_at_a_time(|| command.spawn()).expect("the daemon binary starts");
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
    pub async fn start(address: &TestAddress) -> Self {
        Self::start_with_env(address, &[]).await
    }

    /// As [`Daemon::start`], with these extra environment variables.
    pub async fn start_with_env(address: &TestAddress, env: &[(&str, std::ffi::OsString)]) -> Self {
        let mut daemon = Self::spawn_with_env(address, env);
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
    pub async fn exited(&mut self) -> ExitStatus {
        self.exited_within(TIMEOUT).await
    }

    /// As [`Daemon::exited`], waiting at most `most`.
    pub async fn exited_within(&mut self, most: Duration) -> ExitStatus {
        let deadline = Instant::now() + most;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                self.join_reader();
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the daemon didn't exit within {most:?}: {}",
                self.stderr()
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    /// Kills the daemon, as a crash would (no `daemon.shutdown`), and waits for it to exit. Only
    /// this test's own child, by its handle.
    pub fn kill(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.join_reader();
    }

    pub fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Waits for the stderr reader to finish. Only once the daemon has exited: then its end of
    /// the pipe is closed and the reader stops at once.
    pub fn join_reader(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.join().expect("the stderr reader doesn't panic");
        }
    }

    /// What the daemon has written to stderr so far. While it runs, a line may not have
    /// arrived yet: use [`Daemon::wait_for_log`] for that.
    pub fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// Waits, at most [`TIMEOUT`], until the running daemon's stderr holds `needle`.
    pub async fn wait_for_log(&self, needle: &str) -> String {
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
pub fn project_dir(max_access: AccessLevel) -> TempDir {
    project_dir_in(&std::env::temp_dir(), max_access)
}

/// The same, in a folder of the caller's choice.
pub fn project_dir_in(folder: &Path, max_access: AccessLevel) -> TempDir {
    let dir = tempfile::tempdir_in(folder).unwrap();
    let options = InitOptions {
        roots: Vec::new(),
        max_access,
    };
    Project::init(dir.path(), options).unwrap();
    dir
}

pub fn hello(project: &TempDir, access: AccessLevel) -> Hello {
    let client = ClientName {
        name: "daemon-test".into(),
        version: "0.0.0".into(),
    };
    Hello::new(client, project.path().to_str().unwrap(), access)
}

pub async fn connect(
    address: &TestAddress,
    project: &TempDir,
    access: AccessLevel,
) -> Result<Client, ClientError> {
    Client::connect(&address.address, &hello(project, access), TIMEOUT).await
}

/// As [`connect`], for requests that go on while the daemon stops.
pub async fn connect_until_stopped(address: &TestAddress, project: &TempDir) -> Client {
    let hello = hello(project, AccessLevel::ReadWrite);
    Client::connect(&address.address, &hello, STOPPING)
        .await
        .unwrap()
}

/// A control connection, as the CLI's `daemon stop` (1.4) will open one.
pub async fn connect_control(address: &TestAddress) -> Result<ControlClient, ClientError> {
    let client = ClientName {
        name: "daemon-test-control".into(),
        version: "0.0.0".into(),
    };
    Client::connect_control(&address.address, client, TIMEOUT).await
}

pub async fn call(client: &mut Client, name: &str, input: Value) -> OperationResult {
    call_version(client, name, 1, input).await
}

pub async fn call_version(
    client: &mut Client,
    name: &str,
    version: u32,
    input: Value,
) -> OperationResult {
    let request = client.request(name, version, input);
    client.call(&request).await.unwrap()
}

pub fn first_error(result: &OperationResult) -> ErrorCode {
    assert_eq!(result.status, Status::Failed, "{result:?}");
    result.errors[0].code
}

/// The fake server's request log, in a temporary folder. Kills every fake it lists that is still
/// running when dropped.
pub struct FakeLog {
    dir: TempDir,
}

impl FakeLog {
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    pub fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("requests.log")
    }

    pub fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.path())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn count(&self, line: &str) -> usize {
        self.lines().iter().filter(|l| *l == line).count()
    }

    /// Lets the next thing that waits for a cue go on: what an `answer_late` or `work_late` with
    /// `cue`, or `sync_on_cue`, holds back in the fake.
    pub fn cue(&self) {
        use std::io::Write as _;
        let cue = format!("{}.cue", self.path().display());
        let mut cues = std::fs::OpenOptions::new();
        let mut cues = cues.create(true).append(true).open(cue).unwrap();
        cues.write_all(b"!").unwrap();
    }

    /// The process IDs of every fake started so far.
    pub fn pids(&self) -> Vec<u32> {
        self.lines()
            .iter()
            .filter_map(|l| l.strip_prefix("pid ")?.parse().ok())
            .collect()
    }

    /// Whether the fake with this ID from [`Self::pids`] still runs: it locks its `.alive` file
    /// until it exits. Its ID alone can't tell, because Windows soon gives a finished process's
    /// ID to a new one, such as another test's `betterstudio`.
    pub fn runs(&self, pid: u32) -> bool {
        let alive = format!("{}.{pid}.alive", self.path().display());
        let alive = std::fs::File::open(alive).expect("the fake made its .alive file");
        match alive.try_lock() {
            Ok(()) => false,
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(std::fs::TryLockError::Error(err)) => panic!("check the .alive file: {err}"),
        }
    }
}

impl Drop for FakeLog {
    fn drop(&mut self) {
        for pid in self.pids() {
            if self.runs(pid) {
                kill(pid);
            }
        }
    }
}

/// Whether a process with this ID exists, asked of the OS.
pub fn process_exists(pid: u32) -> bool {
    if cfg!(windows) {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("run tasklist");
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run kill -0")
            .success()
    }
}

pub fn kill(pid: u32) {
    let _ = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
    } else {
        std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output()
    };
}

/// Waits, at most [`TIMEOUT`], until no fake this log lists is running.
pub async fn all_fakes_gone(log: &FakeLog) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let running: Vec<u32> = log.pids().into_iter().filter(|p| log.runs(*p)).collect();
        if running.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "fake servers still running: {running:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The Blender to test with: `BETTERSTUDIO_TEST_BLENDER`, or the one the tool would run here.
pub fn real_blender() -> PathBuf {
    // This program can't start Blender in the sandbox. The daemon's can, and it may have been copied
    // together with this one.
    #[cfg(windows)]
    {
        let beside = std::env::current_exe()
            .unwrap()
            .with_file_name("betterstudio-daemon.exe");
        betterstudio_toolkit::blender::sandbox::start_with(if beside.exists() {
            beside
        } else {
            env!("CARGO_BIN_EXE_betterstudio-daemon").into()
        });
    }
    let named = std::env::var_os("BETTERSTUDIO_TEST_BLENDER").map(PathBuf::from);
    let chosen = || read_choice(&choice_file(&std::env::home_dir()?)).unwrap();
    named
        .or_else(chosen)
        .or_else(|| installed().pop())
        .expect("needs a real Blender: install one, or set BETTERSTUDIO_TEST_BLENDER")
}
