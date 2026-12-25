//! Checking a script in a program of its own.
//!
//! A script can be made to take all the time, memory or stack there is, in ways nobody thought of. So
//! neither the daemon nor the command line looks at one itself: they start their own program again,
//! only for that. That one is held to its limits from outside, and a cancel ends it wherever it is. If
//! a script breaks it, that one check gives no answer, and whoever asked goes on.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};
use std::{fs, thread};

use betterstudio_protocol::ErrorCode;
use betterstudio_toolkit::blender::private_folder;
use betterstudio_toolkit::process::{self, Ended, Limits, Over, Stop};
use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use super::{Checked, KnownKind, ScriptKind};
use crate::error::{Error, ErrorKind};
use crate::lookup::{Reader, Refused};
use crate::place::Place;

/// The argument that makes the program a checker. The snapshot's folder, the script's, what is known of
/// its kind and the first finding to show come after it.
const CHECK: &str = "check-a-script-for-betterstudio";

/// The longest a check may take, in seconds. Then it is stopped, so that there is an answer within 5.
pub const MOST_SECONDS: u32 = 4;
/// The most memory it may use. An ordinary check needs a tenth of it.
pub const MOST_MEMORY: u64 = 1 << 30;
/// The longest answer: 6,000 tokens are far less.
const MOST_SAID: usize = 1 << 20;

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// The script can't be checked as it is, or there is no snapshot.
    Refused(Refused),
    /// It was asked to stop.
    Stopped {
        /// Whether its program was seen to be gone.
        all_gone: bool,
    },
    /// It ended without an answer, which says nothing about the names in the script.
    Unfinished {
        /// What kind of ending.
        code: ErrorCode,
        /// The same in one word.
        reason: &'static str,
        /// What happened, for whoever asked.
        message: String,
        /// Whether trying again can help.
        retriable: bool,
        /// Whether its program was seen to be gone.
        all_gone: bool,
    },
}

/// What the program says.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Said {
    Checked(Box<Checked>),
    Query(String),
    Snapshot(ErrorKind, String),
}

/// Checks `script` by the snapshot in `place`, as [`Reader::check`] does, in a program of its own.
/// `kind` is what is known of its kind, `from` the first finding to show, `snapshot` the start of the
/// id of the copy that the findings before it came from, and `stop` ends it early.
pub fn check(
    place: &Place,
    script: &str,
    kind: KnownKind,
    from: usize,
    snapshot: Option<&str>,
    stop: &Stop,
) -> Result<Checked, Failed> {
    let ends = Instant::now() + Duration::from_secs(MOST_SECONDS.into());
    if script.len() > super::LONGEST_SCRIPT {
        return Err(Failed::Refused(super::too_long()));
    }
    let not_started = |reason, message| Failed::Unfinished {
        code: ErrorCode::Internal,
        reason,
        message,
        retriable: false,
        all_gone: true,
    };
    let folder = private_copy(script).map_err(|err| {
        not_started(
            "no_private_copy",
            format!(
                "nothing was checked, because BetterStudio couldn't put a copy of the script in this \
                 computer's folder for temporary files ({})",
                err.kind()
            ),
        )
    })?;
    let finished = start(place, &folder, (kind, from, snapshot), ends, stop).map_err(|err| {
        not_started(
            "checker_not_started",
            format!(
                "BetterStudio's own program that checks scripts couldn't be started ({}), so nothing \
                 was checked. {UPDATED}",
                err.kind()
            ),
        )
    })?;
    told(finished)
}

/// What the way the program ended says about the check.
fn told(finished: process::Finished) -> Result<Checked, Failed> {
    let all_gone = finished.all_gone;
    let unfinished = |code, reason, message: String, retriable| Failed::Unfinished {
        code,
        reason,
        message,
        retriable,
        all_gone,
    };
    match finished.ended {
        Ended::Exited(status) if status.success() => {
            match serde_json::from_slice(&finished.stdout) {
                Ok(Said::Checked(checked)) => Ok(*checked),
                Ok(Said::Query(message)) => Err(Failed::Refused(Refused::Query(message))),
                Ok(Said::Snapshot(kind, message)) => {
                    let err = Error::new(kind, message);
                    Err(Failed::Refused(Refused::Snapshot(err)))
                }
                Err(_) => Err(unfinished(
                    ErrorCode::Internal,
                    "checker_failed",
                    format!(
                        "BetterStudio's own program that checks scripts gave no usable answer, so \
                         nothing was checked. {UPDATED}"
                    ),
                    false,
                )),
            }
        }
        Ended::Exited(status) if let Some(how) = process::ended_by_a_signal(status) => {
            Err(unfinished(
                ErrorCode::Internal,
                "program_killed",
                format!(
                    "the program that checked this script {how}. Nothing was checked. If this comes \
                     back, check a shorter part of the script"
                ),
                true,
            ))
        }
        Ended::Stopped => Err(Failed::Stopped { all_gone }),
        Ended::TimedOut => Err(unfinished(
            ErrorCode::Timeout,
            "time_limit",
            format!(
                "checking this script wasn't finished after {MOST_SECONDS} s, so it was stopped, \
                 and nothing is known about its names. A shorter part of it may be done in time"
            ),
            false,
        )),
        Ended::TooMuchMemory(Over::Shared) => Err(unfinished(
            ErrorCode::Internal,
            "tools_use_too_much_memory",
            "the check was stopped, because the tools that run now use too much memory together. \
             Nothing was checked. Try again when fewer run"
                .into(),
            true,
        )),
        Ended::TooMuchMemory(Over::Own | Over::Alone) | Ended::TooMuchOutput => Err(unfinished(
            ErrorCode::InvalidRequest,
            "too_much_memory",
            "this script takes more memory to check than it may use, so nothing was checked. A \
             shorter part of it may do"
                .into(),
            false,
        )),
        Ended::Exited(_) | Ended::Lost => Err(unfinished(
            ErrorCode::Internal,
            "checker_failed",
            format!(
                "BetterStudio's own program that checks scripts broke down, so nothing was \
                 checked. Most likely this script is built in a way that it can't follow; a \
                 shorter part of it may do. {UPDATED}"
            ),
            false,
        )),
    }
}

/// What else helps when the program that is started isn't the one that starts it.
const UPDATED: &str = "If BetterStudio was just updated, restart its daemon: `betterstudio daemon \
     stop`";

/// How a kind that isn't known is passed on.
const UNKNOWN: &str = "unknown";

/// The script's file, in a folder of its own.
const FILE: &str = "script.luau";

fn private_copy(script: &str) -> io::Result<TempDir> {
    let folder = private_folder()?;
    fs::write(folder.path().join(FILE), script)?;
    Ok(folder)
}

fn start(
    place: &Place,
    folder: &TempDir,
    (kind, from, snapshot): (KnownKind, usize, Option<&str>),
    ends: Instant,
    stop: &Stop,
) -> io::Result<process::Finished> {
    let mut command = Command::new(process::this_program()?);
    command.arg(CHECK).arg(place.root()).arg(folder.path());
    for kind in [kind.said, kind.by_name] {
        command.arg(kind.map_or(UNKNOWN, ScriptKind::as_str));
    }
    command.arg(from.to_string()).args(snapshot);
    let limits = Limits {
        ends,
        stdout_bytes: MOST_SAID,
        memory_bytes: Some(MOST_MEMORY),
    };
    process::run_until(command, limits, stop)
}

/// Checks a script and gives the exit code, if this program was started for that. Every program that
/// calls [`check`] calls this before anything else.
pub fn check_if_asked() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(OsStr::new(CHECK)) {
        return None;
    }
    let (place, folder) = (args.next()?, PathBuf::from(args.next()?));
    let (said, by_name) = (args.next()?, args.next()?);
    let kind = KnownKind {
        said: said.to_str().and_then(ScriptKind::named),
        by_name: by_name.to_str().and_then(ScriptKind::named),
    };
    let from = args.next()?.to_str()?.parse().ok()?;
    let snapshot = args.next().map(|id| id.to_string_lossy().into_owned());
    // Whoever started this ends it in time, unless something killed them first.
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(u64::from(MOST_SECONDS) + 1));
        std::process::exit(1);
    });
    // Its own thread, because how much stack the first one has differs between systems.
    let checking = thread::spawn(move || -> io::Result<()> {
        let said = say(
            place.into(),
            &folder.join(FILE),
            kind,
            from,
            snapshot.as_deref(),
        )?;
        serde_json::to_writer(io::stdout().lock(), &said).map_err(io::Error::from)
    });
    Some(match checking.join() {
        Ok(Ok(())) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    })
}

fn say(
    place: PathBuf,
    file: &Path,
    kind: KnownKind,
    from: usize,
    snapshot: Option<&str>,
) -> io::Result<Said> {
    let script = fs::read_to_string(file)?;
    // Whoever started this takes the folder away. If something kills them, no copy is left in it.
    let _ = fs::remove_file(file);
    #[cfg(feature = "test-support")]
    crate::testing::misbehave(&script);
    let checked = Place::at(place)
        .map_err(Refused::Snapshot)
        .and_then(|place| Reader::default().check(&place, &script, kind, from, snapshot));
    Ok(match checked {
        Ok(checked) => Said::Checked(Box::new(checked)),
        Err(Refused::Query(message)) => Said::Query(message),
        Err(Refused::Snapshot(err)) => Said::Snapshot(err.kind, err.message),
    })
}

#[cfg(test)]
mod tests {
    use std::process::ExitStatus;

    use betterstudio_toolkit::process::Finished;

    use super::*;

    fn ended(ended: Ended, stdout: &str) -> Result<Checked, Failed> {
        told(Finished {
            ended,
            all_gone: false,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }

    #[test]
    fn no_ending_but_an_answer_looks_like_one() {
        let well = || Ended::Exited(ExitStatus::default());
        for (how, stdout, expected, retry) in [
            (Ended::TimedOut, "", "time_limit", false),
            (
                Ended::TooMuchMemory(Over::Own),
                "",
                "too_much_memory",
                false,
            ),
            (
                Ended::TooMuchMemory(Over::Alone),
                "",
                "too_much_memory",
                false,
            ),
            (
                Ended::TooMuchMemory(Over::Shared),
                "",
                "tools_use_too_much_memory",
                true,
            ),
            (Ended::TooMuchOutput, "", "too_much_memory", false),
            (Ended::Lost, "", "checker_failed", false),
            // An older or newer program answers something else.
            (well(), "", "checker_failed", false),
            (
                well(),
                "{\"checked\":{\"says\":\"No mistake\"}}",
                "checker_failed",
                false,
            ),
        ] {
            match ended(how, stdout) {
                Err(Failed::Unfinished {
                    reason,
                    retriable,
                    all_gone,
                    message,
                    ..
                }) => {
                    assert_eq!((reason, retriable, all_gone), (expected, retry, false));
                    assert!(
                        message.contains("othing was checked")
                            || message.contains("nothing is known"),
                        "{message}"
                    );
                }
                other => panic!("{expected}: {other:?}"),
            }
        }
        assert_eq!(
            ended(Ended::Stopped, ""),
            Err(Failed::Stopped { all_gone: false })
        );
        assert_eq!(
            ended(well(), "{\"query\":\"it is empty\"}"),
            Err(Failed::Refused(Refused::Query("it is empty".into())))
        );
    }
}
