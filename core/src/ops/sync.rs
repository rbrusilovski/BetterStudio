//! The `sync.*` operations (decision 0008 rules 10 and 11, decision 0009 rule 11):
//!
//! - `sync.status` v2 (here): what the daemon knows about a project's sync: the Studio instances
//!   the adapter tracks, with their revisions and baselines, and script sync: the mapping, each
//!   mapped file's revision and Git state from disk, and the state a `sync.check` or
//!   `sync.write_script` of this daemon last saw it in. It never starts Studio's MCP server,
//!   never calls Studio, and shows no state no check or write in this daemon run saw (spec §23).
//!   It also lists the instances in doubt and the lost writes, with the daemon's run and start
//!   time, since those cover this daemon run only (decision 0010 rule 21), and counts the changes
//!   never confirmed, from the evidence store, which outlive a restart (`unknown_outcomes`,
//!   decision 0012 rule 12).
//!   The adapter tracks instances per daemon, not per project (decision 0007 rules 8 and 9), so
//!   the list holds every instance any session of this daemon read or wrote in that Studio.
//! - `sync.check` ([`check`]), `sync.read_script` ([`read`]) and `sync.write_script` ([`write`]),
//!   joining the filesystem and Studio adapters ([`scripts`]), with the daemon's memory of script
//!   states ([`memory`]).

use std::time::{Duration, SystemTime};

use betterstudio_adapter_filesystem::file_revision;
use betterstudio_adapter_studio::read::instance_resource;
use betterstudio_adapter_studio::revisions::{InstanceKey, LOST_CAP, Lost, TrackedSummary};
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{
    DurationClass, EvidenceId, OperationError, ProjectId, ResourceRef, Revision, SideEffects,
    Warning,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::project::Project;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

pub mod check;
pub mod memory;
pub mod read;
pub mod scripts;
pub mod write;

pub use check::{SyncCheck, SyncCheckInput, SyncCheckOutput};
pub use read::{ReadScriptInput, ReadScriptOutput, SyncReadScript};
pub use write::{SyncWriteScript, WriteScriptInput, WriteScriptOutput};

use scripts::{GitAnswer, GitStateName, Loaded, MAX_FILES, MappingNote, ToolName};

/// How far back `sync.status` counts changes never confirmed (decision 0012 rule 12).
pub const UNKNOWN_OUTCOMES_DAYS: u64 = 7;
/// How many of their IDs it lists, newest first.
pub const UNKNOWN_OUTCOMES_NEWEST: usize = 5;

/// Adds the `sync.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(SyncStatus);
    registry.add(SyncCheck);
    registry.add(SyncReadScript);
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
    /// Script sync: the mapping, each mapped file's revision and Git state, and the last state
    /// this daemon saw it in.
    pub scripts: ScriptSync,
    /// The daemon's run (decision 0010 rule 17). `in_doubt` and `lost` cover this run only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daemon_run: Option<String>,
    /// When this daemon run started (RFC 3339, UTC): `in_doubt` and `lost` cover only what
    /// happened since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daemon_started: Option<String>,
    /// Tracked instances (for that Studio, if named) whose last write has an unknown outcome
    /// that no read has settled (decision 0010 rules 9 and 21): no write to one goes ahead until
    /// a `studio.read` of it settles what happened. Empty after a restart: this run only.
    #[serde(default)]
    pub in_doubt: Vec<InDoubtInstance>,
    /// Writes whose outcome stayed unknown in a Studio that went away (or an instance that was
    /// replaced) before a read settled them (decision 0010 rules 11 and 21), oldest first, at
    /// most 100. Nobody can tell whether they landed; a person checks the place. Empty after a
    /// restart: this run only.
    #[serde(default)]
    pub lost: Vec<LostWrite>,
    /// Changes never confirmed, which outlive a restart (decision 0012 rule 12): from the
    /// evidence store, the unmarked records of the last 7 days whose change's outcome is
    /// `unknown`, a write cut off by the daemon stopping included. `evidence.list` with result
    /// `inconclusive` shows them. Left out, with a warning, when the count would be incomplete:
    /// the store can't be read, it holds a record this version can't read, or a change an earlier
    /// daemon run never confirmed couldn't become a record. A count of 0 never hides one an
    /// earlier run left.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unknown_outcomes: Option<UnknownOutcomes>,
}

/// Changes whose outcome was never confirmed (decision 0012 rule 12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct UnknownOutcomes {
    /// How many: unmarked records of the last 7 days whose change is `unknown`. A later change
    /// to what one names marks it, and then it isn't counted.
    pub count: u64,
    /// The newest 5 of their evidence IDs, newest first.
    pub newest: Vec<EvidenceId>,
}

/// An instance in doubt (decision 0010 rule 21).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InDoubtInstance {
    /// Its Studio.
    pub studio_id: String,
    /// Its path.
    pub path: String,
    /// Its `uniqueId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_id: Option<String>,
    /// How BetterStudio names it.
    pub resource: ResourceRef,
    /// The revision kept for it: the latest known one (spec §13.6).
    pub revision: Revision,
    /// The properties the cut-off write sent that no read has settled yet.
    pub properties: Vec<String>,
    /// When the write was cut off (RFC 3339, UTC).
    pub since: String,
    /// The error that made its outcome unknown (`timeout`, `not_connected`, …), without details.
    pub error: OperationError,
}

/// A lost write (decision 0010 rules 11 and 21).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LostWrite {
    /// The Studio it was sent to.
    pub studio_id: String,
    /// The path it was sent to.
    pub path: String,
    /// The instance's `uniqueId`.
    pub unique_id: String,
    /// How BetterStudio named the instance.
    pub resource: ResourceRef,
    /// The properties whose outcome nobody knows.
    pub properties: Vec<String>,
    /// When the write was cut off (RFC 3339, UTC).
    pub since: String,
    /// `studio_gone` (the Studio that had it went away: a closed or reopened place, or its MCP
    /// server turned off) or `instance_replaced` (a read found another instance at the path).
    pub reason: String,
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

/// Script sync, as far as the daemon knows it without calling Studio.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScriptSync {
    /// `available` when the project has a sync tool; `not_available` otherwise.
    pub state: ScriptSyncState,
    /// Why it isn't available: `no_sync_tool`, or the mapping file's problem.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The sync tool: `rojo` or `script_sync`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolName>,
    /// The file the mapping came from, relative to the project folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapping_source: Option<String>,
    /// What the mapping couldn't use; the rest still works.
    pub warnings: Vec<MappingNote>,
    /// The repository's `HEAD` commit, when Git answered and has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_head: Option<String>,
    /// Every mapped script file, sorted by path, at most 500.
    pub files: Vec<ScriptFile>,
}

/// One mapped script file, from disk and the daemon's memory.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScriptFile {
    /// Relative to the project folder, with `/`.
    pub path: String,
    /// The Studio script it maps to, as a dot path.
    pub studio_path: String,
    /// The class its name implies.
    pub class_name: String,
    /// The `RunContext` its name implies, where the tool's naming gives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_context: Option<String>,
    /// The file's revision now; absent when the file doesn't exist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<Revision>,
    /// What Git says about the file.
    pub git_state: GitStateName,
    /// The state a `sync.check` or `sync.write_script` of this daemon last saw, shown only while
    /// the file is still at the revision it was seen at. Absent when nothing in this daemon run
    /// looked, or the file changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_state: Option<FileStateName>,
    /// That state's reason, when it had one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_reason: Option<String>,
    /// When the file was last checked or written, as an RFC 3339 UTC time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_checked: Option<String>,
    /// `true` when the file has changed since it was last seen, so its old state isn't shown:
    /// run `sync.check`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_since_last_check: Option<bool>,
}

/// A remembered state's name, as `sync.check` or `sync.write_script` reported it (`written`,
/// `synced`, `integrated`, `studio_differs`, `missing_in_studio`, `unmapped`, `not_checked`).
pub type FileStateName = String;

/// Whether script sync can be reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScriptSyncState {
    /// `available`: the project has a sync tool, and its mapped files are listed.
    Available,
    /// `not_available`: no sync tool, or its mapping couldn't be read (`reason` says which).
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
            version: 2,
            description: "Reports what the daemon knows about this project's sync without \
                          asking Studio: every Studio instance its adapter tracks in this daemon \
                          run (for one Studio, or all), with its current revision and the \
                          properties its baseline holds; and script sync: the sync tool, each \
                          mapped script file's revision and Git state, and the state a sync.check \
                          or sync.write_script in this daemon run last saw it in, while the file \
                          is unchanged since. Also lists the instances in doubt (a write whose \
                          outcome is unknown, until a studio.read settles it) and the lost writes \
                          (in doubt in a Studio that went away), for this daemon run only, and \
                          counts changes never confirmed (unknown_outcomes). \
                          Never reports a state nothing in this run saw, and never anything as \
                          verified; run sync.check for Studio's current state.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads the daemon's memory, the mapping and the mapped files from disk, and \
                   runs one git status; reads .betterstudio/evidence.db and may add records to it; \
                   never starts or calls Studio.",
            needs_editor: false,
            deadline_seconds: Some(10),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SyncStatusInput,
    ) -> Result<Outcome<SyncStatusOutput>, OperationError> {
        let session = ctx.project_session()?;
        // One look at the adapter's memory: never a call to Studio (0008 rule 10).
        let (tracked, lost, lost_dropped) = {
            let revisions = ctx.daemon().studio().adapter().revisions();
            let wanted = input.studio_id.as_deref();
            let lost: Vec<Lost> = revisions
                .lost()
                .filter(|l| wanted.is_none_or(|id| l.studio_id == id))
                .cloned()
                .collect();
            (revisions.tracked(wanted), lost, revisions.lost_dropped())
        };
        let imports = ctx.daemon().studio().adapter();
        let imports = imports.imports_in_doubt(input.studio_id.as_deref());
        let in_doubt = tracked
            .iter()
            .filter_map(in_doubt_instance)
            .collect::<Result<Vec<_>, _>>()?;
        let lost = lost
            .into_iter()
            .map(lost_write)
            .collect::<Result<Vec<_>, _>>()?;
        let instances = tracked
            .into_iter()
            .map(instance)
            .collect::<Result<Vec<_>, _>>()?;
        let (scripts, mut warnings) = script_sync(ctx)?;
        let (unknown_outcomes, warning) = unknown_outcomes(ctx, session.project());
        warnings.extend(warning);
        if imports > 0 {
            warnings.push(Warning {
                message: format!(
                    "{imports} asset.import run(s) were cut off while adding a model, and whether \
                     it is in the place isn't known: run asset.check with the same input"
                ),
                resource: None,
            });
        }
        if lost_dropped > 0 {
            warnings.push(Warning {
                message: format!(
                    "{lost_dropped} older lost write(s) were dropped from the lost list, which \
                     keeps the newest {LOST_CAP}: their outcome is unknown too"
                ),
                resource: None,
            });
        }
        let mut outcome = Outcome::output(SyncStatusOutput {
            project: session.project_id().clone(),
            studio_id: input.studio_id,
            instances,
            scripts,
            daemon_run: Some(ctx.daemon().daemon_run().to_string()),
            daemon_started: Some(rfc3339(ctx.daemon().started_at())),
            in_doubt,
            lost,
            unknown_outcomes,
        });
        outcome.warnings = warnings;
        Ok(outcome)
    }
}

/// The changes never confirmed in `project`'s evidence store (decision 0012 rule 12), once the
/// running notes another daemon run left are records too. `None` and a warning when some of them
/// aren't, or the store or one of its records can't be read: a count known to be incomplete could
/// say 0 while an unknown change sits in the file. The warning names `.betterstudio/evidence.db`,
/// never an absolute path.
fn unknown_outcomes(
    ctx: &Context<'_>,
    project: &Project,
) -> (Option<UnknownOutcomes>, Option<Warning>) {
    let left_out = |why: String| {
        let message = format!("{why} So unknown_outcomes is left out.");
        (
            None,
            Some(Warning {
                message,
                resource: None,
            }),
        )
    };
    if let Err(unsettled) = crate::evidence::settle_cut_off(ctx.daemon(), project) {
        return left_out(unsettled.to_string());
    }
    let window = Duration::from_secs(UNKNOWN_OUTCOMES_DAYS * 24 * 60 * 60);
    let since = rfc3339(
        SystemTime::now()
            .checked_sub(window)
            .unwrap_or(SystemTime::UNIX_EPOCH),
    );
    match ctx
        .daemon()
        .evidence(project)
        .unknown_outcomes(&since, UNKNOWN_OUTCOMES_NEWEST)
    {
        Ok(found) => match crate::evidence::unreadable_records(found.unreadable) {
            Some(why) => left_out(why),
            None => (
                Some(UnknownOutcomes {
                    count: found.count,
                    newest: found.newest,
                }),
                None,
            ),
        },
        Err(err) => left_out(format!("The evidence store couldn't be read ({err}).")),
    }
}

/// The scripts section of `sync.status`: from disk and memory, never from Studio.
fn script_sync(ctx: &Context<'_>) -> Result<(ScriptSync, Vec<Warning>), OperationError> {
    let session = ctx.project_session()?;
    let project = session.project();
    let loaded = Loaded::load(project.roots());
    let mut warnings = Vec::new();
    let Some(mapping) = loaded.mapping.as_ref().filter(|m| m.tool().is_some()) else {
        let reason = match &loaded.error {
            Some(err) => scripts::details_str(err, "reason")
                .unwrap_or("mapping_unreadable")
                .to_string(),
            None => "no_sync_tool".to_string(),
        };
        warnings.extend(loaded.warning());
        return Ok((
            ScriptSync {
                state: ScriptSyncState::NotAvailable,
                reason: Some(reason),
                tool: None,
                mapping_source: loaded.source(),
                warnings: loaded.notes(),
                git_head: None,
                files: Vec::new(),
            },
            warnings,
        ));
    };
    let mut mapped: Vec<_> = mapping
        .mapped_files()
        .filter(|(path, _)| ctx.resolve_path(path).is_ok())
        .collect();
    if mapped.len() > MAX_FILES {
        warnings.push(Warning {
            message: format!(
                "{} mapped script files; only the first {MAX_FILES} by path are listed",
                mapped.len()
            ),
            resource: None,
        });
        mapped.truncate(MAX_FILES);
    }
    let paths: Vec<String> = mapped.iter().map(|(p, _)| p.to_string()).collect();
    let git = GitAnswer::ask(ctx.daemon().studio(), project.folder(), &paths);
    warnings.extend(git.warning());
    let memory = ctx.daemon().scripts();
    let files = mapped
        .into_iter()
        .map(|(path, script)| {
            let bytes = scripts::read_relative(project.roots(), path).ok().flatten();
            let revision = bytes.as_deref().map(file_revision);
            let seen = memory.last_seen(session.project_id(), path);
            let current = seen.as_ref().filter(|s| s.revision == revision);
            ScriptFile {
                path: path.to_string(),
                studio_path: script.studio_path.clone(),
                class_name: script.class.as_str().to_string(),
                run_context: script.run_context.map(|rc| rc.as_str().to_string()),
                git_state: if bytes.is_some() {
                    git.state(path)
                } else {
                    GitStateName::NotAvailable
                },
                revision,
                last_state: current.map(|s| s.state.clone()),
                last_reason: current.and_then(|s| s.reason.clone()),
                last_checked: seen.as_ref().map(|s| memory::rfc3339(s.at)),
                changed_since_last_check: (seen.is_some() && current.is_none()).then_some(true),
            }
        })
        .collect();
    Ok((
        ScriptSync {
            state: ScriptSyncState::Available,
            reason: None,
            tool: Some(loaded.tool()),
            mapping_source: loaded.source(),
            warnings: loaded.notes(),
            git_head: git.head.clone(),
            files,
        },
        warnings,
    ))
}

/// `t`'s in-doubt entry, if a write to it is in doubt.
fn in_doubt_instance(t: &TrackedSummary) -> Option<Result<InDoubtInstance, OperationError>> {
    let record = t.in_doubt.as_ref()?;
    Some(instance_resource(&t.studio_id, &t.key).map(|resource| {
        InDoubtInstance {
            studio_id: t.studio_id.clone(),
            path: t.path.clone(),
            unique_id: match &t.key {
                InstanceKey::UniqueId(id) => Some(id.clone()),
                InstanceKey::PathClass { .. } => None,
            },
            resource,
            revision: t.revision.clone(),
            properties: record
                .properties
                .iter()
                .map(|p| p.property.clone())
                .collect(),
            since: rfc3339(record.since),
            error: OperationError {
                details: None,
                ..record.error.clone()
            },
        }
    }))
}

/// A lost entry as `sync.status` lists it.
fn lost_write(l: Lost) -> Result<LostWrite, OperationError> {
    let resource = instance_resource(&l.studio_id, &InstanceKey::UniqueId(l.unique_id.clone()))?;
    Ok(LostWrite {
        resource,
        properties: l
            .record
            .properties
            .iter()
            .map(|p| p.property.clone())
            .collect(),
        since: rfc3339(l.record.since),
        reason: l.reason.name().to_string(),
        studio_id: l.studio_id,
        path: l.path,
        unique_id: l.unique_id,
    })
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
                "operation": { "name": "sync.status", "version": 2 },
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
            json!({
                "state": "not_available",
                "reason": "no_sync_tool",
                "warnings": [],
                "files": [],
            })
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
            "operation": { "name": "sync.status", "version": 2 },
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
            "operation": { "name": "sync.status", "version": 2 },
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
