//! What was found wrong, and where.

use std::fmt;

use betterstudio_protocol::{ErrorCode, OperationError};
use serde::Serialize;
use serde_json::json;

/// One thing found in a package or a lock file. It never holds a value from the file (see the
/// crate's documentation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The file, from the package's folder. None when it is about the folder itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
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
        place.extend(self.file.clone());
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

    pub(crate) fn unreadable(file: Option<&str>, err: &std::io::Error) -> Self {
        Self::one(
            Reason::Unreadable,
            Finding {
                file: file.map(shown_path),
                line: None,
                field: None,
                message: format!("couldn't be read: {err}"),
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
        match self.more {
            0 => Ok(()),
            more => write!(f, "\nand {more} more"),
        }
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
            file: Some(shown_path(path)),
            line: None,
            field: None,
            message: message.into(),
        });
    }

    /// About one line of a file.
    pub fn line(&mut self, path: &str, line: usize, message: impl Into<String>) {
        self.add(Finding {
            file: Some(shown_path(path)),
            line: Some(line),
            field: None,
            message: message.into(),
        });
    }

    /// About the package's folder.
    pub fn folder(&mut self, message: impl Into<String>) {
        self.add(Finding {
            file: None,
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

    /// The findings themselves, for ones that don't refuse.
    pub fn into_list(self) -> Vec<Finding> {
        self.list
    }
}

/// A path as a message may show it: anything but visible ASCII is escaped, and it is cut when long.
pub(crate) fn shown_path(path: &str) -> String {
    const SHOWN: usize = 100;
    let mut shown = String::new();
    for c in path.chars().take(SHOWN) {
        if c.is_ascii_graphic() {
            shown.push(c);
        } else {
            shown.extend(c.escape_unicode());
        }
    }
    if path.chars().nth(SHOWN).is_some() {
        shown.push_str("...");
    }
    shown
}
