//! `betterstudio daemon run|start|stop|status` and starting the daemon for other commands
//! (decision 0008 rules 2 and 7).
//!
//! Only `connect` and `daemon start` call [`ensure_daemon`], and `mcp` calls [`ensure_session`]
//! (decision 0008 rules 7 and 12). `doctor`, `sync status`, `op` and `daemon status` never start
//! the daemon (decision 0006 rule 5).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use betterstudio_protocol::channel::{Address, ClientName, Hello};
use betterstudio_protocol::{AccessLevel, ErrorCode, SideEffects, Status};
use betterstudio_sdk::client::{Client, ClientError, Connection, DEFAULT_TIMEOUT, default_address};
use betterstudio_sdk::frontdoor::reports::{DaemonCommand, DaemonOutcome, DaemonReport};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, hello_for, open_control, session_error};
use betterstudio_toolkit::process::one_at_a_time;
use serde_json::json;

use crate::output::{Output, client_name};

/// How long `daemon start` and auto-start wait for a new daemon to answer.
pub const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `daemon stop` waits for the address to stop answering.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a start waits for a daemon that holds the address without answering. One that is
/// stopping may take 10 s for its last requests, 12 s for a playtest and 5 s for Studio's MCP
/// server (decision 0006 rule 5).
const HELD_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a start waits before it tries a held address again.
const HELD_RETRY: Duration = Duration::from_millis(500);
/// How often both poll the address.
const POLL: Duration = Duration::from_millis(50);
/// How long one poll waits for the daemon's answer.
const POLL_TIMEOUT: Duration = Duration::from_secs(2);
/// The daemon's own exit code when another daemon already answers (decision 0006 rule 5).
const DAEMON_ALREADY_RUNNING: i32 = 3;
/// The log file's name, in [`log_folder`].
pub const LOG_FILE: &str = "daemon.log";
/// How many of the log's last lines a failed start shows.
const LOG_TAIL_LINES: usize = 10;

/// The daemon's address: `BETTERSTUDIO_DAEMON_ADDR`, or this user's default (decision 0006
/// rule 2).
pub async fn address() -> Result<Address, FrontDoorError> {
    default_address()
        .await
        .map_err(|err| FrontDoorError::client(&err))
}

/// Whether a client failure means nothing answers at the address, as opposed to something
/// answering that isn't safe or isn't right.
fn nothing_answers(err: &ClientError) -> bool {
    matches!(err, ClientError::Io(_))
}

/// What [`ensure_daemon`] found or did.
#[derive(Debug, Clone)]
pub struct Ensured {
    /// Whether this call started the daemon.
    pub started: bool,
    /// The started daemon's process ID, when this call started it.
    pub pid: Option<u32>,
    /// The version of the daemon that answers.
    pub daemon_version: String,
}

/// Makes sure a daemon answers at `address`, starting one if nothing does (decision 0008 rule
/// 7): spawns this executable as `betterstudio daemon run`, detached from the terminal, with
/// stdin and stdout closed and stderr appended to the log file, then polls the address every
/// 50 ms for up to 10 seconds with a `control_hello`. Starters take a lock file beside the log
/// first, so two `betterstudio` processes never both spawn one. A started daemon that still
/// exits 3 found another one holding the address: one started some other way, which this then
/// connects to, or one that is still shutting down, so this spawns another every 500 ms for up to
/// 30 seconds. Any other exit, or no answer in time, fails with exit 3 and the log's last lines.
///
/// For the CLI's own commands only: it opens control connections, which the MCP server must
/// never do (decision 0006 rule 4). The MCP server calls [`ensure_session`].
pub async fn ensure_daemon(address: &Address) -> Result<Ensured, FrontDoorError> {
    let (daemon_version, pid) = ensure_with(address, || async {
        open_control(address, client_name())
            .await
            .map(|control| control.welcome().daemon_version.clone())
    })
    .await
    .map_err(|failure| match failure {
        Failure::Client(err) => FrontDoorError::client(&err),
        Failure::Front(err) => err,
    })?;
    Ok(Ensured {
        started: pid.is_some(),
        pid,
        daemon_version,
    })
}

/// As [`ensure_daemon`], but asks with the project session's own `hello` instead of a
/// `control_hello`, and returns that session (decision 0008 rule 12, 0006 rule 4): for `betterstudio
/// mcp`, which never opens a control connection. Also returns the started daemon's process ID
/// when this call started it. A `hello` the daemon refuses (no project file, say) fails at once
/// with the refusal. `reopened` says that the session replaces one whose connection broke
/// (decision 0014 rule 11).
pub async fn ensure_session(
    address: &Address,
    folder: &Path,
    access: AccessLevel,
    client: ClientName,
    reopened: bool,
) -> Result<(Client, Option<u32>), FrontDoorError> {
    let hello = Hello {
        reopened,
        ..hello_for(folder, access, client)?
    };
    ensure_with(address, || {
        Client::connect(address, &hello, DEFAULT_TIMEOUT)
    })
    .await
    .map_err(|failure| match failure {
        Failure::Client(err) => session_error(&err),
        Failure::Front(err) => err,
    })
}

/// Why [`ensure_with`] failed: the probe's own error, or starting the daemon.
enum Failure {
    Client(ClientError),
    Front(FrontDoorError),
}

/// Whether a probe's failure, while a daemon this process started may still be getting ready,
/// is worth asking again: nothing answers yet, the connection closed, the answer was slow, or
/// the daemon refused with `not_connected`.
fn still_starting(err: &ClientError) -> bool {
    match err {
        ClientError::Io(_) | ClientError::Closed | ClientError::Timeout => true,
        ClientError::Refused(error) => error.code == ErrorCode::NotConnected,
        _ => false,
    }
}

/// The start sequence both [`ensure_daemon`] and [`ensure_session`] follow, with `probe` asking
/// whether a daemon answers. Returns what the probe returned, and the started daemon's process
/// ID when this call started it.
async fn ensure_with<T, F, Fut>(address: &Address, probe: F) -> Result<(T, Option<u32>), Failure>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, ClientError>>,
{
    match probe().await {
        Ok(value) => return Ok((value, None)),
        Err(err) if nothing_answers(&err) => {}
        Err(err) => return Err(Failure::Client(err)),
    }
    let log = log_path(address).map_err(Failure::Front)?;
    // One starter at a time per log folder: a second waits, then finds the first's daemon.
    let _lock = start_lock(&log).await.map_err(Failure::Front)?;
    if let Ok(value) = probe().await {
        return Ok((value, None));
    }
    let held_until = Instant::now() + HELD_TIMEOUT;
    let mut child = spawn_daemon(&log).map_err(Failure::Front)?;
    let mut answer_by = Instant::now() + START_TIMEOUT;
    // Set while no daemon of ours runs, because another holds the address: when to try again.
    let mut retry_at: Option<Instant> = None;
    loop {
        let answer = tokio::time::timeout(POLL_TIMEOUT, probe())
            .await
            .unwrap_or(Err(ClientError::Timeout));
        match answer {
            Ok(value) => {
                // Another daemon may have answered while ours found the address held and exited. If
                // ours hasn't exited yet, it still counts as the one that answered.
                let ours = retry_at.is_none() && matches!(child.try_wait(), Ok(None));
                return Ok((value, ours.then(|| child.id())));
            }
            Err(err) if still_starting(&err) => {}
            Err(err) => return Err(Failure::Client(err)),
        }
        let now = Instant::now();
        if let Some(at) = retry_at {
            if now >= held_until {
                return Err(Failure::Front(start_failed(
                    &format!(
                        "another daemon holds the address, but didn't answer or stop within {} \
                         seconds (if betterstudio started it, its own last lines are further up in \
                         {LOG_FILE})",
                        HELD_TIMEOUT.as_secs()
                    ),
                    &log,
                )));
            }
            if now >= at {
                child = spawn_daemon(&log).map_err(Failure::Front)?;
                answer_by = Instant::now() + START_TIMEOUT;
                retry_at = None;
            }
        } else if let Some(status) = child.try_wait().map_err(|err| Failure::Front(local(err)))? {
            if status.code() != Some(DAEMON_ALREADY_RUNNING) {
                return Err(Failure::Front(start_failed(
                    &format!("the daemon exited with {status} before it answered"),
                    &log,
                )));
            }
            retry_at = Some(now + HELD_RETRY);
        } else if now >= answer_by {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure::Front(start_failed(
                &format!(
                    "the daemon didn't answer within {} seconds",
                    START_TIMEOUT.as_secs()
                ),
                &log,
            )));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// The start lock's file name, beside the log.
const START_LOCK_FILE: &str = "daemon-start.lock";

/// Takes the start lock beside `log`, waiting for another starter at most
/// [`HELD_TIMEOUT`] and [`START_TIMEOUT`] plus a little. Released when the file is dropped. A
/// starter that crashed releases it too: the OS drops a lock with its process.
async fn start_lock(log: &Path) -> Result<File, FrontDoorError> {
    let path = log.with_file_name(START_LOCK_FILE);
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&path)
        .map_err(|err| FrontDoorError::local(format!("couldn't open the start lock: {err}")))?;
    let deadline = Instant::now() + HELD_TIMEOUT + START_TIMEOUT + Duration::from_secs(5);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                tokio::time::sleep(POLL).await;
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(FrontDoorError {
                    code: ErrorCode::NotConnected,
                    message: "another betterstudio is still starting the daemon".into(),
                    exit: exit::DAEMON_UNREACHABLE,
                    details: None,
                });
            }
            Err(fs::TryLockError::Error(err)) => {
                return Err(FrontDoorError::local(format!(
                    "couldn't take the start lock: {err}"
                )));
            }
        }
    }
}

fn local(err: io::Error) -> FrontDoorError {
    FrontDoorError::local(err.to_string())
}

/// A start that failed: exit 3, with the log's last lines.
fn start_failed(what: &str, log: &Path) -> FrontDoorError {
    let tail = log_tail(log).unwrap_or_default();
    let mut message = format!("couldn't start the BetterStudio daemon: {what}");
    if !tail.is_empty() {
        message.push_str("; its log ends:\n");
        message.push_str(&tail);
    }
    FrontDoorError {
        code: ErrorCode::NotConnected,
        message,
        exit: exit::DAEMON_UNREACHABLE,
        details: None,
    }
}

/// The last lines of the log file.
fn log_tail(log: &Path) -> io::Result<String> {
    let mut file = File::open(log)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(16 * 1024)))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    Ok(lines[lines.len().saturating_sub(LOG_TAIL_LINES)..].join("\n"))
}

/// Spawns `<this executable> daemon run`, detached, with stderr appended to `log`.
fn spawn_daemon(log: &Path) -> Result<Child, FrontDoorError> {
    let exe = std::env::current_exe()
        .map_err(|err| FrontDoorError::local(format!("couldn't find this executable: {err}")))?;
    let folder = log
        .parent()
        .ok_or_else(|| FrontDoorError::local("the log file has no folder"))?;
    let mut file = open_log(log)?;
    let _ = writeln!(
        file,
        "betterstudio: starting the daemon ({})",
        env!("CARGO_PKG_VERSION")
    );
    let mut command = Command::new(exe);
    command
        .args(["daemon", "run"])
        // Not the project folder, so the daemon never keeps it in use.
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(file));
    detach(&mut command);
    one_at_a_time(|| command.spawn())
        .map_err(|err| FrontDoorError::local(format!("couldn't start the daemon: {err}")))
}

/// Its own process group, so the terminal's Ctrl-C and hangup don't reach it.
#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

/// No console window, detached from this console, in a new process group. The values are
/// Windows' documented process creation flags (`windows-sys`'s
/// `Win32::System::Threading` constants of the same names).
#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // A pipe this process got as its stdout must not reach the daemon, or whoever reads that
    // pipe waits for the daemon to exit.
    betterstudio_sdk::windows::stop_standard_handles_inheriting();
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

/// The folder the daemon's log goes in (decision 0008 rule 7): beside the socket on macOS and
/// Linux, `%LOCALAPPDATA%\BetterStudio\` on Windows.
pub fn log_folder(address: &Address) -> Result<PathBuf, FrontDoorError> {
    #[cfg(unix)]
    {
        let Address::Socket(path) = address else {
            return Err(FrontDoorError::local("a named pipe address on Unix"));
        };
        Path::new(path)
            .parent()
            .filter(|folder| !folder.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| FrontDoorError::local("the socket path has no folder"))
    }
    #[cfg(windows)]
    {
        let _ = address;
        let base = std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                FrontDoorError::local("LOCALAPPDATA isn't set, so there's no folder for the log")
            })?;
        Ok(PathBuf::from(base).join("BetterStudio"))
    }
}

/// The log file's path, creating its folder with user-only permissions if needed.
pub fn log_path(address: &Address) -> Result<PathBuf, FrontDoorError> {
    let folder = log_folder(address)?;
    prepare_log_folder(&folder)?;
    Ok(folder.join(LOG_FILE))
}

/// Unix: the socket's folder, made with mode 0700 as the daemon makes it, or checked to be a
/// real folder of this user's with mode 0700 (decision 0006 rule 3).
#[cfg(unix)]
fn prepare_log_folder(folder: &Path) -> Result<(), FrontDoorError> {
    use std::os::unix::fs::DirBuilderExt;
    match fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => {
            return Err(FrontDoorError::local(format!(
                "couldn't make the daemon's folder: {err}"
            )));
        }
    }
    let meta = fs::symlink_metadata(folder).map_err(local)?;
    let uid = betterstudio_sdk::client::current_uid().map_err(local)?;
    betterstudio_sdk::client::check_socket_folder(&meta, uid).map_err(|err| {
        FrontDoorError::local(format!("the daemon's folder can't hold its log: {err}"))
    })
}

/// Windows: `%LOCALAPPDATA%` is in the user's profile, which only that user (and
/// administrators) can reach; the folder inherits that.
#[cfg(windows)]
fn prepare_log_folder(folder: &Path) -> Result<(), FrontDoorError> {
    fs::create_dir_all(folder)
        .map_err(|err| FrontDoorError::local(format!("couldn't make the log's folder: {err}")))
}

/// Opens the log for appending, creating it user-only (mode 0600 on Unix).
fn open_log(log: &Path) -> Result<File, FrontDoorError> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(log)
        .map_err(|err| FrontDoorError::local(format!("couldn't open the daemon's log: {err}")))
}

fn report(command: DaemonCommand, outcome: DaemonOutcome) -> DaemonReport {
    DaemonReport {
        command,
        side_effects: match command {
            DaemonCommand::Status => SideEffects::ReadOnly,
            DaemonCommand::Start | DaemonCommand::Stop => SideEffects::ChangesDaemon,
        },
        outcome,
        daemon_version: None,
        pid: None,
        status: None,
        error: None,
    }
}

fn failed(out: Output, command: DaemonCommand, err: &FrontDoorError) -> u8 {
    if out.json {
        let mut report = report(command, DaemonOutcome::Failed);
        report.error = Some(err.report().error);
        out.json(&report);
    } else {
        eprintln!("betterstudio: {}", err.message);
    }
    err.exit
}

fn not_running(out: Output, command: DaemonCommand) -> u8 {
    if out.json {
        out.json(&report(command, DaemonOutcome::NotRunning));
    } else {
        out.line("The BetterStudio daemon isn't running.");
    }
    exit::DAEMON_UNREACHABLE
}

/// `betterstudio daemon start`.
pub async fn start(out: Output) -> u8 {
    let command = DaemonCommand::Start;
    let address = match address().await {
        Ok(address) => address,
        Err(err) => return failed(out, command, &err),
    };
    match ensure_daemon(&address).await {
        Ok(ensured) => {
            let outcome = if ensured.started {
                DaemonOutcome::Started
            } else {
                DaemonOutcome::AlreadyRunning
            };
            if out.json {
                let mut report = report(command, outcome);
                report.daemon_version = Some(ensured.daemon_version);
                report.pid = ensured.pid;
                out.json(&report);
            } else if ensured.started {
                out.line(&format!(
                    "Started the BetterStudio daemon {}. Stop it with `betterstudio daemon stop`.",
                    ensured.daemon_version
                ));
            } else {
                out.line(&format!(
                    "The BetterStudio daemon {} is already running.",
                    ensured.daemon_version
                ));
            }
            exit::SUCCESS
        }
        Err(err) => failed(out, command, &err),
    }
}

/// `betterstudio daemon stop`: `daemon.shutdown` over a control connection (decision 0006 rule
/// 4), then waits until the address stops answering. The daemon may still be shutting down then;
/// a start waits for it ([`ensure_daemon`]).
pub async fn stop(out: Output) -> u8 {
    let command = DaemonCommand::Stop;
    let address = match address().await {
        Ok(address) => address,
        Err(err) => return failed(out, command, &err),
    };
    let mut control = match open_control(&address, client_name()).await {
        Ok(control) => control,
        Err(err) if nothing_answers(&err) => return not_running(out, command),
        Err(err) => return failed(out, command, &FrontDoorError::client(&err)),
    };
    let version = control.welcome().daemon_version.clone();
    let request = control.request("daemon.shutdown", 1, json!({}));
    match control.call(&request).await {
        Ok(result) if result.status == Status::Succeeded => {}
        Ok(result) => {
            let message = result.errors.first().map_or_else(
                || "the daemon refused to stop".into(),
                |e| e.message.clone(),
            );
            let err = FrontDoorError {
                code: result
                    .errors
                    .first()
                    .map_or(ErrorCode::Internal, |e| e.code),
                message,
                exit: exit::exit_code(&result),
                details: None,
            };
            return failed(out, command, &err);
        }
        Err(err) => return failed(out, command, &FrontDoorError::client(&err)),
    }
    drop(control);
    let deadline = Instant::now() + STOP_TIMEOUT;
    while Connection::open(&address, POLL_TIMEOUT).await.is_ok() {
        if Instant::now() >= deadline {
            let err = FrontDoorError::local(format!(
                "the daemon was asked to stop but still answers after {} seconds",
                STOP_TIMEOUT.as_secs()
            ));
            return failed(out, command, &err);
        }
        tokio::time::sleep(POLL).await;
    }
    if out.json {
        let mut report = report(command, DaemonOutcome::Stopped);
        report.daemon_version = Some(version);
        out.json(&report);
    } else {
        out.line(
            "The BetterStudio daemon is stopping: it takes no new work, and ends once what is \
             under way has finished or been cut short. That can take about 10 seconds, or longer \
             during a test run.",
        );
    }
    exit::SUCCESS
}

/// `betterstudio daemon status`: `daemon.status` over a control connection; never starts
/// anything.
pub async fn status(out: Output) -> u8 {
    let command = DaemonCommand::Status;
    let address = match address().await {
        Ok(address) => address,
        Err(err) => return failed(out, command, &err),
    };
    let mut control = match open_control(&address, client_name()).await {
        Ok(control) => control,
        Err(err) if nothing_answers(&err) => return not_running(out, command),
        Err(err) => return failed(out, command, &FrontDoorError::client(&err)),
    };
    let version = control.welcome().daemon_version.clone();
    let request = control.request("daemon.status", 1, json!({}));
    let result = match control.call(&request).await {
        Ok(result) => result,
        Err(err) => return failed(out, command, &FrontDoorError::client(&err)),
    };
    if result.status != Status::Succeeded {
        let code = exit::exit_code(&result);
        let err = FrontDoorError {
            code: result
                .errors
                .first()
                .map_or(ErrorCode::Internal, |e| e.code),
            message: betterstudio_sdk::frontdoor::summarize(&result),
            exit: code,
            details: None,
        };
        return failed(out, command, &err);
    }
    if out.json {
        let mut report = report(command, DaemonOutcome::Running);
        report.daemon_version = Some(version);
        report.status = result.output;
        out.json(&report);
    } else {
        let output = result.output.unwrap_or_default();
        out.line(&format!(
            "The BetterStudio daemon {version} is running: {} session(s) open, up {} s, run {}.",
            output["sessions"],
            output["uptime_seconds"],
            output["daemon_run"].as_str().unwrap_or("unknown")
        ));
        // Which agents are connected (decision 0013 rule 8). A daemon older than 1.9 lists none.
        for client in output["clients"].as_array().into_iter().flatten() {
            let part = |field: &str| client[field].as_str().unwrap_or("unknown");
            out.line(&format!(
                "  {} {} ({})",
                part("name"),
                part("version"),
                part("access")
            ));
        }
    }
    exit::SUCCESS
}
