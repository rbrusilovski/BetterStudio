//! Helpers shared by the CLI's integration tests: a throwaway daemon address per test, the real
//! `betterstudio` binary run as a person would run it, drop guards that stop every daemon and
//! fake Studio server a test started, and project folders.
//!
//! Every CLI process gets `BETTERSTUDIO_STUDIO_MCP` pointing at the fake Studio MCP server, so a
//! daemon it starts can never start the real `StudioMCP`. On Windows each test also gets its own
//! `LOCALAPPDATA`, so the daemon's log is the test's own.

#![allow(dead_code)]

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use betterstudio_core::project::{InitOptions, Project};
use betterstudio_protocol::channel::ADDRESS_ENV;
use betterstudio_protocol::{AccessLevel, OperationResult, StudioChoice};
use betterstudio_toolkit::blender::{choice_file, write_choice};
use betterstudio_toolkit::process::one_at_a_time;
use serde_json::Value;
use tempfile::TempDir;

/// The longest any single wait in these tests may take.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// How long a test waits for a `sync.write_script` at its longest `wait_seconds` (30): longer
/// than the front doors' own allowance for it (its 55 s deadline plus 10 s, decision 0010 rule
/// 18), so a front door timing out shows as its own result, not as the test giving up.
pub const LONG_TIMEOUT: Duration = Duration::from_secs(90);

/// The fake's one Studio, and the fixture part tests read and write.
pub const STUDIO: &str = "<studio-id-1>";
pub const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";

/// One test's world: its own daemon address, log folder and fake Studio server settings.
pub struct Env {
    /// `BETTERSTUDIO_DAEMON_ADDR`.
    pub address: OsString,
    /// Holds the socket's parent folder (Unix) and `LOCALAPPDATA` (Windows).
    dir: TempDir,
    /// The fake server's request log.
    pub fake: FakeLog,
    scenario: String,
    extra: Vec<(String, OsString)>,
}

impl Env {
    /// A fresh address and the fake server in its `normal` scenario.
    pub fn new() -> Self {
        Self::with_scenario("normal")
    }

    /// A fresh address and the fake server in `scenario`.
    pub fn with_scenario(scenario: &str) -> Self {
        // A short path under /tmp: macOS's sun_path is 104 bytes and its TMPDIR is long.
        #[cfg(unix)]
        let dir = tempfile::Builder::new()
            .prefix("bc")
            .tempdir_in("/tmp")
            .unwrap();
        #[cfg(windows)]
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let address = dir.path().join("d").join("s.sock").into_os_string();
        #[cfg(windows)]
        let address = OsString::from(format!(
            r"\\.\pipe\betterstudio-cli-test-{}-{}",
            std::process::id(),
            unique()
        ));
        Self {
            address,
            dir,
            fake: FakeLog::new(),
            scenario: scenario.into(),
            extra: Vec::new(),
        }
    }

    /// Sets one more environment variable for every CLI process.
    pub fn set(&mut self, name: &str, value: impl Into<OsString>) {
        self.extra.push((name.into(), value.into()));
    }

    /// The folder this test's daemon log goes in: beside the socket on Unix, under
    /// `LOCALAPPDATA` on Windows.
    pub fn log_folder(&self) -> PathBuf {
        #[cfg(unix)]
        {
            Path::new(&self.address).parent().unwrap().to_path_buf()
        }
        #[cfg(windows)]
        {
            self.appdata().join("BetterStudio")
        }
    }

    pub fn log_file(&self) -> PathBuf {
        self.log_folder().join("daemon.log")
    }

    /// The temporary folder holding this test's address (Unix) or `LOCALAPPDATA` (Windows).
    pub fn base(&self) -> &Path {
        self.dir.path()
    }

    #[cfg(windows)]
    fn appdata(&self) -> PathBuf {
        self.dir.path().join("appdata")
    }

    /// The environment every CLI process of this test gets.
    pub fn vars(&self) -> Vec<(String, OsString)> {
        let mut vars = vec![
            (ADDRESS_ENV.to_string(), self.address.clone()),
            (
                "BETTERSTUDIO_STUDIO_MCP".into(),
                OsString::from(env!("CARGO_BIN_EXE_betterstudio-cli-fake-studio-mcp")),
            ),
            (
                "BETTERSTUDIO_FAKE_SCENARIO".into(),
                self.scenario.clone().into(),
            ),
            (
                "BETTERSTUDIO_FAKE_LOG".into(),
                self.fake.path().into_os_string(),
            ),
        ];
        #[cfg(windows)]
        {
            std::fs::create_dir_all(self.appdata()).unwrap();
            vars.push(("LOCALAPPDATA".into(), self.appdata().into_os_string()));
        }
        vars.extend(self.extra.iter().cloned());
        vars
    }

    /// Runs `betterstudio <args>` in the current folder.
    pub fn cli(&self, args: &[&str]) -> Run {
        self.cli_in(None, args)
    }

    /// Runs `betterstudio <args>` in the current folder, waiting at most `timeout` for it.
    pub fn cli_within(&self, timeout: Duration, args: &[&str]) -> Run {
        self.cli_in_within(None, timeout, args)
    }

    /// Runs `betterstudio <args>` in `cwd`.
    pub fn cli_in(&self, cwd: Option<&Path>, args: &[&str]) -> Run {
        self.cli_in_within(cwd, TIMEOUT, args)
    }

    fn cli_in_within(&self, cwd: Option<&Path>, timeout: Duration, args: &[&str]) -> Run {
        Run::wait(self.spawn(cwd, args), args, timeout)
    }

    /// Starts `betterstudio <args>` in `cwd` without waiting for it.
    fn spawn(&self, cwd: Option<&Path>, args: &[&str]) -> Child {
        let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio"));
        command
            .args(args)
            .envs(self.vars())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        spawn_one_at_a_time(&mut command).expect("the betterstudio binary starts")
    }

    /// Starts `betterstudio <args>`, for a test that does something to it while it runs.
    pub fn start(&self, args: &[&str]) -> Going {
        Going(Some(self.spawn(None, args)))
    }

    /// Whether a daemon answers at this test's address, asked with `daemon status` (which never
    /// starts one).
    pub fn answers(&self) -> bool {
        let run = self.cli(&["daemon", "status"]);
        match run.code {
            0 => true,
            3 => false,
            other => panic!("daemon status exited {other}: {run:?}"),
        }
    }

    /// Stops the daemon with `betterstudio daemon stop` and checks the address no longer
    /// answers.
    pub fn stop_and_check(&self) {
        let run = self.cli(&["daemon", "stop"]);
        assert_eq!(run.code, 0, "{run:?}");
        assert!(
            !self.answers(),
            "the daemon still answers after daemon stop"
        );
    }
}

/// Starts `command` while no other test thread is starting a process: on macOS an auto-started daemon
/// could otherwise hold this child's stdout open, and [`Run::wait`]'s inherited-pipe check would fail
/// for a reason that isn't the CLI's (seen in
/// `daemon_two_concurrent_starts_end_with_exactly_one_daemon` on macOS CI).
pub fn spawn_one_at_a_time(command: &mut Command) -> std::io::Result<Child> {
    one_at_a_time(|| command.spawn())
}

/// A `betterstudio` run that is still going. Dropping it kills it.
pub struct Going(Option<Child>);

impl Going {
    fn child(&mut self) -> &mut Child {
        self.0.as_mut().expect("still going")
    }

    /// Presses Ctrl-C, as far as a program can: a terminal sends SIGINT too.
    #[cfg(unix)]
    pub fn ctrl_c(&mut self) {
        let pid = self.child().id().to_string();
        let sent = Command::new("kill").args(["-INT", &pid]).status();
        assert!(sent.expect("run kill").success());
    }

    /// Kills it outright.
    pub fn kill(mut self) {
        self.child().kill().unwrap();
        self.child().wait().unwrap();
    }

    /// Waits for it to end by itself.
    pub fn end(mut self) -> Run {
        let child = self.0.take().expect("still going");
        Run::wait(child, &["(started by the test)"], TIMEOUT)
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// `betterstudio mcp`, spoken to line by line, so that a test decides exactly what is sent and when
/// stdin closes, and sees everything that comes back. Dropping it kills the server.
pub struct RawMcp {
    child: Child,
    stdin: Option<std::process::ChildStdin>,
    lines: mpsc::Receiver<Value>,
}

impl RawMcp {
    /// Starts it for `project` and gets through `initialize`.
    pub fn start(env: &Env, project: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio"));
        command
            .arg("mcp")
            .arg("--project")
            .arg(project)
            .envs(env.vars())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = spawn_one_at_a_time(&mut command).expect("betterstudio mcp starts");
        let stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufRead::lines(stdout).map_while(Result::ok) {
                let _ = tx.send(serde_json::from_str(&line).expect("a JSON message"));
            }
        });
        let stdin = child.stdin.take();
        let mut mcp = Self {
            child,
            stdin,
            lines,
        };
        let client = serde_json::json!({ "name": "betterstudio-test", "version": "0.0.0" });
        let hello = serde_json::json!({
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client,
        });
        mcp.request(0, "initialize", hello);
        assert_eq!(mcp.next()["id"], 0);
        mcp.notify("notifications/initialized", serde_json::json!({}));
        mcp
    }

    fn send(&mut self, message: &Value) {
        use std::io::Write;
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{message}").expect("the server reads");
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(&serde_json::json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub fn request(&mut self, id: u64, method: &str, params: Value) {
        self.send(&serde_json::json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        }));
    }

    /// The next message from the server.
    pub fn next(&self) -> Value {
        self.lines.recv_timeout(TIMEOUT).expect("a message")
    }

    /// Closes stdin, as a client does that is done.
    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// Waits until the server has exited by itself, and gives what it still said.
    pub fn exited(mut self) -> Vec<Value> {
        let deadline = Instant::now() + TIMEOUT;
        while self.child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "betterstudio mcp still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
        self.lines.iter().collect()
    }
}

impl Drop for RawMcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// One finished `betterstudio` run.
#[derive(Debug)]
pub struct Run {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    /// Waits for the CLI to exit (at most `timeout`) and for its stdout and stderr to close.
    /// A pipe that stays open after the CLI has exited means a process it started (an
    /// auto-started daemon) inherited it, which would leave an MCP client waiting forever: that
    /// fails the test.
    fn wait(mut child: Child, args: &[&str], timeout: Duration) -> Self {
        let (out_tx, out_rx) = mpsc::channel();
        let (err_tx, err_rx) = mpsc::channel();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            let _ = out_tx.send(text);
        });
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            let _ = err_tx.send(text);
        });
        let deadline = Instant::now() + timeout;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("betterstudio {args:?} didn't exit within {timeout:?}");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let pipe_wait = Duration::from_secs(10);
        let stdout = out_rx.recv_timeout(pipe_wait).unwrap_or_else(|_| {
            panic!("betterstudio {args:?} exited but its stdout stayed open: a process it started holds it")
        });
        let stderr = err_rx.recv_timeout(pipe_wait).unwrap_or_else(|_| {
            panic!("betterstudio {args:?} exited but its stderr stayed open: a process it started holds it")
        });
        Self {
            code: status.code().expect("an exit code"),
            stdout,
            stderr,
        }
    }

    /// stdout as exactly one JSON value on one line.
    pub fn json(&self) -> Value {
        let lines: Vec<&str> = self.stdout.lines().collect();
        assert_eq!(lines.len(), 1, "exactly one line on stdout: {self:?}");
        serde_json::from_str(lines[0]).unwrap_or_else(|err| panic!("not JSON ({err}): {self:?}"))
    }

    /// stdout as a result envelope, checked with `OperationResult::from_json`.
    pub fn envelope(&self) -> OperationResult {
        let lines: Vec<&str> = self.stdout.lines().collect();
        assert_eq!(lines.len(), 1, "exactly one line on stdout: {self:?}");
        OperationResult::from_json(lines[0]).unwrap_or_else(|err| panic!("{err}: {self:?}"))
    }
}

/// `betterstudio daemon run` in the foreground as this test's child, for tests about other
/// commands. Stopped on drop: `daemon stop` first, then killed if it is still running.
pub struct Foreground<'a> {
    env: &'a Env,
    child: Child,
}

impl<'a> Foreground<'a> {
    pub fn start(env: &'a Env) -> Self {
        Self::start_with(env, &[])
    }

    /// As [`Foreground::start`], with `extra` environment variables after the test's own (so
    /// one of them replaces the test's value).
    pub fn start_with(env: &'a Env, extra: &[(&str, &str)]) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio"));
        command
            .args(["daemon", "run"])
            .envs(env.vars())
            .envs(extra.iter().copied())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = spawn_one_at_a_time(&mut command).expect("the betterstudio binary starts");
        let mut daemon = Self { env, child };
        let deadline = Instant::now() + TIMEOUT;
        while !env.answers() {
            if let Some(status) = daemon.child.try_wait().unwrap() {
                panic!("the daemon exited early with {status}");
            }
            assert!(Instant::now() < deadline, "the daemon didn't answer");
            std::thread::sleep(Duration::from_millis(50));
        }
        daemon
    }

    /// Stops it with `daemon stop` and checks it exits 0 and the address no longer answers.
    pub fn stop(mut self) {
        self.env.stop_and_check();
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(0));
                return;
            }
            assert!(Instant::now() < deadline, "the daemon didn't exit");
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Foreground<'_> {
    /// Kills it, as a crash would: no `daemon stop`, so its sessions' connections just break.
    pub fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Foreground<'_> {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.env.cli(&["daemon", "stop"]);
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.child.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Env {
    /// How many project sessions the daemon has open, from `daemon status --json` (a control
    /// connection, which isn't counted).
    pub fn sessions(&self) -> u64 {
        let run = self.cli(&["daemon", "status", "--json"]);
        assert_eq!(run.code, 0, "{run:?}");
        run.json()["status"]["sessions"].as_u64().unwrap()
    }

    /// Polls [`Env::sessions`] until it is `n` or [`TIMEOUT`] passes, and returns the last count:
    /// the daemon drops a closed session asynchronously, so one read right after a client exits
    /// can still count it.
    pub fn wait_sessions(&self, n: u64) -> u64 {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let count = self.sessions();
            if count == n || Instant::now() >= deadline {
                return count;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Starts `betterstudio mcp --project <folder> <extra>` as an MCP client would, with
    /// `rmcp`'s own client over the child's stdin and stdout, and waits for `initialize`.
    pub async fn mcp(&self, folder: &Path, extra: &[&str]) -> McpClient {
        self.mcp_as(&Agent::named("betterstudio-test", "0.0.0"), folder, extra)
            .await
    }

    /// As [`Env::mcp`], for the agent client `agent`: its name in `initialize`, and only the
    /// environment variables it passes on.
    pub async fn mcp_as(&self, agent: &Agent, folder: &Path, extra: &[&str]) -> McpClient {
        use rmcp::model::{ClientCapabilities, ClientConfig, Implementation, ProtocolVersion};
        use rmcp::service::{ClientLifecycleMode, ClientServiceExt};
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_betterstudio"));
        command.arg("mcp").arg("--project").arg(folder).args(extra);
        if let Some(passed) = agent.passes_only {
            command.env_clear();
            for name in passed {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
        }
        // The test's own variables: a throwaway daemon address, and the fake Studio.
        command.envs(self.vars());
        let server = rmcp::transport::TokioChildProcess::builder(command).stderr(Stdio::null());
        let (transport, _) = one_at_a_time(|| server.spawn()).expect("betterstudio mcp starts");
        let pid = transport.id().expect("a process ID");
        let client = ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new(agent.name.clone(), agent.version.clone()),
        );
        let lifecycle = if agent.skips_initialize {
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::NO_INITIALIZE],
            }
        } else {
            ClientLifecycleMode::Initialize
        };
        let service = client.serve_with_lifecycle(transport, lifecycle);
        let service = tokio::time::timeout(TIMEOUT, service)
            .await
            .expect("the first request answered in time")
            .expect("the MCP session started");
        McpClient {
            service: Some(service),
            pid,
        }
    }
}

/// An agent client, as far as `betterstudio mcp` can tell one from another (decision 0013 rule 9).
pub struct Agent {
    /// The name it gives in `initialize`.
    pub name: String,
    /// The version it gives.
    pub version: String,
    /// The only environment variables it passes to an MCP server; all of them when `None`.
    pub passes_only: Option<&'static [&'static str]>,
    /// Speaks MCP 2026-07-28, which has no `initialize`: it names itself in every request.
    pub skips_initialize: bool,
}

impl Agent {
    /// A client that passes its whole environment on.
    pub fn named(name: &str, version: &str) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            passes_only: None,
            skips_initialize: false,
        }
    }

    /// Claude Code, which passes its whole environment on.
    pub fn claude_code() -> Self {
        Self::named("claude-code", "2.1.334")
    }

    /// Codex, which starts a server with only a short list of variables: `DEFAULT_ENV_VARS` in
    /// `codex-rs/rmcp-client/src/utils.rs`, and on Windows `WINDOWS_CORE_ENV_VARS` in
    /// `codex-rs/protocol/src/shell_environment.rs` (github.com/openai/codex, `main`, read
    /// 2026-12-20). Its `clientInfo` name is `codex-mcp-client`
    /// (`codex-rs/codex-mcp/src/rmcp_client.rs`).
    pub fn codex() -> Self {
        #[cfg(windows)]
        const PASSED: &[&str] = &[
            "PATH",
            "PATHEXT",
            "SHELL",
            "COMSPEC",
            "SYSTEMROOT",
            "WINDIR",
            "SYSTEMDRIVE",
            "USERNAME",
            "USERDOMAIN",
            "USERPROFILE",
            "HOMEDRIVE",
            "HOMEPATH",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "PROGRAMW6432",
            "PROGRAMDATA",
            "LOCALAPPDATA",
            "APPDATA",
            "TEMP",
            "TMP",
            "TMPDIR",
            "POWERSHELL",
            "PWSH",
        ];
        #[cfg(not(windows))]
        const PASSED: &[&str] = &[
            "HOME",
            "LOGNAME",
            "PATH",
            "SHELL",
            "USER",
            "__CF_USER_TEXT_ENCODING",
            "LANG",
            "LC_ALL",
            "TERM",
            "TMPDIR",
            "TZ",
        ];
        Self {
            passes_only: Some(PASSED),
            ..Self::named("codex-mcp-client", "0.98.0")
        }
    }
}

/// A running `betterstudio mcp` and the `rmcp` client talking to it. Dropping it kills the
/// server if it still runs; [`McpClient::close`] closes its stdin and checks it exits.
pub struct McpClient {
    service: Option<rmcp::service::RunningService<rmcp::RoleClient, rmcp::model::ClientConfig>>,
    /// The server's process ID.
    pub pid: u32,
}

impl McpClient {
    fn service(
        &self,
    ) -> &rmcp::service::RunningService<rmcp::RoleClient, rmcp::model::ClientConfig> {
        self.service.as_ref().expect("still open")
    }

    /// What the server said in `initialize`.
    pub fn server_info(&self) -> rmcp::model::ServerPeerInfo {
        (*self.service().peer_info().expect("initialized")).clone()
    }

    /// Every tool the server lists.
    pub async fn tools(&self) -> Vec<rmcp::model::Tool> {
        self.try_tools().await.expect("tools/list")
    }

    /// Every tool the server lists, or the protocol error as it came.
    pub async fn try_tools(&self) -> Result<Vec<rmcp::model::Tool>, rmcp::ServiceError> {
        self.service().list_all_tools().await
    }

    /// Calls `tool` with `arguments` (a JSON object); a protocol error fails the test.
    pub async fn call(&self, tool: &str, arguments: Value) -> rmcp::model::CallToolResult {
        self.try_call(tool, arguments)
            .await
            .unwrap_or_else(|err| panic!("{tool} failed: {err}"))
    }

    /// Calls `tool` with `arguments`, returning a protocol error as it came.
    pub async fn try_call(
        &self,
        tool: &str,
        arguments: Value,
    ) -> Result<rmcp::model::CallToolResult, rmcp::ServiceError> {
        self.try_call_within(TIMEOUT, tool, arguments).await
    }

    /// As [`Self::try_call`], waiting at most `timeout` for the answer.
    pub async fn try_call_within(
        &self,
        timeout: Duration,
        tool: &str,
        arguments: Value,
    ) -> Result<rmcp::model::CallToolResult, rmcp::ServiceError> {
        let Value::Object(arguments) = arguments else {
            panic!("tool arguments are a JSON object")
        };
        let params =
            rmcp::model::CallToolRequestParams::new(tool.to_string()).with_arguments(arguments);
        tokio::time::timeout(timeout, self.service().peer().call_tool(params))
            .await
            .expect("tools/call answered in time")
    }

    /// Closes the client, which closes the server's stdin, and checks the server exits.
    pub async fn close(mut self) {
        let service = self.service.take().expect("still open");
        let _ = tokio::time::timeout(TIMEOUT, service.cancel()).await;
        wait_gone(self.pid);
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        // Once closed, the server has exited and its ID may already be another process's.
        if self.service.is_some() && process_exists(self.pid) {
            kill(self.pid);
        }
    }
}

/// A runtime for a test's async part (the MCP client).
pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A tool result's `structuredContent`.
pub fn structured(result: &rmcp::model::CallToolResult) -> Value {
    result
        .structured_content
        .clone()
        .unwrap_or_else(|| panic!("no structuredContent: {result:?}"))
}

/// A tool result's first text.
pub fn text(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .first()
        .and_then(|c| c.as_text())
        .map(|t| t.text.clone())
        .unwrap_or_default()
}

/// A daemon started by the CLI itself (`daemon start`, `connect`): not this test's child. On
/// drop, `daemon stop`; only if that fails are the recorded process IDs killed if they still run.
pub struct Started<'a> {
    env: &'a Env,
    pub pids: Vec<u32>,
}

impl<'a> Started<'a> {
    pub fn new(env: &'a Env) -> Self {
        Self {
            env,
            pids: Vec::new(),
        }
    }
}

impl Drop for Started<'_> {
    fn drop(&mut self) {
        // 0 is stopped and 3 is not running: the recorded IDs may already be other processes'.
        if matches!(self.env.cli(&["daemon", "stop"]).code, 0 | 3) {
            return;
        }
        for pid in &self.pids {
            if process_exists(*pid) {
                kill(*pid);
            }
        }
    }
}

/// Runs `args` and stops the daemon once Studio's server has been asked for its open Studios `n`
/// times, which it doesn't answer the last time.
pub fn stopped_while_listing(n: usize, args: &[&str]) -> Run {
    let env = Env::with_scenario(&format!("normal,never_answer={n}:list_roblox_studios"));
    let daemon = Foreground::start(&env);
    let going = env.start(args);
    let deadline = Instant::now() + TIMEOUT;
    while env.fake.count("tools/call list_roblox_studios") < n {
        assert!(Instant::now() < deadline, "{:#?}", env.fake.lines());
        std::thread::sleep(Duration::from_millis(25));
    }
    daemon.stop();
    going.end()
}

/// The fake server's request log, in a temporary folder. Kills every fake it lists that is still
/// running when dropped.
pub struct FakeLog {
    dir: TempDir,
}

impl FakeLog {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("requests.log")
    }

    pub fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.path())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Lets the next answer that waits for a `cue` go out.
    pub fn cue(&self) {
        use std::io::Write;
        let cue = format!("{}.cue", self.path().display());
        let mut cues = std::fs::OpenOptions::new();
        let mut cues = cues.create(true).append(true).open(cue).unwrap();
        cues.write_all(b"!").unwrap();
    }

    pub fn count(&self, line: &str) -> usize {
        self.lines().iter().filter(|l| *l == line).count()
    }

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
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("run tasklist");
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    } else {
        // A zombie (exited, not yet reaped) still answers kill -0; `ps` says Z for it.
        let out = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .expect("run ps");
        let stat = String::from_utf8_lossy(&out.stdout);
        out.status.success() && !stat.trim().is_empty() && !stat.trim().starts_with('Z')
    }
}

/// Waits, at most [`TIMEOUT`], until `pid` no longer runs.
pub fn wait_gone(pid: u32) {
    let deadline = Instant::now() + TIMEOUT;
    while process_exists(pid) {
        assert!(Instant::now() < deadline, "process {pid} still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn kill(pid: u32) {
    let _ = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
    } else {
        Command::new("kill").args(["-9", &pid.to_string()]).output()
    };
}

/// A number that differs between calls in one process.
fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::SeqCst)
}

/// A project folder with a project file.
pub fn project(max_access: AccessLevel) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let options = InitOptions {
        roots: Vec::new(),
        max_access,
    };
    Project::init(dir.path(), options).unwrap();
    dir
}

/// A project folder with a project file and the fake's Studio remembered in `studio.json`.
pub fn connected_project() -> TempDir {
    let dir = project(AccessLevel::ReadWrite);
    remember(dir.path(), STUDIO);
    dir
}

/// Writes `studio_id` as the project's remembered Studio.
pub fn remember(folder: &Path, studio_id: &str) {
    let choice = StudioChoice {
        format_version: 1,
        studio_id: studio_id.into(),
        studio_name: None,
        place_name: None,
    };
    betterstudio_sdk::frontdoor::studio::write_choice(folder, &choice).unwrap();
}

/// Every file and folder under `dir`, relative, sorted.
pub fn listing(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            out.push(
                path.strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
            if path.is_dir() {
                walk(base, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// A string path for a command-line argument.
pub fn arg(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

/// The fixture's ModuleScript, as Script Sync wrote it under `scripts/ServerScriptService`.
pub const LOGIC_SCRIPT: &str = "scripts/ServerScriptService/FixtureDoorLogic.luau";

/// [`LOGIC_SCRIPT`]'s text, the same as the fake Studio's `FixtureDoorLogic`.
pub const LOGIC_SCRIPT_SOURCE: &str =
    "--!strict\nlocal Logic = {}\nLogic.Speed = 1\nreturn Logic\n";

/// Writes [`LOGIC_SCRIPT`] into `folder`, maps its folder for Script Sync in
/// `.betterstudio/sync.json`, and points the fake's sync tool at it (`FAKE_STUDIO_SYNC`, its
/// file in `holder`). Call before starting the daemon.
pub fn map_logic_script(env: &mut Env, folder: &Path, holder: &Path) {
    std::fs::create_dir_all(folder.join("scripts/ServerScriptService")).unwrap();
    std::fs::write(folder.join(LOGIC_SCRIPT), LOGIC_SCRIPT_SOURCE).unwrap();
    std::fs::write(
        folder.join(".betterstudio/sync.json"),
        serde_json::json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [{ "dir": "scripts/ServerScriptService", "studio_path": "ServerScriptService" }]
        })
        .to_string(),
    )
    .unwrap();
    let file = holder.join("fake-sync.json");
    std::fs::write(
        &file,
        serde_json::json!({
            "project": folder,
            "scripts": [{ "studio_path": "ServerScriptService.FixtureDoorLogic",
                          "file": LOGIC_SCRIPT, "class_name": "ModuleScript" }]
        })
        .to_string(),
    )
    .unwrap();
    env.set("FAKE_STUDIO_SYNC", file);
}

/// The revision of `bytes` as a file (decision 0009 rule 6).
pub fn file_revision_of(bytes: &[u8]) -> String {
    betterstudio_adapter_filesystem::file_revision(bytes)
        .as_str()
        .to_string()
}

/// Removes the fields decision 0008 rule 14 lets differ between the two front doors' envelopes
/// for the same request, and nothing else: revisions issued by different reads,
/// `daemon.status`' uptime, session count and clients, `project.info`'s session and access,
/// `sync.status` entries' revisions, and the evidence IDs on the result and its changes, which
/// name each run's own records (decision 0012 rule 14).
pub fn normalize_envelope(operation: &str, mut envelope: Value) -> Value {
    let top = envelope.as_object_mut().expect("an envelope is an object");
    top.remove("revision_before");
    top.remove("revision_after");
    top.remove("evidence_ids");
    for change in top
        .get_mut("changes")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(change) = change.as_object_mut() {
            change.remove("evidence_ids");
        }
    }
    if let Some(output) = top.get_mut("output").and_then(Value::as_object_mut) {
        output.remove("revision");
        // The time of the look differs between two calls (decision 0012 rule 14).
        if operation.starts_with("evidence.")
            && let Some(freshness) = output.get_mut("freshness").and_then(Value::as_object_mut)
        {
            freshness.remove("checked_at");
        }
        match operation {
            "daemon.status" => {
                output.remove("uptime_seconds");
                output.remove("sessions");
                output.remove("clients");
            }
            "project.info" => {
                output.remove("session");
                output.remove("access");
            }
            "sync.status" => {
                for list in ["instances", "in_doubt"] {
                    for instance in output
                        .get_mut(list)
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        instance.as_object_mut().unwrap().remove("revision");
                    }
                }
            }
            _ => {}
        }
    }
    envelope
}

/// A folder of the skill fixtures, as if BetterStudio came with them, and a home folder of the
/// test's own ([`home_without_blender`]), so no test sees or changes the person's approvals. Returns
/// the folder that holds both, which must outlive the daemon.
pub fn skills_of_our_own(env: &mut Env) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/skills");
    for name in ["small-fixture", "full-fixture"] {
        copy_folder(&fixtures.join(name), &dir.path().join("skills").join(name));
    }
    let home = dir.path().join("home");
    home_without_blender(&home);
    env.set("BETTERSTUDIO_TEST_SKILLS", dir.path().join("skills"));
    env.set("HOME", &home);
    env.set("USERPROFILE", &home);
    dir
}

/// A folder of the test's own that isn't in the person's home folder, for a knowledge snapshot that
/// a program with a made-up home folder uses. On Windows the usual folder for temporary files is in
/// the real home folder. To that program, approvals there look like a project's.
pub fn folder_outside_home() -> TempDir {
    #[cfg(windows)]
    let parent = std::env::var_os("PUBLIC").expect("Windows sets PUBLIC");
    #[cfg(unix)]
    let parent = "/tmp";
    tempfile::tempdir_in(parent).unwrap()
}

/// Adds a later version of one of [`skills_of_our_own`], before the daemon starts: the same package
/// with another version number.
pub fn a_later_version(skills: &TempDir, name: &str, old: &str, new: &str) {
    let skills = skills.path().join("skills");
    let folder = skills.join(format!("{name}-{new}"));
    copy_folder(&skills.join(name), &folder);
    let toml = std::fs::read_to_string(folder.join("skill.toml")).unwrap();
    let line = format!("\nversion = \"{old}\"\n");
    assert!(toml.contains(&line), "{toml}");
    let toml = toml.replace(&line, &format!("\nversion = \"{new}\"\n"));
    std::fs::write(folder.join("skill.toml"), toml).unwrap();
}

/// Makes a home folder that holds only the person's choice of a Blender that is gone. So a test gives
/// the same on a computer with Blender as on one without.
pub fn home_without_blender(home: &Path) {
    write_choice(&choice_file(home), &home.join("gone")).unwrap();
}

/// Copies a folder with all in it.
pub fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}
