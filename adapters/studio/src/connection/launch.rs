//! How Studio's MCP server is started on each OS (decision 0001 rule 1, 0007 rule 2).
//!
//! [`plan`] is a pure function of the OS and two environment values, so every OS's command line
//! is tested on every OS.

use std::ffi::OsString;
use std::path::PathBuf;

/// The variable that replaces the launch command on every OS: a program path, started with no
/// arguments (0007 rule 2). Tests use it, or [`LaunchCommand`] directly, to start the fake server.
pub const OVERRIDE_VAR: &str = "BETTERSTUDIO_STUDIO_MCP";

/// Where `StudioMCP` lives on macOS (0001 rule 1).
pub const MACOS_STUDIO_MCP: &str = "/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP";

/// The operating systems the launch rules tell apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Linux, and any other OS Studio doesn't run on.
    Other,
}

impl TargetOs {
    /// The OS this program was built for.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            TargetOs::MacOs
        } else if cfg!(windows) {
            TargetOs::Windows
        } else {
            TargetOs::Other
        }
    }
}

/// A program and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    /// The program to start.
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
}

impl LaunchCommand {
    /// A program with no arguments.
    pub fn program(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
        }
    }

    /// The same program with these arguments (tests pass the fake server's scenario this way).
    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }
}

/// What the adapter does when it needs the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchPlan {
    /// Start this command.
    Command(LaunchCommand),
    /// Studio doesn't run on this OS: every `studio.*` operation is `capability_unavailable`
    /// with reason `os`.
    Unsupported,
    /// The command can't be built on this machine (Windows without a usable `LOCALAPPDATA`):
    /// `not_connected`, with this explanation.
    Misconfigured(String),
}

/// The launch plan for `os`, given the override variable's value and `LOCALAPPDATA`'s.
pub fn plan(
    os: TargetOs,
    override_program: Option<OsString>,
    local_app_data: Option<OsString>,
) -> LaunchPlan {
    if let Some(program) = override_program.filter(|p| !p.is_empty()) {
        return LaunchPlan::Command(LaunchCommand::program(program));
    }
    match os {
        TargetOs::MacOs => LaunchPlan::Command(LaunchCommand::program(MACOS_STUDIO_MCP)),
        TargetOs::Windows => {
            let Some(dir) = local_app_data
                .and_then(|d| d.into_string().ok())
                .filter(|d| is_absolute_windows_path(d))
            else {
                return LaunchPlan::Misconfigured(
                    "LOCALAPPDATA isn't set to an absolute path, so Roblox's mcp.bat can't be found"
                        .into(),
                );
            };
            let bat = format!(r"{}\Roblox\mcp.bat", dir.trim_end_matches(['\\', '/']));
            LaunchPlan::Command(LaunchCommand {
                program: PathBuf::from("cmd.exe"),
                args: vec!["/c".into(), bat.into()],
            })
        }
        TargetOs::Other => LaunchPlan::Unsupported,
    }
}

/// The launch plan for this machine: this OS, with [`OVERRIDE_VAR`] and `LOCALAPPDATA` read
/// from the environment.
pub fn plan_from_env() -> LaunchPlan {
    plan(
        TargetOs::current(),
        std::env::var_os(OVERRIDE_VAR),
        std::env::var_os("LOCALAPPDATA"),
    )
}

/// `C:\…` or `C:/…` (a drive root), checked as text so the rule is the same on every OS.
fn is_absolute_windows_path(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_starts_studio_mcp_in_the_app_bundle() {
        assert_eq!(
            plan(TargetOs::MacOs, None, None),
            LaunchPlan::Command(LaunchCommand::program(
                "/Applications/RobloxStudio.app/Contents/MacOS/StudioMCP"
            ))
        );
    }

    #[test]
    fn windows_runs_mcp_bat_through_cmd() {
        assert_eq!(
            plan(
                TargetOs::Windows,
                None,
                Some(r"C:\Users\someone\AppData\Local".into())
            ),
            LaunchPlan::Command(LaunchCommand {
                program: "cmd.exe".into(),
                args: vec![
                    "/c".into(),
                    r"C:\Users\someone\AppData\Local\Roblox\mcp.bat".into()
                ],
            })
        );
        // A trailing separator doesn't double up.
        let LaunchPlan::Command(c) = plan(TargetOs::Windows, None, Some(r"D:\Local\".into()))
        else {
            panic!("expected a command");
        };
        assert_eq!(c.args[1], OsString::from(r"D:\Local\Roblox\mcp.bat"));
    }

    #[test]
    fn windows_without_localappdata_starts_nothing() {
        for value in [
            None,
            Some(""),
            Some("relative\\dir"),
            Some("\\\\server\\share"),
        ] {
            assert!(
                matches!(
                    plan(TargetOs::Windows, None, value.map(OsString::from)),
                    LaunchPlan::Misconfigured(_)
                ),
                "{value:?}"
            );
        }
    }

    #[test]
    fn linux_is_unsupported() {
        assert_eq!(plan(TargetOs::Other, None, None), LaunchPlan::Unsupported);
    }

    #[test]
    fn override_wins_on_every_os() {
        for os in [TargetOs::MacOs, TargetOs::Windows, TargetOs::Other] {
            assert_eq!(
                plan(os, Some("/opt/fake/StudioMCP".into()), None),
                LaunchPlan::Command(LaunchCommand::program("/opt/fake/StudioMCP"))
            );
        }
        // An empty override is ignored.
        assert_eq!(
            plan(TargetOs::Other, Some("".into()), None),
            LaunchPlan::Unsupported
        );
    }
}
