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
//! - It has a time limit. A program it runs ([`ToolRun::program`]) is gone soon after it, with
//!   everything that program started, and a run that goes past it is never a success.
//! - It can be cancelled (decision 0017), and then its programs are gone just as soon.
//! - At most [`MOST_RUNS`] runs go on at once in the daemon.
//! - If its own work goes on too long after its time limit or a cancel, the channel answers without
//!   it.
//! - Its answer never takes more than [`TOOL_ANSWER_BYTES`]. A bigger one is saved in the
//!   project's `.betterstudio/answers/`.
//!
//! A tool that only reads files can also give an earlier answer again while nothing it came from has
//! changed (`reuse.rs`), and one that needs Blender finds it with `blender.rs` and runs it with
//! `ToolRun::blender`, in the system's sandbox if there is one.
//!
//! Every [`Tool`] is `read_only`: it changes nothing in the project or the place, so a read-only
//! session can run it. An operation that changes something reports its changes as any other
//! [`Handler`] does. `asset.import` (roadmap 2E) is one that is a tool too: it gives its own
//! [`ToolFacts`], made with [`ToolInfo::facts`], takes one of the [`Runs`], and calls
//! `Context::sends_change` right before it sends its change.

mod answer;
mod blend_files;
pub(crate) mod blender;
mod input;
pub mod mesh_inspect;
pub mod mesh_report;
mod reader;
mod reuse;
pub mod rig_inspect;
pub mod studio_capture;
#[cfg(feature = "test-support")]
pub mod test_tool;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{
    DurationClass, ErrorCode, OperationError, OperationName, OperationResult, ProjectId,
    SideEffects, TOOL_ANSWER_BYTES, ToolFact, ToolFacts, ToolLimits, Warning,
};
use betterstudio_toolkit::blender::Script;
use betterstudio_toolkit::blender::sandbox::{Checked, NotStarted, SandboxLabel};
use betterstudio_toolkit::process::{self, Ended, Finished, Limits, Over, STOP_TIME, Stop};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Notify;

pub use answer::{SavedFile, ToolOutput};
pub(crate) use answer::{fit, fits, save};
pub(crate) use input::parse;
pub use reader::read_if_asked;

use self::blender::Found;
use crate::paths::ScopedPath;
use crate::registry::{Context, Handler, OperationInfo, Outcome};

/// The most seconds any tool may work.
pub const MOST_SECONDS: u32 = 120;

/// How long after its time limit a tool's answer may come: its program is stopped first. The
/// descriptor's `deadline_seconds` is the time limit plus this.
pub const STOP_SECONDS: u32 = 5;
const _: () = assert!(STOP_TIME.as_secs() < STOP_SECONDS as u64);

/// Why a run was cancelled, in its error's `details.reason`: its client asked, or went away
/// (decision 0017 rules 1 and 5).
pub const CANCEL_REQUESTED: &str = "cancel_requested";

/// The same, when the daemon was told to stop (decision 0017 rule 7).
pub const DAEMON_STOPPING: &str = "daemon_stopping";

/// The most tool runs at once, over all sessions. Each may be a program as heavy as Blender, so one
/// more is refused, not kept waiting.
pub const MOST_RUNS: usize = 8;

/// The most runs of one project that may go on after they were given up, before no more are started in
/// it.
const MOST_STUCK: usize = 4;

/// The name, in [`ToolInfo::needs`], of an open Roblox Studio.
pub const STUDIO: &str = "studio";

/// The longest a `studio_id` may be, in bytes. Studio's are 36.
const STUDIO_ID_BYTES: usize = 256;

/// The name, in [`ToolFacts::changes`], of the answers saved because they are too big. Every tool
/// has it.
pub const SAVED_ANSWERS: &str = "saved_answers";

/// The most a tool's program may write to stdout.
const PROGRAM_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// The most memory a tool's program may use. All that run at once may use
/// [half of the computer's](process::shared_bytes) together.
pub const PROGRAM_MEMORY: u64 = 8 << 30;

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

impl ToolInfo {
    /// What the descriptor says of it beyond an ordinary operation's.
    pub(crate) fn facts(&self) -> ToolFacts {
        let mut changes = facts(self.changes);
        changes.extend(facts(&[(
            SAVED_ANSWERS,
            "An answer over the size limit is saved as a file in the project's \
             .betterstudio/answers/.",
        )]));
        ToolFacts {
            needs: facts(self.needs),
            changes,
            limits: ToolLimits {
                time_seconds: self.time_seconds,
                file_bytes: self.file_bytes,
                answer_bytes: TOOL_ANSWER_BYTES,
            },
        }
    }
}

/// One tool. See the [module's documentation](self) for what it gets for free.
pub trait Tool: Send + Sync + 'static {
    /// Its input: a struct that refuses unknown fields (`#[serde(deny_unknown_fields)]`).
    type Input: DeserializeOwned + JsonSchema;
    /// Its answer. All numbers say their unit, and positions their axes (spec §19).
    type Output: Serialize + JsonSchema;

    /// Its name, version, needs, changes and limits.
    fn info(&self) -> ToolInfo;

    /// The earliest version that this one still fits: a skill tested with that version, or any
    /// since, may run this one, and is told that it wasn't tested with it (decision 0019 rule 3).
    /// Say so only if the same input still works, every field of the answer keeps its meaning and
    /// unit, and it needs and changes nothing new. Without it, such a skill stops, which is safe:
    /// a wrong yes lets a skill misread an answer.
    fn fits_since(&self) -> Option<u32> {
        None
    }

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

/// When a tool that may work for `seconds` has to end: earlier if it is run for a skill, whose
/// command has less time left.
pub(crate) fn ends_after(seconds: u32) -> Instant {
    let ends = Instant::now() + Duration::from_secs(seconds.into());
    crate::deadline::current().map_or(ends, |most| most.min(ends))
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
    reused: Cell<bool>,
    /// Whether every program it ran so far was seen to be gone.
    all_gone: Cell<bool>,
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

    /// Tells the agent something that didn't stop the run. Only the first 20 are given.
    pub fn warn(&self, message: &str) {
        let mut warnings = self.warnings.borrow_mut();
        warnings.push(warning(message));
        warnings.truncate(MOST_WARNINGS);
    }

    /// As [`ToolRun::warn`], but it comes first, so no number of others can crowd it out.
    fn warn_first(&self, message: &str) {
        let mut warnings = self.warnings.borrow_mut();
        warnings.insert(0, warning(message));
        warnings.truncate(MOST_WARNINGS);
    }

    /// Says that the answer is an earlier run's ([`ToolOutput::reused`]).
    fn is_reused(&self) {
        self.reused.set(true);
    }

    /// Fails with `timeout` once the tool's time is up, and with `cancelled` once the run is
    /// cancelled. Work done in Rust can't be stopped from outside, so a tool calls this in every
    /// loop that could be long.
    pub fn check_time(&self) -> Result<(), OperationError> {
        self.in_time()?;
        match self.ctx.stop.asked() {
            Some(why) => Err(cancelled(self.info.name, why, self.all_gone.get())),
            None => Ok(()),
        }
    }

    fn in_time(&self) -> Result<(), OperationError> {
        if Instant::now() < self.ends {
            return Ok(());
        }
        Err(out_of_time(self.info, self.all_gone.get()))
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

    /// Runs a program until it exits, the tool's time is up or the run is cancelled. When this
    /// returns, the program and everything it started is gone. Its stdin is empty, and it gets only
    /// the environment [`process::run`] passes on.
    ///
    /// A program that is missing is `capability_unavailable` (`program_missing`), one that runs out
    /// of time `timeout` (`time_limit`), one that a cancel stops `cancelled` (its reason), and one
    /// that exits with a failure, says or uses too much or whose result can't be read whole
    /// `internal` (`program_failed`, `program_killed`, `too_much_output`, `too_much_memory`,
    /// `tools_use_too_much_memory`, `result_lost`); each name is the error's `details.reason`.
    pub fn program(&self, command: Command) -> Result<ProgramOutput, OperationError> {
        self.program_within(command, PROGRAM_MEMORY, PROGRAM_OUTPUT_BYTES)
    }

    /// As [`ToolRun::program`], with limits of its own on its memory and on what it writes to stdout.
    fn program_within(
        &self,
        command: Command,
        memory_bytes: u64,
        stdout_bytes: usize,
    ) -> Result<ProgramOutput, OperationError> {
        let limits = self.limits(memory_bytes, stdout_bytes);
        let finished = process::run_until(command, limits, self.ctx.stop)
            .map_err(|err| not_started(self.info.name, &err))?;
        // The end of its words goes in the message too: some agents see only that.
        let words = one_line(String::from_utf8_lossy(&finished.stderr).trim());
        self.ended(finished, memory_bytes).map_err(|mut err| {
            let failed = err.details.as_ref();
            if failed.is_some_and(|details| details["reason"] == json!("program_failed"))
                && !words.is_empty()
            {
                err.message += &format!("; the end of what it said: {:?}", last(&words, 300));
            }
            err
        })
    }

    /// Runs `script` in Blender: the one way for a tool to give Blender a file. It is held to the limits
    /// of [`ToolRun::program`], and to the system's sandbox if there is one. Gives what the answer has to
    /// say of that. An error gets it by itself, in `details.sandbox`, and so does the warning that there
    /// is none.
    ///
    /// Besides the errors of [`ToolRun::program`], it is `capability_unavailable` (`sandbox_not_started`)
    /// if this system has a sandbox that can't be started: then Blender isn't either. It is `internal` if
    /// something got through the sandbox (`sandbox_open`) or nothing shows that it held
    /// (`sandbox_not_confirmed`). Either can be the file's doing, except when Blender ended before it opened
    /// the file: because the check from inside got through, or by itself before the check could say
    /// anything. The message says which.
    fn blender(&self, blender: &Found, script: &Script) -> Result<SandboxLabel, OperationError> {
        let name = self.info.name;
        let limits = self.limits(PROGRAM_MEMORY, PROGRAM_OUTPUT_BYTES);
        // The channel may answer in this run's place before Blender has ended.
        let until_checked = match blender.sandbox.label() {
            SandboxLabel::ON => SandboxLabel::NOT_CONFIRMED,
            none => none,
        };
        self.ctx.gate.label(Some(until_checked));
        let ran = script.run(&blender.program, blender.sandbox, limits, self.ctx.stop);
        let ran = ran.map_err(|err| {
            self.ctx.gate.label(None);
            match err {
                NotStarted::Program(err) => not_started(name, &err),
                NotStarted::Sandbox { why, fix } => failure(
                    ErrorCode::CapabilityUnavailable,
                    format!(
                        "Blender wasn't started, because the sandbox that keeps it away from the rest \
                         of this computer couldn't be: {why}. {fix}"
                    ),
                    json!({ "reason": "sandbox_not_started" }),
                ),
            }
        })?;
        self.ctx.gate.label(Some(ran.sandbox));
        let never_opened_the_file = ran.never_opened_the_file();
        let ended = self.ended(ran.finished, PROGRAM_MEMORY);
        if ran.sandbox != SandboxLabel::NOT_CONFIRMED {
            return ended.map(|_| ran.sandbox);
        }
        if let Some(Checked::GotThrough {
            what,
            before_the_file,
        }) = ran.checked
        {
            let when = if before_the_file {
                "So Blender was ended before it opened any file"
            } else {
                "That was seen only after Blender had ended, so the file may have done it. Nothing of this \
                 run is used. If the file is from a stranger, don't open it"
            };
            let mut err = failure(
                ErrorCode::Internal,
                format!(
                    "the sandbox around Blender doesn't hold on this computer: what ran in it could {}. \
                     {when}. Running it again won't help. Tell the person: BetterStudio needs a fix, \
                     perhaps because the system was updated",
                    what.join(" and ").replace('_', " ")
                ),
                json!({ "reason": "sandbox_open", "got_through": what }),
            );
            err.details.as_mut().expect("it has some")["all_gone"] = json!(self.all_gone.get());
            return Err(err);
        }
        let mut details = match ended {
            // That can be why the check said nothing.
            Err(err) if ended_early(&err) => return Err(err),
            // So can this, but it can also be the file's doing.
            Err(mut err) if err.retriable => {
                err.message += ". Nothing shows that the sandbox around Blender held. If the file is from a \
                                stranger, don't open it, and don't try again with it";
                return Err(err);
            }
            Err(err) => err.details.unwrap_or_default(),
            Ok(_) => json!({}),
        };
        details["reason"] = json!("sandbox_not_confirmed");
        let what = if never_opened_the_file {
            "Blender ended by itself in its sandbox before it opened any file, so there is no answer. The \
             sandbox may keep something from Blender that it needs on this computer. Try once more. If it \
             stays like this, tell the person: BetterStudio may need a fix for this Blender or this system"
        } else {
            "nothing shows that the sandbox around Blender held, so nothing of this run is used. The sandbox \
             may keep something from Blender that it needs, or the file may have broken Blender. If the file \
             is from a stranger, don't open it. If this happens with other files too, tell the person: \
             BetterStudio may need a fix for this Blender or this system"
        };
        Err(failure(ErrorCode::Internal, what.into(), details))
    }

    /// Says that the answer comes from a run of Blender with this label, though Blender isn't run now.
    fn is_from_blender(&self, sandbox: SandboxLabel) {
        self.ctx.gate.label(Some(sandbox));
    }

    fn limits(&self, memory_bytes: u64, stdout_bytes: usize) -> Limits {
        Limits {
            ends: self.ends,
            stdout_bytes,
            memory_bytes: Some(memory_bytes),
        }
    }

    /// What a program that ran within `memory_bytes` said, or the error of how it ended. The message has
    /// none of the program's own words: a file that has taken over Blender could speak to the agent there.
    /// They are in `details.stderr` alone.
    fn ended(
        &self,
        finished: Finished,
        memory_bytes: u64,
    ) -> Result<ProgramOutput, OperationError> {
        let name = self.info.name;
        // What an earlier program of this run left behind counts too.
        let all_gone = self.all_gone.get() && finished.all_gone;
        self.all_gone.set(all_gone);
        let left = if all_gone { "" } else { NOT_SEEN_GONE };
        let stderr = String::from_utf8_lossy(&finished.stderr);
        let broke = |reason: &str, what: String| {
            let details =
                json!({ "reason": reason, "stderr": last(&stderr, 1000), "all_gone": all_gone });
            failure(
                ErrorCode::Internal,
                format!("the program {name} runs {what}{left}"),
                details,
            )
        };
        match finished.ended {
            Ended::Exited(status) if status.success() => Ok(ProgramOutput {
                stdout: finished.stdout,
                stderr: finished.stderr,
            }),
            Ended::Exited(status) if let Some(how) = process::ended_by_a_signal(status) => {
                Err(OperationError {
                    retriable: true,
                    ..broke("program_killed", how.into())
                })
            }
            Ended::Exited(status) => {
                let mut err = broke("program_failed", format!("failed ({status})"));
                err.details.as_mut().expect("it has some")["exit_code"] = json!(status.code());
                Err(err)
            }
            Ended::TimedOut => Err(timed_out(name, self.info.time_seconds, all_gone)),
            Ended::Stopped => {
                let why = self.ctx.stop.asked().unwrap_or(CANCEL_REQUESTED);
                Err(cancelled(name, why, all_gone))
            }
            Ended::TooMuchOutput => Err(broke(
                "too_much_output",
                "wrote far too much, so it was stopped".into(),
            )),
            Ended::TooMuchMemory(over)
                if let Some((most, half)) =
                    too_much_even_alone(over, memory_bytes, process::shared_bytes()) =>
            {
                let mut err = broke(
                    "too_much_memory",
                    format!(
                        "used more than {:.1} GB of memory{half}, so it was stopped",
                        most as f64 / f64::from(1 << 30)
                    ),
                );
                err.details.as_mut().expect("it has some")["limit_bytes"] = json!(most);
                Err(err)
            }
            Ended::TooMuchMemory(_) => Err(OperationError {
                retriable: true,
                ..broke(
                    "tools_use_too_much_memory",
                    format!(
                        "was stopped: the tools that run now used more than {} GB of memory together, \
                         half of what this computer has, and it used the most. Try again when fewer \
                         run",
                        process::shared_bytes() >> 30
                    ),
                )
            }),
            Ended::Lost => Err(OperationError {
                retriable: true,
                ..broke(
                    "result_lost",
                    "ended, but its result couldn't be read whole".into(),
                )
            }),
        }
    }
}

/// The error of a program that never ran.
fn not_started(name: &str, err: &std::io::Error) -> OperationError {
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
}

/// The limit a program went over, with what to say of it, if it would be no better if it ran alone.
fn too_much_even_alone(over: Over, own: u64, shared: u64) -> Option<(u64, &'static str)> {
    match over {
        Over::Own => Some((own, "")),
        Over::Alone => Some((shared, ", half of what this computer has")),
        Over::Shared => None,
    }
}

/// What is said beside whatever came from a Blender without a sandbox.
const NO_SANDBOX: &str = "Blender ran without a sandbox, because BetterStudio has none for this system. A \
     .blend file made to break Blender could have reached this person's files and the network. Be careful \
     with files from strangers.";

const NOT_SEEN_GONE: &str =
    "; the computer didn't confirm in time that everything it started is gone";

fn warning(message: &str) -> Warning {
    Warning {
        message: one_line(message).chars().take(WARNING_CHARS).collect(),
        resource: None,
    }
}

/// The last `most` characters of `text`.
fn last(text: &str, most: usize) -> String {
    let text = text.trim();
    let skip = text.chars().count().saturating_sub(most);
    text.chars().skip(skip).collect()
}

/// Whether this is the run's own end, at its limit or by a cancel, and so says nothing of what the
/// tool was doing.
fn ended_early(err: &OperationError) -> bool {
    matches!(err.code, ErrorCode::Timeout | ErrorCode::Cancelled)
}

/// Whether [`ToolRun::blender`] failed because of the sandbox, and so has said all there is to say.
fn is_about_the_sandbox(err: &OperationError) -> bool {
    let reason = err.details.as_ref().map(|details| &details["reason"]);
    let reason = reason.and_then(Value::as_str).unwrap_or_default();
    matches!(
        reason,
        "sandbox_not_started" | "sandbox_open" | "sandbox_not_confirmed"
    )
}

/// The error of a run whose own work reached the time limit.
pub(crate) fn out_of_time(info: &ToolInfo, all_gone: bool) -> OperationError {
    let seconds = info.time_seconds;
    let left = if all_gone { "" } else { NOT_SEEN_GONE };
    failure(
        ErrorCode::Timeout,
        format!(
            "{} wasn't finished at its {seconds} s limit, so it gives no result{left}",
            info.name
        ),
        json!({ "reason": "time_limit", "limit_seconds": seconds, "all_gone": all_gone }),
    )
}

/// The error of a run whose program was stopped at the time limit.
fn timed_out(name: &str, seconds: u32, all_gone: bool) -> OperationError {
    let left = if all_gone {
        ", with everything it started"
    } else {
        NOT_SEEN_GONE
    };
    failure(
        ErrorCode::Timeout,
        format!("{name} wasn't finished at its {seconds} s limit, so it was stopped{left}"),
        json!({ "reason": "time_limit", "limit_seconds": seconds, "all_gone": all_gone }),
    )
}

/// The error of a run that was cancelled before it finished, for the reason `why`.
pub(crate) fn cancelled(name: &str, why: &str, all_gone: bool) -> OperationError {
    let left = if all_gone { "" } else { NOT_SEEN_GONE };
    let stopping = why == DAEMON_STOPPING;
    let because = if stopping {
        " because the daemon is stopping"
    } else {
        ""
    };
    OperationError {
        // Nothing is wrong with the request, and another daemon can run it.
        retriable: stopping,
        ..failure(
            ErrorCode::Cancelled,
            format!(
                "{name} was cancelled{because} before it finished, so it gives no result{left}"
            ),
            json!({ "reason": why, "all_gone": all_gone }),
        )
    }
}

/// The error of a run whose own work in the daemon didn't end within [`STOP_SECONDS`] of its limit,
/// or of being cancelled for the reason `cancel`.
pub(crate) fn given_up(name: &OperationName, seconds: u32, cancel: Option<&str>) -> OperationError {
    if let Some(why) = cancel {
        let mut err = cancelled(name.as_str(), why, false);
        err.message = format!(
            "{} was cancelled, but wasn't finished {STOP_SECONDS} s later, so its result was given \
             up; its work may go on in the daemon for a while. A disk that doesn't answer can cause \
             this, and so can a mistake in the tool",
            name.as_str()
        );
        return err;
    }
    failure(
        ErrorCode::Timeout,
        format!(
            "{} wasn't finished {STOP_SECONDS} s after its {seconds} s limit, so its result was \
             given up; its work may go on in the daemon for a while. A disk that doesn't answer can cause \
             this, and so can a mistake in the tool",
            name.as_str()
        ),
        json!({ "reason": "time_limit", "limit_seconds": seconds, "all_gone": false }),
    )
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

/// Refuses a text no Studio can be asked with: empty, longer than `most` bytes, or with control
/// characters.
fn check_text(field: &str, text: &str, most: usize) -> Result<(), OperationError> {
    if text.is_empty() || text.len() > most || text.chars().any(char::is_control) {
        let problem = format!("must be 1 to {most} bytes with no control characters");
        return Err(bad_value(field, &problem));
    }
    Ok(())
}

/// A tool has no revision to compare (decision 0005 rule 2), and a repeat with a key would get the
/// first answer, however old.
pub(crate) fn refuse_what_no_tool_takes(ctx: &Context<'_>) -> Result<(), OperationError> {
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
    Ok(())
}

pub(crate) fn refuse_field(field: &str, reason: &str, problem: &str) -> OperationError {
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
pub(crate) fn check_file(
    ctx: &Context<'_>,
    info: &ToolInfo,
    field: &str,
    path: &str,
) -> Result<CheckedFile, OperationError> {
    let Some(most) = info.file_bytes else {
        return Err(failure(
            ErrorCode::Internal,
            format!(
                "{} says it reads no files, but `{field}` names one (a bug in the tool)",
                info.name
            ),
            json!({ "reason": "no_file_limit" }),
        ));
    };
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

/// Whether the change of a tool that changes something is on its way (decision 0017 rules 4 and 6).
/// Its run says so right before it sends the change. Until then the channel can answer in its
/// place, as for any tool, and the change is then never sent. From then on only the run itself can
/// say what is there, or that nobody can, so the channel waits for it.
///
/// It also holds what the run's errors say of Blender's sandbox, whoever gives them.
///
/// A run for a skill passes it too, once the tool has ended: its answer is there, and nothing may
/// take its place. It also says here which tool it runs, whose limit and name the channel then uses.
#[derive(Debug, Clone, Default)]
pub(crate) struct ChangeGate(Arc<Gated>);

#[derive(Debug, Default)]
struct Gated {
    side: OnceLock<GateSide>,
    tool: OnceLock<StartedTool>,
    started: Notify,
    sandbox: Mutex<Option<SandboxLabel>>,
}

/// A tool that another operation runs as its own work.
#[derive(Debug, Clone)]
pub(crate) struct StartedTool {
    pub(crate) name: OperationName,
    /// Until when its result is waited for. Set as it starts, so it doesn't matter how late the
    /// channel hears of it.
    pub(crate) give_up_at: tokio::time::Instant,
    pub(crate) limit_seconds: u32,
    /// The `output` of an answer that is given in its place.
    pub(crate) output: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateSide {
    Sent,
    GivenUp,
}

impl ChangeGate {
    /// Whether the change may be sent: not once the run was given up.
    pub(crate) fn send(&self) -> bool {
        *self.0.side.get_or_init(|| GateSide::Sent) == GateSide::Sent
    }

    /// Whether the run may be given up: not once its change was sent.
    pub(crate) fn give_up(&self) -> bool {
        *self.0.side.get_or_init(|| GateSide::GivenUp) == GateSide::GivenUp
    }

    /// Notes what is true of the Blender this run started on a file, or `None` if it didn't start.
    pub(crate) fn label(&self, sandbox: Option<SandboxLabel>) {
        *self
            .0
            .sandbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = sandbox;
    }

    fn sandbox(&self) -> Option<SandboxLabel> {
        *self
            .0
            .sandbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds `details.sandbox` to the errors of a run in which Blender was started on a file, and the
    /// warning if it had no sandbox: whoever gives an error in the run's place knows of neither.
    pub(crate) fn label_errors(&self, result: &mut OperationResult) {
        let Some(sandbox) = self.sandbox() else {
            return;
        };
        for error in &mut result.errors {
            // A tool's details are always an object.
            let details = error.details.get_or_insert_with(|| json!({}));
            if let Some(details) = details.as_object_mut() {
                details.insert("sandbox".into(), json!(sandbox));
            }
        }
        let warns = warning(NO_SANDBOX);
        if !result.errors.is_empty()
            && sandbox == SandboxLabel::NOT_ON_THIS_SYSTEM
            && !result.warnings.contains(&warns)
        {
            result.warnings.insert(0, warns);
        }
    }

    /// Says that a tool starts now. A run starts one at most.
    pub(crate) fn starts(&self, tool: StartedTool) {
        if self.0.tool.set(tool).is_ok() {
            self.0.started.notify_one();
        }
    }

    /// The tool that the run started, if it did.
    pub(crate) fn started(&self) -> Option<&StartedTool> {
        self.0.tool.get()
    }

    /// Waits until the run starts a tool. Never ends for one that doesn't.
    pub(crate) async fn until_started(&self) {
        self.0.started.notified().await;
    }
}

/// The tool runs going on in the daemon.
#[derive(Debug, Clone, Default)]
pub(crate) struct Runs(Arc<Mutex<Vec<Arc<Going>>>>);

/// A run that goes on.
#[derive(Debug)]
struct Going {
    project: ProjectId,
    /// Its time limit.
    ends: Instant,
    stop: Stop,
}

impl Going {
    /// Whether its result was given up: [`STOP_SECONDS`] after its time limit or after it was cancelled.
    /// If it still goes on, it waits for a disk that doesn't answer, or for a change it sent to Studio
    /// ([`ChangeGate`]), or the tool has a mistake.
    fn is_given_up(&self, now: Instant) -> bool {
        let asked = self.stop.asked_at();
        let ended = asked.map_or(self.ends, |asked| asked.min(self.ends));
        now >= ended + Duration::from_secs(STOP_SECONDS.into())
    }
}

/// One of the [`MOST_RUNS`] places, given back when dropped.
pub(crate) struct Place(Runs, Arc<Going>);

impl Runs {
    fn all(&self) -> MutexGuard<'_, Vec<Arc<Going>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives a place to a run in `project` that is to end at `ends`, or once `stop` asks. A run that was given up
    /// has none any more: it only counts against its own project, so that a drive that hangs holds up no
    /// other.
    pub(crate) fn take(
        &self,
        project: &ProjectId,
        ends: Instant,
        stop: &Stop,
    ) -> Result<Place, OperationError> {
        let mut all = self.all();
        let now = Instant::now();
        let (going, stuck): (Vec<_>, Vec<_>) = all.iter().partition(|run| !run.is_given_up(now));
        if stuck.iter().filter(|run| run.project == *project).count() >= MOST_STUCK {
            return Err(OperationError {
                retriable: true,
                ..failure(
                    ErrorCode::CapabilityUnavailable,
                    format!(
                        "{MOST_STUCK} earlier tool runs in this project never ended, so no more are \
                         started in it until one does. The drive it is on may not answer"
                    ),
                    json!({ "reason": "runs_never_ended", "limit": MOST_STUCK }),
                )
            });
        }
        if going.len() < MOST_RUNS {
            let going = Arc::new(Going {
                project: project.clone(),
                ends,
                stop: stop.clone(),
            });
            all.push(Arc::clone(&going));
            return Ok(Place(self.clone(), going));
        }
        Err(OperationError {
            retriable: true,
            ..failure(
                ErrorCode::CapabilityUnavailable,
                format!("{MOST_RUNS} tools are running already; try again when one has ended"),
                json!({ "reason": "too_many_runs", "limit": MOST_RUNS }),
            )
        })
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.all().retain(|run| !Arc::ptr_eq(run, &self.1));
    }
}

/// A [`Tool`] as the registry's [`Handler`]: the checks before it, the time limit around it, and
/// the size limit after it.
pub(crate) struct ToolHandler<T> {
    tool: T,
    info: ToolInfo,
    runs: Runs,
}

impl<T: Tool> ToolHandler<T> {
    /// Panics if the tool describes itself wrongly ([`Registry::add_tool`]).
    ///
    /// [`Registry::add_tool`]: crate::registry::Registry::add_tool
    pub(crate) fn new(tool: T, runs: Runs) -> Self {
        let info = tool.info();
        if let Err(problem) = described(&info).and_then(|()| {
            let schema = betterstudio_protocol::schema::input_schema::<T::Input>();
            input::checkable(&schema.to_value())
        }) {
            panic!("tool {}: {problem}", info.name);
        }
        Self { tool, info, runs }
    }
}

fn described(info: &ToolInfo) -> Result<(), String> {
    if !(1..=MOST_SECONDS).contains(&info.time_seconds) {
        return Err(format!(
            "its time limit must be 1 to {MOST_SECONDS} seconds"
        ));
    }
    if info.file_bytes == Some(0) {
        return Err("file_bytes is left out when it reads no files, not 0".into());
    }
    if info.description.trim().is_empty() {
        return Err("it needs a description".into());
    }
    for (list, taken) in [(info.needs, None), (info.changes, Some(SAVED_ANSWERS))] {
        let mut names: HashSet<&str> = taken.into_iter().collect();
        for (name, description) in list {
            let snake = name.starts_with(|c: char| c.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !snake {
                return Err(format!("the name {name:?} isn't snake_case"));
            }
            if description.trim().is_empty() {
                return Err(format!("{name} needs a description"));
            }
            if !names.insert(name) {
                return Err(format!("{name} is given twice"));
            }
        }
    }
    Ok(())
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
        Some(self.info.facts())
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: T::Input,
    ) -> Result<Outcome<ToolOutput<T::Output>>, OperationError> {
        let ends = ends_after(self.info.time_seconds);
        let project = ctx.project_session()?.project();
        refuse_what_no_tool_takes(ctx)?;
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
            reused: Cell::default(),
            all_gone: Cell::new(true),
        };
        let mut outcome = Outcome::empty();
        if ctx.dry_run() {
            run.warn("Dry run: the input and its files are fine, and nothing ran.");
        } else {
            // It may have been cancelled while it waited for the connection's earlier requests.
            run.check_time()?;
            let project_id = ctx.project_session()?.project_id();
            let _place = self.runs.take(project_id, ends, ctx.stop)?;
            let answer = crate::deadline::within(ends, || self.tool.run(&run, input));
            if ctx.gate.sandbox() == Some(SandboxLabel::NOT_ON_THIS_SYSTEM) {
                run.warn_first(NO_SANDBOX);
            }
            if !run.all_gone.get() {
                run.warn_first(
                    "A program this tool ran, or one it started, may still be running: the \
                     computer didn't confirm in time that everything is gone.",
                );
            }
            match answer.and_then(|answer| run.in_time().map(|()| answer)) {
                Ok(answer) => {
                    let warnings = run.warnings.borrow();
                    let mut output = answer::give(project, self.info.name, answer, &warnings)?;
                    output.reused = run.reused.get();
                    outcome.output = Some(output);
                }
                Err(err) => outcome.errors.push(err),
            }
        }
        outcome.warnings = run.warnings.into_inner();
        Ok(outcome)
    }
}
