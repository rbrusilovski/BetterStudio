//! The request and result envelope (spec §13.3, decision 0005 rules 2–5, 7 and 8).
//!
//! Requests and the two small types both envelopes share ([`Operation`], [`ResourceRef`]) reject
//! unknown fields; result types ignore them, so an older client can read a newer daemon's result
//! (0005 rule 7). Optional fields are left out when empty, never written as `null`; a reader treats
//! `null` in one as absent (0005 rule 3).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{
    EvidenceId, IdempotencyKey, OperationName, OperationVersion, ProjectId, ResourceId,
    ResourceKind, Revision, SessionId,
};

/// The envelope format version this crate reads and writes (0005 rule 8).
pub const ENVELOPE_VERSION: u32 = 1;

/// The version of a result that holds the error code `cancelled`: version 1 plus that code
/// (decision 0017 rule 3). Every other envelope says [`ENVELOPE_VERSION`].
pub const CANCELLED_ENVELOPE_VERSION: u32 = 2;

/// One operation request: what to run, where, and how carefully (spec §13.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Envelope format version; `1` today.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub envelope_version: u32,
    /// Which project the operation acts on.
    pub project: ProjectId,
    /// Which agent session sends the request.
    pub session: SessionId,
    /// The operation to run, and which version of its input and output the caller speaks.
    pub operation: Operation,
    /// The operation's own input. The envelope doesn't look inside it; the operation's own schema
    /// checks it before the operation runs. Defaults to an empty object.
    #[serde(default = "empty_object")]
    pub input: Value,
    /// If given and the current revision differs, the operation stops with `stale_revision`
    /// (spec §13.6): before changing anything, or, if the revision moves partway, with the
    /// result `partially_applied` and saying which changes landed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_revision: Option<Revision>,
    /// Resources the operation may touch. Empty means no narrowing beyond the session's own
    /// scope. No duplicates.
    #[serde(default)]
    #[schemars(extend("uniqueItems" = true))]
    pub scope: Vec<ResourceRef>,
    /// Plan only: report the changes the operation would make, and apply none.
    #[serde(default)]
    pub dry_run: bool,
    /// For operations that support retries: the core applies a key at most once per project and
    /// answers a repeat with the first result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<IdempotencyKey>,
}

/// The result of one operation (spec §13.3, §23).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OperationResult {
    /// Envelope format version: `1`, or `2` when an error's code is `cancelled`, which version 1
    /// doesn't have (decision 0017 rule 3).
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub envelope_version: u32,
    /// The operation that ran.
    pub operation: Operation,
    /// How it ended.
    pub status: Status,
    /// Whether this was a dry run, in which case nothing was applied.
    #[serde(default)]
    pub dry_run: bool,
    /// The revision the operation started from, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision_before: Option<Revision>,
    /// The new revision, present only when the destination acknowledged the change (spec §23)
    /// and no change is `unknown` (spec §13.6: until a readback, the last revision known for
    /// sure is `revision_before`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision_after: Option<Revision>,
    /// How the changes were confirmed.
    #[serde(default)]
    pub acknowledgement: Acknowledgement,
    /// Every change planned or made. In a partial or failed real run, the `planned` ones are the
    /// ones that didn't happen and the `unknown` ones may or may not have happened.
    #[serde(default)]
    pub changes: Vec<Change>,
    /// The operation's own output, described by its own schema, when it returns data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    /// Things the agent should know that didn't stop the operation.
    #[serde(default)]
    pub warnings: Vec<Warning>,
    /// Evidence records this operation produced (spec §24). No duplicates.
    #[serde(default)]
    #[schemars(extend("uniqueItems" = true))]
    pub evidence_ids: Vec<EvidenceId>,
    /// What went wrong, if anything.
    #[serde(default)]
    pub errors: Vec<OperationError>,
}

/// Which operation, at which version.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    /// The operation's name, such as `sync.status`.
    pub name: OperationName,
    /// The version of the operation's input and output.
    pub version: OperationVersion,
}

/// A resource, named by its stable ID within a domain rather than by a display name (spec §23).
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct ResourceRef {
    /// The domain the ID lives in, such as `file` or `studio_instance`.
    pub kind: ResourceKind,
    /// The resource's stable ID within that domain.
    pub id: ResourceId,
}

/// How an operation ended (0005 rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// `succeeded`: everything asked for was done, with no errors.
    Succeeded,
    /// `partially_applied`: some changes were applied and then something failed; `changes`
    /// says which happened.
    PartiallyApplied,
    /// `failed`: nothing is known to have been applied. A change the daemon can't account
    /// for is reported `unknown`.
    Failed,
}

/// How the destination confirmed the changes (spec §23).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Acknowledgement {
    /// `none`: not confirmed.
    #[default]
    None,
    /// `destination`: the destination confirmed it received the write.
    Destination,
    /// `readback`: an independent read of the destination confirmed the state.
    Readback,
}

/// One change an operation planned or made.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Change {
    /// The resource changed.
    pub resource: ResourceRef,
    /// What kind of change.
    pub kind: ChangeKind,
    /// How far the change got.
    pub state: ChangeState,
    /// The evidence records made for this change (decision 0012 rule 6). Each is also listed on
    /// the result's `evidence_ids` (R13).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_ids: Vec<EvidenceId>,
}

/// What kind of change was made to a resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// `created`: the resource was created.
    Created,
    /// `modified`: the resource's content or properties changed.
    Modified,
    /// `deleted`: the resource was deleted.
    Deleted,
    /// `moved`: the resource moved or was renamed, keeping its ID.
    Moved,
}

/// How far a change got: one of spec §23's stages, in order `planned`, `written`, `synced`,
/// `integrated`, `verified`, or `unknown` when the daemon can't tell.
///
/// The type deliberately has no ordering: `unknown` is not a step on that ladder, so code can't
/// compare it as applied by accident; ask `is_applied()` instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeState {
    /// `planned`: not applied; planned in a dry run, or not reached in a failed or partial run.
    Planned,
    /// `written`: reached its first destination, such as a file on disk.
    Written,
    /// `synced`: the destination it must reach, such as Studio, received it.
    Synced,
    /// `integrated`: connected to the things that use it.
    Integrated,
    /// `verified`: an independent read or test confirmed it.
    Verified,
    /// `unknown`: the daemon can't tell whether the change reached the destination, for example
    /// after a `timeout` or `not_connected` partway through the operation (spec §13.6). The agent
    /// must read back the actual state before retrying or building on it. Never applied, never
    /// in a dry run or a `succeeded` result, and never with a `revision_after` (0005 R4, R12).
    Unknown,
}

impl ChangeState {
    /// Whether the change is known to be applied: `written`, `synced`, `integrated` or
    /// `verified`. `planned` and `unknown` are not.
    pub fn is_applied(self) -> bool {
        match self {
            ChangeState::Written
            | ChangeState::Synced
            | ChangeState::Integrated
            | ChangeState::Verified => true,
            ChangeState::Planned | ChangeState::Unknown => false,
        }
    }
}

/// Something the agent should know that didn't stop the operation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    /// What happened, for people.
    pub message: String,
    /// The resource it concerns, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<ResourceRef>,
}

/// A structured error (0005 rule 5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OperationError {
    /// What kind of error, for programs.
    pub code: ErrorCode,
    /// What happened, for people.
    pub message: String,
    /// The resource it concerns, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<ResourceRef>,
    /// Anything more the operation adds, as JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    /// Whether sending the same request again might succeed.
    #[serde(default)]
    pub retriable: bool,
}

/// What kind of error (0005 rule 5). Partial failure is not a code: it is status
/// `partially_applied` plus an error saying what stopped it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// `capability_unavailable`: the destination can't do this, for example a missing tool or
    /// an older Studio build (§23).
    CapabilityUnavailable,
    /// `permission_denied`: the session, the project settings or the destination refused (§23).
    PermissionDenied,
    /// `not_connected`: the destination isn't reachable (§23). If the connection dropped
    /// partway, a change that may or may not have landed is `unknown`.
    NotConnected,
    /// `stale_revision`: `expected_revision` didn't match: a conflict, and the mutation stopped;
    /// `changes` says what landed before it was found
    /// (§13.6, §23).
    StaleRevision,
    /// `invalid_request`: the envelope or the operation's input is malformed (§13.6).
    InvalidRequest,
    /// `unknown_operation`: no operation has this name.
    UnknownOperation,
    /// `unsupported_version`: the operation or envelope version isn't supported.
    UnsupportedVersion,
    /// `path_outside_project`: a path resolves outside the project's configured roots (§13.6).
    PathOutsideProject,
    /// `approval_required`: the action needs a person's separate approval, such as an upload or
    /// publish (§13.6).
    ApprovalRequired,
    /// `timeout`: the operation ran out of time; `changes` says what happened, and a change
    /// that may or may not have landed is `unknown` (§13.6).
    Timeout,
    /// `internal`: a bug or unexpected failure inside BetterStudio.
    Internal,
    /// `cancelled`: a tool's run was stopped before it finished, because its client asked or the
    /// daemon was stopping. Only in a result whose `envelope_version` is 2 (decision 0017).
    Cancelled,
}

/// `{}`: the default request input.
fn empty_object() -> Value {
    Value::Object(serde_json::Map::new())
}
