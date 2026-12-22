//! `studio.read`: read one instance's properties, record its baseline and give it a revision
//! (decision 0007 rules 8, 9 and 12).
//!
//! A read is two calls: `inspect_instance` for the instance, then `search_game_tree` under its
//! parent to confirm the path names exactly one instance (dot paths repeat when names repeat).
//! A path that names more than one is refused as ambiguous.
//!
//! A read of an instance **in doubt** (decision 0010 rules 10 and 11) also says what happened to
//! the write whose outcome was unknown: each property it sent `landed`, `not_landed` or was
//! `changed_by_someone_else` (`settled`), and the mark is cleared. A sent value still at its
//! baseline settles only when the read starts at least `settle_after` (5 s) after the cut-off, and
//! after the server the write was sent to has gone (decision 0014 rule 2), since a cut-off write
//! can land a moment after an early read (D4); sooner, the read settles nothing and warns. A read
//! of the same `uniqueId` in the same Studio settles a lost entry the same way.
//!
//! `studio.read` v2 (decision 0011 rule 11) also says **what** changed: `changed_properties`
//! lists, through the one diff helper ([`crate::diff`]), each property that changed since the
//! previous baseline (whenever `changed_since_last_read` is true), or since the `since_revision`
//! the request names when that revision is still in the instance's history. A `since_revision`
//! the history doesn't hold (aged out, before a dropped baseline, another instance's or another
//! daemon run's) is a normal answer, `since_revision_unknown: true`, never an error. Every value
//! in the list goes through the 1 KiB digest rule ([`crate::diff::digest_long_value`]). The read
//! compares and records under one hold of the revisions lock.
//!
//! With several agents at work (decision 0014 rules 3 and 8), "last read" is the agent's own:
//! [`StudioAdapter::read_for`] compares with the revision that agent was last given, whoever
//! recorded what is there now. And since reads and edits overlap, another agent's edit may be
//! recorded between a read's look at the instance and its own record: a read overtaken that way
//! looks again ([`LOOKS`]), so an old value is never recorded as a new change.
//!
//! [`StudioAdapter::still_at`] (decision 0012 rule 11) asks whether an instance is still as it
//! was at a revision, for `evidence.inspect`: at most one `inspect_instance`, compared with the
//! tracked baseline through the same diff helper. Unlike a read it records nothing: baselines,
//! revisions, histories and in-doubt marks stay exactly as they were, and a "not connected" reply
//! drops no baseline.

use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    OperationError, ResourceId, ResourceKind, ResourceRef, Revision, Warning,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::agent::AgentRevisions;
use crate::connection::{Answer, deadline};
use crate::contract::Feature;
use crate::diff::{self, Changed};
use crate::errors::{self, ReplyContext, ReplyKind};
use crate::luau;
use crate::revisions::{InDoubt, InstanceKey, Revisions, SentProperty};
use crate::tools::StudioTool;

/// The most times one read looks at its instance when other agents' reads and edits overtake it
/// (decision 0014 rule 3). An edit's readback does the same.
pub(crate) const LOOKS: usize = 3;

/// What `studio.read` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    /// The Studio to read from, from `studio.probe`. Never chosen for the agent (§13.1).
    pub studio_id: String,
    /// The instance's dot path, such as `Workspace.FixtureLab.RoundTrip`.
    pub path: String,
    /// The properties to return; all of them when absent. Every one must exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<Vec<String>>,
    /// A revision of this instance from an earlier read or write in this daemon run: the read
    /// lists every property that changed since it in `changed_properties`. One the daemon no
    /// longer holds (aged out, from before a dropped baseline, another instance's or another
    /// daemon run's) gives `since_revision_unknown: true` and no list, never an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_revision: Option<Revision>,
}

/// One property that changed, as `studio.read` lists it in `changed_properties` (decision 0011
/// rule 11). A value whose compact JSON is longer than 1 KiB is `{"sha256", "bytes"}` instead of
/// the value (rule 12).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct PropertyChange {
    /// The property, as `inspect_instance` names it (a `CFrame` is `<name>.Position` and
    /// `<name>.Rotation`).
    pub property: String,
    /// Its value before; absent if it wasn't there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// Its value now; absent if it is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// `changed`'s properties as `changed_properties` lists them, through the 1 KiB digest rule;
/// `None` when nothing changed.
fn listed(changed: Changed) -> Option<Vec<PropertyChange>> {
    if changed.is_empty() {
        return None;
    }
    let digest = |v: Option<Value>| v.map(|v| diff::digest_long_value(&v));
    Some(
        changed
            .properties
            .into_iter()
            .map(|p| PropertyChange {
                property: p.property,
                before: digest(p.before),
                after: digest(p.after),
            })
            .collect(),
    )
}

/// What `studio.read` returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ReadOutput {
    /// The Studio read from.
    pub studio_id: String,
    /// The instance's path, as Studio spelled it.
    pub path: String,
    /// The instance's class.
    pub class_name: String,
    /// The instance's `uniqueId`, when Studio gave one. Without it the instance can be read but
    /// not written (0007 rule 8).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    /// The requested properties (all of them by default), as Studio reported them.
    pub properties: Map<String, Value>,
    /// The instance's revision after this read (0007 rule 9).
    pub revision: Revision,
    /// Whether it changed since this session was last given its revision, by a read or by its own
    /// edit; for a session that never was, whether this daemon run had read it before and found
    /// other values this time (decision 0014 rule 8). Also `true` when nobody can tell
    /// (`since_revision_unknown`).
    pub changed_since_last_read: bool,
    /// The properties that changed, sorted by name, each with its value before and after
    /// (decision 0011 rule 11). Without `since_revision`: what `changed_since_last_read` is about,
    /// covering the whole instance even when `properties` names only some. With `since_revision`:
    /// since that revision, present when anything changed since it. Values longer than 1 KiB are a
    /// SHA-256 digest (rule 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_properties: Option<Vec<PropertyChange>>,
    /// Present, as `true`, only when the request's `since_revision` isn't in this instance's
    /// history (aged out, from before a dropped baseline, another instance's or another daemon
    /// run's), or the request named none and that goes for the revision this session was last
    /// given, or what its agent saw went with a session that this one replaced (decision 0014 rule
    /// 11): nothing can be compared with it, so there is no `changed_properties`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub since_revision_unknown: bool,
    /// The instance as a resource: kind `studio_instance`.
    pub resource: ResourceRef,
    /// Present only on the read that settled a write whose outcome was unknown (decision 0010
    /// rule 10): what that write sent and what happened to each property.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled: Option<Settled>,
}

/// What happened to one property of a write whose outcome was unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SettleOutcome {
    /// Studio holds the value the write sent.
    Landed,
    /// Studio still holds the baseline value, read at least 5 s after the write was cut off.
    NotLanded,
    /// Studio holds neither: someone else changed it.
    ChangedBySomeoneElse,
}

/// One property of a settled write.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SettledProperty {
    /// The property.
    pub property: String,
    /// The value the write sent.
    pub sent: Value,
    /// The baseline value the write was checked against, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<Value>,
    /// The value this read found, in the sent value's form, when Studio reported one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<Value>,
    /// What happened to it.
    pub outcome: SettleOutcome,
}

/// A write whose outcome was unknown, as the read that settled it saw it (decision 0010 rule 10).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Settled {
    /// The operation that sent the write (`studio.set_properties`).
    pub operation: String,
    /// When the write was cut off (RFC 3339, UTC).
    pub since: String,
    /// The error that made its outcome unknown.
    pub error: OperationError,
    /// Each property the write sent and was still unsettled.
    pub properties: Vec<SettledProperty>,
}

/// Where `property` stands in `properties`, Studio's live values: at the value sent, at its
/// baseline (`NotLanded`), or neither; and the live value in the sent value's form.
pub(crate) fn outcome_of(
    property: &SentProperty,
    properties: &Map<String, Value>,
) -> (SettleOutcome, Option<Value>) {
    let live = property.sent.current_in(&property.property, properties);
    let outcome = match &live {
        Some(live) if property.sent.matches(live) => SettleOutcome::Landed,
        Some(live)
            if property
                .baseline
                .as_ref()
                .is_some_and(|b| luau::same(b, live)) =>
        {
            SettleOutcome::NotLanded
        }
        _ => SettleOutcome::ChangedBySomeoneElse,
    };
    (outcome, live)
}

/// Settles `record` against `properties`, read by a read that started at `started`: `None` when a
/// sent value is still at its baseline and the read started sooner than `settle_after` after the
/// cut-off (decision 0010 rule 10).
fn settle(
    record: &InDoubt,
    properties: &Map<String, Value>,
    started: Instant,
    patience: &Patience,
) -> Option<Settled> {
    // A look from before the write was cut off may have seen Studio before the write reached it.
    if started < record.cut_off {
        return None;
    }
    let settled: Vec<SettledProperty> = record
        .properties
        .iter()
        .map(|p| {
            let (outcome, live) = outcome_of(p, properties);
            SettledProperty {
                property: p.property.clone(),
                sent: p.sent.to_json(),
                baseline: p.baseline.clone(),
                live,
                outcome,
            }
        })
        .collect();
    if patience.early(record, started)
        && settled
            .iter()
            .any(|p| p.outcome == SettleOutcome::NotLanded)
    {
        return None;
    }
    Some(Settled {
        operation: record.operation.clone(),
        since: betterstudio_protocol::time::rfc3339(record.since),
        error: record.error.clone(),
        properties: settled,
    })
}

/// When a cut-off write that Studio doesn't show may be said not to have landed (decision 0010 rule
/// 10): `after` it was cut off, and after the last server that was given up on had gone, since one
/// that still runs may yet hand it to Studio (decision 0014 rule 2).
struct Patience {
    after: Duration,
    /// [`crate::connection::Connection::quiet_since`].
    quiet_since: Option<Instant>,
}

impl Patience {
    /// The moment from which `after` counts for `record`; `None` while a server given up on runs.
    fn from(&self, record: &InDoubt) -> Option<Instant> {
        self.quiet_since.map(|quiet| quiet.max(record.cut_off))
    }

    /// Whether a look that began at `started` was too early to say that `record`'s write didn't
    /// land.
    fn early(&self, record: &InDoubt, started: Instant) -> bool {
        self.from(record)
            .is_none_or(|from| started.saturating_duration_since(from) < self.after)
    }

    /// The warning of a read too early to settle `record`.
    fn warning(&self, path: &str, record: &InDoubt) -> Warning {
        let left = self
            .from(record)
            .map_or(self.after, |from| self.after.saturating_sub(from.elapsed()));
        Warning {
            message: format!(
                "An earlier write to {path} was cut off and its outcome is unknown, and Studio still shows a value it sent at the old value; a cut-off write can still land a moment later, so this read settles nothing and {path} stays in doubt. Read it again in {:.1} s or later.",
                left.as_secs_f64()
            ),
            resource: None,
        }
    }
}

/// Whether `unique_id` is all zeros, as Studio gives for the running game's instances during a
/// playtest. It names no instance, so nothing can be told from it about the one in the place.
pub fn is_zero_id(unique_id: &str) -> bool {
    unique_id.chars().all(|c| matches!(c, '0' | '-'))
}

/// Whether an instance is still as it was at a revision ([`StudioAdapter::still_at`], decision
/// 0012 rule 11).
#[derive(Debug, Clone, PartialEq)]
pub enum StillAt {
    /// It is still at that revision, and Studio's values now are its baseline's.
    Same,
    /// It changed: the adapter has issued a newer revision since (that revision is still in its
    /// history), or Studio's values now aren't the baseline's.
    Moved,
    /// Nothing is at its path, or another instance is.
    Gone,
    /// The revision comes from another daemon run, and nothing from then is known.
    DaemonRestarted,
    /// The adapter doesn't hold that revision: the instance wasn't read in this run, its
    /// baseline was dropped since (a lost Studio, a conflict), or its history no longer has it.
    NotTracked,
    /// A write to it has an unknown outcome no read has settled, or is still running.
    InDoubt,
    /// Studio couldn't be read, or its answer couldn't confirm the instance.
    Unreadable(OperationError),
}

/// The instance resource for `key` in `studio_id` (0007 rule 8).
pub fn instance_resource(
    studio_id: &str,
    key: &InstanceKey,
) -> Result<ResourceRef, OperationError> {
    let id = match key {
        InstanceKey::UniqueId(uid) => format!("{studio_id}:{uid}"),
        InstanceKey::PathClass { path, .. } => format!("{studio_id}:path={path}"),
    };
    Ok(ResourceRef {
        kind: ResourceKind::parse("studio_instance").expect("a valid kind"),
        id: ResourceId::parse(id).map_err(|e| {
            errors::invalid_input(format!("The studio_id or path can't name a resource: {e}."))
        })?,
    })
}

/// How the adapter names an instance read with this `uniqueId` (or none), path and class (0007
/// rule 8).
fn key_of(unique_id: Option<&str>, path: &str, class: &str) -> InstanceKey {
    match unique_id {
        Some(uid) => InstanceKey::UniqueId(uid.to_string()),
        None => InstanceKey::PathClass {
            path: path.to_string(),
            class: class.to_string(),
        },
    }
}

/// One instance as `inspect_instance` describes it.
pub(crate) struct Inspected {
    pub(crate) path: String,
    pub(crate) class: String,
    pub(crate) unique_id: Option<String>,
    pub(crate) properties: Map<String, Value>,
}

fn parse_instance(v: &Value, requested_path: &str) -> Option<Inspected> {
    let o = v.as_object()?;
    Some(Inspected {
        path: o
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or(requested_path)
            .to_string(),
        class: o.get("className")?.as_str()?.to_string(),
        unique_id: o
            .get("uniqueId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        properties: o.get("properties")?.as_object()?.clone(),
    })
}

/// Reads `inspect_instance`'s answer for `path`: one instance, or, when the path names several,
/// Studio's `{"note", "count", "totalFound", "matches": [...]}` (macOS run 1), which is refused
/// as ambiguous with every match's path, class and `uniqueId` (0007 rule 8). Anything else is
/// `capability_unavailable` with the text attached.
pub(crate) fn parse_inspect(
    text: &str,
    studio_id: &str,
    path: &str,
) -> Result<Inspected, OperationError> {
    let unexpected = || {
        errors::unexpected_reply(
            StudioTool::InspectInstance,
            &crate::ToolReply {
                is_error: false,
                text: text.to_string(),
            },
            "an instance",
        )
    };
    let parsed: Value = serde_json::from_str(text).map_err(|_| unexpected())?;
    let items = match &parsed {
        Value::Object(o) if o.contains_key("matches") => o
            .get("matches")
            .and_then(Value::as_array)
            .ok_or_else(unexpected)?,
        // Not seen from Studio; kept because the tool's description allows a plain list.
        Value::Array(items) => items,
        Value::Object(_) => return parse_instance(&parsed, path).ok_or_else(unexpected),
        _ => return Err(unexpected()),
    };
    match items.len() {
        0 => Err(unexpected()),
        1 => parse_instance(&items[0], path).ok_or_else(unexpected),
        _ => {
            let matches = items
                .iter()
                .map(|i| {
                    json!({
                        "path": i.get("path"),
                        "class_name": i.get("className"),
                        "unique_id": i.get("uniqueId"),
                    })
                })
                .collect();
            let ids = items
                .iter()
                .filter_map(|i| i.get("uniqueId").and_then(Value::as_str))
                .map(str::to_string)
                .collect();
            Err(errors::ambiguous_path(studio_id, path, matches, ids))
        }
    }
}

/// `inspect_instance`'s arguments. `Edit` is the place itself: during a playtest, a read that
/// names no data model is answered by the running game (decision 0013's recordings).
fn inspect_args(studio_id: &str, path: &str) -> Map<String, Value> {
    Map::from_iter([
        ("studio_id".to_string(), json!(studio_id)),
        ("datamodel_type".to_string(), json!("Edit")),
        ("path".to_string(), json!(path)),
    ])
}

/// Refuses input that can't be sent: empty, too long, or holding control characters.
pub(crate) fn check_text(field: &str, value: &str, max: usize) -> Result<(), OperationError> {
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(errors::invalid_input(format!(
            "{field} must be 1 to {max} bytes with no control characters."
        )));
    }
    Ok(())
}

/// What a read saw, with the revisions lock still held, so nothing can be recorded between the
/// check that it wasn't overtaken and its own record.
struct Look<'a> {
    instance: Inspected,
    key: InstanceKey,
    /// When this look started.
    started: Instant,
    revisions: MutexGuard<'a, Revisions>,
}

impl StudioAdapter {
    /// Reads one instance (`studio.read`).
    pub async fn read(&self, request: &ReadRequest) -> Result<ReadOutput, OperationError> {
        self.read_reporting(request).await.map(|(output, _)| output)
    }

    /// [`Self::read`], with the warnings the read has for the agent: a read too early to settle
    /// an in-doubt write, or one that found its instance replaced (decision 0010 rule 10).
    pub async fn read_reporting(
        &self,
        request: &ReadRequest,
    ) -> Result<(ReadOutput, Vec<Warning>), OperationError> {
        self.read_as(request, None).await
    }

    /// [`Self::read_reporting`] for one of several agents (decision 0014 rule 8): it says what
    /// changed since `agent` was last given the instance's revision, and gives it this one.
    pub async fn read_for(
        &self,
        request: &ReadRequest,
        agent: &AgentRevisions,
    ) -> Result<(ReadOutput, Vec<Warning>), OperationError> {
        let (output, warnings) = self.read_as(request, Some(agent)).await?;
        let key = key_of(
            output.unique_id.as_deref(),
            &output.path,
            &output.class_name,
        );
        let revision = output.revision.clone();
        agent.tell(&output.studio_id, &output.path, key, revision);
        Ok((output, warnings))
    }

    /// Looks at the instance at `path`, again if something newer than what this look saw was
    /// recorded meanwhile (decision 0014 rule 3). One overtaken [`LOOKS`] times answers with what
    /// was recorded last: it was recorded while this read ran, so it is as good an answer as
    /// another look.
    async fn look(&self, studio_id: &str, path: &str) -> Result<Look<'_>, OperationError> {
        let mut looks = 0;
        loop {
            looks += 1;
            let started = Instant::now();
            let mark = self.revisions().mark();
            let mut instance = self.inspect(studio_id, path).await?;
            self.confirm_unique(studio_id, &instance).await?;
            let mut key = key_of(
                instance.unique_id.as_deref(),
                &instance.path,
                &instance.class,
            );
            let revisions = self.revisions();
            let (at, seen) = (&instance.path, &instance.properties);
            if let Some((newer, recorded)) = revisions.newer(studio_id, &key, at, seen, mark) {
                if looks < LOOKS {
                    continue;
                }
                key = newer;
                instance = Inspected {
                    unique_id: match &key {
                        InstanceKey::UniqueId(uid) => Some(uid.clone()),
                        InstanceKey::PathClass { .. } => None,
                    },
                    path: recorded.path,
                    class: recorded.class,
                    properties: Map::clone(&recorded.baseline),
                };
            }
            return Ok(Look {
                instance,
                key,
                started,
                revisions,
            });
        }
    }

    async fn read_as(
        &self,
        request: &ReadRequest,
        agent: Option<&AgentRevisions>,
    ) -> Result<(ReadOutput, Vec<Warning>), OperationError> {
        check_text("studio_id", &request.studio_id, 256)?;
        check_text("path", &request.path, 1024)?;
        for p in request.properties.iter().flatten() {
            check_text("Each property name", p, 256)?;
        }
        let studio_id = request.studio_id.as_str();

        let contract = self
            .connection()
            .contract()
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        if !contract.allows(Feature::Read) {
            return Err(errors::feature_off(Feature::Read, &contract));
        }

        // The read compares and records under one hold of the revisions lock (decision 0011
        // rule 11), so an in-doubt mark set between its check and its `observe` can't be cleared
        // unsettled. Nothing below awaits.
        let Look {
            instance,
            key,
            started,
            mut revisions,
        } = self.look(studio_id, &request.path).await?;

        let properties = match &request.properties {
            None => instance.properties.clone(),
            Some(names) => {
                let mut out = Map::new();
                for name in names {
                    let value = instance
                        .properties
                        .get(name)
                        .ok_or_else(|| errors::missing_property(&instance.path, name))?;
                    out.insert(name.clone(), value.clone());
                }
                out
            }
        };

        let resource = instance_resource(studio_id, &key)?;
        let patience = Patience {
            after: self.connection().config().settle_after,
            quiet_since: self.connection().quiet_since(),
        };
        let mut warnings = Vec::new();
        let mut settled = None;
        // Another instance tracked at this path was replaced. If it was in doubt, its write can't
        // be settled and goes to the lost list (decision 0010 rule 10).
        if revisions.found_at(studio_id, &key, &instance.path) {
            warnings.push(Warning {
                message: format!(
                    "An earlier write to the instance that was at {} has an unknown outcome, and another instance is there now, so that write can't be settled: it is on the lost list.",
                    instance.path
                ),
                resource: None,
            });
        }
        // What `since_revision` compares against, looked up before this read adds an entry
        // that could push it out of the history.
        let since = request.since_revision.as_ref().map(|r| {
            revisions
                .map_at(studio_id, &key, r)
                .map(|m| diff::diff(m, &instance.properties))
        });
        // Since this agent was last given the instance's revision (decision 0014 rule 8): what
        // changed, or `None` when nobody can say, because the history no longer holds that revision
        // (it has aged out, or the baseline was dropped), or because what the agent was given went
        // with an earlier session (rule 11). An agent that was given none, or none of this
        // instance, compares with the previous baseline, if any.
        let told = agent
            .and_then(|agent| agent.told(studio_id, &instance.path))
            .filter(|told| told.key == key);
        let since_last = if let Some(told) = told {
            revisions
                .map_at(studio_id, &key, &told.revision)
                .map(|then| diff::diff(then, &instance.properties))
        } else if agent.is_some_and(AgentRevisions::has_started_over) {
            None
        } else {
            let previous = revisions.current(studio_id, &key);
            Some(previous.map_or_else(Changed::default, |t| {
                diff::diff(&t.baseline, &instance.properties)
            }))
        };
        let changed_since_last_read = since_last.as_ref().is_none_or(|c| !c.is_empty());
        let since = since.unwrap_or(since_last);
        let since_revision_unknown = since.is_none();
        let changed_properties = since.and_then(listed);
        let record = revisions
            .current(studio_id, &key)
            .and_then(|t| t.in_doubt.clone());
        let mut lost = None;
        if let Some(record) = record {
            match settle(&record, &instance.properties, started, &patience) {
                Some(done) => settled = Some(done),
                None => {
                    // Too early: nothing is settled, and the kept revision stands.
                    warnings.push(patience.warning(&instance.path, &record));
                    let revision = revisions
                        .current(studio_id, &key)
                        .expect("just found")
                        .revision
                        .clone();
                    drop(revisions);
                    let output = ReadOutput {
                        studio_id: studio_id.to_string(),
                        changed_since_last_read,
                        changed_properties,
                        since_revision_unknown,
                        revision,
                        path: instance.path,
                        class_name: instance.class,
                        unique_id: instance.unique_id,
                        properties,
                        resource,
                        settled: None,
                    };
                    return Ok((output, warnings));
                }
            }
        } else if let InstanceKey::UniqueId(uid) = &key {
            lost = revisions.take_lost(studio_id, uid);
        }
        let observed = revisions.observe(
            studio_id,
            key.clone(),
            &instance.path,
            &instance.class,
            instance.properties.clone(),
        );
        if let Some(lost) = lost {
            // The same Studio and uniqueId again: the lost write is settled like an in-doubt one
            // (decision 0010 rule 11), or, if this read is too early, is in doubt again.
            match settle(&lost.record, &instance.properties, started, &patience) {
                Some(done) => settled = Some(done),
                None => {
                    warnings.push(patience.warning(&instance.path, &lost.record));
                    revisions.mark_in_doubt(studio_id, &key, lost.record);
                }
            }
        }
        drop(revisions);
        let output = ReadOutput {
            studio_id: studio_id.to_string(),
            path: instance.path,
            class_name: instance.class,
            unique_id: instance.unique_id,
            properties,
            revision: observed.revision,
            changed_since_last_read,
            changed_properties,
            since_revision_unknown,
            resource,
            settled,
        };
        Ok((output, warnings))
    }

    /// Whether the instance `unique_id` at `path` in `studio_id` is still as it was at
    /// `revision` (decision 0012 rule 11), for `evidence.inspect`.
    ///
    /// From memory first, calling nothing: a revision of another daemon run is
    /// [`StillAt::DaemonRestarted`]; an instance the adapter doesn't track is
    /// [`StillAt::NotTracked`]; one in doubt or with a write in flight, [`StillAt::InDoubt`]; one
    /// at a newer revision, [`StillAt::Moved`] while `revision` is still in its history (every
    /// later revision in one history is a change) and [`StillAt::NotTracked`] otherwise. Only an
    /// instance still at `revision` is read: one `inspect_instance`, no Luau, whose values are
    /// compared with the baseline as a read compares them ([`diff::diff`]).
    ///
    /// Changes nothing the adapter keeps: no baseline, revision, history or in-doubt mark, and,
    /// unlike a read, a "not connected" reply drops no baseline ([`StillAt::Unreadable`]).
    pub async fn still_at(
        &self,
        studio_id: &str,
        path: &str,
        unique_id: &str,
        revision: &Revision,
    ) -> StillAt {
        if errors::from_other_run(revision, &self.run_id()) {
            return StillAt::DaemonRestarted;
        }
        let key = InstanceKey::UniqueId(unique_id.to_string());
        let (baseline, class) = match self.tracked_at(studio_id, &key, revision) {
            Ok(tracked) => tracked,
            Err(found) => return found,
        };
        if let Err(e) =
            check_text("studio_id", studio_id, 256).and_then(|()| check_text("path", path, 1024))
        {
            return StillAt::Unreadable(e);
        }
        let contract = match self.connection().contract().await {
            Ok(contract) => contract,
            Err(e) => return StillAt::Unreadable(errors::from_call_error(&e)),
        };
        if !contract.allows(Feature::Read) {
            return StillAt::Unreadable(errors::feature_off(Feature::Read, &contract));
        }
        let tool = StudioTool::InspectInstance;
        let reply = match self
            .connection()
            .call(tool, inspect_args(studio_id, path))
            .await
        {
            Ok(answer) => answer.reply,
            Err(e) => return StillAt::Unreadable(errors::from_call_error(&e)),
        };
        // Read directly, not through `reply_text`: this look changes no baseline.
        if errors::reply_kind(&reply) == ReplyKind::InstanceNotFound {
            return StillAt::Gone;
        }
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: Some(path),
        };
        if let Some(e) = errors::from_reply(tool, &reply, cx) {
            return StillAt::Unreadable(e);
        }
        let now = match parse_inspect(&reply.text, studio_id, path) {
            Ok(now) => now,
            Err(e) => return StillAt::Unreadable(e),
        };
        match now.unique_id.as_deref() {
            Some(found) if is_zero_id(found) => {
                return StillAt::Unreadable(errors::unexpected_reply(
                    tool,
                    &reply,
                    "a uniqueId that isn't all zeros",
                ));
            }
            Some(found) if found == unique_id => {}
            Some(_) => return StillAt::Gone,
            None => {
                return StillAt::Unreadable(errors::unexpected_reply(
                    tool,
                    &reply,
                    "an instance with a uniqueId",
                ));
            }
        }
        // Looked at again after the call: a write may have started, been cut off or landed
        // meanwhile.
        if let Err(found) = self.tracked_at(studio_id, &key, revision) {
            return found;
        }
        if now.class != class || !diff::diff(&baseline, &now.properties).is_empty() {
            return StillAt::Moved;
        }
        StillAt::Same
    }

    /// The baseline and class `key` has while it is at `revision`, neither in doubt nor being
    /// written; otherwise what [`Self::still_at`] answers without asking Studio.
    fn tracked_at(
        &self,
        studio_id: &str,
        key: &InstanceKey,
        revision: &Revision,
    ) -> Result<(Arc<Map<String, Value>>, String), StillAt> {
        let revisions = self.revisions();
        let Some(tracked) = revisions.current(studio_id, key) else {
            return Err(StillAt::NotTracked);
        };
        if tracked.in_doubt.is_some() || revisions.write_in_flight(studio_id, key) {
            return Err(StillAt::InDoubt);
        }
        if tracked.revision != *revision {
            return Err(if revisions.map_at(studio_id, key, revision).is_some() {
                StillAt::Moved
            } else {
                StillAt::NotTracked
            });
        }
        Ok((Arc::clone(&tracked.baseline), tracked.class.clone()))
    }

    /// Calls a read tool and maps its errors, dropping the Studio's baselines when the server
    /// says it isn't connected (0007 rule 6).
    pub(crate) async fn read_call(
        &self,
        tool: StudioTool,
        studio_id: &str,
        path: &str,
        args: Map<String, Value>,
    ) -> Result<String, OperationError> {
        let answer = self
            .connection()
            .call(tool, args)
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        self.reply_text(tool, studio_id, path, answer)
    }

    /// A read tool's reply as text, or the error it stands for, dropping the Studio's baselines
    /// when the server says it isn't connected (0007 rule 6).
    pub(crate) fn reply_text(
        &self,
        tool: StudioTool,
        studio_id: &str,
        path: &str,
        answer: Answer,
    ) -> Result<String, OperationError> {
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: Some(path),
        };
        if let Some(e) = errors::from_reply(tool, &answer.reply, cx) {
            self.drop_if_gone(&answer, studio_id);
            return Err(e);
        }
        Ok(answer.reply.text)
    }

    /// Drops the Studio's baselines when `answer` says that it isn't there (0007 rule 6), unless
    /// the answer may only have missed it (decision 0014 rule 2). Asked and dropped under one hold
    /// of the revisions lock: whoever hears from the Studio records it after that.
    pub(crate) fn drop_if_gone(&self, answer: &Answer, studio_id: &str) {
        if errors::studio_gone(errors::reply_kind(&answer.reply)) {
            let mut revisions = self.revisions();
            if !answer.may_have_missed(studio_id) {
                revisions.drop_studio(studio_id);
            }
        }
    }

    pub(crate) async fn inspect(
        &self,
        studio_id: &str,
        path: &str,
    ) -> Result<Inspected, OperationError> {
        let tool = StudioTool::InspectInstance;
        let text = self
            .read_call(tool, studio_id, path, inspect_args(studio_id, path))
            .await?;
        parse_inspect(&text, studio_id, path)
    }

    /// [`Self::inspect`], with "nothing at that path" as `None` instead of an error.
    pub(crate) async fn inspect_if_present(
        &self,
        studio_id: &str,
        path: &str,
    ) -> Result<Option<Inspected>, OperationError> {
        let tool = StudioTool::InspectInstance;
        let answer = self
            .connection()
            .call(tool, inspect_args(studio_id, path))
            .await
            .map_err(|e| errors::from_call_error(&e))?;
        if errors::reply_kind(&answer.reply) == ReplyKind::InstanceNotFound {
            return Ok(None);
        }
        let text = self.reply_text(tool, studio_id, path, answer)?;
        parse_inspect(&text, studio_id, path).map(Some)
    }

    /// [`Self::inspect`], and once more, on a new server, if the server went away under it. Calls
    /// share it, so another agent's call may have taken it down (decision 0014 rule 2).
    pub(crate) async fn inspect_through(
        &self,
        studio_id: &str,
        path: &str,
    ) -> Result<Inspected, OperationError> {
        let seen = self.inspect(studio_id, path).await;
        let least = self.connection().config().min_call_time;
        let again = seen.as_ref().is_err_and(errors::connection_broke)
            && !self.connection().is_stopping()
            && deadline::time_left().is_none_or(|left| left >= least);
        if again {
            return self.inspect(studio_id, path).await;
        }
        seen
    }

    /// Confirms with `search_game_tree` that the instance's path names exactly one instance
    /// under its parent. Top-level paths (services) aren't checked (0007 rule 8).
    pub(crate) async fn confirm_unique(
        &self,
        studio_id: &str,
        instance: &Inspected,
    ) -> Result<(), OperationError> {
        let Some((parent, name)) = instance.path.rsplit_once('.') else {
            return Ok(());
        };
        let tool = StudioTool::SearchGameTree;
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("path".to_string(), json!(parent)),
            ("max_depth".to_string(), json!(1)),
            ("keywords".to_string(), json!(name)),
        ]);
        let text = self
            .read_call(tool, studio_id, &instance.path, args)
            .await?;
        let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&text) else {
            return Err(errors::unexpected_reply(
                tool,
                &crate::ToolReply {
                    is_error: false,
                    text,
                },
                "a list of instances",
            ));
        };
        let matches: Vec<Value> = entries
            .iter()
            .filter(|e| e.get("fullPath").and_then(Value::as_str) == Some(instance.path.as_str()))
            .map(|e| json!({ "path": e.get("fullPath"), "class_name": e.get("className") }))
            .collect();
        match matches.len() {
            1 => Ok(()),
            0 => Err(errors::unconfirmed_path(studio_id, &instance.path)),
            _ => Err(errors::ambiguous_path(
                studio_id,
                &instance.path,
                matches,
                instance.unique_id.iter().cloned().collect(),
            )),
        }
    }
}
