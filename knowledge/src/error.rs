//! What can go wrong, in words a person can act on. No message ever quotes a source: they end up
//! in terminals, logs and test output.

use std::fmt;

use serde::{Deserialize, Serialize};

/// What kind of problem it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorKind {
    /// This computer has no snapshot yet.
    NoSnapshot,
    /// There is a snapshot, but it can't be used.
    Damaged,
    /// No update waits, or there is nothing to go back to.
    NoOther,
    /// There is one, but it may not be put in use.
    Refused,
    /// Another fetch or removal is running.
    Busy,
    /// A license, a README sentence or a page's own terms aren't what decision 0016 looked at.
    TermsChanged,
    /// The download failed, or isn't the pinned content.
    Download,
    /// The server answered that there is nothing at that address. A fetch turns this into
    /// [`ErrorKind::TermsChanged`], because every address it asks for did exist.
    Missing,
    /// A fetched file isn't in the form the importer knows.
    Unreadable,
    /// The snapshot folder is somewhere it must not be.
    Place,
    /// The computer refused a file operation.
    Io,
}

/// A problem and what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    /// What kind of problem it is.
    pub kind: ErrorKind,
    /// What happened and what to do next.
    pub message: String,
    /// What is wrong with a copy that can't be used, without what to do about it.
    pub why: Option<String>,
}

/// This crate's results.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// A problem of `kind`.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            why: None,
        }
    }

    /// A file operation the computer refused.
    pub fn io(what: impl fmt::Display, err: &std::io::Error) -> Self {
        Self::new(ErrorKind::Io, format!("couldn't {what}: {err}"))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}
