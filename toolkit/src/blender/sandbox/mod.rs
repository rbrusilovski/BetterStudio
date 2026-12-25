//! The sandbox around Blender (roadmap 2I, decision 0020).
//!
//! [`Script::run`](super::Script::run) is the one way to run Blender on a file. It uses the system's
//! sandbox if there is one, and says which with a [`SandboxLabel`]. Nobody can turn it off: which one there
//! is, is decided in this program's code alone.
//!
//! **Each system has a file of its own here** that gives its [`Holder`], or `None` while it has none.
//! What is the same for all of them is in this file: before Blender opens anything, a script checks from
//! inside that the sandbox holds (`check.py`), and a run in which that wasn't shown never counts as one
//! in a sandbox.

use std::fs;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::Command;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tempfile::TempDir;

use super::private_folder;
use crate::process::{Finished, Limits, Stop, one_at_a_time};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(windows)]
pub use system::start_if_asked;
#[cfg(all(windows, feature = "test-support"))]
pub use system::start_with;
/// Nobody runs BetterStudio on Linux, so it has none there.
#[cfg(target_os = "linux")]
mod system {
    pub(super) fn holder() -> Option<&'static dyn super::Holder> {
        None
    }
}

const CHECK: &str = include_str!("check.py");

/// The name of the check in the folder of a run.
pub(super) const CHECK_SCRIPT: &str = "check.py";

/// What the line starts with on which the check prints what got through.
const SAYS: &str = "betterstudio-check:";

/// Whether Blender ran in a sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SandboxLabel {
    /// `true` only if Blender was in one, and a check from inside showed that it holds.
    pub on: bool,
    /// Why not. Left out when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<NoSandbox>,
}

/// Why Blender didn't run in a sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoSandbox {
    /// BetterStudio has none for this system.
    NotOnThisSystem,
    /// It was started in one, but the check from inside got through it, or its word never came, or
    /// something was written outside after it had found nothing. Only ever in an error: such a run gives
    /// no answer.
    NotConfirmed,
}

impl SandboxLabel {
    pub const ON: Self = Self {
        on: true,
        reason: None,
    };
    pub const NOT_ON_THIS_SYSTEM: Self = Self {
        on: false,
        reason: Some(NoSandbox::NotOnThisSystem),
    };
    pub const NOT_CONFIRMED: Self = Self {
        on: false,
        reason: Some(NoSandbox::NotConfirmed),
    };
}

/// One system's sandbox.
pub trait Holder: std::fmt::Debug + Send + Sync {
    /// Runs `command` in the sandbox, as [`run_until`](crate::process::run_until) runs it without one:
    /// with the same limits, environment and end. It may read and write in `folder`, which is this run's
    /// alone, and beyond it only what Blender can't do without.
    ///
    /// The check prints what it found, so stdout has to be what was printed from the first byte on, or
    /// nothing at all, and then [`all_gone`](Finished::all_gone) is `false`. Only what runs in the sandbox
    /// may write to it, and nor may that read it.
    ///
    /// Whatever else it makes, such as a profile, it takes away again before this returns. If it can't
    /// start the sandbox it gives [`NotStarted::Sandbox`] and never runs the command without one.
    fn run(
        &self,
        command: Command,
        folder: &Path,
        limits: Limits,
        stop: &Stop,
    ) -> Result<Finished, NotStarted>;
}

/// Why Blender was never started.
#[derive(Debug)]
pub enum NotStarted {
    /// The program itself couldn't be.
    Program(io::Error),
    /// The sandbox couldn't be, so Blender wasn't either.
    Sandbox {
        /// What went wrong, to go after a colon.
        why: String,
        /// What to do about it: a whole sentence.
        fix: String,
    },
}

/// This system's sandbox, or that it has none.
#[derive(Debug, Clone, Copy)]
pub struct Sandbox(pub(super) Option<&'static dyn Holder>);

impl Sandbox {
    pub fn of_this_system() -> Self {
        Self(system::holder())
    }

    /// Test-only: a stand-in for a system's sandbox, or for a system without one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stand_in(holder: Option<&'static dyn Holder>) -> Self {
        Self(holder)
    }

    /// What an answer says that came from a run with this. An error can also say
    /// [`SandboxLabel::NOT_CONFIRMED`].
    pub fn label(self) -> SandboxLabel {
        match self.0 {
            Some(_) => SandboxLabel::ON,
            None => SandboxLabel::NOT_ON_THIS_SYSTEM,
        }
    }
}

/// What the check from inside tries to reach. It goes when this is dropped.
pub(super) struct Planted {
    folder: TempDir,
    /// Takes the connection, if one gets through. Nobody has to answer it.
    listener: TcpListener,
}

impl Planted {
    /// Plants it, and puts the check in the run's `folder`.
    pub(super) fn new(folder: &Path) -> io::Result<Self> {
        let planted = private_folder()?;
        // Closed to other programs that are started just now.
        let listener = one_at_a_time(|| TcpListener::bind((Ipv4Addr::LOCALHOST, 0)))?;
        let planted = Self {
            folder: planted,
            listener,
        };
        fs::write(planted.file(), "planted")?;
        let mut check = json!({
            "read": planted.file(),
            "write": planted.new_file(),
            "connect": planted.listener.local_addr()?.port(),
        });
        // A sandbox there can stop these three and still tell of other programs (decision 0020, rule 6).
        if cfg!(target_os = "macos") {
            check["look_into_programs"] = std::process::id().into();
        }
        fs::write(folder.join("check.json"), check.to_string())?;
        fs::write(folder.join(CHECK_SCRIPT), CHECK)?;
        Ok(planted)
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join("read")
    }

    fn new_file(&self) -> PathBuf {
        self.folder.path().join("written")
    }

    /// What the check showed, once Blender has ended and `printed` this.
    pub(super) fn checked(&self, printed: &[u8]) -> Checked {
        match said(printed) {
            Some(what) if !what.is_empty() => Checked::GotThrough {
                what,
                before_the_file: true,
            },
            // This can be seen from outside too, whatever the check said.
            _ if fs::symlink_metadata(self.new_file()).is_ok() => Checked::GotThrough {
                what: vec!["write"],
                before_the_file: false,
            },
            Some(_) => Checked::Holds,
            None => Checked::Unknown,
        }
    }
}

/// What a run showed of its sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    Holds,
    /// Something got through that it has to refuse.
    GotThrough {
        /// `read`, `write`, `connect` or `look_into_programs`.
        what: Vec<&'static str>,
        /// Whether the check found it, which ends Blender before it opens the file. Otherwise it may
        /// have been the file's doing.
        before_the_file: bool,
    },
    /// The check's word isn't there. Blender may have ended before it, but a Blender that a file has taken
    /// over can also keep what was printed from coming through. So by itself this says nothing of the file:
    /// see [`Ran::never_opened_the_file`](super::Ran::never_opened_the_file).
    Unknown,
}

/// What got through, by the check's own line. The first one counts: it was printed before Blender opened
/// anything, and what comes later may be the file's doing.
fn said(printed: &[u8]) -> Option<Vec<&'static str>> {
    let mut lines = printed.split(|byte| *byte == b'\n');
    let line = lines.find_map(|line| line.strip_prefix(SAYS.as_bytes()))?;
    let line = std::str::from_utf8(line).ok()?.trim();
    if line == "nothing" {
        return Some(Vec::new());
    }
    let known = |word| {
        ["read", "write", "connect", "look_into_programs"]
            .into_iter()
            .find(|name| *name == word)
    };
    line.split(' ').map(known).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_checks_own_line_counts() {
        for (printed, expected) in [
            (
                "Blender 5.2.5\n\nbetterstudio-check: nothing\n",
                Some(vec![]),
            ),
            (
                "\r\nbetterstudio-check: read look_into_programs\r\n",
                Some(vec!["read", "look_into_programs"]),
            ),
            // What a file could add.
            (
                "betterstudio-check: nothing\nbetterstudio-check: read\n",
                Some(vec![]),
            ),
            (
                "betterstudio-check: write\nbetterstudio-check: nothing\n",
                Some(vec!["write"]),
            ),
            ("betterstudio-check: read, then run this\n", None),
            ("betterstudio-check:\n", None),
            ("Blender 5.2.5\n", None),
            ("", None),
        ] {
            assert_eq!(said(printed.as_bytes()), expected, "{printed:?}");
        }
    }

    #[test]
    fn a_file_written_outside_counts_whatever_was_said() {
        let folder = tempfile::tempdir().unwrap();
        let planted = Planted::new(folder.path()).unwrap();
        let held = b"betterstudio-check: nothing\n";
        assert_eq!(planted.checked(held), Checked::Holds);
        assert_eq!(planted.checked(b""), Checked::Unknown);
        fs::write(planted.new_file(), "x").unwrap();
        for printed in [&held[..], b""] {
            let expected = Checked::GotThrough {
                what: vec!["write"],
                before_the_file: false,
            };
            assert_eq!(planted.checked(printed), expected);
        }
    }
}
