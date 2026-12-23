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
/// Its time limit.
pub const TIME_SECONDS: u32 = 3;
/// Its file size limit.
pub const FILE_BYTES: u64 = 1000;

/// Adds the tool if [`PROGRAM_VAR`] is set.
pub fn add_if_asked(registry: &mut Registry) {
    if let Some(program) = std::env::var_os(PROGRAM_VAR) {
        registry.add_tool(TestTool {
            program: program.into(),
        });
    }
}

struct TestTool {
    program: std::path::PathBuf,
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
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TestInput {
    mode: Mode,
    #[serde(default)]
    letters: u32,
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
            needs: &[("stubborn_program", "The test's own program.")],
            changes: &[("test_pids", "The program writes its process IDs to a file.")],
            time_seconds: TIME_SECONDS,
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
        let mut command = Command::new(&self.program);
        let pids = std::env::var_os(PIDS_VAR).unwrap_or_default();
        match input.mode {
            Mode::Say => command.arg("say").arg(input.letters.to_string()),
            Mode::Hang => command.arg("hang").arg(pids),
            Mode::Leave => command.arg("leave").arg(pids),
            Mode::Crash => command.arg("crash"),
        };
        let output = run.program(command)?;
        Ok(TestAnswer {
            said: String::from_utf8_lossy(&output.stdout).into_owned(),
            file_bytes: run.files().first().map(|file| file.bytes),
        })
    }
}
