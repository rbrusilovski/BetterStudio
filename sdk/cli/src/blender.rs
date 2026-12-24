//! `betterstudio blender use`: the person at the computer chooses which Blender the tools run.
//!
//! It is a person's choice, never an agent's: which program runs is as much as running anything. So
//! it asks in a terminal and has no `--yes`.

use std::time::{Duration, Instant};

use betterstudio_core::paths::display_path;
use betterstudio_sdk::frontdoor::FrontDoorError;
use betterstudio_toolkit::blender::{
    OLDEST, Version, choice_file, parse_version, program_in, version, write_choice,
};
use betterstudio_toolkit::process::{self, Ended, Limits};

use crate::args::BlenderUseArgs;
use crate::connect::{ask, can_ask};
use crate::output::Output;

/// How long a program may take to say its version. The first start after an install can be slow.
const VERSION_WAIT: Duration = Duration::from_secs(30);

/// `blender use`: returns the exit code.
pub fn choose(out: Output, args: &BlenderUseArgs) -> u8 {
    match run(out, args) {
        Ok(()) => 0,
        Err(err) => out.fail(&err),
    }
}

fn run(out: Output, args: &BlenderUseArgs) -> Result<(), FrontDoorError> {
    // Before anything runs: an agent mustn't get the program started either.
    if !can_ask(out) {
        return Err(FrontDoorError::invalid(
            "blender use asks the person at the computer, so it only works in a terminal, without \
             --json; nothing was changed",
        ));
    }
    let program = program_in(&args.program);
    let program = std::fs::canonicalize(&program)
        .map_err(|err| FrontDoorError::invalid(format!("{}: {err}", program.display())))?;
    let shown = display_path(&program);
    let answer = ask(&format!(
        "Let BetterStudio's tools run {shown} as Blender, in every project on this computer? [y/N] "
    ))?;
    if !matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
        return Err(FrontDoorError::invalid("nothing was changed"));
    }
    let found = ask_version(&shown)?;
    if !found.is_supported() {
        let (major, minor) = OLDEST;
        return Err(FrontDoorError::invalid(format!(
            "that is Blender {}, and the tools need {major}.{minor} or later; nothing was changed",
            found.name
        )));
    }
    let home = std::env::home_dir()
        .ok_or_else(|| FrontDoorError::local("this account has no home folder"))?;
    let file = choice_file(&home);
    write_choice(&file, shown.as_ref())
        .map_err(|err| FrontDoorError::local(format!("couldn't save the choice: {err}")))?;
    out.human(&format!(
        "The tools now run Blender {}. To undo this, delete {}.",
        found.name,
        file.display()
    ));
    if cfg!(windows) && !is_in_program_files(&shown) {
        out.human(
            "This one isn't in Program Files. Windows usually doesn't let BetterStudio's sandbox start it there, \
             and then the tools refuse to run it. If they do, install Blender in Program Files, where its \
             installer puts it.",
        );
    }
    Ok(())
}

/// Whether a program on Windows is where every AppContainer may read, on whatever drive that is.
fn is_in_program_files(program: &str) -> bool {
    let folder = program.split('\\').nth(1).unwrap_or_default();
    ["program files", "program files (x86)"].contains(&folder.to_lowercase().as_str())
}

fn ask_version(program: &str) -> Result<Version, FrontDoorError> {
    let limits = Limits {
        ends: Instant::now() + VERSION_WAIT,
        stdout_bytes: 1024 * 1024,
        memory_bytes: Some(betterstudio_core::tools::PROGRAM_MEMORY),
    };
    let ran = process::run(version(program.as_ref()), limits)
        .map_err(|err| FrontDoorError::invalid(format!("it couldn't be started: {err}")))?;
    match ran.ended {
        Ended::Exited(status) if status.success() => parse_version(&ran.stdout),
        _ => None,
    }
    .ok_or_else(|| FrontDoorError::invalid("it doesn't answer as Blender; nothing was changed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_program_files_is_program_files() {
        for (program, expected) in [
            (
                r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe",
                true,
            ),
            (r"D:\program files (x86)\blender.exe", true),
            (r"C:\Tools\Program Files\blender.exe", false),
            (r"C:\Program Files of mine\blender.exe", false),
            (r"C:\blender.exe", false),
        ] {
            assert_eq!(is_in_program_files(program), expected, "{program}");
        }
    }
}
