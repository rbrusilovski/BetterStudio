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

    /// Lets the next thing that waits for a cue go on: what an `answer_late` or `work_late` with
    /// `cue`, or `sync_on_cue`, holds back in the fake.
    pub fn cue(&self) {
        use std::io::Write as _;
        let mut cues = std::fs::OpenOptions::new();
        let mut cues = cues.create(true).append(true).open(self.cues()).unwrap();
        cues.write_all(b"!").unwrap();
    }

    /// Forgets the cues given so far: a server started later waits for its first one again.
    pub fn take_cues_back(&self) {
        std::fs::remove_file(self.cues()).expect("a cue was given");
    }

    fn cues(&self) -> PathBuf {
        PathBuf::from(format!("{}.cue", self.path().display()))
    }

    /// The world file a fake started with [`fake_args_with_state`] keeps (roadmap 1.7).
    pub fn state(&self) -> PathBuf {
        self.dir.path().join("world.json")
    }

    /// Every fake process that logged its `pid` line.
    pub fn pids(&self) -> Vec<u32> {
        self.lines()
            .iter()
            .filter_map(|l| l.strip_prefix("pid ")?.parse().ok())
            .collect()
    }

    /// Whether the fake with this ID from [`Self::pids`] still runs. It locks its `.alive` file
    /// until it exits. Its ID alone can't tell, because Windows soon gives a finished process's
    /// ID to a new one. The ID is still asked about when the file is locked, because Windows may
    /// let go of a finished process's lock a little late.
    pub fn runs(&self, pid: u32) -> bool {
        let alive = format!("{}.{pid}.alive", self.path().display());
        let alive = std::fs::File::open(alive).expect("the fake made its .alive file");
        // Shared, so two checks at once don't take each other for the fake.
        match alive.try_lock_shared() {
            Ok(()) => false,
            Err(std::fs::TryLockError::WouldBlock) => process_exists(pid),
            Err(std::fs::TryLockError::Error(err)) => panic!("check the .alive file: {err}"),
        }
    }

    /// Checks that every fake process this log names has exited, waiting up to 5 s for each.
    pub fn assert_all_gone(&self) {
        let pids = self.pids();
        assert!(!pids.is_empty(), "no fake logged its pid");
        for pid in pids {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while self.runs(pid) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(!self.runs(pid), "fake {pid} is still running");
        }
    }
}

/// [`fake_args`], plus the world file in `log`'s folder, so restarts keep the world.
pub fn fake_args_with_state(scenario: &str, log: &LogDir) -> Vec<String> {
    let mut args = fake_args(scenario, log);
    args.extend([
        "--state".to_string(),
        log.state().to_string_lossy().into_owned(),
    ]);
    args
}

/// A connection configuration for the fake in `scenario` with its world file in `log`'s
/// folder, 5 s caps on `initialize` and `tools/list`, and `call_timeout` on each call.
pub fn world_config(
    scenario: &str,
    log: &LogDir,
    call_timeout: std::time::Duration,
) -> betterstudio_adapter_studio::ConnectionConfig {
    use betterstudio_adapter_studio::connection::{LaunchCommand, LaunchPlan};
    let mut config = betterstudio_adapter_studio::ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args_with_state(scenario, log)),
    ));
    config.call_timeout = call_timeout;
    config.init_timeout = std::time::Duration::from_secs(5);
    config.second_readback_after = std::time::Duration::from_millis(100);
    config
}

/// How long a test that isn't about time waits for each answer, so that a machine that pauses for some
/// seconds doesn't fail it. A test that needs a call to run out of time says how soon itself.
pub const PATIENT: std::time::Duration = std::time::Duration::from_secs(60);

/// [`world_config`], with [`PATIENT`] waits.
pub fn patient_config(
    scenario: &str,
    log: &LogDir,
) -> betterstudio_adapter_studio::ConnectionConfig {
    let mut config = world_config(scenario, log, PATIENT);
    config.init_timeout = PATIENT;
    config
}

/// [`patient_config`], except that a write that hangs is cut off after 5 s.
pub fn cut_off_config(
    scenario: &str,
    log: &LogDir,
) -> betterstudio_adapter_studio::ConnectionConfig {
    if scenario.contains("hang") {
        return world_config(scenario, log, std::time::Duration::from_secs(5));
    }
    patient_config(scenario, log)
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

/// Whether any process has this ID, asked of the OS (not of our handle). For a fake, ask
/// [`LogDir::runs`]: the ID may be another process's by now.
fn process_exists(pid: u32) -> bool {
    if cfg!(windows) {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("run tasklist");
        assert!(out.status.success(), "tasklist failed: {out:?}");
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

/// An adapter whose server is the fake, in `scenario`, logging to `log`, with [`PATIENT`] waits.
pub fn adapter(scenario: &str, log: &LogDir) -> betterstudio_adapter_studio::StudioAdapter {
    adapter_with_timeouts(scenario, log, PATIENT, PATIENT)
}

/// [`adapter`], with this cap on each `tools/call`.
pub fn adapter_with_timeout(
    scenario: &str,
    log: &LogDir,
    call_timeout: std::time::Duration,
) -> betterstudio_adapter_studio::StudioAdapter {
    let init_timeout = std::time::Duration::from_secs(5);
    adapter_with_timeouts(scenario, log, call_timeout, init_timeout)
}

fn adapter_with_timeouts(
    scenario: &str,
    log: &LogDir,
    call_timeout: std::time::Duration,
    init_timeout: std::time::Duration,
) -> betterstudio_adapter_studio::StudioAdapter {
    use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args(scenario, log)),
    ));
    config.call_timeout = call_timeout;
    config.init_timeout = init_timeout;
    config.second_readback_after = std::time::Duration::from_millis(100);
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
    config.call_timeout = PATIENT;
    config.init_timeout = PATIENT;
    betterstudio_adapter_studio::StudioAdapter::new(config)
}

/// The fake's one Studio.
pub const STUDIO: &str = "<studio-id-1>";
