//! `sync.write_script` (decision 0009 rules 8, 9 and 11): writes one script file after a conflict
//! check, waits for the project's sync tool to bring it into Studio, and reports the change in the
//! state it reached.
//!
//! In order: resolve and check the path and its mapping; check the file is at
//! `expected_revision`; check Studio's copy doesn't differ from the file (unless it is merely
//! behind a write this daemon made); a dry run stops here; write through a temporary file and a
//! rename; then read Studio back every 250 ms until it has the new text or `wait_seconds` pass,
//! and check the script is integrated. The file check, the Studio check and the rename run in the
//! file's turn, one write at a time per file (decision 0014 rule 9); the wait runs outside it, and
//! ends when another write replaces the file (rule 10). BetterStudio never writes the script's
//! source into Studio itself, never calls `execute_luau`, and never marks a change `verified`.
//!
//! A written change hands the dispatcher its evidence (decision 0012 rule 5): the file at its new
//! revision and, when Studio was read, Studio's copy at its text revision, with a `studio_text`
//! check and, once the text matches, an `integration` check. Revisions only, never the text.

use std::time::{Duration, Instant, SystemTime};

use betterstudio_adapter_filesystem::revision::{normalise_for_compare, normalised_digest};
use betterstudio_adapter_filesystem::{
    Comparison, FileMapping, MappedScript, Mapping, RootCheck, WriteError, WriteOutcome, compare,
    file_revision, prepare_write, studio_text_revision,
};
use betterstudio_adapter_studio::ScriptSource;
use betterstudio_adapter_studio::errors;
use betterstudio_adapter_studio::scripts::Integration;
use betterstudio_protocol::{
    Acknowledgement, Change, ChangeKind, ChangeState, ConflictReason, ConflictReport,
    DurationClass, ErrorCode, EvidenceCheck, EvidenceKind, EvidenceResult, OperationError,
    ResourceId, ResourceKind, ResourceRef, Revision, SideEffects, Tested, Warning,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::memory::{Prior, Seen, Written};
use super::scripts::{Readback, behind, code_name, details_str, read_relative};
use crate::evidence::EvidenceDraft;
use crate::ops::studio::StudioHost;
use crate::permissions::FILE_KIND;
use crate::registry::{Context, Handler, OperationInfo, Outcome};
use crate::turns::NoTurn;

/// `sync.write_script`'s deadline before its wait (decision 0010 rule 16): its deadline is this
/// plus `wait_seconds`.
const BASE_DEADLINE: Duration = Duration::from_secs(25);

/// The most the Studio check before the write may take (decision 0010 rule 16).
const STUDIO_CHECK_TIME: Duration = Duration::from_secs(10);

/// The most a write waits for its file's turn (decision 0014 rule 9): as long as the one before it
/// may take to check Studio.
const FILE_TURN_TIME: Duration = STUDIO_CHECK_TIME;

/// How often Studio is read back while waiting (0009 rule 9).
pub const POLL: Duration = Duration::from_millis(250);

/// `wait_seconds` when it is left out.
pub const DEFAULT_WAIT_SECONDS: u32 = 10;

/// The most `wait_seconds` may be. The front doors wait the operation's `deadline_seconds` plus
/// 10 s (decision 0010 rule 18), which allows for it.
pub const MAX_WAIT_SECONDS: u32 = 30;

/// What `sync.write_script` takes, with the envelope's `expected_revision` (the file's revision
/// from `sync.check`; leave it out only to create a new file), `dry_run` and `idempotency_key`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WriteScriptInput {
    /// The Studio to check and read back from, from `studio.probe`. The front doors fill it from
    /// `.betterstudio/studio.json` when it is left out. Without one the file is still written,
    /// and the result is `partially_applied` with `not_connected` (`no_studio_chosen`).
    #[serde(default)]
    pub studio_id: Option<String>,
    /// The script file, relative to the project folder. It must be a file the project's sync
    /// tool maps to a Studio script.
    pub path: String,
    /// The file's whole new text.
    pub content: String,
    /// How long to wait for Studio to get the change, in seconds: default 10, at most 30; 0
    /// reads Studio back once, straight after the write.
    #[serde(default)]
    pub wait_seconds: Option<u32>,
    /// Studio's text revision (`studio:sha256:<hex>`) from `sync.read_script` or a conflict
    /// report, to write past a script a person changed in Studio on purpose: the write goes
    /// ahead only while Studio still holds exactly that text, whatever the file holds. Needs a
    /// Studio; if Studio can't be read, nothing is written.
    #[serde(default)]
    pub expected_studio_revision: Option<Revision>,
}

/// What `sync.write_script` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WriteScriptOutput {
    /// The file, relative to the project folder, with `/`.
    pub path: String,
    /// The Studio script it maps to, as a dot path.
    pub studio_path: String,
    /// The class its name implies.
    pub class_name: String,
    /// The `RunContext` its name implies, where the tool's naming gives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_context: Option<String>,
    /// The file's revision now: the new one once written, the old one (if any) otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// How far the change got: `planned`, `written`, `synced`, `integrated` or `unknown`.
    pub state: ChangeState,
    /// Why it stopped there: `disabled`, `wrong_class` or `wrong_run_context` (synced, not
    /// integrated); `not_synced_yet`, `file_changed` (the file was changed again before Studio got
    /// this text), `no_studio_chosen` or an error code (written).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Whether Studio's copy was checked before the write.
    pub studio_checked: bool,
}

/// `sync.write_script`.
#[derive(Debug, Clone, Copy)]
pub struct SyncWriteScript;

impl Handler for SyncWriteScript {
    type Input = WriteScriptInput;
    type Output = WriteScriptOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "sync.write_script",
            version: 2,
            description: "Writes one script file of the project after checking it is still at \
                          expected_revision and that Studio's copy hasn't changed, then waits \
                          (wait_seconds, default 10, at most 30) for the project's sync tool \
                          (Rojo or Script Sync, which the person runs) to bring it into Studio. \
                          The change reports how far it got: written (on disk; Studio hasn't got \
                          it: partially_applied with timeout, run sync.check later), synced \
                          (Studio's source matches, read back) or integrated (synced, in place, \
                          right class, enabled). A conflict is stale_revision: with failed, \
                          nothing was written; with partially_applied, the file was written, and \
                          then someone changed it or Studio's copy. Its details say why and name \
                          the read that settles it. Writes to one file go one \
                          at a time: this waits its turn, at most 10 s, then is failed with \
                          timeout (reason file_turn), nothing written: send it again. Get \
                          the revision from sync.check first; leave it out only to create a new \
                          file. When Studio's copy differs (someone edited it in Studio), read \
                          both sides with sync.read_script and write the text you choose with \
                          its studio revision as expected_studio_revision. Never writes into \
                          Studio itself, never saves the place, never reports a change as \
                          verified.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "One file write in the project. Studio calls as sync.check for one script \
                   (script_read, inspect_instance, search_game_tree), then the same three calls \
                   for each 250 ms poll while waiting; no execute_luau, so no undo waypoint from \
                   BetterStudio (the sync tool's own edit in Studio may add one). A dry run \
                   writes nothing.",
            needs_editor: true,
            deadline_seconds: Some(55),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: WriteScriptInput,
    ) -> Result<Outcome<WriteScriptOutput>, OperationError> {
        let wait = input.wait_seconds.unwrap_or(DEFAULT_WAIT_SECONDS);
        if wait > MAX_WAIT_SECONDS {
            return Err(OperationError {
                code: ErrorCode::InvalidRequest,
                message: format!(
                    "wait_seconds is at most {MAX_WAIT_SECONDS}; run sync.check later to see \
                     whether a change reached Studio"
                ),
                resource: None,
                details: Some(json!({ "reason": "wait_too_long", "wait_seconds": wait })),
                retriable: false,
            });
        }
        // Its own deadline is 25 s plus its wait (decision 0010 rule 16; the descriptor's 55 s is
        // the most, at the 30-second maximum wait), within the dispatcher's.
        let end = Instant::now() + BASE_DEADLINE + Duration::from_secs(u64::from(wait));
        crate::deadline::within(end, || self.write(ctx, input, wait))
    }
}

impl SyncWriteScript {
    fn write(
        &self,
        ctx: &Context<'_>,
        input: WriteScriptInput,
        wait: u32,
    ) -> Result<Outcome<WriteScriptOutput>, OperationError> {
        let session = ctx.project_session()?;
        let project_id = session.project_id();
        let roots = session.project().roots();
        // Step 1: the path, inside the roots and the session's scope, and its mapping.
        ctx.resolve_path(&input.path)?;
        let resolved = RootCheck::resolve(roots, &input.path)
            .map_err(|refusal| refusal.to_operation_error(&input.path))?;
        let resource = file_resource(&resolved.relative)?;
        let planned_kind = if resolved.path.exists() {
            ChangeKind::Modified
        } else {
            ChangeKind::Created
        };
        let mapping = Mapping::load(roots).map_err(|err| err.to_operation_error())?;
        // The mapped Studio script, for a `file_changed` report (decision 0010 rule 2).
        let mapped_path = match mapping.lookup_resolved(&resolved).mapping {
            FileMapping::Mapped(script) => Some(script.studio_path),
            FileMapping::Unmapped(_) => None,
        };
        let refusal = Refusal {
            resource: &resource,
            studio_path: mapped_path.as_deref(),
            studio_id: input.studio_id.as_deref(),
        };

        let host = ctx.daemon().studio();
        let memory = ctx.daemon().scripts();
        let arrived = Instant::now();
        let until = crate::deadline::turn_ends_within(FILE_TURN_TIME);
        let turn = memory
            .file_turn(project_id, &resolved.relative, until)
            .map_err(|why| no_file_turn(why, &resource, arrived.elapsed()))?;

        // Step 2: the file check.
        let expected = ctx.request().expected_revision.as_ref();
        let prepared = match prepare_write(roots, &mapping, &input.path, expected) {
            Ok(prepared) => prepared,
            Err(err) => return Ok(refusal.refused(planned_kind, &err)),
        };
        let path = prepared.path().to_string();
        let script = prepared.script().clone();
        let before = prepared.revision_before().cloned();
        let kind = if before.is_some() {
            ChangeKind::Modified
        } else {
            ChangeKind::Created
        };
        let report = Report {
            resource: resource.clone(),
            kind,
            path: path.clone(),
            script: script.clone(),
            before: before.clone(),
            expected: expected.cloned(),
            studio_id: input.studio_id.clone(),
        };
        let replaced = match prepared.current_bytes() {
            None => Prior::Created,
            Some(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) => Prior::Text(normalised_digest(text)),
                Err(_) => Prior::NotUtf8,
            },
        };

        // Step 3: Studio's copy, when a Studio is named and answers. `still_behind` says
        // whether Studio may still be behind an earlier write of this daemon to this file (rule
        // 8): then this write keeps that write's replaced texts, so Studio catching up one
        // write at a time isn't taken for a person's edit (PR 16 review, must-fix 1). It is
        // also assumed when Studio wasn't read, since nothing showed Studio got the earlier
        // write; `behind` still needs the file to be at that write's revision.
        //
        // With `expected_studio_revision` (decision 0010 rule 8) Studio must be read, and the
        // check passes when Studio's text revision is exactly the one the agent saw, whether or
        // not it matches the file: the agent has seen Studio's side and chosen. That text then
        // counts as "behind" while the sync tool delivers this write (`seen`).
        let mut warnings = Vec::new();
        let pending = memory.pending_write(project_id, &path);
        let mut seen: Option<Prior> = None;
        // Why Studio's copy couldn't be checked, when the write goes on without that.
        let mut unchecked: Option<OperationError> = None;
        let (studio_checked, still_behind) =
            match (&input.studio_id, &input.expected_studio_revision) {
                (None, Some(_)) => {
                    return Ok(report.studio_unread(OperationError {
                        code: ErrorCode::NotConnected,
                        message: "expected_studio_revision needs Studio to be read, but no Studio \
                              is chosen: nothing was written. Run `betterstudio connect`, or \
                              pass studio_id"
                            .to_string(),
                        resource: Some(resource.clone()),
                        details: Some(json!({ "reason": "no_studio_chosen" })),
                        retriable: false,
                    }));
                }
                (Some(studio_id), Some(wanted)) => {
                    match studio_check(host, studio_id, &script.studio_path) {
                        Readback::Script(source) => {
                            if studio_text_revision(&source.source) != *wanted {
                                return Ok(
                                    report.studio_conflict("studio_differs", Some(&source.source))
                                );
                            }
                            seen = Some(Prior::Text(normalised_digest(&source.source)));
                            let lagging =
                                behind(pending.as_ref(), before.as_ref(), Some(&source.source));
                            (true, lagging)
                        }
                        Readback::Missing => {
                            return Ok(report.studio_conflict("studio_differs", None));
                        }
                        Readback::Failed(err) => {
                            return Ok(report.studio_unread(OperationError {
                                resource: Some(resource.clone()),
                                ..err
                            }));
                        }
                    }
                }
                (None, None) => (false, true),
                (Some(studio_id), None) => {
                    match studio_check(host, studio_id, &script.studio_path) {
                        Readback::Script(source) => {
                            let lagging =
                                behind(pending.as_ref(), before.as_ref(), Some(&source.source));
                            let conflict = match prepared.current_bytes() {
                                Some(bytes) => (compare(bytes, &source.source)
                                    != Comparison::Matches
                                    && !lagging)
                                    .then_some("studio_differs"),
                                None => (normalise_for_compare(&source.source)
                                    != normalise_for_compare(&input.content))
                                .then_some("studio_has_script"),
                            };
                            if let Some(reason) = conflict {
                                return Ok(report.studio_conflict(reason, Some(&source.source)));
                            }
                            (true, lagging)
                        }
                        Readback::Missing => {
                            (true, behind(pending.as_ref(), before.as_ref(), None))
                        }
                        // BetterStudio had Studio for something else all that time, such as a
                        // test run (decision 0013 rule 4). That isn't a Studio that can't be
                        // reached, which doesn't stop a write (0009 rule 9).
                        Readback::Failed(err) if errors::never_asked(&err) => {
                            return Ok(report.studio_unread(OperationError {
                                resource: Some(resource.clone()),
                                ..errors::no_turn_to_check()
                            }));
                        }
                        Readback::Failed(err) => {
                            unchecked = Some(err.clone());
                            warnings.push(Warning {
                        message: format!(
                            "Studio wasn't checked before the write ({}: {}); only the file's \
                             revision was",
                            code_name(err.code),
                            err.message
                        ),
                        resource: Some(resource.clone()),
                    });
                            (false, true)
                        }
                    }
                }
            };
        let mut carried = match &pending {
            Some(pending) if still_behind && before.as_ref() == Some(&pending.revision) => {
                pending.priors.clone()
            }
            _ => Vec::new(),
        };
        carried.extend(seen);

        // Step 4: a dry run stops here.
        if ctx.dry_run() {
            let mut outcome = report.outcome(ChangeState::Planned, None, None, studio_checked);
            outcome.warnings = warnings;
            return Ok(outcome);
        }

        // A stopping daemon can't look at Studio again, so a write it couldn't check there isn't
        // made: it could undo a person's edit. One that was checked finishes (decision 0006 rule 5).
        if let Some(why) = unchecked
            && ctx.daemon().shutdown().is_requested()
        {
            return Ok(report.studio_unread(OperationError {
                code: ErrorCode::CapabilityUnavailable,
                message: format!(
                    "nothing was written: Studio's copy of the script couldn't be checked ({}: \
                     {}), and the daemon is stopping, so it can't look again; start the daemon \
                     again, check the file (sync.check), then send it again",
                    code_name(why.code),
                    why.message
                ),
                resource: Some(resource.clone()),
                details: Some(json!({ "reason": errors::DAEMON_STOPPING })),
                retriable: true,
            }));
        }

        // Step 5: the write, still in the file's turn.
        let after = match prepared.commit(roots, &input.content) {
            Err(err) => return Ok(refusal.refused(kind, &err)),
            Ok(WriteOutcome::Unknown { reason, .. }) => {
                let mut outcome = report.outcome(ChangeState::Unknown, None, None, studio_checked);
                outcome.errors.push(OperationError {
                    code: ErrorCode::Internal,
                    message: format!(
                        "the file was replaced but its new contents couldn't be confirmed \
                         ({reason}); read it (sync.check) before writing again"
                    ),
                    resource: Some(resource.clone()),
                    details: Some(json!({ "path": path, "reason": "write_unconfirmed" })),
                    retriable: false,
                });
                outcome.warnings = warnings;
                return Ok(outcome);
            }
            Ok(WriteOutcome::Written { revision_after, .. }) => revision_after,
        };
        let written = Written::new(after.clone(), carried, replaced);
        memory.record_write(project_id, &path, written.clone());
        drop(turn);

        // Step 6: wait for Studio, outside the turn.
        let remember = |state: ChangeState, reason: Option<&str>| {
            memory.observe(
                project_id,
                &path,
                Seen {
                    state: state_name(state).to_string(),
                    reason: reason.map(str::to_string),
                    revision: Some(after.clone()),
                    at: SystemTime::now(),
                },
            );
        };
        // What the change's evidence names (decision 0012 rule 5). Its file is named relative to
        // the project folder, which `evidence.inspect` resolves names from: only files there map
        // to scripts (`Mapping::lookup_resolved`), so a write never gets here for another root.
        debug_assert!(
            resolved.in_project_folder(),
            "a mapped script file is in the project folder"
        );
        let evidence = Evidence {
            file: Tested {
                resource: resource.clone(),
                revision: Some(after.clone()),
                studio_id: None,
                path: Some(path.clone()),
            },
            studio_id: input.studio_id.as_deref(),
            script: &script,
        };
        let Some(studio_id) = &input.studio_id else {
            remember(ChangeState::Written, Some("no_studio_chosen"));
            let mut outcome = report.written(&after, "no_studio_chosen", studio_checked);
            outcome.evidence.push(evidence.draft(
                None,
                text_check(
                    EvidenceResult::NotRun,
                    &after,
                    None,
                    "no Studio was chosen, so Studio's copy wasn't read",
                ),
                None,
                &mut warnings,
            ));
            outcome.errors.push(OperationError {
                code: ErrorCode::NotConnected,
                message: "the file is written, but no Studio is chosen, so BetterStudio can't \
                          see whether it reached Studio: run `betterstudio connect`, then \
                          sync.check"
                    .to_string(),
                resource: Some(resource.clone()),
                details: Some(json!({ "reason": "no_studio_chosen" })),
                retriable: false,
            });
            outcome.warnings = warnings;
            return Ok(outcome);
        };
        let deadline = Instant::now() + Duration::from_secs(u64::from(wait));
        // Studio's text revision at its last read, while it had a script there.
        let mut seen: Option<Revision> = None;
        // Whether any read of Studio got an answer during the wait. Every other read failed
        // because its connection broke, since any other failure ends the wait.
        let mut reached = false;
        let stop = loop {
            let started = Instant::now();
            match Readback::read(host, studio_id, &script.studio_path) {
                Readback::Script(source) => {
                    reached = true;
                    seen = Some(studio_text_revision(&source.source));
                    if compare(input.content.as_bytes(), &source.source) == Comparison::Matches {
                        break Waited::Synced(source);
                    }
                    let still_behind = behind(Some(&written), Some(&after), Some(&source.source));
                    if let Some(err) = replaced_since(roots, &report, &after) {
                        break Waited::Replaced(err, text_when_replaced(reached, still_behind));
                    }
                    if !still_behind {
                        break Waited::Differs(
                            report
                                .script_report(ConflictReason::StudioDiffers, Some(&source.source))
                                .with_cause("while_waiting")
                                .with_expected(None)
                                .with_current(Some(after.clone()))
                                .into_error(
                                    "the file is written, but while waiting, Studio's copy \
                                     changed to text that is neither the new file nor the text \
                                     it replaced: someone edited the script in Studio. Nothing \
                                     more was done; read both sides (sync.read_script) before \
                                     writing again",
                                ),
                        );
                    }
                }
                // Studio doesn't have a new file's script until the sync tool delivers it.
                Readback::Missing => {
                    reached = true;
                    seen = None;
                    if let Some(err) = replaced_since(roots, &report, &after) {
                        break Waited::Replaced(err, text_when_replaced(reached, true));
                    }
                }
                // The server timed out or its connection broke: the next poll starts a new one
                // and the wait goes on (decision 0010 rule 15). A Studio reply, such as its
                // `studio_id` answering "not connected" (the place closed), ends it.
                Readback::Failed(err) if errors::connection_broke(&err) => {}
                // The daemon is stopping and had no more time for this read.
                Readback::Failed(err)
                    if details_str(&err, "reason") == Some(errors::DAEMON_STOPPING) =>
                {
                    if let Some(err) = replaced_since(roots, &report, &after) {
                        break Waited::Replaced(err, text_when_replaced(reached, true));
                    }
                    let error = OperationError {
                        message: "the file is written, but the daemon is stopping, so it no \
                                  longer waits for Studio to get it; start the daemon again, \
                                  then run sync.check"
                            .to_string(),
                        resource: Some(resource.clone()),
                        ..err
                    };
                    break Waited::Stopped(error, reached);
                }
                Readback::Failed(err) => break Waited::Unreadable(err),
            }
            if started >= deadline {
                if let Some(err) = replaced_since(roots, &report, &after) {
                    break Waited::Replaced(err, text_when_replaced(reached, true));
                }
                let timeout = OperationError {
                    code: ErrorCode::Timeout,
                    message: format!(
                        "the file is written; Studio hasn't got it yet (waited {wait} s); run \
                         sync.check later"
                    ),
                    resource: Some(resource.clone()),
                    details: Some(json!({ "reason": "not_synced", "wait_seconds": wait })),
                    retriable: true,
                };
                break if reached {
                    Waited::TimedOut(timeout)
                } else {
                    Waited::Unreachable(timeout)
                };
            }
            std::thread::sleep(POLL);
        };

        // The evidence of a wait that didn't end with Studio's copy matching.
        let unmatched = waited_check(&stop, &after, seen.as_ref(), wait);
        let stopped = matches!(stop, Waited::Stopped(..));
        let mut outcome = match stop {
            Waited::Synced(source) => {
                memory.clear_write(project_id, &path, &after);
                let (state, reason, integrated) = integration_of(source.integration(
                    script.class.as_str(),
                    script.run_context.map(|rc| rc.as_str()),
                ));
                remember(state, reason.as_deref());
                let mut outcome =
                    report.outcome(state, Some(after.clone()), reason.clone(), studio_checked);
                outcome.acknowledgement = Acknowledgement::Readback;
                outcome.evidence.push(evidence.draft(
                    seen.as_ref(),
                    text_check(
                        EvidenceResult::Pass,
                        &after,
                        seen.as_ref(),
                        "Studio's copy matches the file",
                    ),
                    Some(integration_check(&script, integrated, reason.as_deref())),
                    &mut warnings,
                ));
                if let Some(reason) = reason {
                    warnings.push(Warning {
                        message: format!(
                            "Studio has the new text, but the script isn't integrated: {reason} \
                             (the write and the sync both happened; this is the script's own \
                             state in Studio)"
                        ),
                        resource: Some(resource.clone()),
                    });
                }
                outcome
            }
            Waited::Replaced(err, _) => {
                // Nothing is remembered: what the file reached since is the later write's to say.
                let mut outcome = report.written(&after, "file_changed", studio_checked);
                outcome.errors.push(err);
                outcome
            }
            Waited::Differs(err)
            | Waited::TimedOut(err)
            | Waited::Unreachable(err)
            | Waited::Stopped(err, _)
            | Waited::Unreadable(err) => {
                let reason = if stopped || err.code == ErrorCode::Timeout {
                    "not_synced_yet".to_string()
                } else {
                    code_name(err.code)
                };
                remember(ChangeState::Written, Some(&reason));
                let mut outcome = report.written(&after, &reason, studio_checked);
                outcome.errors.push(err);
                outcome
            }
        };
        if let Some(check) = unmatched {
            let draft = evidence.draft(seen.as_ref(), check, None, &mut warnings);
            outcome.evidence.push(draft);
        }
        outcome.warnings = warnings;
        Ok(outcome)
    }
}

/// Step 3's read of Studio's copy, given at most [`STUDIO_CHECK_TIME`] (decision 0010 rule 16).
fn studio_check(host: &StudioHost, studio_id: &str, studio_path: &str) -> Readback {
    crate::deadline::within(Instant::now() + STUDIO_CHECK_TIME, || {
        Readback::read_through(host, studio_id, studio_path)
    })
}

/// How the wait ended.
enum Waited {
    /// Studio's copy matches the new text.
    Synced(Box<ScriptSource>),
    /// The file was changed again before Studio got this write's text (decision 0014 rule 10), with
    /// the evidence's `studio_text` result ([`text_when_replaced`]).
    Replaced(OperationError, EvidenceResult),
    /// Studio's copy changed to other text while waiting (`studio_differs`).
    Differs(OperationError),
    /// Studio hadn't got the new text in time.
    TimedOut(OperationError),
    /// The time ran out and no read of Studio got an answer: every one ended with its
    /// connection broken. The operation's error is the same as [`Waited::TimedOut`]'s.
    Unreachable(OperationError),
    /// The daemon was stopping, and its time ran out before Studio had the new text; with whether
    /// any read of Studio got an answer.
    Stopped(OperationError, bool),
    /// Studio couldn't be read.
    Unreadable(OperationError),
}

/// The conflict of a write that left the file at `after` when the file has moved on since: another
/// agent wrote it, or the sync tool saved a person's edit in Studio. This write's text will never
/// reach Studio, so there is nothing left to wait for (decision 0014 rule 10). `None` while the
/// file still is what this write left, or can't be read.
fn replaced_since(
    roots: &crate::paths::ProjectRoots,
    report: &Report,
    after: &Revision,
) -> Option<OperationError> {
    let now = read_relative(roots, &report.path).ok()?;
    let now = now.as_deref().map(file_revision);
    (now.as_ref() != Some(after)).then(|| {
        report
            .script_report(ConflictReason::FileChanged, None)
            .with_cause("while_waiting")
            .with_expected(Some(after.clone()))
            .with_current(now)
            .into_error(
                "the file was written, and then changed again before Studio got this text, so \
                 Studio gets the later one: another agent wrote the file, or the sync tool saved \
                 an edit made in Studio. Read both sides (sync.read_script) before writing again",
            )
    })
}

/// A write whose file's turn didn't come (decision 0014 rule 9): nothing was written.
fn no_file_turn(why: NoTurn, resource: &ResourceRef, waited: Duration) -> OperationError {
    let (code, message) = match why {
        NoTurn::TimedOut => (
            ErrorCode::Timeout,
            format!(
                "another write to this file was still running after {:.1} s, so this one was \
                 never made: writes to one file go one at a time. Check the file (sync.check), \
                 then send it again",
                waited.as_secs_f64()
            ),
        ),
        NoTurn::Closed => (
            ErrorCode::NotConnected,
            "the daemon is stopping, so this write, still waiting for its file's turn, was never \
             made; start the daemon again, check the file (sync.check), then send it again"
                .to_string(),
        ),
        // Only a tool's run can be cancelled, and those don't wait for a file.
        NoTurn::Cancelled => (
            ErrorCode::Cancelled,
            "this write was cancelled while it waited for its file's turn, so it was never made"
                .to_string(),
        ),
    };
    OperationError {
        code,
        message,
        resource: Some(resource.clone()),
        details: Some(json!({
            "reason": "file_turn",
            "waited_ms": waited.as_millis() as u64,
        })),
        retriable: true,
    }
}

/// What a synced script's integration check found (`ScriptSource::integration`), as its state,
/// why not when it isn't integrated, and the result of the evidence's `integration` check:
/// `pass`, `fail` when it isn't, `inconclusive` when that couldn't be read (0009 rule 8,
/// decision 0012 rule 5).
fn integration_of(
    found: Result<Integration, OperationError>,
) -> (ChangeState, Option<String>, EvidenceResult) {
    match found {
        Ok(Integration::Integrated) => (ChangeState::Integrated, None, EvidenceResult::Pass),
        Ok(Integration::NotIntegrated { reason }) => (
            ChangeState::Synced,
            Some(reason.code().to_string()),
            EvidenceResult::Fail,
        ),
        Err(err) => (
            ChangeState::Synced,
            Some(code_name(err.code)),
            EvidenceResult::Inconclusive,
        ),
    }
}

/// The evidence check that says whether Studio's copy has the new text.
const STUDIO_TEXT_CHECK: &str = "studio_text";
/// The evidence check that says whether the synced script is integrated.
const INTEGRATION_CHECK: &str = "integration";

/// What a write's evidence names (decision 0012 rule 5): the file at its new revision, and
/// Studio's copy when Studio was read. Never the script's text.
struct Evidence<'a> {
    file: Tested,
    studio_id: Option<&'a str>,
    script: &'a MappedScript,
}

impl Evidence<'_> {
    /// The change's draft: the file, plus Studio's copy at `seen` (its text revision at the last
    /// read that found a script), with `text` and, once the text matches, `integration`. A
    /// script change never says `verified`, so its state needs no pointer into the output.
    /// If Studio's copy can't be named as a resource, the record names only the file and
    /// `warnings` says so.
    fn draft(
        &self,
        seen: Option<&Revision>,
        text: EvidenceCheck,
        integration: Option<EvidenceCheck>,
        warnings: &mut Vec<Warning>,
    ) -> EvidenceDraft {
        let mut tested = vec![self.file.clone()];
        if let (Some(studio_id), Some(revision)) = (self.studio_id, seen) {
            match ResourceId::parse(format!("{studio_id}:path={}", self.script.studio_path)) {
                Ok(id) => tested.push(Tested {
                    resource: ResourceRef {
                        kind: ResourceKind::parse("studio_instance").expect("a valid kind"),
                        id,
                    },
                    revision: Some(revision.clone()),
                    studio_id: Some(studio_id.to_string()),
                    path: Some(self.script.studio_path.clone()),
                }),
                Err(_) => {
                    // A studio_id and a mapped Studio path always make an ID today.
                    debug_assert!(
                        false,
                        "Studio's copy of {} can't be named as a resource",
                        self.script.studio_path
                    );
                    warnings.push(Warning {
                        message: format!(
                            "Studio's copy of {} can't be named as a resource, so this change's \
                             evidence names only the file",
                            self.script.studio_path
                        ),
                        resource: Some(self.file.resource.clone()),
                    });
                }
            }
        }
        EvidenceDraft {
            change: self.file.resource.clone(),
            kind: EvidenceKind::Readback,
            tested,
            checks: std::iter::once(text).chain(integration).collect(),
            state_in_output: None,
        }
    }
}

/// The `studio_text` check: the file's new revision expected, Studio's text revision measured
/// (both revisions, never the text).
fn text_check(
    result: EvidenceResult,
    file: &Revision,
    seen: Option<&Revision>,
    note: &str,
) -> EvidenceCheck {
    EvidenceCheck {
        name: STUDIO_TEXT_CHECK.to_string(),
        result,
        expected: Some(json!({ "revision": file })),
        measured: seen.map(|revision| json!({ "revision": revision })),
        note: Some(note.to_string()),
    }
}

/// The `integration` check of a script whose text matches: the class, run context and enabled
/// state its file name implies, and, when it isn't integrated, why.
fn integration_check(
    script: &MappedScript,
    result: EvidenceResult,
    reason: Option<&str>,
) -> EvidenceCheck {
    let class = script.class.as_str();
    let mut expected = json!({ "class": class });
    if let Some(run_context) = script.run_context {
        expected["run_context"] = json!(run_context.as_str());
    }
    // A ModuleScript has no `Enabled` (0009 rule 8).
    if class != "ModuleScript" {
        expected["enabled"] = Value::Bool(true);
    }
    let note = match result {
        EvidenceResult::Pass => "integrated",
        EvidenceResult::Fail => "synced, not integrated",
        _ => "whether it is integrated couldn't be read",
    };
    EvidenceCheck {
        name: INTEGRATION_CHECK.to_string(),
        result,
        expected: Some(expected),
        measured: reason.map(|reason| json!({ "reason": reason })),
        note: Some(note.to_string()),
    }
}

/// The `studio_text` result of a write whose file was changed again while it waited (decision 0012
/// rule 5): `blocked` when no read of Studio got an answer (`reached`), `inconclusive` when Studio
/// was still behind this write, `fail` when it had other text.
fn text_when_replaced(reached: bool, still_behind: bool) -> EvidenceResult {
    match (reached, still_behind) {
        (false, _) => EvidenceResult::Blocked,
        (true, true) => EvidenceResult::Inconclusive,
        (true, false) => EvidenceResult::Fail,
    }
}

/// The `studio_text` check of a wait that ended without Studio's copy matching: `fail` when it
/// changed to other text, `inconclusive` when Studio hadn't got it in time, `blocked` when Studio
/// couldn't be read, by its answer or because no read got one (decision 0012 rule 5). When the
/// file was changed again first, whichever of these held then. `None` when it matched.
fn waited_check(
    stop: &Waited,
    file: &Revision,
    seen: Option<&Revision>,
    wait: u32,
) -> Option<EvidenceCheck> {
    Some(match stop {
        Waited::Synced(_) => return None,
        Waited::Replaced(_, result) => text_check(
            *result,
            file,
            seen,
            "the file was changed again before Studio got this text",
        ),
        Waited::Differs(_) => text_check(
            EvidenceResult::Fail,
            file,
            seen,
            "Studio's copy changed to other text while BetterStudio waited",
        ),
        Waited::TimedOut(_) => text_check(
            EvidenceResult::Inconclusive,
            file,
            seen,
            &format!("Studio hadn't got the new text after {wait} s"),
        ),
        Waited::Unreachable(_) => text_check(
            EvidenceResult::Blocked,
            file,
            seen,
            &format!(
                "Studio couldn't be read: every read in {wait} s ended with its connection broken"
            ),
        ),
        Waited::Stopped(_, reached) => text_check(
            text_when_replaced(*reached, true),
            file,
            seen,
            "the daemon was stopping, so BetterStudio no longer waited for Studio to get this text",
        ),
        Waited::Unreadable(err) => text_check(
            EvidenceResult::Blocked,
            file,
            seen,
            &format!("Studio couldn't be read ({})", code_name(err.code)),
        ),
    })
}

/// A change state's name.
fn state_name(state: ChangeState) -> &'static str {
    match state {
        ChangeState::Planned => "planned",
        ChangeState::Written => "written",
        ChangeState::Synced => "synced",
        ChangeState::Integrated => "integrated",
        ChangeState::Verified => "verified",
        ChangeState::Unknown => "unknown",
    }
}

/// A file as a resource: kind `file`, its path relative to the project folder.
fn file_resource(relative: &str) -> Result<ResourceRef, OperationError> {
    Ok(ResourceRef {
        kind: ResourceKind::parse(FILE_KIND).expect("a valid kind"),
        id: ResourceId::parse(relative).map_err(|err| OperationError {
            code: ErrorCode::InvalidRequest,
            message: format!("the path can't name a resource: {err}"),
            resource: None,
            details: None,
            retriable: false,
        })?,
    })
}

/// What a write refused before anything was written names.
struct Refusal<'a> {
    resource: &'a ResourceRef,
    /// The mapped Studio script, when the mapping names one.
    studio_path: Option<&'a str>,
    /// The Studio the write named, if any.
    studio_id: Option<&'a str>,
}

impl Refusal<'_> {
    /// A write refused before anything was written: `failed`, the change `planned`. A
    /// `file_changed` conflict report gains the mapped Studio script and the Studio, so its
    /// `next` reads the same Studio (decision 0010 rule 5).
    fn refused(&self, kind: ChangeKind, err: &WriteError) -> Outcome<WriteScriptOutput> {
        let mut outcome = Outcome::empty();
        outcome.changes.push(Change {
            resource: self.resource.clone(),
            kind,
            state: ChangeState::Planned,
            evidence_ids: Vec::new(),
        });
        if let WriteError::Stale {
            current: Some(current),
            ..
        } = err
        {
            outcome.revision_before = Some(current.clone());
        }
        let mut error = OperationError {
            resource: Some(self.resource.clone()),
            ..err.to_operation_error()
        };
        if let Some(mut report) = ConflictReport::of_error(&error) {
            if let Some(studio_path) = self.studio_path {
                report = report.with_script_path(studio_path);
            }
            report = report.with_next_studio_id(self.studio_id);
            error.details = Some(report.to_details());
        }
        outcome.errors.push(error);
        outcome
    }
}

/// What every outcome of one write names.
struct Report {
    resource: ResourceRef,
    kind: ChangeKind,
    path: String,
    script: MappedScript,
    before: Option<Revision>,
    /// The request's `expected_revision`: the file revision the agent expected.
    expected: Option<Revision>,
    /// The Studio the write named, if any.
    studio_id: Option<String>,
}

impl Report {
    fn outcome(
        &self,
        state: ChangeState,
        after: Option<Revision>,
        reason: Option<String>,
        studio_checked: bool,
    ) -> Outcome<WriteScriptOutput> {
        let mut outcome = Outcome::output(WriteScriptOutput {
            path: self.path.clone(),
            studio_path: self.script.studio_path.clone(),
            class_name: self.script.class.as_str().to_string(),
            run_context: self.script.run_context.map(|rc| rc.as_str().to_string()),
            revision: after.clone().or_else(|| self.before.clone()),
            state,
            reason,
            studio_checked,
        });
        outcome.changes.push(Change {
            resource: self.resource.clone(),
            kind: self.kind,
            state,
            evidence_ids: Vec::new(),
        });
        outcome.revision_before = self.before.clone();
        outcome.revision_after = after;
        outcome
    }

    /// The file is written and confirmed on disk; Studio's side is open: acknowledgement
    /// `destination` (0009 rule 9).
    fn written(
        &self,
        after: &Revision,
        reason: &str,
        studio_checked: bool,
    ) -> Outcome<WriteScriptOutput> {
        let mut outcome = self.outcome(
            ChangeState::Written,
            Some(after.clone()),
            Some(reason.to_string()),
            studio_checked,
        );
        outcome.acknowledgement = Acknowledgement::Destination;
        outcome
    }

    /// Studio couldn't be read, but `expected_studio_revision` needs it: `failed` with `error`,
    /// nothing written (decision 0010 rule 8: a write that depends on what Studio holds never
    /// goes ahead blind).
    fn studio_unread(&self, error: OperationError) -> Outcome<WriteScriptOutput> {
        let mut outcome = self.outcome(ChangeState::Planned, None, None, false);
        outcome.errors.push(error);
        outcome
    }

    /// A script conflict report about this write's file (decision 0010 rules 2 and 4): the
    /// expected and current file revisions, the mapped script and Studio's text revision of
    /// `studio_text` (never the text itself), `next` `sync.read_script` with this write's Studio.
    fn script_report(&self, reason: ConflictReason, studio_text: Option<&str>) -> ConflictReport {
        ConflictReport::script(
            reason,
            self.resource.clone(),
            &self.path,
            Some(&self.script.studio_path),
            self.studio_id.as_deref(),
        )
        .with_expected(self.expected.clone())
        .with_current(self.before.clone())
        .with_studio_revision(studio_text.map(studio_text_revision))
    }

    /// Studio's copy (`studio_text`, `None` when Studio has no script there) conflicts with the
    /// file, or with the `expected_studio_revision` given: `failed`, `stale_revision`, nothing
    /// written.
    fn studio_conflict(
        &self,
        reason: &str,
        studio_text: Option<&str>,
    ) -> Outcome<WriteScriptOutput> {
        let mut outcome = self.outcome(ChangeState::Planned, None, None, true);
        let (reason, message) = match reason {
            "studio_has_script" => (
                ConflictReason::StudioHasScript,
                format!(
                    "Studio already has a script at {} whose text isn't this content, and the \
                     file doesn't exist: nothing was written. Read both sides \
                     (sync.read_script) and resolve it first",
                    self.script.studio_path
                ),
            ),
            _ if studio_text.is_none() => (
                ConflictReason::StudioDiffers,
                format!(
                    "Studio has no script at {} any more, so it isn't at the \
                     expected_studio_revision: nothing was written. Read both sides \
                     (sync.read_script) and resolve it first",
                    self.script.studio_path
                ),
            ),
            _ => (
                ConflictReason::StudioDiffers,
                format!(
                    "Studio's copy of {} differs from the file (or from the \
                     expected_studio_revision given), so someone may have edited it in Studio: \
                     nothing was written. Read both sides (sync.read_script) and resolve it first",
                    self.script.studio_path
                ),
            ),
        };
        outcome
            .errors
            .push(self.script_report(reason, studio_text).into_error(message));
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_adapter_filesystem::{RunContext, ScriptClass};

    fn door() -> MappedScript {
        MappedScript {
            studio_path: "ServerScriptService.Door".to_string(),
            class: ScriptClass::Script,
            run_context: Some(RunContext::Server),
        }
    }

    #[test]
    fn integration_that_cant_be_read_is_an_inconclusive_check() {
        // Decision 0012 rule 5: the text matched, but whether the script is integrated couldn't
        // be read (a value in a form the adapter doesn't read).
        let unreadable = OperationError {
            code: ErrorCode::CapabilityUnavailable,
            message: "RunContext isn't in a form BetterStudio reads".to_string(),
            resource: None,
            details: Some(json!({ "reason": "unexpected_reply" })),
            retriable: false,
        };
        let (state, reason, result) = integration_of(Err(unreadable));
        assert_eq!(state, ChangeState::Synced);
        assert_eq!(reason.as_deref(), Some("capability_unavailable"));
        assert_eq!(result, EvidenceResult::Inconclusive);
        let check = integration_check(&door(), result, reason.as_deref());
        assert_eq!(check.name, "integration");
        assert_eq!(check.result, EvidenceResult::Inconclusive);
        assert_eq!(
            check.expected,
            Some(json!({ "class": "Script", "run_context": "Server", "enabled": true }))
        );
        assert_eq!(
            check.measured,
            Some(json!({ "reason": "capability_unavailable" }))
        );
        // With a passing studio_text check, the record is inconclusive.
        let text = text_check(
            EvidenceResult::Pass,
            &Revision::parse("file:sha256:aa").unwrap(),
            None,
            "matches",
        );
        assert_eq!(
            EvidenceResult::worst([text.result, check.result]),
            EvidenceResult::Inconclusive
        );
    }

    #[test]
    fn a_replaced_write_records_what_studio_showed_then() {
        assert_eq!(text_when_replaced(false, true), EvidenceResult::Blocked);
        assert_eq!(text_when_replaced(true, true), EvidenceResult::Inconclusive);
        assert_eq!(text_when_replaced(true, false), EvidenceResult::Fail);
    }

    #[test]
    fn integration_found_or_not_is_pass_or_fail() {
        let (state, reason, result) = integration_of(Ok(Integration::Integrated));
        assert_eq!(
            (state, reason, result),
            (ChangeState::Integrated, None, EvidenceResult::Pass)
        );
        let (state, reason, result) = integration_of(Ok(Integration::NotIntegrated {
            reason: betterstudio_adapter_studio::scripts::NotIntegrated::Disabled,
        }));
        assert_eq!(state, ChangeState::Synced);
        assert_eq!(reason.as_deref(), Some("disabled"));
        assert_eq!(result, EvidenceResult::Fail);
    }
}
