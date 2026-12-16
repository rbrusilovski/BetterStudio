//! `sync.status` (decision 0008 rules 10 and 11): what the daemon knows about a project's sync
//! today. Before roadmap 1.6 that is the Studio instances the adapter tracks, with their
//! revisions and baselines, and script sync as `not_available`. 1.6 fills in scripts here.
//!
//! It reads the adapter's memory only: it never starts Studio's MCP server, never calls Studio
//! and never reports anything as synced or verified (spec §23). The adapter tracks instances per
//! daemon, not per project (decision 0007 rules 8 and 9), so the list holds every instance any
//! session of this daemon read or wrote in that Studio.

use betterstudio_adapter_studio::read::instance_resource;
use betterstudio_adapter_studio::revisions::{InstanceKey, TrackedSummary};
use betterstudio_protocol::{
    DurationClass, OperationError, ProjectId, ResourceRef, Revision, SideEffects,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

pub mod check;
pub mod memory;
pub mod scripts;
pub mod write;

pub use check::{SyncCheck, SyncCheckInput, SyncCheckOutput};
pub use write::{SyncWriteScript, WriteScriptInput, WriteScriptOutput};

/// Why script sync isn't reported yet.
pub const SCRIPTS_NOT_AVAILABLE: &str = "script sync arrives in roadmap 1.6";

/// Adds the `sync.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(SyncStatus);
    registry.add(SyncCheck);
    registry.add(SyncWriteScript);
}

/// What `sync.status` takes.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncStatusInput {
    /// The Studio to report on, from `studio.probe`. Without it, every Studio's tracked
    /// instances are listed.
    #[serde(default)]
    pub studio_id: Option<String>,
}

/// What `sync.status` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SyncStatusOutput {
    /// The session's project.
    pub project: ProjectId,
    /// The Studio asked about, if one was named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_id: Option<String>,
    /// Every Studio instance the daemon's adapter tracks (for that Studio, if named) in this
    /// daemon run: read with `studio.read` or written by an acknowledged `studio.set_properties`,
    /// and not dropped since. Nothing is persisted, so the list is empty after a restart.
    pub instances: Vec<TrackedInstance>,
    /// Script sync, which roadmap 1.6 adds.
    pub scripts: ScriptSync,
}

/// One tracked Studio instance (decision 0007 rules 8 and 9).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TrackedInstance {
    /// The Studio it was read in.
    pub studio_id: String,
    /// The path it was read at.
    pub path: String,
    /// Its class.
    pub class_name: String,
    /// Its `uniqueId`, when Studio gave one; without it the instance can be read but not
    /// written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    /// The instance as a resource: kind `studio_instance`.
    pub resource: ResourceRef,
    /// Its current revision, from its last read or acknowledged write.
    pub revision: Revision,
    /// The names of the properties its baseline holds: those a write is checked against.
    pub baseline_properties: Vec<String>,
}

/// The state of script sync.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScriptSync {
    /// Whether it can be reported.
    pub state: ScriptSyncState,
    /// Why not, for people.
    pub reason: String,
}

/// Whether script sync can be reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScriptSyncState {
    /// `not_available`: nothing syncs scripts yet (roadmap 1.6).
    NotAvailable,
}

/// `sync.status`: a project's sync state as far as the daemon knows it.
#[derive(Debug, Clone, Copy)]
pub struct SyncStatus;

impl Handler for SyncStatus {
    type Input = SyncStatusInput;
    type Output = SyncStatusOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "sync.status",
            version: 1,
            description: "Reports what the daemon knows about this project's sync: every Studio \
                          instance its adapter tracks in this daemon run (for one Studio, or \
                          all), with its current revision and the properties its baseline holds, \
                          and script sync, which is not available until roadmap 1.6. Never \
                          reports anything as synced or verified.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "None: reads the daemon's memory; never starts or calls Studio.",
            needs_editor: false,
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SyncStatusInput,
    ) -> Result<Outcome<SyncStatusOutput>, OperationError> {
        let session = ctx.project_session()?;
        let tracked = ctx
            .daemon()
            .studio()
            .adapter()
            .revisions()
            .tracked(input.studio_id.as_deref());
        let instances = tracked
            .into_iter()
            .map(instance)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Outcome::output(SyncStatusOutput {
            project: session.project_id().clone(),
            studio_id: input.studio_id,
            instances,
            scripts: ScriptSync {
                state: ScriptSyncState::NotAvailable,
                reason: SCRIPTS_NOT_AVAILABLE.to_string(),
            },
        }))
    }
}

fn instance(t: TrackedSummary) -> Result<TrackedInstance, OperationError> {
    let resource = instance_resource(&t.studio_id, &t.key)?;
    let unique_id = match t.key {
        InstanceKey::UniqueId(id) => Some(id),
        InstanceKey::PathClass { .. } => None,
    };
    Ok(TrackedInstance {
        studio_id: t.studio_id,
        path: t.path,
        class_name: t.class,
        unique_id,
        resource,
        revision: t.revision,
        baseline_properties: t.baseline_properties,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use betterstudio_protocol::{AccessLevel, ErrorCode, Status};
    use serde_json::{Map, Value, json};

    use super::*;
    use crate::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
    use crate::ops::studio::StudioHost;
    use crate::session::tests::{client, project};
    use crate::session::{ControlConnection, Session, SessionTable};
    use crate::state::DaemonState;

    struct Harness {
        _dir: tempfile::TempDir,
        dispatcher: Dispatcher,
        session: Arc<Session>,
    }

    /// A dispatcher whose adapter can't launch anything (Studio unsupported), so a test that
    /// reached Studio would fail instead of starting a server.
    fn harness() -> Harness {
        let (dir, project) = project(AccessLevel::ReadOnly);
        let sessions = Arc::new(SessionTable::new());
        let session = sessions
            .open(project, AccessLevel::ReadOnly, vec![], client())
            .unwrap();
        let adapter = betterstudio_adapter_studio::StudioAdapter::new(
            betterstudio_adapter_studio::ConnectionConfig::new(
                betterstudio_adapter_studio::connection::launch::LaunchPlan::Unsupported,
            ),
        );
        let state = DaemonState::with_studio(sessions, StudioHost::new(adapter));
        Harness {
            _dir: dir,
            dispatcher: Dispatcher::with_state(Registry::builtin(), state, DEFAULT_IDEMPOTENCY_CAP),
            session,
        }
    }

    impl Harness {
        fn sync_status(&self, input: Value) -> Value {
            let request = json!({
                "envelope_version": 1,
                "project": self.session.project_id(),
                "session": self.session.id(),
                "operation": { "name": "sync.status", "version": 1 },
                "input": input,
            });
            let result = self
                .dispatcher
                .handle(&self.session, request.to_string().as_bytes());
            assert_eq!(result.status, Status::Succeeded, "{result:#?}");
            assert!(result.changes.is_empty());
            result.output.unwrap()
        }

        fn observe(&self, studio_id: &str, key: InstanceKey, path: &str) -> Revision {
            let props = Map::from_iter([("Transparency".to_string(), json!(0.0))]);
            self.dispatcher
                .state()
                .studio()
                .adapter()
                .revisions()
                .observe(studio_id, key, path, "Part", props)
                .revision
        }
    }

    #[test]
    fn sync_status_with_nothing_tracked_lists_nothing_and_scripts_not_available() {
        let h = harness();
        let output = h.sync_status(json!({}));
        assert_eq!(output["project"], json!(h.session.project_id()));
        assert_eq!(output["instances"], json!([]));
        assert!(output.get("studio_id").is_none());
        assert_eq!(
            output["scripts"],
            json!({ "state": "not_available", "reason": "script sync arrives in roadmap 1.6" })
        );
        assert_eq!(h.dispatcher.state().studio().adapter().server_starts(), 0);
    }

    #[test]
    fn sync_status_lists_tracked_instances_for_one_studio_or_all() {
        let h = harness();
        let a = h.observe("s1", InstanceKey::UniqueId("u1".into()), "Workspace.A");
        h.observe(
            "s1",
            InstanceKey::PathClass {
                path: "Workspace.B".into(),
                class: "Part".into(),
            },
            "Workspace.B",
        );
        h.observe("s2", InstanceKey::UniqueId("u9".into()), "Workspace.C");

        let one = h.sync_status(json!({ "studio_id": "s1" }));
        assert_eq!(one["studio_id"], "s1");
        assert_eq!(
            one["instances"][0],
            json!({
                "studio_id": "s1",
                "path": "Workspace.A",
                "class_name": "Part",
                "unique_id": "u1",
                "resource": { "kind": "studio_instance", "id": "s1:u1" },
                "revision": a.as_str(),
                "baseline_properties": ["Transparency"],
            })
        );
        assert!(one["instances"][1].get("unique_id").is_none());
        assert_eq!(one["instances"][1]["resource"]["id"], "s1:path=Workspace.B");
        assert_eq!(one["instances"].as_array().unwrap().len(), 2);

        let all = h.sync_status(json!({}));
        assert_eq!(all["instances"].as_array().unwrap().len(), 3);
        // Nothing in it claims a sync state (spec §23).
        let text = all.to_string();
        assert!(
            !text.contains("synced") && !text.contains("verified"),
            "{text}"
        );
        assert_eq!(h.dispatcher.state().studio().adapter().server_starts(), 0);
    }

    #[test]
    fn sync_status_needs_a_project_session_and_refuses_unknown_input() {
        let h = harness();
        let control = ControlConnection::new(client());
        let request = json!({
            "envelope_version": 1,
            "project": "daemon",
            "session": control.id(),
            "operation": { "name": "sync.status", "version": 1 },
        });
        let result = h
            .dispatcher
            .handle_control(&control, request.to_string().as_bytes());
        assert_eq!(result.status, Status::Failed);
        assert_eq!(result.errors[0].code, ErrorCode::PermissionDenied);

        let request = json!({
            "envelope_version": 1,
            "project": h.session.project_id(),
            "session": h.session.id(),
            "operation": { "name": "sync.status", "version": 1 },
            "input": { "studio": "s1" },
        });
        let result = h
            .dispatcher
            .handle(&h.session, request.to_string().as_bytes());
        assert_eq!(result.errors[0].code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn sync_status_describes_itself_as_a_free_read() {
        let descriptor = Registry::builtin()
            .list()
            .into_iter()
            .find(|d| d.name.as_str() == "sync.status")
            .unwrap();
        assert_eq!(descriptor.side_effects, SideEffects::ReadOnly);
        assert_eq!(descriptor.duration, DurationClass::Instant);
        assert!(!descriptor.needs_editor);
    }
}
