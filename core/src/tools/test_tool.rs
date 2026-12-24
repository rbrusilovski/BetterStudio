//! Test-only (the `test-support` feature; never in a shipped daemon): `test.tool`, which runs the
//! toolkit's stubborn program, so that what every tool shares can be tested through a real daemon
//! before, and apart from, the real tools.

use std::process::Command;

use betterstudio_protocol::{DurationClass, OperationError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Tool, ToolInfo, ToolRun, bad_value};
use crate::registry::Registry;

/// The program `test.tool` runs. The daemon has the tool only when this is set.
pub const PROGRAM_VAR: &str = "BETTERSTUDIO_TEST_TOOL";
/// The file in which the program writes its process ID and that of the second one it starts.
pub const PIDS_VAR: &str = "BETTERSTUDIO_TEST_TOOL_PIDS";
/// Its time limit, unless [`SECONDS_VAR`] gives another.
pub const TIME_SECONDS: u32 = 3;
/// Its time limit in seconds, for tests of runs that go on for longer.
pub const SECONDS_VAR: &str = "BETTERSTUDIO_TEST_TOOL_SECONDS";
/// What it needs, which is always there.
pub const NEED: (&str, &str) = ("stubborn_program", "The test's own program.");
/// Its file size limit.
pub const FILE_BYTES: u64 = 1000;

/// Adds the tool if [`PROGRAM_VAR`] is set.
pub fn add_if_asked(registry: &mut Registry) {
    if let Some(program) = std::env::var_os(PROGRAM_VAR) {
        registry.add_tool(TestTool {
            program: program.into(),
            time_seconds: std::env::var(SECONDS_VAR).map_or(TIME_SECONDS, |seconds| {
                seconds.parse().expect("a number of seconds")
            }),
        });
    }
}

struct TestTool {
    program: std::path::PathBuf,
    time_seconds: u32,
}

/// What the program should do.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Mode {
    /// Say `letters` letters.
    Say,
    /// Start a second program, ignore every polite request to stop, and never end.
    Hang,
    /// Start a second program and exit without it.
    Leave,
    /// Fail.
    Crash,
    /// Leave something running that nothing finds and that holds the output open.
    Escape,
    /// The same, but the output is whole.
    EscapeQuietly,
    /// Run no program. In every mode the tool then works for `seconds` in the daemon, without
    /// watching the clock.
    Work,
    /// Run no program, and look at the clock all the time until the run is over.
    Wait,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TestInput {
    mode: Mode,
    /// Another program to run before it. How that one ends is ignored.
    #[serde(default)]
    first: Option<Mode>,
    #[serde(default)]
    letters: u32,
    #[serde(default)]
    seconds: u8,
    #[serde(default)]
    warnings: u8,
    /// A file in the project.
    #[serde(default)]
    file: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct TestAnswer {
    said: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_bytes: Option<u64>,
}

impl TestTool {
    /// The program for `mode`, unless it runs none.
    fn command(&self, mode: Mode, letters: u32) -> Option<Command> {
        let mut command = Command::new(&self.program);
        let pids = std::env::var_os(PIDS_VAR).unwrap_or_default();
        match mode {
            Mode::Say => command.arg("say").arg(letters.to_string()),
            Mode::Hang => command.arg("hang").arg(pids),
            Mode::Leave => command.arg("leave").arg(pids),
            Mode::Crash => command.arg("crash"),
            Mode::Escape => command.arg("escape"),
            Mode::EscapeQuietly => command.arg("escape-quietly"),
            Mode::Work | Mode::Wait => return None,
        };
        Some(command)
    }
}

impl Tool for TestTool {
    type Input = TestInput;
    type Output = TestAnswer;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "test.tool",
            version: 7,
            description: "Runs a stubborn program, for BetterStudio's own tests.",
            duration: DurationClass::Seconds,
            cost: "None.",
            needs: &[NEED],
            changes: &[("test_pids", "The program writes its process IDs to a file.")],
            time_seconds: self.time_seconds,
            file_bytes: Some(FILE_BYTES),
        }
    }

    fn check(&self, input: &TestInput) -> Result<(), OperationError> {
        if input.letters > 1_000_000 {
            return Err(bad_value("letters", "must be at most 1000000"));
        }
        Ok(())
    }

    fn files<'i>(&self, input: &'i TestInput) -> Vec<(&'static str, &'i str)> {
        input.file.iter().map(|f| ("file", f.as_str())).collect()
    }

    fn run(&self, run: &ToolRun<'_>, input: TestInput) -> Result<TestAnswer, OperationError> {
        if let Some(first) = input.first.and_then(|mode| self.command(mode, 0)) {
            let _ = run.program(first);
        }
        for n in 0..input.warnings {
            run.warn(&format!("Warning {n}."));
        }
        if let Mode::Wait = input.mode {
            loop {
                run.check_time()?;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let said = match self.command(input.mode, input.letters) {
            Some(command) => run.program(command)?.stdout,
            None => b"worked".to_vec(),
        };
        std::thread::sleep(std::time::Duration::from_secs(input.seconds.into()));
        Ok(TestAnswer {
            said: String::from_utf8_lossy(&said).into_owned(),
            file_bytes: run.files().first().map(|file| file.bytes),
        })
    }
}
