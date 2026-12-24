//! The built-in operations (decision 0006 rule 9): 1.2's `daemon.status`, `project.info` and
//! `daemon.shutdown`, 1.3's `studio.*` operations and 1.9's `studio.run_tests` in [`studio`]
//! (decision 0007 rule 12, decision 0013 rule 2), 1.4's `daemon.operations` and `sync.status` and
//! 1.6's `sync.check` and `sync.write_script` in [`sync`] (decision 0008 rule 11, decision 0009
//! rule 11), and 1.8's `evidence.list` and `evidence.inspect` in [`evidence`] (decision 0012 rules
//! 10 and 11). 2D's `knowledge.*` is in [`knowledge`], 2E's `asset.import` and `asset.check` are in
//! [`asset`] (decision 0018) and its `asset.import_by_hand` in [`by_hand`], and 2B's `skills.*` in
//! [`skills`] (decision 0019).

pub mod asset;
pub mod by_hand;
pub mod evidence;
pub mod knowledge;
pub mod skill_uses;
pub mod skills;
pub mod studio;
pub mod sync;

use betterstudio_protocol::{
    AccessLevel, DurationClass, ENVELOPE_VERSION, OperationError, OperationList, ProjectId,
    SessionId, SideEffects,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::paths::display_path;
use crate::registry::{Caller, Context, Handler, OperationInfo, Outcome, Registry};
use crate::session::ClientInfo;
use crate::state::DAEMON_VERSION;

/// Adds the built-in operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(DaemonStatus);
    registry.add(ProjectInfo);
    registry.add(DaemonShutdown);
    registry.add(DaemonOperations);
    studio::register(registry);
    sync::register(registry);
    evidence::register(registry);
    knowledge::register(registry);
    asset::register(registry);
    skills::register(registry);
    skill_uses::register(registry);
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
    /// Who opened each of them, sorted by name (decision 0013 rule 8). Only on a control
    /// connection, which `betterstudio daemon status` opens for a person: a name is the client's
    /// own text, so a session's agent isn't given the others'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clients: Option<Vec<ConnectedClient>>,
    /// Seconds since the daemon started.
    pub uptime_seconds: u64,
    /// The daemon's run (decision 0010 rule 17): the same as the `welcome`'s, and the `<run>`
    /// of every Studio revision this daemon issues. A new one after every restart.
    pub daemon_run: String,
}

/// One open session's client, as `daemon.status` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConnectedClient {
    /// What the client calls itself, such as `codex-mcp-client`. For people to read: it proves
    /// nothing, and allows nothing.
    pub name: String,
    /// The version it gave.
    pub version: String,
    /// The access its session was granted.
    pub access: AccessLevel,
}

impl Handler for DaemonStatus {
    type Input = NoInput;
    type Output = StatusOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "daemon.status",
            version: 1,
            description: "Reports the daemon's version, open session count, uptime and run; to a \
                          person (betterstudio daemon status), also which clients are connected.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "None: reads in-memory state.",
            needs_editor: false,
            deadline_seconds: Some(10),
        }
    }

    fn run(&self, ctx: &Context<'_>, _: NoInput) -> Result<Outcome<StatusOutput>, OperationError> {
        let open = ctx.daemon().sessions().clients();
        let sessions = open.len();
        let named = |(client, access): (ClientInfo, AccessLevel)| ConnectedClient {
            name: client.name,
            version: client.version,
            access,
        };
        let clients = matches!(ctx.caller(), Caller::Control(_))
            .then(|| open.into_iter().map(named).collect());
        Ok(Outcome::output(StatusOutput {
            daemon_version: DAEMON_VERSION.to_string(),
            envelope_version: ENVELOPE_VERSION,
            sessions,
            clients,
            uptime_seconds: ctx.daemon().started().elapsed().as_secs(),
            daemon_run: ctx.daemon().daemon_run().to_string(),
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
            deadline_seconds: Some(10),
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
            deadline_seconds: Some(15),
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

/// `daemon.operations`: every registered operation's descriptor, with its generated input and
/// output schemas, so both front doors build their lists from the daemon (decision 0006 rule 9,
/// decision 0008 rule 11). Allowed on a control connection and on any project session.
#[derive(Debug, Clone, Copy)]
pub struct DaemonOperations;

impl Handler for DaemonOperations {
    type Input = NoInput;
    type Output = OperationList;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "daemon.operations",
            version: 1,
            description: "Lists every operation this daemon offers, sorted by name then version, \
                          each with its description, side effects, required access, approval, \
                          duration class, cost, editor need and its input and output schemas.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "None: reads the operation registry.",
            needs_editor: false,
            deadline_seconds: Some(10),
        }
    }

    fn run(&self, ctx: &Context<'_>, _: NoInput) -> Result<Outcome<OperationList>, OperationError> {
        Ok(Outcome::output(OperationList {
            operations: ctx.registry().list(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use betterstudio_protocol::{ErrorCode, Operation, OperationResult, Status};
    use serde_json::{Value, json};

    use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
    use crate::registry::{Lookup, Registry};
    use crate::session::tests::{client, project};
    use crate::session::{ControlConnection, SessionTable};

    use super::*;

    /// Every built-in operation, as `daemon.operations` must list them.
    const BUILTIN: [&str; 32] = [
        "asset.check",
        "asset.import",
        "asset.import_by_hand",
        "daemon.operations",
        "daemon.shutdown",
        "daemon.status",
        "evidence.inspect",
        "evidence.list",
        "knowledge.check",
        "knowledge.lookup",
        "knowledge.read",
        "knowledge.search",
        "project.info",
        "skills.inspect",
        "skills.install",
        "skills.list",
        "skills.read",
        "skills.remove",
        "skills.report",
        "skills.rollback",
        "skills.run",
        "skills.run_change",
        "skills.update",
        "skills.use",
        "studio.probe",
        "studio.read",
        "studio.run_tests",
        "studio.set_properties",
        "sync.check",
        "sync.read_script",
        "sync.status",
        "sync.write_script",
    ];

    fn request(project: &Value, session: &Value, name: &str, input: Value) -> Vec<u8> {
        json!({
            "envelope_version": 1,
            "project": project,
            "session": session,
            "operation": { "name": name, "version": 1 },
            "input": input,
        })
        .to_string()
        .into_bytes()
    }

    fn listed(result: &OperationResult) -> OperationList {
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        serde_json::from_value(result.output.clone().unwrap()).unwrap()
    }

    #[test]
    fn daemon_operations_lists_the_registry_from_a_read_only_session_and_a_control_connection() {
        let (_dir, project) = project(AccessLevel::ReadOnly);
        let sessions = Arc::new(SessionTable::new());
        let session = sessions
            .open(project, AccessLevel::ReadOnly, vec![], client())
            .unwrap();
        let dispatcher = Dispatcher::new(Registry::builtin(), sessions, DEFAULT_IDEMPOTENCY_CAP);
        let expected = Registry::builtin().list();

        let from_session = dispatcher.handle(
            &session,
            &request(
                &json!(session.project_id()),
                &json!(session.id()),
                "daemon.operations",
                json!({}),
            ),
        );
        let control = ControlConnection::new(client());
        let from_control = dispatcher.handle_control(
            &control,
            &request(
                &json!("daemon"),
                &json!(control.id()),
                "daemon.operations",
                json!({}),
            ),
        );
        for result in [&from_session, &from_control] {
            let list = listed(result);
            let names: Vec<&str> = list.operations.iter().map(|d| d.name.as_str()).collect();
            assert_eq!(names, BUILTIN);
            // The registry's own descriptors, schemas included, unchanged.
            assert_eq!(list.operations, expected);
            for descriptor in &list.operations {
                assert!(descriptor.input_schema.is_object(), "{}", descriptor.name);
                assert!(descriptor.output_schema.is_object(), "{}", descriptor.name);
            }
        }
        assert_eq!(from_session.output, from_control.output);
    }

    #[test]
    fn only_a_test_run_changes_the_project_without_reporting_a_change() {
        let registry = Registry::builtin();
        let silent: Vec<String> = registry
            .list()
            .into_iter()
            .filter(|d| {
                let operation = Operation {
                    name: d.name.clone(),
                    version: d.version,
                };
                match registry.lookup(&operation) {
                    Lookup::Found(found) => !found.reports_changes(),
                    _ => unreachable!("a listed operation is registered"),
                }
            })
            .map(|d| d.name.to_string())
            .collect();
        assert_eq!(silent, ["studio.run_tests"]);
    }

    #[test]
    fn daemon_operations_refuses_input_fields() {
        let (_dir, project) = project(AccessLevel::ReadOnly);
        let sessions = Arc::new(SessionTable::new());
        let session = sessions
            .open(project, AccessLevel::ReadOnly, vec![], client())
            .unwrap();
        let dispatcher = Dispatcher::new(Registry::builtin(), sessions, DEFAULT_IDEMPOTENCY_CAP);
        let result = dispatcher.handle(
            &session,
            &request(
                &json!(session.project_id()),
                &json!(session.id()),
                "daemon.operations",
                json!({ "name": "project.info" }),
            ),
        );
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        assert_eq!(result.errors[0].code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn daemon_operations_describes_itself_as_a_free_read() {
        let descriptor = Registry::builtin()
            .list()
            .into_iter()
            .find(|d| d.name.as_str() == "daemon.operations")
            .unwrap();
        assert_eq!(descriptor.side_effects, SideEffects::ReadOnly);
        assert_eq!(descriptor.required_access, AccessLevel::ReadOnly);
        assert_eq!(descriptor.duration, DurationClass::Instant);
        assert!(!descriptor.needs_editor);
        assert!(!descriptor.needs_approval);
    }
}
