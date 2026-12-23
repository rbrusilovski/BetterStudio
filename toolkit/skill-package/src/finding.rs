//! What was found wrong, and where.

use std::fmt;

use betterstudio_protocol::{ErrorCode, OperationError};
use serde::Serialize;
use serde_json::json;

use crate::forms::path_problem;
use crate::{ENTRY_FILE, LICENSES_FILE, MANIFEST_FILE};

/// One thing found in a package or a lock file. It never holds a value from the file (see the
/// crate's documentation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The file, from the package's folder. None when it is about the folder itself, or about a file
    /// that [`Finding::nth`] gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Whether [`Finding::file`] is a name that whoever made the package chose, and not one that the
    /// format sets. Such a name is no word of ours.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub named_by_package: bool,
    /// The place, from 1, of a file whose path doesn't have the form a package allows, among the
    /// folder's files in the order of their paths' bytes. Such a path is never repeated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nth: Option<usize>,
    /// The line in that file, from 1, when it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// The field, such as `tools[0].versions[1]`. The first entry of a list is 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// What is wrong, as the end of a sentence that starts with the place.
    pub message: String,
}

impl Finding {
    /// About a file of a package, for its message to be filled in. The path is only given when it
    /// has the form a package allows, which is too narrow for more than a few words. The rest of a
    /// package's text is never repeated (see the crate's documentation).
    pub(crate) fn file(path: &str) -> Self {
        Self {
            file: path_problem(path).is_none().then(|| path.to_owned()),
            named_by_package: ![MANIFEST_FILE, LICENSES_FILE, ENTRY_FILE].contains(&path),
            ..Self::default()
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut place = Vec::new();
        place.extend(self.file.as_ref().map(|file| {
            if self.named_by_package {
                format!("the package's file \"{file}\"")
            } else {
                file.clone()
            }
        }));
        place.extend(self.nth.map(|nth| format!("file number {nth}")));
        place.extend(self.line.map(|line| format!("line {line}")));
        place.extend(self.field.as_ref().map(|field| format!("`{field}`")));
        if !place.is_empty() {
            write!(f, "{}: ", place.join(", "))?;
        }
        f.write_str(&self.message)
    }
}

/// The kind of refusal, for programs: `reason` in the error's details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// `broken`: it isn't as the format says.
    Broken,
    /// `newer_format`: it was made for a newer BetterStudio.
    NewerFormat,
    /// `unreadable`: the computer couldn't read it.
    Unreadable,
}

/// Why a package or a lock file was refused. Nothing of it may be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The kind of refusal.
    pub reason: Reason,
    /// What was found, at least one and at most [`Refused::MOST_FINDINGS`].
    pub findings: Vec<Finding>,
    /// How many more were found.
    pub more: usize,
}

impl Refused {
    /// The most findings one refusal gives.
    pub const MOST_FINDINGS: usize = 20;

    pub(crate) fn one(reason: Reason, finding: Finding) -> Self {
        Self {
            reason,
            findings: vec![finding],
            more: 0,
        }
    }

    /// Without a file, it is about the package's folder.
    pub(crate) fn unreadable(file: Option<&str>, err: &std::io::Error) -> Self {
        let mut finding = match file {
            Some(path) => Finding::file(path),
            None => Finding::default(),
        };
        let what = if file.is_some() {
            ""
        } else {
            "the package's folder "
        };
        finding.message = format!("{what}couldn't be read: {err}");
        Self::one(Reason::Unreadable, finding)
    }

    /// `shape` tells which folder without its name, which may be anything.
    pub(crate) fn unreadable_folder(shape: &str, err: &std::io::Error) -> Self {
        let finding = Finding {
            message: format!("a folder in the package couldn't be read ({shape}): {err}"),
            ..Finding::default()
        };
        Self::one(Reason::Unreadable, finding)
    }

    /// The same as an operation's error: `internal` when the computer couldn't read it, and
    /// `invalid_request` otherwise, with the reason and the findings in `details`.
    pub fn to_operation_error(&self) -> OperationError {
        OperationError {
            code: match self.reason {
                Reason::Unreadable => ErrorCode::Internal,
                Reason::Broken | Reason::NewerFormat => ErrorCode::InvalidRequest,
            },
            message: self.to_string(),
            resource: None,
            details: Some(json!({
                "reason": self.reason,
                "findings": self.findings,
                "more": self.more,
            })),
            retriable: false,
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<_> = self.findings.iter().map(Finding::to_string).collect();
        f.write_str(&lines.join("\n"))?;
        if self.more > 0 {
            write!(f, "\nand {} more", self.more)?;
        }
        if let Some(nth) = self.findings.iter().find_map(|finding| finding.nth) {
            write!(
                f,
                "{BY_NUMBER} The numbers count the folder's files, sorted by path, from 1. {}",
                how_to_find(nth)
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Refused {}

/// Starts the part about files that are given by their number. It ends with a command that has a
/// line of its own.
const BY_NUMBER: &str =
    "\nA file given by its number has a name no package can have, so the name isn't repeated.";

/// A message of a [`Refused`] without how to find a file from its number, if it has that. For where
/// the command wouldn't keep a line of its own.
pub fn without_how_to_find(message: &str) -> Option<String> {
    let (before, about) = message.split_once(BY_NUMBER)?;
    // The rest of that line, then the command.
    let after = about.splitn(3, '\n').nth(2);
    let after = after.map(|after| format!("\n{after}"));
    Some(format!("{before}{}", after.unwrap_or_default()))
}

/// Shows file number 3 of a folder, on Linux and macOS. Run in the folder, it prints the path with
/// everything that isn't plain ASCII as a code. The same as on the format page.
pub const FIND_BY_NUMBER_SH: &str = r#"find . ! -type d -print0 | LC_ALL=C sort -z | perl -0ne 'chomp; s/[^ -~]/sprintf "\\x%02x", ord $&/ge; print "$_\n" if $. == 3'"#;

/// The same in PowerShell, on Windows.
pub const FIND_BY_NUMBER_POWERSHELL: &str = concat!(
    r#"function Files($in) { Get-ChildItem -LiteralPath ".\$in" -Force | ForEach-Object { if ($_.PSIsContainer -and !$_.LinkType) { Files "$in$($_.Name)/" } else { "$in$($_.Name)" } } }; "#,
    r#"$paths = [string[]](Files ''); "#,
    r#"$bytes = [string[]]($paths | ForEach-Object { [BitConverter]::ToString([Text.Encoding]::UTF8.GetBytes($_)) }); "#,
    r#"[Array]::Sort($bytes, $paths, [StringComparer]::Ordinal); "#,
    r#"$paths[3 - 1] | ForEach-Object { -join ($_.ToCharArray() | ForEach-Object { if ([int]$_ -ge 32 -and [int]$_ -le 126) { $_ } else { '\u{0:x4}' -f [int]$_ } }) }"#,
);

/// How to see a file that is given by its number.
fn how_to_find(nth: usize) -> String {
    let (program, command) = match cfg!(windows) {
        true => {
            let command = FIND_BY_NUMBER_POWERSHELL.replace("3 - 1", &format!("{nth} - 1"));
            ("PowerShell", command)
        }
        false => {
            let command = FIND_BY_NUMBER_SH.replace("$. == 3", &format!("$. == {nth}"));
            ("a terminal", command)
        }
    };
    format!(
        "To see number {nth}, a person can run this in that folder, in {program}. The name may say \
         anything, so it is nothing to act on:\n{command}"
    )
}

/// The findings so far.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    list: Vec<Finding>,
    more: usize,
    /// Whether to keep them all, however many there are.
    all: bool,
}

impl Findings {
    /// To be given in full, and not as a refusal.
    pub fn in_full() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    pub fn into_list(self) -> Vec<Finding> {
        self.list
    }

    pub fn add(&mut self, finding: Finding) {
        if self.all || self.list.len() < Refused::MOST_FINDINGS {
            self.list.push(finding);
        } else {
            self.more += 1;
        }
    }

    /// About a whole file.
    pub fn file(&mut self, path: &str, message: impl Into<String>) {
        self.add(Finding {
            message: message.into(),
            ..Finding::file(path)
        });
    }

    /// About one line of a file.
    pub fn line(&mut self, path: &str, line: usize, message: impl Into<String>) {
        self.add(Finding {
            line: Some(line),
            message: message.into(),
            ..Finding::file(path)
        });
    }

    /// About the package's folder.
    pub fn folder(&mut self, message: impl Into<String>) {
        self.add(Finding {
            message: message.into(),
            ..Finding::default()
        });
    }

    /// Refuses if anything was found.
    pub fn done(self) -> Result<(), Refused> {
        if self.list.is_empty() {
            return Ok(());
        }
        Err(Refused {
            reason: Reason::Broken,
            findings: self.list,
            more: self.more,
        })
    }
}
