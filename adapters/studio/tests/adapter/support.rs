//! Helpers shared by the adapter's integration tests.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// The fake Studio MCP server, built by Cargo for these tests.
pub fn fake_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_betterstudio-fake-studio-mcp"))
}

/// The recorded-reply folder.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// A temporary folder for the fake's request log; removed when dropped.
pub struct LogDir {
    dir: tempfile::TempDir,
}

impl LogDir {
    /// A new, empty folder.
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("temp dir"),
        }
    }

    /// The log file's path.
    pub fn path(&self) -> PathBuf {
        self.dir.path().join("requests.log")
    }

    /// Every line the fake logged.
    pub fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.path())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// How many logged lines equal `line`.
    pub fn count(&self, line: &str) -> usize {
        self.lines().iter().filter(|l| *l == line).count()
    }
}

/// The fake's arguments for a scenario, logging to `log`.
pub fn fake_args(scenario: &str, log: &LogDir) -> Vec<String> {
    vec![
        "--scenario".into(),
        scenario.into(),
        "--log".into(),
        log.path().to_string_lossy().into_owned(),
    ]
}

/// Whether a process with this ID still exists, asked of the OS (not of our handle).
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

/// An adapter whose server is the fake, in `scenario`, logging to `log`.
pub fn adapter(scenario: &str, log: &LogDir) -> betterstudio_adapter_studio::StudioAdapter {
    adapter_with_timeout(scenario, log, std::time::Duration::from_secs(5))
}

/// [`adapter`], with this cap on each `tools/call`.
pub fn adapter_with_timeout(
    scenario: &str,
    log: &LogDir,
    call_timeout: std::time::Duration,
) -> betterstudio_adapter_studio::StudioAdapter {
    use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args(scenario, log)),
    ));
    config.call_timeout = call_timeout;
    config.init_timeout = std::time::Duration::from_secs(5);
    betterstudio_adapter_studio::StudioAdapter::new(config)
}

/// [`adapter`], with the fake sync tool reading the mapping file `sync` (Phase 4.3).
pub fn adapter_with_sync(
    scenario: &str,
    log: &LogDir,
    sync: &Path,
) -> betterstudio_adapter_studio::StudioAdapter {
    use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
    let mut args = fake_args(scenario, log);
    args.extend(["--sync".to_string(), sync.to_string_lossy().into_owned()]);
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(args),
    ));
    config.call_timeout = std::time::Duration::from_secs(5);
    config.init_timeout = std::time::Duration::from_secs(5);
    betterstudio_adapter_studio::StudioAdapter::new(config)
}

/// The fake's one Studio.
pub const STUDIO: &str = "<studio-id-1>";
