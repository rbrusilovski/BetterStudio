//! `knowledge.lookup` (roadmap 2D): what Roblox's engine reference says about an exact name, from
//! this computer's snapshot of it.
//!
//! **It only reads.** The snapshot comes from `betterstudio knowledge fetch`, which a person runs
//! in a terminal: nothing here may reach the internet (decision 0006 rule 8), so without a
//! snapshot that can be trusted this fails with `capability_unavailable` and says what to run.
//! The daemon's own `BETTERSTUDIO_KNOWLEDGE_DIR`, when set, says where the snapshot is.

use betterstudio_knowledge::error::Error;
use betterstudio_knowledge::lookup::{Lookup, Query, Reader, Refused};
use betterstudio_knowledge::place::Place;
use betterstudio_protocol::{DurationClass, ErrorCode, OperationError, SideEffects};
use serde_json::json;

use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

/// Adds the `knowledge.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(KnowledgeLookup::default());
}

/// `knowledge.lookup`: names in Roblox's engine reference.
#[derive(Debug, Default)]
pub struct KnowledgeLookup {
    /// Remembers that the snapshot was checked, for as long as its files don't change.
    reader: Reader,
}

impl Handler for KnowledgeLookup {
    type Input = Query;
    type Output = Lookup;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "knowledge.lookup",
            version: 1,
            description: "Exact Roblox API names (Type, Type.Member, Enum.Name.Item): signature, \
                          security, inheritance, deprecation and source, or that a name is \
                          misplaced or isn't there.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads this computer's copy of the reference, never the internet.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(&self, _: &Context<'_>, query: Query) -> Result<Outcome<Lookup>, OperationError> {
        let place = Place::of_this_user().map_err(|err| unavailable(&err))?;
        let lookup = self.reader.look_up(&place, &query);
        lookup
            .map(Outcome::output)
            .map_err(|refused| match refused {
                Refused::Query(message) => OperationError {
                    code: ErrorCode::InvalidRequest,
                    message,
                    resource: None,
                    details: Some(json!({ "reason": "bad_query" })),
                    retriable: false,
                },
                Refused::Snapshot(err) => unavailable(&err),
            })
    }
}

/// There is no snapshot to answer from. An agent gets no guess, and no path of this computer.
fn unavailable(err: &Error) -> OperationError {
    let (reason, message) = Refused::unavailable(err);
    OperationError {
        code: ErrorCode::CapabilityUnavailable,
        message,
        resource: None,
        details: Some(json!({ "reason": reason })),
        retriable: false,
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_knowledge::error::ErrorKind;

    use super::*;

    #[test]
    fn a_refusal_says_what_to_do_and_names_no_folder() {
        for kind in [
            ErrorKind::NoSnapshot,
            ErrorKind::Damaged,
            ErrorKind::Busy,
            ErrorKind::Unreadable,
            ErrorKind::Place,
            ErrorKind::Io,
        ] {
            let refused = unavailable(&Error::new(kind, "can't open /home/someone/game"));
            assert_eq!(refused.code, ErrorCode::CapabilityUnavailable);
            let said = refused.message;
            assert!(!said.contains("someone"), "{said}");
            assert!(said.contains("betterstudio knowledge fetch"), "{said}");
        }
    }

    /// Decision 0006 rule 8: the crate it reads with can also download, so the daemon must never
    /// call that part.
    #[test]
    fn the_daemon_uses_only_the_reading_half_of_the_knowledge_crate() {
        let mut folders = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        let mut used = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                // Every use names one module right after the crate, so a list of them, a `*` or
                // another name for the crate shows up here as something else.
                let after = text.split(concat!("betterstudio_", "knowledge")).skip(1);
                used.extend(after.map(|rest| {
                    let name = |c: &char| c.is_alphanumeric() || "_:".contains(*c);
                    let path: String = rest.chars().take_while(name).collect();
                    let module = path.trim_start_matches("::").split("::").next();
                    module.unwrap_or_default().to_string()
                }));
            }
        }
        used.sort();
        used.dedup();
        assert_eq!(used, ["error", "lookup", "place"]);
    }
}
