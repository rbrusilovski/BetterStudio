//! `knowledge.lookup`, `knowledge.search` and `knowledge.read` (roadmap 2D): what Roblox's engine
//! reference says about an exact name, what the accepted sources and our own findings say about a
//! plain question, and a page of those sources, all from this computer's snapshot.
//! `knowledge.check` (roadmap 2F): which uses of Roblox's API in a script are mistakes by it.
//!
//! A script can take any amount of work, so `knowledge.check` runs in a program of its own and is
//! registered as a tool, which can be cancelled (decision 0017).
//!
//! **They only read.** The snapshot comes from `betterstudio knowledge fetch`, which a person runs
//! in a terminal: nothing here may reach the internet (decision 0006 rule 8), so without a
//! snapshot that can be trusted this fails with `capability_unavailable` and says what to run.
//! The daemon's own `BETTERSTUDIO_KNOWLEDGE_DIR`, when set, says where the snapshot is.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use betterstudio_knowledge::check::{self, Checked, Failed, Input, KnownKind};
use betterstudio_knowledge::error::Error;
use betterstudio_knowledge::lookup::{Lookup, Query, Reader, Refused};
use betterstudio_knowledge::place::Place;
use betterstudio_knowledge::search::{PageQuery, PageText, Question, SearchAnswer};
use betterstudio_protocol::{
    DurationClass, ErrorCode, OperationError, SideEffects, TOOL_ANSWER_BYTES, ToolFacts, ToolLimits,
};
use serde_json::json;

use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};
use crate::tools::{self, CANCEL_REQUESTED, Runs, STOP_SECONDS};

/// Adds the `knowledge.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    // One for all of them: it holds what was checked and indexed.
    let reader = Arc::new(Reader::default());
    registry.add(KnowledgeLookup {
        reader: Arc::clone(&reader),
    });
    registry.add(KnowledgeSearch {
        reader: Arc::clone(&reader),
    });
    registry.add(KnowledgeRead { reader });
    registry.add(KnowledgeCheck {
        runs: registry.runs(),
    });
}

/// `knowledge.lookup`: names in Roblox's engine reference.
#[derive(Debug, Default)]
pub struct KnowledgeLookup {
    /// Remembers that the snapshot was checked, for as long as its files don't change.
    reader: Arc<Reader>,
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
        from_place(|place| self.reader.look_up(place, &query))
    }
}

/// `knowledge.search`: passages and findings for a plain question.
#[derive(Debug)]
struct KnowledgeSearch {
    reader: Arc<Reader>,
}

impl Handler for KnowledgeSearch {
    type Input = Question;
    type Output = SearchAnswer;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "knowledge.search",
            version: 1,
            description: "A plain question about Roblox: passages of the accepted docs and what \
                          BetterStudio measured in Studio, each with its source, or that nothing \
                          fits these words. Judge whether they answer it.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads this computer's copy of the sources, never the internet. The first \
                   question takes a few seconds.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        _: &Context<'_>,
        question: Question,
    ) -> Result<Outcome<SearchAnswer>, OperationError> {
        from_place(|place| self.reader.search(place, &question))
    }
}

/// `knowledge.read`: a page of the accepted sources.
#[derive(Debug)]
struct KnowledgeRead {
    reader: Arc<Reader>,
}

impl Handler for KnowledgeRead {
    type Input = PageQuery;
    type Output = PageText;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "knowledge.read",
            version: 1,
            description: "Reads a page that knowledge.search found, from its `read_on` on.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads this computer's copy of the sources, never the internet.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(&self, _: &Context<'_>, query: PageQuery) -> Result<Outcome<PageText>, OperationError> {
        from_place(|place| self.reader.read_page(place, &query))
    }
}

/// `knowledge.check`: the uses of Roblox's API in one script.
#[derive(Debug)]
struct KnowledgeCheck {
    runs: Runs,
}

impl Handler for KnowledgeCheck {
    type Input = Input;
    type Output = Checked;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "knowledge.check",
            version: 1,
            description: "Finds made-up, misplaced and outdated Roblox names in one Luau script, \
                          and names it may not use, without running it. Give its path in the \
                          project or its text, and `kind` where the file's name doesn't tell it, \
                          above all for a plugin. A finding \
                          is a mistake, outdated or unsure: unsure means that the text can't \
                          settle it, so don't change the script for that alone. No finding \
                          doesn't show that the script works.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads this computer's copy of the reference, never the internet.",
            needs_editor: false,
            deadline_seconds: Some(check::MOST_SECONDS + STOP_SECONDS),
        }
    }

    fn tool(&self) -> Option<ToolFacts> {
        Some(ToolFacts {
            needs: Vec::new(),
            changes: Vec::new(),
            limits: ToolLimits {
                time_seconds: check::MOST_SECONDS,
                file_bytes: Some(check::LONGEST_SCRIPT as u64),
                answer_bytes: TOOL_ANSWER_BYTES,
            },
        })
    }

    fn run(&self, ctx: &Context<'_>, input: Input) -> Result<Outcome<Checked>, OperationError> {
        let ends = Instant::now() + Duration::from_secs(check::MOST_SECONDS.into());
        tools::refuse_what_no_tool_takes(ctx)?;
        let _place = (self.runs).take(ctx.project_session()?.project_id(), ends, ctx.stop)?;
        let (script, kind) = match (input.path, input.text) {
            (Some(path), None) => {
                // By the name that was asked for. A link can lead to a file with another.
                let kind = KnownKind::of_file(input.kind, Path::new(&path));
                let path = ctx.resolve_path(&path)?;
                (check::read(path.path()).map_err(refuse)?, kind)
            }
            (None, Some(text)) => (
                text,
                KnownKind {
                    said: input.kind,
                    by_name: None,
                },
            ),
            _ => {
                return Err(refuse(Refused::Query(
                    "give either the script's `path` or its `text`".into(),
                )));
            }
        };
        let from = input.from.unwrap_or(0) as usize;
        let place = Place::of_this_user().map_err(|err| unavailable(&err))?;
        let snapshot = input.snapshot.as_deref();
        check::check_apart(&place, &script, kind, from, snapshot, ctx.stop)
            .map(Outcome::output)
            .map_err(|failed| match failed {
                Failed::Refused(refused) => refuse(refused),
                Failed::Stopped { all_gone } => {
                    let why = ctx.stop.asked().unwrap_or(CANCEL_REQUESTED);
                    tools::cancelled("knowledge.check", why, all_gone)
                }
                Failed::Unfinished {
                    code,
                    reason,
                    message,
                    retriable,
                    all_gone,
                } => OperationError {
                    code,
                    message,
                    resource: None,
                    details: Some(json!({ "reason": reason, "all_gone": all_gone })),
                    retriable,
                },
            })
    }
}

/// Answers from this computer's snapshot, or says why that can't be done.
fn from_place<T>(
    read: impl FnOnce(&Place) -> Result<T, Refused>,
) -> Result<Outcome<T>, OperationError> {
    let place = Place::of_this_user().map_err(|err| unavailable(&err))?;
    read(&place).map(Outcome::output).map_err(refuse)
}

fn refuse(refused: Refused) -> OperationError {
    match refused {
        Refused::Query(message) => OperationError {
            code: ErrorCode::InvalidRequest,
            message,
            resource: None,
            details: Some(json!({ "reason": "bad_query" })),
            retriable: false,
        },
        Refused::Snapshot(err) => unavailable(&err),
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
        assert_eq!(used, ["check", "error", "lookup", "place", "search"]);
    }
}
