//! Tools: the operations that do production work, such as inspecting a mesh (roadmap 2A, spec
//! §13.3, §19 and §20). `toolkit/README.md` says how to add one and how its runs end.
//!
//! A tool is an ordinary operation in the registry, so sessions, permissions, scopes and both front
//! doors treat it like any other. Written as a [`Tool`] and added with
//! [`Registry::add_tool`](crate::registry::Registry::add_tool), it also gets what every tool must
//! have, once, here:
//!
//! - It says what it needs, what it can leave behind and its limits
//!   ([`ToolFacts`](betterstudio_protocol::ToolFacts) in its descriptor).
//! - A wrong input, or a file it may not read, is refused before any of it runs, and the message
//!   names the field.
//! - It has a time limit, and a program it runs ([`ToolRun::program`]) is gone soon after it, with
//!   everything that program started.
//! - Its answer never takes more than [`TOOL_ANSWER_BYTES`]. A bigger one is saved in the
//!   project's `.betterstudio/answers/`.
//!
//! Every tool is `read_only` for now: it changes nothing in the project or the place, so a
//! read-only session can run it. One that changes something needs a way to report its changes
//! first (roadmap 3B).

mod answer;
#[cfg(feature = "test-support")]
pub mod test_tool;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{
    DurationClass, ErrorCode, OperationError, SideEffects, TOOL_ANSWER_BYTES, ToolFact, ToolFacts,
    ToolLimits, Warning,
};
use betterstudio_toolkit::process::{self, Ended, Limits, STOP_TIME};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub(crate) use answer::fit;
pub use answer::{SavedFile, ToolOutput};

use crate::paths::ScopedPath;
use crate::registry::{BadInput, Context, Handler, OperationInfo, Outcome};

/// The most seconds any tool may work.
pub const MOST_SECONDS: u32 = 120;

/// How long after its time limit a tool's answer may come: its program is stopped first. The
/// descriptor's `deadline_seconds` is the time limit plus this.
pub const STOP_SECONDS: u32 = 5;
const _: () = assert!(STOP_TIME.as_secs() < STOP_SECONDS as u64);

/// The name, in [`ToolInfo::needs`], of an open Roblox Studio.
pub const STUDIO: &str = "studio";

/// The name, in [`ToolFacts::changes`], of the answers saved because they are too big. Every tool
/// has it.
pub const SAVED_ANSWERS: &str = "saved_answers";

/// The most a tool's program may write to stdout.
const PROGRAM_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// How many warnings one run may give, and how long each may be, so they never crowd out the
/// answer.
const MOST_WARNINGS: usize = 20;
const WARNING_CHARS: usize = 300;

/// What a tool says about itself.
#[derive(Debug, Clone)]
pub struct ToolInfo {
    /// Two or more dotted lowercase segments, such as `mesh.inspect`.
    pub name: &'static str,
    /// The tool's version. It goes up whenever the same input could give another answer: a changed
    /// input or output, but also a changed measurement or a fixed mistake. Skills name the version
    /// they were made for.
    pub version: u32,
    /// What it does, in one line.
    pub description: &'static str,
    /// How long it is expected to take.
    pub duration: DurationClass,
    /// What it costs to run, for people.
    pub cost: &'static str,
    /// What has to be there for it to run: a snake_case name such as [`STUDIO`], and what it is
    /// for.
    pub needs: &'static [(&'static str, &'static str)],
    /// What a run can leave behind besides a saved answer, such as a step in Studio's undo
    /// history: a snake_case name and what it means.
    pub changes: &'static [(&'static str, &'static str)],
    /// The longest a run may work: 1 to [`MOST_SECONDS`].
    pub time_seconds: u32,
    /// The largest file it reads, if it reads any.
    pub file_bytes: Option<u64>,
}

/// One tool. See the [module's documentation](self) for what it gets for free.
pub trait Tool: Send + Sync + 'static {
    /// Its input: a struct that refuses unknown fields (`#[serde(deny_unknown_fields)]`).
    type Input: DeserializeOwned + JsonSchema;
    /// Its answer. All numbers say their unit, and positions their axes (spec §19).
    type Output: Serialize + JsonSchema;

    /// Its name, version, needs, changes and limits.
    fn info(&self) -> ToolInfo;

    /// Refuses, with [`bad_value`], an input whose values are of the right type but can't be used.
    fn check(&self, _input: &Self::Input) -> Result<(), OperationError> {
        Ok(())
    }

    /// The files the input names, each with its field. They are checked before the tool runs, and
    /// [`ToolRun::files`] has them in this order.
    fn files<'i>(&self, _input: &'i Self::Input) -> Vec<(&'static str, &'i str)> {
        Vec::new()
    }

    /// Does the work. An error with code `timeout` says it ran out of time; the other endings are
    /// in `toolkit/README.md`.
    fn run(&self, run: &ToolRun<'_>, input: Self::Input) -> Result<Self::Output, OperationError>;
}

/// A file a tool may read: inside the project and the session's scope, and not over the tool's
/// size limit.
#[derive(Debug, Clone)]
pub struct CheckedFile {
    /// Where it is, with links resolved.
    pub path: ScopedPath,
    /// Its size when it was checked.
    pub bytes: u64,
}

/// One run of a tool, as the tool sees it.
pub struct ToolRun<'a> {
    ctx: &'a Context<'a>,
    info: &'a ToolInfo,
    ends: Instant,
    files: Vec<CheckedFile>,
    warnings: RefCell<Vec<Warning>>,
}

impl ToolRun<'_> {
    /// The request, its session and the daemon.
    pub fn ctx(&self) -> &Context<'_> {
        self.ctx
    }

    /// When the tool's time is up.
    pub fn ends(&self) -> Instant {
        self.ends
    }

    /// The files [`Tool::files`] named, in its order.
    pub fn files(&self) -> &[CheckedFile] {
        &self.files
    }

    /// Tells the agent something that didn't stop the run.
    pub fn warn(&self, message: &str) {
        let mut warnings = self.warnings.borrow_mut();
        if warnings.len() < MOST_WARNINGS {
            warnings.push(Warning {
                message: one_line(message).chars().take(WARNING_CHARS).collect(),
                resource: None,
            });
        }
    }

    /// Checks a file as those of [`Tool::files`] are, for one the tool only learns of while it
    /// runs. `field` is the input's field to name in the refusal.
    pub fn check_file(&self, field: &str, path: &str) -> Result<CheckedFile, OperationError> {
        check_file(self.ctx, self.info, field, path)
    }

    /// Saves `bytes` in the project's `.betterstudio/answers/`, for something an answer points to,
    /// such as a picture. `extension` has no dot. The same bytes always give the same file.
    pub fn save(&self, extension: &str, bytes: &[u8]) -> Result<SavedFile, OperationError> {
        let project = self.ctx.project_session()?.project();
        answer::save(project, self.info.name, extension, bytes)
    }

    /// Runs a program until it exits or the tool's time is up. When this returns, the program and
    /// everything it started is gone. Its stdin is empty.
    ///
    /// A program that is missing is `capability_unavailable` (`program_missing`), one that runs out
    /// of time `timeout` (`time_limit`), and one that exits with a failure or says too much
    /// `internal` (`program_failed`, `too_much_output`); each name is the error's `details.reason`.
    pub fn program(&self, command: Command) -> Result<ProgramOutput, OperationError> {
        let limits = Limits {
            ends: self.ends,
            stdout_bytes: PROGRAM_OUTPUT_BYTES,
        };
        let name = self.info.name;
        let finished = process::run(command, limits).map_err(|err| {
            let missing = err.kind() == std::io::ErrorKind::NotFound;
            let (code, reason) = if missing {
                (ErrorCode::CapabilityUnavailable, "program_missing")
            } else {
                (ErrorCode::Internal, "program_not_started")
            };
            failure(
                code,
                format!("the program {name} needs couldn't be started: {err}"),
                json!({ "reason": reason }),
            )
        })?;
        let left = if finished.all_gone {
            ""
        } else {
            self.warn(
                "The program this tool ran, or one it started, may still be running: the computer \
                 didn't confirm in time that it is gone.",
            );
            ", but the computer didn't confirm in time that all of it is gone"
        };
        let complaint = || {
            let text = String::from_utf8_lossy(&finished.stderr);
            let last: Vec<char> = text.trim().chars().rev().take(1000).collect();
            last.into_iter().rev().collect::<String>()
        };
        match finished.ended {
            Ended::Exited(status) if status.success() => Ok(ProgramOutput {
                stdout: finished.stdout,
                stderr: finished.stderr,
            }),
            Ended::Exited(status) => Err(failure(
                ErrorCode::Internal,
                format!("the program {name} runs failed ({status}); details.stderr has its words"),
                json!({
                    "reason": "program_failed",
                    "exit_code": status.code(),
                    "stderr": complaint(),
                    "all_gone": finished.all_gone,
                }),
            )),
            Ended::TimedOut => {
                let seconds = self.info.time_seconds;
                Err(failure(
                    ErrorCode::Timeout,
                    format!(
                        "{name} was still working at its {seconds} s limit, so it and everything it \
                         started was stopped{left}"
                    ),
                    json!({
                        "reason": "time_limit",
                        "limit_seconds": seconds,
                        "all_gone": finished.all_gone,
                    }),
                ))
            }
            Ended::TooMuchOutput => Err(failure(
                ErrorCode::Internal,
                format!("the program {name} runs wrote far too much, so it was stopped{left}"),
                json!({ "reason": "too_much_output", "all_gone": finished.all_gone }),
            )),
        }
    }
}

/// What a program that succeeded said.
#[derive(Debug)]
pub struct ProgramOutput {
    /// All it wrote to stdout.
    pub stdout: Vec<u8>,
    /// The last 8 KiB it wrote to stderr.
    pub stderr: Vec<u8>,
}

/// The refusal of a value a tool can't use: `invalid_request`, naming `field`. `problem` completes
/// the sentence, such as "must be 1 to 10".
pub fn bad_value(field: &str, problem: &str) -> OperationError {
    refuse_field(field, "bad_value", &format!(" {problem}"))
}

fn refuse_field(field: &str, reason: &str, problem: &str) -> OperationError {
    failure(
        ErrorCode::InvalidRequest,
        format!("`{field}`{problem}"),
        json!({ "field": field, "reason": reason }),
    )
}

fn failure(code: ErrorCode, message: String, details: Value) -> OperationError {
    OperationError {
        code,
        message,
        resource: None,
        details: Some(details),
        retriable: false,
    }
}

/// Checks a file a tool was given: inside the project, in scope, there, a file, and not too big.
fn check_file(
    ctx: &Context<'_>,
    info: &ToolInfo,
    field: &str,
    path: &str,
) -> Result<CheckedFile, OperationError> {
    let most = info
        .file_bytes
        .expect("a tool that reads files gives file_bytes");
    let scoped = ctx.resolve_path(path).map_err(|mut err| {
        err.message = format!("`{field}`: {}", err.message);
        let details = err.details.get_or_insert_with(|| json!({}));
        details["field"] = json!(field);
        // The session's scope is the one thing that refuses a path without a reason of its own.
        if err.code == ErrorCode::PermissionDenied && details.get("reason").is_none() {
            details["reason"] = json!("outside_scope");
        }
        err
    })?;
    let found = match fs::metadata(scoped.path()) {
        Ok(found) => found,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(refuse_field(
                field,
                "not_found",
                " names a file that isn't there",
            ));
        }
        Err(err) => {
            let problem = format!(" names a file that can't be read: {err}");
            return Err(refuse_field(field, "unreadable", &problem));
        }
    };
    if !found.is_file() {
        return Err(refuse_field(field, "not_a_file", " doesn't name a file"));
    }
    let bytes = found.len();
    if bytes > most {
        return Err(failure(
            ErrorCode::InvalidRequest,
            format!(
                "`{field}` names a file of {bytes} bytes, and {} reads at most {most}",
                info.name
            ),
            json!({ "field": field, "reason": "too_large", "bytes": bytes, "limit_bytes": most }),
        ));
    }
    Ok(CheckedFile {
        path: scoped,
        bytes,
    })
}

/// Reads a tool's input, saying in which field it doesn't fit.
pub(crate) fn parse<T: DeserializeOwned>(input: Value) -> Result<T, BadInput> {
    serde_path_to_error::deserialize(input).map_err(|err| {
        let reason = err.inner().to_string();
        let at = err.path().to_string();
        // The path of a missing or unknown field can end at the object that should hold it.
        let field = match (field_named(&reason), at.as_str()) {
            (Some(name), ".") => name.to_string(),
            (Some(name), at) if at != name && !at.ends_with(&format!(".{name}")) => {
                format!("{at}.{name}")
            }
            _ => at,
        };
        BadInput {
            reason,
            field: Some(field),
        }
    })
}

/// The field serde's reason is about, when it is about a field and not a value.
fn field_named(reason: &str) -> Option<&str> {
    ["missing field `", "unknown field `", "duplicate field `"]
        .iter()
        .find_map(|start| reason.strip_prefix(start))
        .and_then(|rest| rest.split('`').next())
}

/// The refusal of an input that doesn't fit the tool's schema. A reason about a value may quote it,
/// so that one is only in `details`.
pub(crate) fn bad_field(field: &str, reason: &str) -> OperationError {
    let problem = match field_named(reason) {
        Some(_) if reason.starts_with("missing") => " is missing from the input",
        Some(_) if reason.starts_with("unknown") => " isn't a field of this tool's input",
        Some(_) => " is given twice",
        None => " has a value of the wrong type or form; see details.reason",
    };
    failure(
        ErrorCode::InvalidRequest,
        format!("`{field}`{problem}"),
        json!({ "field": field, "reason": reason }),
    )
}

/// A [`Tool`] as the registry's [`Handler`]: the checks before it, the time limit around it, and
/// the size limit after it.
pub(crate) struct ToolHandler<T> {
    tool: T,
    info: ToolInfo,
}

impl<T: Tool> ToolHandler<T> {
    pub(crate) fn new(tool: T) -> Self {
        let info = tool.info();
        assert!(
            (1..=MOST_SECONDS).contains(&info.time_seconds),
            "tool {}: its time limit must be 1 to {MOST_SECONDS} seconds",
            info.name
        );
        Self { tool, info }
    }
}

fn facts(list: &[(&str, &str)]) -> Vec<ToolFact> {
    list.iter()
        .map(|(name, description)| ToolFact {
            name: name.to_string(),
            description: description.to_string(),
        })
        .collect()
}

impl<T: Tool> Handler for ToolHandler<T> {
    type Input = T::Input;
    type Output = ToolOutput<T::Output>;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: self.info.name,
            version: self.info.version,
            description: self.info.description,
            side_effects: SideEffects::ReadOnly,
            duration: self.info.duration,
            cost: self.info.cost,
            needs_editor: self.info.needs.iter().any(|(name, _)| *name == STUDIO),
            deadline_seconds: Some(self.info.time_seconds + STOP_SECONDS),
        }
    }

    fn tool(&self) -> Option<ToolFacts> {
        let mut changes = facts(self.info.changes);
        changes.extend(facts(&[(
            SAVED_ANSWERS,
            "An answer over the size limit is saved as a file in the project's \
             .betterstudio/answers/.",
        )]));
        Some(ToolFacts {
            needs: facts(self.info.needs),
            changes,
            limits: ToolLimits {
                time_seconds: self.info.time_seconds,
                file_bytes: self.info.file_bytes,
                answer_bytes: TOOL_ANSWER_BYTES,
            },
        })
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: T::Input,
    ) -> Result<Outcome<ToolOutput<T::Output>>, OperationError> {
        let ends = Instant::now() + Duration::from_secs(self.info.time_seconds.into());
        let project = ctx.project_session()?.project();
        // A tool has no revision to compare (decision 0005 rule 2), and a repeat with a key would
        // get the first answer, however old.
        if ctx.request().expected_revision.is_some() {
            return Err(refuse_field(
                "expected_revision",
                "not_taken",
                " can't be given to a tool: there is no revision to compare it with",
            ));
        }
        if ctx.request().idempotency_key.is_some() {
            return Err(refuse_field(
                "idempotency_key",
                "not_taken",
                " can't be given to a tool: a repeat would get the first answer, even if something \
                 changed since",
            ));
        }
        self.tool.check(&input)?;
        let files = self
            .tool
            .files(&input)
            .into_iter()
            .map(|(field, path)| check_file(ctx, &self.info, field, path))
            .collect::<Result<_, _>>()?;
        let run = ToolRun {
            ctx,
            info: &self.info,
            ends,
            files,
            warnings: RefCell::default(),
        };
        let mut outcome = Outcome::empty();
        if ctx.dry_run() {
            run.warn("Dry run: the input and its files are fine, and nothing ran.");
        } else {
            let answer = crate::deadline::within(ends, || self.tool.run(&run, input));
            match answer {
                Ok(answer) => {
                    let warnings = run.warnings.borrow();
                    outcome.output =
                        Some(answer::give(project, self.info.name, answer, &warnings)?);
                }
                Err(err) => outcome.errors.push(err),
            }
        }
        outcome.warnings = run.warnings.into_inner();
        Ok(outcome)
    }
}
