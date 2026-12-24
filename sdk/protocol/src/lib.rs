//! BetterStudio operation envelope: the request and result types every part shares (spec §13.3,
//! decision 0005).
//!
//! - [`conflict`]: the conflict report every `stale_revision` error carries in its `details`,
//!   and how to read one (decision 0010 rules 1–5).
//! - [`channel`]: the daemon's channel: handshake frames, the frame format and cap, and where
//!   the daemon listens (decision 0006 rules 2 and 4).
//! - [`digest`]: the SHA-256 hex digest that revisions and long-value digests share
//!   (decisions 0009 rule 6, 0010 rule 6, 0011 rule 12).
//! - [`envelope`]: [`Request`], [`OperationResult`] and the types inside them.
//! - [`ids`]: typed identifiers that can't hold a malformed value (0005 rule 6).
//! - [`rules`]: the envelope rules the types alone can't enforce, and parsing that checks them
//!   (0005 rules 4 and 11).
//! - [`service`]: what the core daemon shares with clients and the project folder: the project
//!   identity file, access levels and operation descriptors (decision 0006).
//! - [`schema`]: the settings every published JSON Schema is generated with (0005 rule 9).
//!
//! The crate depends only on `serde`, `serde_json`, `schemars` and `sha2` (decision 0005 rule 1, as
//! amended by 0011 rule 12 for [`digest`]).

#![warn(missing_docs)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod channel;
pub mod conflict;
pub mod digest;
pub mod envelope;
pub mod evidence;
pub mod ids;
pub mod rules;
pub mod schema;
pub mod service;
pub mod text;
pub mod time;

pub use conflict::{
    ConflictReason, ConflictReport, NextInput, NextOperation, NextRead, PropertyConflict,
    ScriptConflict,
};
pub use envelope::{
    Acknowledgement, CANCELLED_ENVELOPE_VERSION, Change, ChangeKind, ChangeState, ENVELOPE_VERSION,
    ErrorCode, Operation, OperationError, OperationResult, Request, ResourceRef, Status, Warning,
};
pub use evidence::{
    EVIDENCE_FORMAT_VERSION, EvidenceCheck, EvidenceEnvironment, EvidenceKind, EvidenceRecord,
    EvidenceResult, StaleMark, StaleReason, Tested,
};
pub use ids::{
    EvidenceId, IdError, IdempotencyKey, OperationName, OperationVersion, ProjectId, ResourceId,
    ResourceKind, Revision, SessionId,
};
pub use rules::{EnvelopeError, RuleViolation};
pub use service::{
    AccessLevel, DurationClass, OperationDescriptor, OperationList, PROJECT_FILE_FORMAT_VERSION,
    ProjectFile, SKILLS_RUN, SKILLS_RUN_CHANGE, STUDIO_CHOICE_FILE, STUDIO_CHOICE_FORMAT_VERSION,
    SYNC_MAPPING_FILE, SYNC_MAPPING_FORMAT_VERSION, SideEffects, StudioChoice, SyncFile,
    SyncFolder, TOOL_ANSWER_BYTES, ToolFact, ToolFacts, ToolLimits,
};
