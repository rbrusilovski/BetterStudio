//! `studio.set_properties`: write properties of one instance through the adapter's Luau
//! template, and report exactly which landed (decision 0007 rules 9–11).
//!
//! A write naming `Source` or `LinkedSource` is refused with `permission_denied` before anything
//! else, dry runs included: a script's source changes through its file, with `sync.write_script`
//! and the project's sync tool (decision 0009 rules 1 and 15).
//!
//! Before anything is sent: the instance needs a baseline from a `studio.read` in this run, the
//! request's `expected_revision` (if any) must pass the per-property check (v2, decision 0011 rule
//! 6: an older revision is refused only if a property the write sets changed since, or the revision
//! is no longer in the instance's history; otherwise the write goes ahead on the current revision
//! with `rebased_from` and a warning; `conflict_scope` `instance` refuses any change since the
//! agent's revision, rule 9), the contract must allow writes, and an `inspect_instance` of the path
//! must find the same `uniqueId` and class with the written properties still at their baseline
//! values. Other properties found changed there become an **observed revision** the write builds on
//! (rule 9); under `conflict_scope` `instance` they refuse the write instead, even with no
//! `expected_revision`, as `revision_mismatch` with the observed revision as current. Then one
//! `execute_luau` call runs the template, which checks the baseline again in the same unyielding
//! chunk, applies the properties in order and reads them back. Last, an independent
//! `inspect_instance` confirms what landed: those changes are `verified`. What that readback (or a
//! recovery's) found for each property is in [`WriteOutcome::checks`], for the change's evidence
//! record (decision 0012 rule 5).
//!
//! A write whose template was sent and whose answer didn't come (roadmap 1.7, decision 0010
//! rules 9, 12 and 13) marks the instance in doubt and reads it back within the recovery budget
//! (`recover.rs`), never sending the write again: what the readback finds at the value sent is
//! `verified`; everything else stays `unknown`, and the instance stays in doubt until a read
//! settles it. A write to an instance in doubt is refused before anything is sent.
//!
//! At most one write per instance is in flight: right before the template is sent, the write checks
//! again, under one hold of the revisions lock, that the instance is still tracked, not in doubt
//! and not being written by another write, records the observed revision (only while the instance
//! is still at the revision the write looked at), re-runs the per-property check if the revision
//! moved meanwhile, builds the template's steps on the current baseline (decision 0011 rule 7), and
//! claims it until it has answered (a guard, so a dropped request releases it too). A second write
//! is refused with reason `in_doubt` and cause `write_in_flight` (decision 0010 rule 9): before any
//! Studio call when the claim is already held, else at the claim. A write that looked before the
//! claim was taken and whose own check then finds the instance changed (by the first write) drops
//! nothing while the instance is claimed or in doubt: it is refused the same way, or with plain
//! `in_doubt` once the first write is in doubt. The daemon doesn't let it come to that: live edits
//! in one Studio take turns (decision 0014 rule 4).
//!
//! **A write that names no `expected_revision`** is checked as if it had named the revision its
//! agent was last given, or, when it was given none, the one the instance had when the write
//! arrived ([`Arrival`], decision 0014 rule 7). So another agent's change to a property it sets
//! stops it, as a person's does. If nobody had read the instance by then, it is refused.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use betterstudio_protocol::{
    Acknowledgement, Change, ChangeKind, ChangeState, ENVELOPE_VERSION, Operation, OperationError,
    OperationName, OperationResult, OperationVersion, PropertyConflict, ResourceId, ResourceKind,
    ResourceRef, Revision, Status, Warning,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::agent::{Arrival, Told};
use crate::connection::{CallError, Stage, deadline};
use crate::contract::Feature;
use crate::diff::{self, Changed};
use crate::errors::{self, ReplyContext, ReplyKind};
use crate::luau::{self, Params, PropertyValue, Step, StepStatus, TemplateReply};
use crate::read::{Inspected, LOOKS, check_text, instance_resource};
use crate::recover::{Found, RecoveryState, Target};
use crate::revisions::{InDoubt, InstanceKey, LostReason, Revisions, SentProperty, WriteBlocked};
use crate::tools::StudioTool;
use crate::{SEND_AFTER_STOP, StudioAdapter, TIME_AFTER_STOP};

/// The most properties one write may set.
pub const MAX_PROPERTIES: usize = 64;

/// Why a property read back without a value it can be compared with isn't confirmed.
const CANT_SHOW: &str = "an independent read can't show it";

/// An error code's name, as the envelope spells it.
fn code_name(code: betterstudio_protocol::ErrorCode) -> String {
    match serde_json::to_value(code) {
        Ok(Value::String(name)) => name,
        _ => "internal".to_string(),
    }
}

/// The properties `studio.set_properties` refuses for good (decision 0009 rule 15), matched
/// without regard to case.
pub const SCRIPT_SOURCE_PROPERTIES: [&str; 2] = ["Source", "LinkedSource"];

/// What `studio.set_properties` takes. The request envelope's `expected_revision` and `dry_run`
/// apply too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetPropertiesRequest {
    /// The Studio to write in, from `studio.probe`. Never chosen for the agent (§13.1).
    pub studio_id: String,
    /// The instance's dot path, as read with `studio.read` in this run.
    pub path: String,
    /// Property name to new value: numbers, booleans, strings, and `Vector3`, `Color3` and
    /// `CFrame` tagged with `type`. Applied in name order (by bytes); a failure stops the rest.
    /// `Source` and `LinkedSource` are refused with `permission_denied`: a script's source
    /// changes through `sync.write_script`.
    pub properties: BTreeMap<String, PropertyValue>,
    /// What stops the write when the instance changed since the revision it is based on, which is
    /// its `expected_revision` or, left out, the one this session was last given (decisions 0011
    /// rule 6 and 0014 rule 7): with `properties` (the default) only a change to a property it
    /// sets; otherwise it writes on the current revision and says so in a warning, and in
    /// `rebased_from` if the request named the older one. With `instance`, any change does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict_scope: Option<ConflictScope>,
}

/// What stops a write whose instance changed since the revision it is based on (decision 0011 rules
/// 5 and 6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConflictScope {
    /// Only a change to a property the write sets (the default).
    #[default]
    Properties,
    /// Any change to the instance since the agent's revision (decision 0011 rule 9): an older
    /// `expected_revision` is refused whatever changed, and so are unrelated live changes the
    /// check before sending finds, which are recorded as an observed revision first.
    Instance,
}

/// One property's outcome.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct PropertyResult {
    /// The property.
    pub property: String,
    /// How far the change got, as in the result's `changes`.
    pub state: ChangeState,
    /// What the write template did with it, when it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<StepStatus>,
    /// The value read back: from the independent readback when there was one, else from the
    /// template's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readback: Option<Value>,
}

/// What `studio.set_properties` returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SetPropertiesOutput {
    /// The Studio written in.
    pub studio_id: String,
    /// The instance's path.
    pub path: String,
    /// The instance's `uniqueId`, once known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    /// The instance as a resource: kind `studio_instance`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<ResourceRef>,
    /// One entry per property, in the order they were applied.
    pub properties: Vec<PropertyResult>,
    /// The request's `expected_revision`, when the write went ahead on a newer revision because
    /// no property it sets changed since (decision 0011 rule 8). A warning names what did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebased_from: Option<Revision>,
}

/// Everything a write reports, ready to become a result envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteOutcome {
    /// The operation's output.
    pub output: SetPropertiesOutput,
    /// One change per property, kind `modified`, resource `studio_property`.
    pub changes: Vec<Change>,
    /// Things the agent should know.
    pub warnings: Vec<Warning>,
    /// What stopped it.
    pub errors: Vec<OperationError>,
    /// The instance's revision when the write started.
    pub revision_before: Option<Revision>,
    /// The new revision, when something landed and nothing is `unknown`.
    pub revision_after: Option<Revision>,
    /// The weakest acknowledgement covering every applied change.
    pub acknowledgement: Acknowledgement,
    /// What the independent readback found for each property, in the order of `changes`:
    /// `None` for a property that wasn't applied or sent. Not part of the operation's output;
    /// core turns it into the change's evidence (decision 0012 rule 5).
    pub checks: Vec<Option<ReadbackCheck>>,
}

/// What the independent readback after a write found for one property (decision 0012 rule 5):
/// the adapter's own comparison (within float32 precision, decision 0007 rule 10), which the
/// evidence record takes without comparing again.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadbackCheck {
    /// Read back at the value sent: this value.
    Matches(Value),
    /// Read back at another value: this one.
    Differs(Value),
    /// Not read back, and why, in BetterStudio's words (never Studio's reply text).
    Unreadable(String),
}

impl WriteOutcome {
    /// The status the dispatcher derives: no errors is `succeeded`, errors with an applied
    /// change `partially_applied`, otherwise `failed` (0005 rule 4).
    pub fn status(&self) -> Status {
        let applied = self.changes.iter().any(|c| c.state.is_applied());
        match (self.errors.is_empty(), applied) {
            (true, _) => Status::Succeeded,
            (false, true) => Status::PartiallyApplied,
            (false, false) => Status::Failed,
        }
    }

    /// This outcome as a `studio.set_properties` v2 result envelope.
    pub fn into_result(self, dry_run: bool) -> OperationResult {
        let status = self.status();
        OperationResult {
            envelope_version: ENVELOPE_VERSION,
            operation: Operation {
                name: OperationName::parse("studio.set_properties").expect("a valid name"),
                version: OperationVersion::new(2).expect("a valid version"),
            },
            status,
            dry_run,
            revision_before: self.revision_before,
            revision_after: self.revision_after,
            acknowledgement: self.acknowledgement,
            changes: self.changes,
            output: Some(serde_json::to_value(&self.output).expect("the output is JSON")),
            warnings: self.warnings,
            evidence_ids: Vec::new(),
            errors: self.errors,
        }
    }
}

/// Builds a write's outcome as it goes.
struct Draft {
    outcome: WriteOutcome,
    /// Each property's change resource, once the instance is known.
    resources: Vec<ResourceRef>,
}

impl Draft {
    fn new(request: &SetPropertiesRequest) -> Self {
        Self {
            outcome: WriteOutcome {
                output: SetPropertiesOutput {
                    studio_id: request.studio_id.clone(),
                    path: request.path.clone(),
                    unique_id: None,
                    resource: None,
                    properties: Vec::new(),
                    rebased_from: None,
                },
                changes: Vec::new(),
                warnings: Vec::new(),
                errors: Vec::new(),
                revision_before: None,
                revision_after: None,
                acknowledgement: Acknowledgement::None,
                checks: Vec::new(),
            },
            resources: Vec::new(),
        }
    }

    /// The instance is known: every property becomes a `planned` change.
    fn instance(
        &mut self,
        request: &SetPropertiesRequest,
        key: &InstanceKey,
        unique_id: &str,
        revision: Revision,
    ) -> Result<(), OperationError> {
        let sid = &request.studio_id;
        self.outcome.output.unique_id = Some(unique_id.to_string());
        self.outcome.output.resource = Some(instance_resource(sid, key)?);
        self.outcome.revision_before = Some(revision);
        for name in request.properties.keys() {
            let id = ResourceId::parse([sid, ":", unique_id, "#", name].concat()).map_err(|e| {
                errors::invalid_input(format!("Property {name} can't name a resource: {e}."))
            })?;
            let resource = ResourceRef {
                kind: ResourceKind::parse("studio_property").expect("a valid kind"),
                id,
            };
            self.resources.push(resource.clone());
            self.outcome.changes.push(Change {
                resource,
                kind: ChangeKind::Modified,
                state: ChangeState::Planned,
                evidence_ids: Vec::new(),
            });
            self.outcome.output.properties.push(PropertyResult {
                property: name.clone(),
                state: ChangeState::Planned,
                step: None,
                readback: None,
            });
            self.outcome.checks.push(None);
        }
        Ok(())
    }

    /// What a conflict found before the baseline is used names: the instance as this run knows
    /// it (`studio_instance` by `uniqueId`), or by its path when this run hasn't read it.
    fn subject(
        &self,
        request: &SetPropertiesRequest,
        expected: Option<&Revision>,
        current: Option<Revision>,
    ) -> Result<errors::Conflicted, OperationError> {
        let resource = match &self.outcome.output.resource {
            Some(resource) => resource.clone(),
            None => instance_resource(
                &request.studio_id,
                &InstanceKey::PathClass {
                    path: request.path.clone(),
                    class: String::new(),
                },
            )?,
        };
        Ok(errors::Conflicted {
            studio_id: request.studio_id.clone(),
            path: request.path.clone(),
            resource,
            expected: expected.cloned(),
            current,
        })
    }

    fn set_state(&mut self, i: usize, state: ChangeState) {
        if let Some(c) = self.outcome.changes.get_mut(i) {
            c.state = state;
        }
        if let Some(p) = self.outcome.output.properties.get_mut(i) {
            p.state = state;
        }
    }

    /// What the independent readback found for property `i`.
    fn check(&mut self, i: usize, check: ReadbackCheck) {
        if let Some(slot) = self.outcome.checks.get_mut(i) {
            *slot = Some(check);
        }
    }

    /// Every applied property of `steps` couldn't be read back, because of `why`.
    fn check_applied(&mut self, steps: &[luau::StepResult], why: &str) {
        for (i, step) in steps.iter().enumerate() {
            if step.status == StepStatus::Applied {
                self.check(i, ReadbackCheck::Unreadable(why.to_string()));
            }
        }
    }

    fn warn(&mut self, i: Option<usize>, message: String) {
        self.outcome.warnings.push(Warning {
            message,
            resource: i.and_then(|i| self.resources.get(i).cloned()),
        });
    }

    /// Stops with `error`; every change stays as it is (`planned` unless set otherwise).
    fn fail(mut self, error: OperationError) -> WriteOutcome {
        self.outcome.errors.push(error);
        self.outcome
    }
}

/// Refuses input that can't be sent.
fn check_request(request: &SetPropertiesRequest) -> Result<(), OperationError> {
    check_text("studio_id", &request.studio_id, 256)?;
    check_text("path", &request.path, 1024)?;
    if request.properties.is_empty() || request.properties.len() > MAX_PROPERTIES {
        return Err(errors::invalid_input(format!(
            "properties must name 1 to {MAX_PROPERTIES} properties."
        )));
    }
    for (name, value) in &request.properties {
        check_text("Each property name", name, 256)?;
        value
            .check()
            .map_err(|why| errors::invalid_input(format!("Property {name}: {why}.")))?;
    }
    Ok(())
}

/// Runs `f` in the phase ending at `end`, if there is one.
pub(crate) async fn in_phase<F: std::future::Future>(
    end: Option<std::time::Instant>,
    f: F,
) -> F::Output {
    match end {
        Some(end) => deadline::within(end, f).await,
        None => f.await,
    }
}

/// Whether a failed call of `tool` may have reached Studio: a timeout, a lost connection or an
/// answer nobody can read, during that `tools/call` itself. A failure to start or initialize the
/// server, or to hear from it that Studio has attached, never sent it.
pub(crate) fn maybe_sent(tool: StudioTool, e: &CallError) -> bool {
    matches!(
        e,
        CallError::Timeout { stage, .. }
            | CallError::Disconnected { stage, .. }
            | CallError::Unreadable { stage, .. }
            if *stage == Stage::Call(tool)
    )
}

/// What a write sends, as an in-doubt record and an in-flight claim keep it.
fn sent_properties(steps: &[Step]) -> Vec<SentProperty> {
    steps
        .iter()
        .map(|s| SentProperty {
            property: s.property.clone(),
            sent: s.value.clone(),
            baseline: s.baseline.clone(),
        })
        .collect()
}

/// Each sent property with its `baseline` and `sent` value, as an `in_doubt` or
/// `write_in_flight` report lists it (decision 0010 rules 2 and 9).
fn sent_conflicts(sent: &[SentProperty]) -> Vec<PropertyConflict> {
    sent.iter()
        .map(|p| PropertyConflict {
            property: p.property.clone(),
            baseline: p.baseline.clone(),
            live: None,
            sent: Some(p.sent.to_json()),
        })
        .collect()
}

/// The refusal of a write that [`crate::revisions::Revisions::begin_write`] or
/// [`crate::revisions::Revisions::drop_unless_busy`] blocked, naming `subject` with the
/// instance's current revision (decision 0010 rules 4 and 9).
fn refusal(blocked: WriteBlocked, subject: errors::Conflicted) -> OperationError {
    match blocked {
        WriteBlocked::Forgotten => errors::no_baseline(&errors::Conflicted {
            current: None,
            ..subject
        }),
        WriteBlocked::InDoubt { revision, record } => errors::in_doubt(
            &errors::Conflicted {
                current: Some(revision),
                ..subject
            },
            sent_conflicts(&record.properties),
        ),
        WriteBlocked::InFlight {
            revision,
            properties,
        } => errors::write_in_flight(
            &errors::Conflicted {
                current: Some(revision),
                ..subject
            },
            sent_conflicts(&properties),
        ),
        WriteBlocked::Moved { revision } => errors::revision_mismatch(
            &errors::Conflicted {
                current: Some(revision),
                ..subject
            },
            &[],
        ),
    }
}

/// Each property of `request` as a template step, with its baseline from `baseline` in the
/// value's own JSON form, so the template can compare (0007 rule 10; decision 0011 rule 7: always
/// the current baseline, never the one at an older `expected_revision`).
fn steps_on(request: &SetPropertiesRequest, baseline: &Map<String, Value>) -> Vec<Step> {
    request
        .properties
        .iter()
        .map(|(name, value)| Step {
            property: name.clone(),
            value: value.clone(),
            baseline: value.current_in(name, baseline),
        })
        .collect()
}

/// A written property's value in `map`, in the written value's JSON form when it can be read
/// so, else as the map holds it, through the 1 KiB rule (decision 0011 rules 10 and 12).
fn reported_value(name: &str, value: &PropertyValue, map: &Map<String, Value>) -> Option<Value> {
    value
        .current_in(name, map)
        .or_else(|| map.get(name).cloned())
        .map(|v| diff::digest_long_value(&v))
}

/// Decision 0011 rule 6 for a write whose base revision (`base`: the request's
/// `expected_revision`, or the revision the write looked at) isn't the instance's current one,
/// which `subject.current` names. With `conflict_scope` `instance`, refused as
/// `revision_mismatch`. With `properties`: refused as `history_gone` if `base` isn't in the
/// instance's history, or as `properties_changed` if a written property changed since; else what
/// changed, for the rebased write's warning. Calls no Studio tool.
fn check_moved(
    revisions: &Revisions,
    request: &SetPropertiesRequest,
    scope: ConflictScope,
    key: &InstanceKey,
    base: &Revision,
    subject: &errors::Conflicted,
) -> Result<Changed, OperationError> {
    let sid = request.studio_id.as_str();
    let written: Vec<&str> = request.properties.keys().map(String::as_str).collect();
    let changed = revisions.changed_since(sid, key, base);
    if scope == ConflictScope::Instance {
        // The properties that changed but aren't written, when both maps are known (rule 10).
        let others = changed
            .as_ref()
            .map(|c| c.split_by(written.iter().copied()).1)
            .unwrap_or_default();
        return Err(errors::revision_mismatch(subject, &others));
    }
    let (Some(changed), Some(then), Some(now)) = (
        changed,
        revisions.map_at(sid, key, base),
        revisions.current(sid, key),
    ) else {
        return Err(errors::history_gone(subject));
    };
    let overlapping: Vec<PropertyConflict> = request
        .properties
        .iter()
        .filter(|(name, _)| {
            changed
                .properties
                .iter()
                .any(|c| diff::touches(name, &c.property))
        })
        .map(|(name, value)| PropertyConflict {
            property: name.clone(),
            baseline: reported_value(name, value, then),
            live: reported_value(name, value, &now.baseline),
            sent: None,
        })
        .collect();
    if overlapping.is_empty() {
        Ok(changed)
    } else {
        let others = changed.split_by(written.iter().copied()).1;
        Err(errors::properties_changed(subject, overlapping, &others))
    }
}

/// The warning of a write that went ahead on `current` though it was based on the older `base`
/// (decision 0011 rule 8): the properties that changed between them, names only. None when the
/// request didn't name `base` and nothing differs any more: then there is nothing to tell.
fn rebased_warning(
    path: &str,
    base: &Revision,
    current: &Revision,
    changed: &Changed,
    named: bool,
) -> Option<String> {
    let names = changed.names();
    if names.is_empty() && !named {
        return None;
    }
    let what = if names.is_empty() {
        "no property's value differs now".to_string()
    } else {
        format!("{} changed", diff::list_names(&names))
    };
    Some(format!(
        "{path} moved from revision {base} to {current} ({what}), and no property this write sets changed, so it was written on revision {current}. studio.read with since_revision shows the values."
    ))
}

/// What a write that names no `expected_revision` is checked from.
#[derive(Clone, Copy)]
enum Unnamed<'a> {
    /// The instance's current revision: the caller isn't one of several agents.
    Current,
    /// What there was when the write arrived ([`Arrival`]); `None` if nobody had read the
    /// instance by then.
    Arrival(Option<&'a Told>),
}

/// A write's claim on its instance ([`crate::revisions::Revisions::begin_write`]), released
/// when dropped: whether the write succeeds, fails, is cut off (marked in doubt before the
/// claim ends) or its future is dropped, the next write never finds a stale claim. Dropping it
/// only takes the revisions lock (a std mutex, never held across an `.await`): it never awaits
/// or blocks on the runtime.
///
/// A future dropped while its template may be out releases the claim **without** marking the
/// instance in doubt. That is acceptable only because of how core runs a write: each handler
/// drives its future to completion with `block_on` (`core/src/ops/studio.rs`), so a write future
/// is dropped only when the daemon's runtime shuts down, and then every in-memory baseline,
/// in-doubt mark and lost entry goes with it (decision 0010 rule 21). A caller that can cancel a
/// write any other way must mark the instance in doubt itself.
struct WriteClaim<'a> {
    adapter: &'a StudioAdapter,
    studio_id: &'a str,
    key: &'a InstanceKey,
}

impl Drop for WriteClaim<'_> {
    fn drop(&mut self) {
        self.adapter.revisions().end_write(self.studio_id, self.key);
    }
}

impl StudioAdapter {
    /// Marks `key` in doubt after a write whose template was sent and whose outcome is unknown
    /// (decision 0010 rule 9, amending 0007 rules 3 and 9): its baseline and revision are kept
    /// with what was sent. If its baseline went while the write ran, the record goes to the lost
    /// list instead (rule 11), and the reason is returned.
    fn mark_in_doubt(
        &self,
        target: &Target<'_>,
        key: &InstanceKey,
        error: &OperationError,
    ) -> Option<LostReason> {
        let record = InDoubt {
            operation: "studio.set_properties".into(),
            properties: sent_properties(target.steps),
            error: OperationError {
                retriable: false,
                ..error.clone()
            },
            since: std::time::SystemTime::now(),
            cut_off: std::time::Instant::now(),
        };
        self.revisions()
            .mark_in_doubt_or_lose(target.studio_id, key, target.path, record)
    }

    /// A write whose template was sent and whose outcome is unknown (decision 0010 rules 9, 12
    /// and 13): marks the instance in doubt, reads it back (never writing again), and settles
    /// what the readback proves. The result keeps `error` first, never retriable, with
    /// `details.recovery`; a change the readback found at the value sent is `verified`
    /// (acknowledgement `readback`), every other stays `unknown`, and one found at neither the
    /// baseline nor the value sent adds a `values_changed` conflict. Only when every change is
    /// verified is the readback the new baseline, with a revision; otherwise the instance stays
    /// in doubt for the properties still unsettled.
    async fn cut_off(
        &self,
        mut draft: Draft,
        target: &Target<'_>,
        key: &InstanceKey,
        subject: &errors::Conflicted,
        mut error: OperationError,
    ) -> WriteOutcome {
        let sid = target.studio_id;
        let lost = self.mark_in_doubt(target, key, &error);
        if let Some(reason) = lost {
            draft.warn(
                None,
                format!(
                    "{} was forgotten while the write ran ({}), so this write's unknown outcome is on the lost list until a read of the same instance in the same Studio settles it.",
                    target.path,
                    reason.name()
                ),
            );
        }
        for i in 0..draft.outcome.changes.len() {
            draft.set_state(i, ChangeState::Unknown);
        }
        let back = self.recovery_readback(target).await;
        let mut changed = Vec::new();
        if let Some(seen) = &back.seen {
            let mut unsettled = Vec::new();
            for (i, (f, step)) in seen.sent.iter().zip(target.steps).enumerate() {
                match f {
                    Found::Sent(live) => {
                        draft.set_state(i, ChangeState::Verified);
                        draft.outcome.output.properties[i].readback = Some(live.clone());
                        draft.check(i, ReadbackCheck::Matches(live.clone()));
                    }
                    Found::Baseline(live) => {
                        unsettled.push(step.property.clone());
                        draft.check(i, ReadbackCheck::Differs(live.clone()));
                    }
                    Found::Other(live) => {
                        unsettled.push(step.property.clone());
                        draft.check(
                            i,
                            match live {
                                Some(live) => ReadbackCheck::Differs(live.clone()),
                                None => ReadbackCheck::Unreadable(CANT_SHOW.to_string()),
                            },
                        );
                        changed.push(PropertyConflict {
                            property: step.property.clone(),
                            baseline: step.baseline.clone(),
                            live: live.clone(),
                            sent: Some(step.value.to_json()),
                        });
                    }
                }
            }
            if seen.sent.iter().any(|f| matches!(f, Found::Sent(_))) {
                draft.outcome.acknowledgement = Acknowledgement::Readback;
            }
            if back.state == RecoveryState::Settled {
                // Independent inspection confirmed every change (0005 R7, 0007 rule 9).
                let mut revisions = self.revisions();
                revisions.settle(sid, key);
                let (at, found) = (target.path, &seen.properties);
                if revisions.newer(sid, key, at, found, seen.mark).is_some() {
                    // What another agent's read found since is newer (decision 0014 rule 3).
                    draft.warn(
                        None,
                        format!(
                            "{} was read again by someone else while this write was read back, so this write has no revision of its own. Read it again with studio.read.",
                            target.path
                        ),
                    );
                } else {
                    let observed = revisions.observe(
                        sid,
                        key.clone(),
                        target.path,
                        target.class,
                        seen.properties.clone(),
                    );
                    draft.outcome.revision_after = Some(observed.revision);
                }
            } else {
                self.revisions().narrow_in_doubt(sid, key, &unsettled);
            }
        } else {
            let why = format!(
                "the readback after the cut-off write found nothing to compare ({})",
                back.reason.unwrap_or("not_attempted")
            );
            for i in 0..target.steps.len() {
                draft.check(i, ReadbackCheck::Unreadable(why.clone()));
            }
        }
        error.retriable = false;
        let mut details = match error.details.take() {
            Some(Value::Object(map)) => map,
            Some(other) => Map::from_iter([("detail".to_string(), other)]),
            None => Map::new(),
        };
        details.insert("recovery".into(), back.details());
        error.details = Some(Value::Object(details));
        draft.outcome.errors.push(error);
        if !changed.is_empty() {
            draft
                .outcome
                .errors
                .push(errors::changed_during_recovery(subject, changed));
        }
        draft.outcome
    }

    /// A write that can only be refused, whatever Studio holds: its request is malformed, or it
    /// sets a script's source. The daemon asks before the write waits for its turn (decision 0014
    /// rule 4), so that nobody waits to hear what waiting can't change.
    pub fn refused_unseen(&self, request: &SetPropertiesRequest) -> Option<WriteOutcome> {
        let mut draft = Draft::new(request);
        if let Err(e) = check_request(request) {
            return Some(draft.fail(e));
        }
        let sid = request.studio_id.as_str();
        // A script's Source and LinkedSource are the sync tool's to write (0009 rules 1 and 15),
        // so they are refused before anything is sent, dry runs included (0007 rules 7, 12, 13).
        // The names are matched without regard to case, so no spelling of them reaches Studio.
        let name = request.properties.keys().find(|n| {
            SCRIPT_SOURCE_PROPERTIES
                .iter()
                .any(|p| n.eq_ignore_ascii_case(p))
        })?;
        // When the instance is known from this run's read, every change is reported `planned`;
        // the lookup is the adapter's own memory, not a call to Studio.
        let known = self.revisions().find_path(sid, &request.path);
        if let Some((key, tracked)) = known
            && let InstanceKey::UniqueId(uid) = &key
            && draft
                .instance(request, &key, uid, tracked.revision.clone())
                .is_err()
        {
            draft = Draft::new(request);
        }
        Some(draft.fail(errors::script_source_refused(sid, &request.path, name)))
    }

    /// Looks at an instance for a write, before it sends or after it lands: again if something newer
    /// than what it saw was recorded meanwhile, at most [`LOOKS`] times (decision 0014 rule 3).
    /// Returns the last look, and the mark from before it.
    async fn look_for_write(
        &self,
        studio_id: &str,
        path: &str,
        key: &InstanceKey,
    ) -> (Result<Inspected, OperationError>, u64) {
        let mut looks = 0;
        loop {
            looks += 1;
            let mark = self.revisions().mark();
            let seen = self.inspect_through(studio_id, path).await;
            let overtaken = seen.as_ref().is_ok_and(|seen| {
                let (at, found) = (&seen.path, &seen.properties);
                let newer = self.revisions().newer(studio_id, key, at, found, mark);
                newer.is_some()
            });
            if !overtaken || looks == LOOKS {
                return (seen, mark);
            }
        }
    }

    /// Writes properties of one instance (`studio.set_properties`). `expected_revision` is the
    /// request envelope's; a dry run checks what it can without calling Studio and plans every
    /// change.
    pub async fn set_properties(
        &self,
        request: &SetPropertiesRequest,
        expected_revision: Option<&Revision>,
        dry_run: bool,
    ) -> WriteOutcome {
        self.set_properties_from(request, expected_revision, Unnamed::Current, dry_run)
            .await
    }

    /// [`Self::set_properties`] for one of several agents (decision 0014 rule 7): a write that
    /// names no `expected_revision` is checked from `arrival`, and the agent is given the revision
    /// it leaves.
    pub async fn set_properties_for(
        &self,
        request: &SetPropertiesRequest,
        expected_revision: Option<&Revision>,
        arrival: &Arrival<'_>,
        dry_run: bool,
    ) -> WriteOutcome {
        let unnamed = Unnamed::Arrival(arrival.from.as_ref());
        let outcome = self
            .set_properties_from(request, expected_revision, unnamed, dry_run)
            .await;
        if let Some(revision) = outcome.revision_after.clone()
            && let Some(uid) = outcome.output.unique_id.clone()
        {
            let key = InstanceKey::UniqueId(uid);
            let agent = arrival.agent;
            agent.tell(&request.studio_id, &request.path, key, revision);
        }
        outcome
    }

    async fn set_properties_from(
        &self,
        request: &SetPropertiesRequest,
        expected_revision: Option<&Revision>,
        unnamed: Unnamed<'_>,
        dry_run: bool,
    ) -> WriteOutcome {
        if let Some(refused) = self.refused_unseen(request) {
            return refused;
        }
        let mut draft = Draft::new(request);
        let sid = request.studio_id.as_str();

        // An instance in doubt, or with another write to it in flight, is refused first, dry
        // runs included, before any Studio call (decision 0010 rules 4 (a) and 9): no write
        // builds on a revision whose last write's outcome is unknown, or not known yet.
        let busy = {
            let revisions = self.revisions();
            revisions
                .find_path(sid, &request.path)
                .and_then(|(key, tracked)| {
                    let blocked = match &tracked.in_doubt {
                        Some(record) => WriteBlocked::InDoubt {
                            revision: tracked.revision.clone(),
                            record: Box::new(record.clone()),
                        },
                        None => WriteBlocked::InFlight {
                            revision: tracked.revision.clone(),
                            properties: revisions.in_flight(sid, &key)?,
                        },
                    };
                    Some((key, tracked, blocked))
                })
        };
        if let Some((key, tracked, blocked)) = busy
            && let InstanceKey::UniqueId(uid) = &key
        {
            if draft
                .instance(request, &key, uid, tracked.revision.clone())
                .is_err()
            {
                draft = Draft::new(request);
            }
            let subject =
                match draft.subject(request, expected_revision, Some(tracked.revision.clone())) {
                    Ok(subject) => subject,
                    Err(e) => return draft.fail(e),
                };
            return draft.fail(refusal(blocked, subject));
        }

        // A revision from another daemon run is refused first, before looking for a baseline
        // (decision 0010 rule 4 (b)): nothing from before the restart is known.
        let found = self.revisions().find_path(sid, &request.path);
        if let Some(expected) = expected_revision
            && errors::from_other_run(expected, &self.run_id())
        {
            let current = found.as_ref().map(|(_, t)| t.revision.clone());
            if let Some((key, tracked)) = &found
                && let InstanceKey::UniqueId(uid) = key
                && draft
                    .instance(request, key, uid, tracked.revision.clone())
                    .is_err()
            {
                draft = Draft::new(request);
            }
            let subject = match draft.subject(request, Some(expected), current) {
                Ok(subject) => subject,
                Err(e) => return draft.fail(e),
            };
            return draft.fail(errors::daemon_restarted(&subject));
        }

        // The baseline from this run's read (0007 rule 9). Nothing is sent without one, nor when
        // the write names no revision and nobody had read the instance when it arrived.
        let unread = expected_revision.is_none() && matches!(unnamed, Unnamed::Arrival(None));
        let Some((key, tracked)) = found.filter(|_| !unread) else {
            return match draft.subject(request, expected_revision, None) {
                Ok(subject) => draft.fail(errors::no_baseline(&subject)),
                Err(e) => draft.fail(e),
            };
        };
        let InstanceKey::UniqueId(uid) = &key else {
            return draft.fail(errors::not_writable(sid, &request.path));
        };
        if let Err(e) = draft.instance(request, &key, uid, tracked.revision.clone()) {
            return draft.fail(e);
        }
        // What this write is based on: the revision it names, or the one its agent was last given
        // (decision 0014 rule 7).
        let from = match unnamed {
            Unnamed::Arrival(from) => from,
            Unnamed::Current => None,
        };
        let basis = expected_revision.or(from.map(|told| &told.revision));
        // What every conflict from here on names (decision 0010 rule 2).
        let subject = errors::Conflicted {
            studio_id: sid.to_string(),
            path: tracked.path.clone(),
            resource: draft
                .outcome
                .output
                .resource
                .clone()
                .expect("the instance is known"),
            expected: basis.cloned(),
            current: Some(tracked.revision.clone()),
        };
        if expected_revision.is_none() && from.is_some_and(|told| told.key != key) {
            // The agent was given another instance's revision at this path: that one was replaced,
            // and someone else has read what is there now.
            return draft.fail(errors::instance_changed(&subject, "unique_id_changed"));
        }
        let scope = request.conflict_scope.unwrap_or_default();
        // The revision this write looked at: its baseline is what the check before sending
        // compares with.
        let looked = tracked.revision.clone();
        let mut rebased_from = None;
        // Decision 0011 rule 6, before any Studio call (so a dry run decides the same): an older
        // basis is refused only if a property this write sets changed since it (or, with
        // `conflict_scope` `instance`, if anything did); otherwise the write goes ahead on the
        // current revision and says so (rule 8), echoing the revision if the request named it.
        if let Some(base) = basis
            && *base != looked
        {
            let checked = check_moved(&self.revisions(), request, scope, &key, base, &subject);
            match checked {
                Ok(changed) => {
                    rebased_from = expected_revision.cloned();
                    let named = expected_revision.is_some();
                    if let Some(message) =
                        rebased_warning(&tracked.path, base, &looked, &changed, named)
                    {
                        draft.warn(None, message);
                    }
                }
                Err(e) => return draft.fail(e),
            }
        }
        draft.outcome.output.rebased_from = rebased_from.clone();

        // Each property's baseline, in the value's own JSON form, so the template can compare.
        let steps = steps_on(request, &tracked.baseline);
        for (i, s) in steps.iter().enumerate() {
            if s.baseline.is_none() {
                draft.warn(
                    Some(i),
                    format!(
                        "The last read of {} has no value for {} that BetterStudio can compare, so a change someone else made to it wouldn't be noticed.",
                        tracked.path, s.property
                    ),
                );
            }
        }
        if dry_run {
            return draft.outcome;
        }

        // Decision 0010 rule 16: the calls up to and including the template get the time until
        // the operation's deadline less the recovery budget, which is kept back for a recovery
        // (and for the readback after a landed write). Without a deadline only the caps apply.
        let send_end = deadline::phase_end().map(|end| {
            end.checked_sub(self.connection().config().recovery_budget)
                .unwrap_or(end)
        });
        // A stopping daemon still sends an edit that passes its checks soon, and answers it (decision
        // 0006 rule 5).
        let contract = async {
            let contract = in_phase(send_end, self.connection().contract()).await;
            contract.map_err(|e| errors::from_call_error(&e))
        };
        let not_sent = async {
            self.stopping_for(SEND_AFTER_STOP).await;
            Err(errors::edit_not_sent(sid))
        };
        let contract = match self.unless(not_sent, contract).await {
            Ok(c) => c,
            Err(e) => return draft.fail(e),
        };
        if !contract.allows(Feature::SetProperties) {
            return draft.fail(errors::feature_off(Feature::SetProperties, &contract));
        }

        // Is the instance at the path still the one that was read, with the read's values?
        let look = in_phase(send_end, self.look_for_write(sid, &tracked.path, &key));
        let not_sent = async {
            self.stopping_for(SEND_AFTER_STOP).await;
            (Err(errors::edit_not_sent(sid)), self.revisions().mark())
        };
        let (now, looked_at) = self.unless(not_sent, look).await;

        // What the check before sending found: the instance replaced, or a written property
        // changed. Decision 0011 rule 9: the baseline (and its history) is dropped only if the
        // instance is still at the revision this write looked at; if another write moved it
        // meanwhile, nothing is dropped and rule 6's check runs at the current revision.
        let found = |found: &dyn Fn(&errors::Conflicted) -> OperationError| -> OperationError {
            let mut revisions = self.revisions();
            match revisions.drop_if_still_at(sid, &key, &looked, looked_at) {
                Ok(_) => found(&subject),
                Err(WriteBlocked::Moved { revision }) => {
                    let subject = errors::Conflicted {
                        current: Some(revision),
                        ..subject.clone()
                    };
                    let base = basis.unwrap_or(&looked);
                    match check_moved(&revisions, request, scope, &key, base, &subject) {
                        Ok(_) => found(&subject),
                        Err(e) => e,
                    }
                }
                Err(blocked) => refusal(blocked, subject.clone()),
            }
        };

        let now = match now {
            Ok(now) => now,
            Err(e) => {
                let gone = e
                    .details
                    .as_ref()
                    .is_some_and(|d| d["reply"] == ReplyKind::InstanceNotFound.name());
                if gone {
                    return draft.fail(found(&|s| errors::instance_changed(s, "instance_gone")));
                }
                return draft.fail(e);
            }
        };
        if now.unique_id.as_deref() != Some(uid.as_str()) || now.class != tracked.class {
            let reason = if now.class != tracked.class {
                "class_changed"
            } else {
                "unique_id_changed"
            };
            return draft.fail(found(&|s| errors::instance_changed(s, reason)));
        }
        let moved: Vec<PropertyConflict> = steps
            .iter()
            .filter_map(|s| {
                let base = s.baseline.as_ref()?;
                let live = s.value.current_in(&s.property, &now.properties)?;
                (!luau::same(base, &live)).then(|| PropertyConflict {
                    property: s.property.clone(),
                    baseline: Some(base.clone()),
                    live: Some(live),
                    sent: None,
                })
            })
            .collect();
        if !moved.is_empty() && !self.skips_value_precheck() {
            return draft.fail(found(&|s| errors::conflict(s, moved.clone(), "inspect")));
        }
        // Properties this write doesn't set that differ from the baseline (decision 0011 rule 9).
        let written: Vec<&str> = request.properties.keys().map(String::as_str).collect();
        let live_changed = diff::diff(&tracked.baseline, &now.properties);
        let others: Vec<String> = live_changed
            .split_by(written.iter().copied())
            .1
            .into_iter()
            .map(str::to_string)
            .collect();

        // Decision 0010 rule 9 and 0011 rule 9: the checks above read a snapshot and then waited
        // on Studio, so another write to this instance may have started, been cut off or landed
        // since. Under one hold of the revisions lock, with nothing awaited: the refusals 1.7
        // built (forgotten, in doubt, another write in flight); the observed revision, recorded
        // only while the instance is still at the revision this write looked at; rule 6's check
        // again if it moved; the steps on the current baseline (rule 7); and the claim. At most
        // one write per instance is in flight, and none builds on a revision in doubt.
        let claimed = {
            let mut revisions = self.revisions();
            let at = |current: &Revision| errors::Conflicted {
                current: Some(current.clone()),
                ..subject.clone()
            };
            let current = match revisions.check_claim(sid, &key) {
                Ok(current) => current,
                Err(blocked) => return draft.fail(refusal(blocked, subject)),
            };
            let mut built_on = current.clone();
            if current == looked {
                // Not when a later look found them as they were: this one is older, so it isn't
                // recorded (decision 0014 rule 3).
                if !others.is_empty() && !revisions.recorded_since(sid, &key, looked_at) {
                    // The live map is the observed revision's baseline, except that each
                    // property this write sets keeps its baseline value, so the template still
                    // checks it against what this run last saw (rule 7).
                    let mut live = now.properties.clone();
                    live.retain(|k, _| !written.iter().any(|w| diff::touches(w, k)));
                    for (k, v) in tracked.baseline.iter() {
                        if written.iter().any(|w| diff::touches(w, k)) {
                            live.insert(k.clone(), v.clone());
                        }
                    }
                    built_on = revisions
                        .observe_for_write(sid, &key, &looked, live)
                        .expect("at the revision looked at, not in doubt and not claimed");
                    let names: Vec<&str> = others.iter().map(String::as_str).collect();
                    match scope {
                        ConflictScope::Instance => {
                            return draft.fail(errors::revision_mismatch(&at(&built_on), &names));
                        }
                        ConflictScope::Properties => draft.warn(
                            None,
                            format!(
                                "Someone else changed {} on {} since BetterStudio last read it, none of them a property this write sets, so BetterStudio recorded what Studio has now as revision {built_on} and wrote on it.",
                                diff::list_names(&names),
                                tracked.path
                            ),
                        ),
                    }
                }
            } else {
                // Moved since this write looked: the live map may be older than the current
                // revision, so it isn't recorded; rule 6's check runs against the current one.
                let base = basis.unwrap_or(&looked);
                match check_moved(&revisions, request, scope, &key, base, &at(&current)) {
                    Ok(changed) => {
                        let named = expected_revision.is_some();
                        if let Some(message) =
                            rebased_warning(&tracked.path, base, &current, &changed, named)
                        {
                            draft.warn(None, message);
                        }
                    }
                    Err(e) => return draft.fail(e),
                }
            }
            if let Some(expected) = expected_revision
                && *expected != built_on
            {
                draft.outcome.output.rebased_from = Some(expected.clone());
            }
            let baseline = &revisions
                .current(sid, &key)
                .expect("check_claim found it")
                .baseline;
            let steps = steps_on(request, baseline);
            let base = Arc::clone(baseline);
            match revisions.begin_write(sid, &key, &built_on, sent_properties(&steps)) {
                Ok(()) => (steps, built_on, base, revisions.mark()),
                Err(blocked) => return draft.fail(refusal(blocked, at(&built_on))),
            }
        };
        let (steps, built_on, base, claimed_at) = claimed;
        let _claim = WriteClaim {
            adapter: self,
            studio_id: sid,
            key: &key,
        };
        // What every conflict from here on names: the revision the write is built on.
        let subject = errors::Conflicted {
            current: Some(built_on),
            ..subject
        };

        // One execute_luau call: check, apply, read back (0007 rule 10).
        let params = Params {
            path: now.path.clone(),
            class_name: tracked.class.clone(),
            steps,
        };
        let code = match luau::fill(&params) {
            Ok(code) => code,
            Err(e) => return draft.fail(e),
        };
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(sid)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("code".to_string(), json!(code)),
        ]);
        let tool = StudioTool::ExecuteLuau;
        let target = Target {
            studio_id: sid,
            path: &now.path,
            unique_id: uid,
            class: &tracked.class,
            steps: &params.steps,
        };
        // Whether it went out: a server that went away since the checks is started anew first.
        let sent = AtomicBool::new(false);
        let send = async {
            let call = self.connection().call_noting(tool, args, &sent);
            let answer = in_phase(send_end, call).await;
            answer.map_err(|e| (errors::from_call_error(&e), maybe_sent(tool, &e)))
        };
        let unanswered = async {
            self.stopping_for(TIME_AFTER_STOP).await;
            if sent.load(Ordering::SeqCst) {
                Err((errors::edit_cut_short(sid), true))
            } else {
                Err((errors::edit_not_sent(sid), false))
            }
        };
        let answer = match self.unless(unanswered, send).await {
            Ok(answer) => answer,
            Err((error, true)) => {
                return self.cut_off(draft, &target, &key, &subject, error).await;
            }
            Err((error, false)) => return draft.fail(error),
        };
        let cx = ReplyContext {
            studio_id: Some(sid),
            path: Some(&tracked.path),
        };
        let reply = &answer.reply;
        if let Some(error) = errors::from_reply(tool, reply, cx) {
            if errors::studio_gone(errors::reply_kind(reply)) {
                // Studio didn't run the chunk at all.
                self.drop_if_gone(&answer, sid);
                return draft.fail(error);
            }
            // The chunk raised an error outside its own pcalls: what it did is unknown.
            return self.cut_off(draft, &target, &key, &subject, error).await;
        }
        let template = match luau::parse_reply(&reply.text, &params) {
            Ok(template) => template,
            Err(error) => return self.cut_off(draft, &target, &key, &subject, error).await,
        };

        // Studio says that the instance, or a value of it, isn't what this write was checked
        // against: what is recorded of it is dropped (0007 rule 9), unless another agent's read was
        // recorded since. That is newer, so it stays (decision 0014 rule 3).
        let drop_what_was_read = |mut subject: errors::Conflicted| {
            let mut revisions = self.revisions();
            if revisions.recorded_since(sid, &key, claimed_at) {
                let tracked = revisions.current(sid, &key);
                subject.current = tracked.map(|t| t.revision.clone());
            } else {
                revisions.drop_instance(sid, &key);
            }
            subject
        };
        let steps = match template {
            TemplateReply::Conflict(conflicts) => {
                let subject = drop_what_was_read(subject);
                let list = conflicts
                    .into_iter()
                    .map(|c| PropertyConflict {
                        baseline: params
                            .steps
                            .iter()
                            .find(|s| s.property == c.property)
                            .and_then(|s| s.baseline.clone()),
                        property: c.property,
                        live: Some(c.live),
                        sent: None,
                    })
                    .collect();
                return draft.fail(errors::conflict(&subject, list, "template"));
            }
            TemplateReply::Refused { reason, detail } => {
                let error = match reason.as_str() {
                    "recording_unavailable" => errors::recording_unavailable(&tracked.path),
                    // The path no longer names exactly the instance that was read: gone,
                    // another class, or several (decision 0010 rule 4: `instance_replaced`).
                    "ambiguous" | "not_found" | "class_mismatch" => {
                        errors::instance_changed(&drop_what_was_read(subject), &reason)
                    }
                    _ => errors::template_refused(&reason, detail.as_deref()),
                };
                return draft.fail(error);
            }
            TemplateReply::Steps { steps, .. } => steps,
        };

        // What the template applied is synced, acknowledged by Studio (0007 rule 11).
        let mut written = Map::new();
        let mut stop = None;
        for (i, step) in steps.iter().enumerate() {
            draft.outcome.output.properties[i].step = Some(step.status);
            match step.status {
                StepStatus::Applied => {
                    draft.set_state(i, ChangeState::Synced);
                    let value = &request.properties[&step.property];
                    match &step.readback {
                        Some(back) if value.matches(back) => {}
                        Some(back) => draft.warn(
                            Some(i),
                            format!(
                                "{} was written, but Studio read it back as {back}.",
                                step.property
                            ),
                        ),
                        None => draft.warn(
                            Some(i),
                            format!(
                                "{} was written, but Studio couldn't read it back.",
                                step.property
                            ),
                        ),
                    }
                    let landed = step.readback.clone().unwrap_or_else(|| value.to_json());
                    draft.outcome.output.properties[i].readback = Some(landed.clone());
                    written.extend(luau::inspect_form(&step.property, &landed));
                }
                StepStatus::Failed => {
                    let text = step.error.as_deref().unwrap_or_default();
                    stop = Some(errors::step_failed(&tracked.path, &step.property, text));
                }
                StepStatus::NotReached => {}
            }
        }
        if written.is_empty() {
            // Nothing landed: the baseline still holds.
            return match stop {
                Some(e) => draft.fail(e),
                None => draft.fail(errors::template_refused("no_steps", None)),
            };
        }

        // An independent readback: what it confirms is verified (0005 R7, 0007 rule 11).
        let mut readback_baseline = None;
        let cut_short = async {
            self.stopping_for(TIME_AFTER_STOP).await;
            (
                Err(errors::read_cut_short(Some(sid))),
                self.revisions().mark(),
            )
        };
        let look = self.look_for_write(sid, &now.path, &key);
        let (back, mark) = self.unless(cut_short, look).await;
        match back {
            Ok(back) if back.unique_id.as_deref() == Some(uid.as_str()) => {
                for (i, step) in steps.iter().enumerate() {
                    if step.status != StepStatus::Applied {
                        continue;
                    }
                    let value = &request.properties[&step.property];
                    match value.current_in(&step.property, &back.properties) {
                        Some(live) if value.matches(&live) => {
                            draft.set_state(i, ChangeState::Verified);
                            draft.outcome.output.properties[i].readback = Some(live.clone());
                            draft.check(i, ReadbackCheck::Matches(live));
                        }
                        Some(live) => {
                            draft.warn(
                                Some(i),
                                format!(
                                    "{} was written, but an independent read found {live}.",
                                    step.property
                                ),
                            );
                            draft.check(i, ReadbackCheck::Differs(live));
                        }
                        None => {
                            draft.warn(
                                Some(i),
                                format!(
                                    "{} was written, but an independent read can't show it.",
                                    step.property
                                ),
                            );
                            draft.check(i, ReadbackCheck::Unreadable(CANT_SHOW.to_string()));
                        }
                    }
                }
                readback_baseline = Some((back.path, back.properties));
            }
            Ok(_) => {
                draft.warn(
                    None,
                    format!(
                        "The independent read of {} found another instance, so the write isn't verified.",
                        now.path
                    ),
                );
                draft.check_applied(
                    &steps,
                    "the independent read found another instance at the path",
                );
            }
            Err(e) => {
                draft.warn(
                    None,
                    format!(
                        "The independent read of {} failed ({}), so the write isn't verified.",
                        now.path, e.message
                    ),
                );
                draft.check_applied(
                    &steps,
                    &format!("the independent read failed ({})", code_name(e.code)),
                );
            }
        }

        let all_verified = draft
            .outcome
            .changes
            .iter()
            .filter(|c| c.state.is_applied())
            .all(|c| c.state == ChangeState::Verified);
        draft.outcome.acknowledgement = if all_verified {
            Acknowledgement::Readback
        } else {
            Acknowledgement::Destination
        };
        let revision = {
            let mut revisions = self.revisions();
            let newest = readback_baseline
                .filter(|(at, found)| revisions.newer(sid, &key, at, found, mark).is_none());
            // Without a readback that is the newest look, a read may have found a written property
            // at yet another value since: that is newer than what this write knows (decision 0014
            // rule 3).
            let moved_on = newest.is_none()
                && revisions.current(sid, &key).is_some_and(|t| {
                    written.iter().any(|(name, value)| {
                        let now = t.baseline.get(name);
                        now != base.get(name) && !now.is_some_and(|now| luau::same(now, value))
                    })
                });
            if moved_on {
                Err(format!(
                    "{} was read again by someone else after this write, and has another value for a property it set, so this write has no revision of its own. Read it again with studio.read.",
                    now.path
                ))
            } else {
                let revision = revisions.record_write(sid, &key, written);
                if let Some((_, found)) = newest
                    && revision.is_some()
                {
                    revisions.set_baseline(sid, &key, found);
                }
                revision.ok_or_else(|| {
                    format!(
                        "{} was forgotten while the write ran, so it has no new revision. Read it again.",
                        now.path
                    )
                })
            }
        };
        match revision {
            Ok(revision) => draft.outcome.revision_after = Some(revision),
            Err(why) => draft.warn(None, why),
        }
        match stop {
            Some(e) => draft.fail(e),
            None => draft.outcome,
        }
    }
}
