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

use super::{folder, private_folder};
use crate::process::{Finished, Limits, Stop, one_at_a_time};

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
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

/// The most bytes of what the check says that are read.
const MOST_SAID: u64 = 1000;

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
    /// It was started in one, but the check from inside got through it or never said anything. Only
    /// ever in an error: such a run gives no answer.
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
        let check = json!({
            "read": planted.file(),
            "write": planted.new_file(),
            "connect": planted.listener.local_addr()?.port(),
        });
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

    /// What got through, once Blender has ended. `None` if the check in `folder` didn't say, and then
    /// nothing shows that the sandbox holds.
    pub(super) fn got_through(&self, folder: &Path) -> Option<Vec<String>> {
        let said = folder::read(folder, "checked.json", MOST_SAID).ok();
        let mut said: Option<Vec<String>> =
            said.and_then(|said| serde_json::from_slice(&said).ok());
        // This can be seen from outside too, whatever the check says.
        if fs::symlink_metadata(self.new_file()).is_ok() {
            let said = said.get_or_insert_default();
            if !said.iter().any(|name| name == "write") {
                said.push("write".into());
            }
        }
        said
    }
}
