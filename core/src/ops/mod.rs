//! The built-in operations (decision 0006 rule 9): 1.2's `daemon.status`, `project.info` and
//! `daemon.shutdown`, and 1.3's `studio.*` operations in [`studio`] (decision 0007 rule 12).

pub mod studio;

use betterstudio_protocol::{
    AccessLevel, DurationClass, ENVELOPE_VERSION, OperationError, ProjectId, SessionId, SideEffects,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::paths::display_path;
use crate::registry::{Caller, Context, Handler, OperationInfo, Outcome, Registry};
use crate::state::DAEMON_VERSION;

/// Adds the built-in operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(DaemonStatus);
    registry.add(ProjectInfo);
    registry.add(DaemonShutdown);
    studio::register(registry);
}

/// The input of an operation that takes none: `{}`, refusing any field.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoInput {}

/// `daemon.status`: the daemon's version and how busy it is.
#[derive(Debug, Clone, Copy)]
pub struct DaemonStatus;

/// What `daemon.status` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StatusOutput {
    /// The daemon's version.
    pub daemon_version: String,
    /// The envelope version it reads and writes.
    pub envelope_version: u32,
    /// How many sessions are open, for every project.
    pub sessions: usize,
    /// Seconds since the daemon started.
    pub uptime_seconds: u64,
}

impl Handler for DaemonStatus {
    type Input = NoInput;
    type Output = StatusOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "daemon.status",
            version: 1,
            description: "Reports the daemon's version, open session count and uptime.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "None: reads in-memory state.",
            needs_editor: false,
        }
    }

    fn run(&self, ctx: &Context<'_>, _: NoInput) -> Result<Outcome<StatusOutput>, OperationError> {
        Ok(Outcome::output(StatusOutput {
            daemon_version: DAEMON_VERSION.to_string(),
            envelope_version: ENVELOPE_VERSION,
            sessions: ctx.daemon().sessions().len(),
            uptime_seconds: ctx.daemon().started().elapsed().as_secs(),
        }))
    }
}

/// `project.info`: the session's project and what the session may do in it.
#[derive(Debug, Clone, Copy)]
pub struct ProjectInfo;

/// What `project.info` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ProjectInfoOutput {
    /// The project's ID.
    pub project: ProjectId,
    /// The project's roots, project folder first, with links resolved.
    pub roots: Vec<String>,
    /// The session asking.
    pub session: SessionId,
    /// The session's granted access.
    pub access: AccessLevel,
    /// The highest access the project allows.
    pub max_access: AccessLevel,
}

impl Handler for ProjectInfo {
    type Input = NoInput;
    type Output = ProjectInfoOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "project.info",
            version: 1,
            description: "Reports the session's project ID, its roots and the session's access.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "None: reads in-memory state.",
            needs_editor: false,
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        _: NoInput,
    ) -> Result<Outcome<ProjectInfoOutput>, OperationError> {
        let session = ctx.project_session()?;
        let project = session.project();
        Ok(Outcome::output(ProjectInfoOutput {
            project: session.project_id().clone(),
            roots: project.roots().folders().map(display_path).collect(),
            session: session.id().clone(),
            access: session.access(),
            max_access: project.max_access(),
        }))
    }
}

/// `daemon.shutdown`: asks the daemon to stop. It only sets the shutdown flag; the daemon's run
/// loop does the stopping (decision 0006 rule 5).
///
/// Who may (decision 0006 rules 5 and 8, Rik's decision of 2026-12-14): a control connection
/// always; a `read_write` project session only while it is the only session open on the
/// daemon, checked and latched atomically by [`DaemonState::shutdown_if_alone`]; otherwise
/// `permission_denied` saying other sessions are open. A `read_only` session is refused before
/// this runs. A dry run makes the same check and stops nothing.
///
/// [`DaemonState::shutdown_if_alone`]: crate::state::DaemonState::shutdown_if_alone
#[derive(Debug, Clone, Copy)]
pub struct DaemonShutdown;

/// What `daemon.shutdown` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ShutdownOutput {
    /// Whether the daemon will stop: `false` in a dry run.
    pub stopping: bool,
}

impl Handler for DaemonShutdown {
    type Input = NoInput;
    type Output = ShutdownOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "daemon.shutdown",
            version: 1,
            description: "Stops the daemon after in-flight requests finish, ending every session. \
                          A project session may stop it only when no other session is open.",
            side_effects: SideEffects::ChangesDaemon,
            duration: DurationClass::Instant,
            cost: "Ends every session of every project, for all of this user's agents.",
            needs_editor: false,
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        _: NoInput,
    ) -> Result<Outcome<ShutdownOutput>, OperationError> {
        let daemon = ctx.daemon();
        match (ctx.caller(), ctx.dry_run()) {
            (Caller::Control(_), true) => {}
            (Caller::Control(_), false) => daemon.shutdown().request(),
            (Caller::Session(session), true) => daemon.sessions().check_alone(session.id())?,
            (Caller::Session(session), false) => daemon.shutdown_if_alone(session.id())?,
        }
        Ok(Outcome::output(ShutdownOutput {
            stopping: !ctx.dry_run(),
        }))
    }
}
