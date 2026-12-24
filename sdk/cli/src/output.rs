//! Where a command's output goes (decision 0008 rule 5): without `--json`, short human text on
//! stdout and problems on stderr; with `--json`, exactly one JSON value on stdout and nothing
//! else there.

use std::io::Write;

use betterstudio_protocol::channel::ClientName;
use betterstudio_sdk::frontdoor::FrontDoorError;
use serde::Serialize;

/// The name this client gives the daemon in its `hello`.
pub fn client_name() -> ClientName {
    ClientName {
        name: "betterstudio-cli".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    }
}

/// How the running command prints.
#[derive(Debug, Clone, Copy)]
pub struct Output {
    /// `--json` was given.
    pub json: bool,
}

impl Output {
    /// Prints `value` as one line of JSON on stdout.
    pub fn json<T: Serialize + ?Sized>(&self, value: &T) {
        let text = serde_json::to_string(value).expect("a report always serializes");
        self.line(&text);
    }

    /// Prints one line of text on stdout, as it is.
    pub fn line(&self, text: &str) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{text}");
        let _ = out.flush();
    }

    /// Prints human text on stdout, with a line feed at the end if it has none; nothing with
    /// `--json`.
    pub fn human(&self, text: &str) {
        if !self.json {
            self.line(text.strip_suffix('\n').unwrap_or(text));
        }
    }

    /// Prints a note on stderr, in either mode: stderr isn't part of `--json`'s one value.
    pub fn note(&self, text: &str) {
        eprintln!("betterstudio: {text}");
    }

    /// Reports `err` (as `{"error": …}` with `--json`, on stderr otherwise) and returns its exit
    /// code.
    pub fn fail(&self, err: &FrontDoorError) -> u8 {
        if self.json {
            self.json(&err.report());
        } else {
            eprintln!("betterstudio: {}", err.message);
        }
        err.exit
    }
}
