//! BetterStudio operation envelope: the request and result types every part shares (spec §13.3,
//! decision 0005).
//!
//! - [`envelope`]: [`Request`], [`OperationResult`] and the types inside them.
//! - [`ids`]: typed identifiers that can't hold a malformed value (0005 rule 6).

#![warn(missing_docs)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod envelope;
pub mod ids;

pub use envelope::{
    Acknowledgement, Change, ChangeKind, ChangeState, ENVELOPE_VERSION, ErrorCode, Operation,
    OperationError, OperationResult, Request, ResourceRef, Status, Warning,
};
pub use ids::{
    EvidenceId, IdError, IdempotencyKey, OperationName, OperationVersion, ProjectId, ResourceId,
    ResourceKind, Revision, SessionId,
};
