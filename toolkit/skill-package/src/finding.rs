//! What was found wrong, and where.

use std::fmt;

use betterstudio_protocol::{ErrorCode, OperationError};
use serde::Serialize;
use serde_json::json;

use crate::forms::path_problem;
use crate::{ENTRY_FILE, LICENSES_FILE, LOCK_FILE, MANIFEST_FILE};

/// One thing found in a package or a lock file. It never holds a value from the file (see the
/// crate's documentation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The file, from the package's folder. None when it is about the folder itself, or about a file
    /// that [`Finding::nth`] gives. Unless the format sets the name, it is the package's own word.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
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

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut place = Vec::new();
        place.extend(self.file.as_deref().map(|file| match file {
            MANIFEST_FILE | LICENSES_FILE | ENTRY_FILE | LOCK_FILE => file.to_owned(),
            // Marked as a name that whoever made the package chose, and not our words.
            theirs => format!("the package's file \"{theirs}\""),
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

    /// Without a file, it is about a folder.
    pub(crate) fn unreadable(file: Option<&str>, err: &std::io::Error) -> Self {
        let what = match file {
            Some(_) => "",
            None => "the package's folder, or one in it, ",
        };
        Self::one(
            Reason::Unreadable,
            Finding {
                file: file.and_then(may_be_shown),
                nth: None,
                line: None,
                field: None,
                message: format!("{what}couldn't be read: {err}"),
            },
        )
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
        if self.findings.iter().any(|finding| finding.nth.is_some()) {
            f.write_str(
                "\nA file given by its number has a name no package can have, so the name isn't \
                 repeated. The numbers count the folder's files, sorted by path, from 1.",
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Refused {}

/// The findings so far.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    list: Vec<Finding>,
    more: usize,
}

impl Findings {
    pub fn add(&mut self, finding: Finding) {
        if self.list.len() < Refused::MOST_FINDINGS {
            self.list.push(finding);
        } else {
            self.more += 1;
        }
    }

    /// About a whole file.
    pub fn file(&mut self, path: &str, message: impl Into<String>) {
        self.add(Finding {
            file: may_be_shown(path),
            nth: None,
            line: None,
            field: None,
            message: message.into(),
        });
    }

    /// About one line of a file.
    pub fn line(&mut self, path: &str, line: usize, message: impl Into<String>) {
        self.add(Finding {
            file: may_be_shown(path),
            nth: None,
            line: Some(line),
            field: None,
            message: message.into(),
        });
    }

    /// About the package's folder.
    pub fn folder(&mut self, message: impl Into<String>) {
        self.add(Finding {
            file: None,
            nth: None,
            line: None,
            field: None,
            message: message.into(),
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

/// A path that a message may give: only one of the form a package allows, which is too narrow for
/// more than a few words. The rest of a package's text is never repeated (see the crate's
/// documentation).
fn may_be_shown(path: &str) -> Option<String> {
    path_problem(path).is_none().then(|| path.to_owned())
}
