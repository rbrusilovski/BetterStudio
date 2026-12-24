//! Installs skills into a project, updates them and rolls them back (roadmap 2B, [decision 0019](../../../docs/decisions/0019-skill-package-and-lock.md)).
//!
//! The project's lock file, `betterstudio.lock.json`, names each skill's exact version and
//! checksum. This crate changes that file, keeps a copy of each package in `.betterstudio/skills/`,
//! and is the only way to a skill's text: [`Store::open`] gives the very bytes it checked, or a
//! refusal that says what to do.
//!
//! **Three things make a copy trusted, each time it is read:** the lock file names its checksum,
//! its files give that checksum, and either BetterStudio carries that same package ([`Shelf`]) or
//! a person approved it on this computer ([`Approvals`]). What the lock file says about where a
//! skill came from is never a reason.
//!
//! **A change is safe to stop anywhere.** Copies are written first, under names nothing reads, and
//! the lock file is replaced last, in one step. What a stopped change leaves is a copy nobody names.
//!
//! **A project's own changes to a skill** are in a file of the project that this crate only reads.
//! A change that they don't fit is refused.
//!
//! Until a package is trusted, none of its text gets out of this crate: only its ID, version and
//! checksum (0019 rule 6), and the paths of files that changed, as `betterstudio-skill-package`
//! gives them.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

mod approvals;
mod computer;
mod copies;
mod files;
mod fit;
mod index;
mod moves;
mod plan;
mod problem;
mod shelf;
mod store;
mod uses;

pub use approvals::Approvals;
pub use computer::{Computer, Offer, ToolChoice};
#[cfg(feature = "test-support")]
pub use files::test_steps;
pub use fit::INSTRUCTION_TOKENS;
pub use index::{AGENTS_FILE, INDEX_UNCONFIRMED, Indexed};
pub use shelf::Shelf;
#[cfg(feature = "test-support")]
pub use shelf::TEST_SKILLS_ENV;
pub use store::{Done, Opened, Skill, State, Store, UNCONFIRMED, What};
pub use uses::{AllowedTool, CalledTool, OTHER_TOKENS, Page, SentPage, UseReport};
