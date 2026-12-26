//! A daemon's dispatcher in this process, over the built-in operations, with the fake Studio MCP
//! server as its Studio: for tests that need the adapter's timings or a deadline shortened
//! (`deadline.rs`, `conflict_reconnect.rs`). Requests go through [`Dispatcher::handle`] exactly
//! as the channel sends them; every result is checked with `validate()`. Moved from
//! `deadline.rs` (Phase 4.4) and given options for the 1.7 gate suite. Roadmap 1.8 added a person's
//! edit to the fake's world file ([`Harness::edit_world`]), a daemon restart on the same project
//! ([`Harness::stop`], [`Options::project`]) and the fixture's door script ([`Options::door`]).
//! The helpers after [`Harness`] are the ones several test files use.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
use betterstudio_core::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher, last_handler};
use betterstudio_core::ops::studio::StudioHost;
use betterstudio_core::project::Project;
use betterstudio_core::registry::Registry;
use betterstudio_core::session::{ClientInfo, Session, SessionTable};
use betterstudio_core::state::DaemonState;
use betterstudio_protocol::{
    AccessLevel, EvidenceId, OperationDescriptor, OperationResult, ResourceRef, Revision,
    SideEffects, Status,
};
use betterstudio_verification::{EvidenceStore, Stored};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

use super::{FakeLog, all_fakes_gone, project_dir};

/// The fake's one Studio and the fixture part tests read and write.
pub const STUDIO: &str = "<studio-id-1>";
pub const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
/// The fixture's ModuleScript, as Script Sync writes it, and its Studio path.
pub const SCRIPT: &str = "scripts/ServerScriptService/FixtureDoorLogic.luau";
pub const SCRIPT_STUDIO: &str = "ServerScriptService.FixtureDoorLogic";
/// The fixture's door Script (run context `Legacy`), as Script Sync writes it, its Studio path,
/// and the text [`Options::door`] gives it.
pub const DOOR: &str = "scripts/ServerScriptService/FixtureDoor.legacy.luau";
pub const DOOR_STUDIO: &str = "ServerScriptService.FixtureDoor";
pub const DOOR_SOURCE: &str = "local door = script.Parent\nprint(door)\n";

/// The time an answer may take past its deadline: building it once the last call ended.
pub const SLACK: Duration = Duration::from_secs(1);
/// The time an operation that changes the project may take past its deadline in all, with the
/// dispatcher's own use of the evidence store before and after its handler: what the front doors
/// wait beyond the deadline (decisions 0010 rule 18 and 0012 rule 8).
pub const FRONT_DOOR_MARGIN: Duration = Duration::from_secs(10);

/// How to build a [`Harness`].
pub struct Options<'a> {
    /// The fake's scenario (`--scenario`).
    pub scenario: &'a str,
    /// Deadlines replacing the descriptors' (`Dispatcher::with_deadline`).
    pub deadlines: &'a [(&'a str, Duration)],
    /// The script file's first text. With `sync`, the fixture's own source.
    pub script: &'a str,
    /// Turn on the fake's sync tool for [`SCRIPT`] (`--sync`), as Script Sync would.
    pub sync: bool,
    /// Give the fake a world file (`--state`), so a new fake process after a kill or an exit
    /// sees the same values and `uniqueId`s, and the 1.7 restart scenarios count processes.
    pub world: bool,
    /// Changes to the adapter's connection settings after the defaults below.
    pub configure: fn(&mut ConnectionConfig),
    /// With `sync`, also map [`DOOR_STUDIO`] to [`DOOR`] in the fake's sync tool, the file
    /// holding [`DOOR_SOURCE`].
    pub door: bool,
    /// The project folder of an earlier harness ([`Harness::stop`]), used as it is instead of a
    /// new one: the same project, files and evidence after a daemon restart.
    pub project: Option<TempDir>,
    /// The operations.
    pub registry: Registry,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            scenario: "normal",
            deadlines: &[],
            script: "return {}\n",
            sync: false,
            world: false,
            configure: |_| {},
            door: false,
            project: None,
            registry: Registry::builtin(),
        }
    }
}

/// The fixture `FixtureDoorLogic` source, the same as the fake Studio's.
pub const LOGIC_SOURCE: &str = "--!strict\nlocal Logic = {}\nLogic.Speed = 1\nreturn Logic\n";

pub struct Harness {
    pub runtime: tokio::runtime::Runtime,
    pub project: TempDir,
    /// Holds the fake's world file and sync mapping.
    holder: TempDir,
    pub dispatcher: Dispatcher,
    pub session: Arc<Session>,
    pub log: FakeLog,
}

impl Harness {
    /// A dispatcher whose Studio is the fake in `scenario`, with the adapter's default caps
    /// (30 s per call) except a 1 s recovery budget and a 100 ms pause before a second
    /// readback, and `deadlines` replacing the descriptors'. The project maps
    /// `scripts/ServerScriptService` for Script Sync and holds [`SCRIPT`] as `return {}`.
    pub fn new(scenario: &str, deadlines: &[(&str, Duration)]) -> Self {
        Self::with(Options {
            scenario,
            deadlines,
            ..Options::default()
        })
    }

    /// A harness built as `options` says (see [`Harness::new`] for the defaults).
    pub fn with(options: Options<'_>) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let log = FakeLog::new();
        let holder = tempfile::tempdir().unwrap();
        let reused = options.project.is_some();
        let project = options
            .project
            .unwrap_or_else(|| project_dir(AccessLevel::ReadWrite));
        if !reused {
            std::fs::write(
                project.path().join(".betterstudio/sync.json"),
                json!({
                    "format_version": 1,
                    "tool": "script_sync",
                    "folders": [{ "dir": "scripts/ServerScriptService", "studio_path": "ServerScriptService" }]
                })
                .to_string(),
            )
            .unwrap();
            let file = project.path().join(SCRIPT);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let script = if options.sync {
                LOGIC_SOURCE
            } else {
                options.script
            };
            std::fs::write(&file, script).unwrap();
            if options.door {
                std::fs::write(project.path().join(DOOR), DOOR_SOURCE).unwrap();
            }
        }

        let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
        let mut args = vec![
            "--scenario".to_string(),
            options.scenario.to_string(),
            "--log".to_string(),
            log.path().to_string_lossy().into_owned(),
        ];
        if options.world {
            args.push("--state".into());
            args.push(path_arg(&holder.path().join("world.json")));
        }
        if options.sync {
            let mapping = holder.path().join("fake-sync.json");
            let mut scripts = vec![json!({ "studio_path": SCRIPT_STUDIO, "file": SCRIPT,
                                           "class_name": "ModuleScript" })];
            if options.door {
                scripts.push(json!({ "studio_path": DOOR_STUDIO, "file": DOOR,
                                     "class_name": "Script", "run_context": "Legacy" }));
            }
            std::fs::write(
                &mapping,
                json!({ "project": project.path(), "scripts": scripts }).to_string(),
            )
            .unwrap();
            args.push("--sync".into());
            args.push(path_arg(&mapping));
        }
        let mut config = ConnectionConfig::new(LaunchPlan::Command(
            LaunchCommand::program(fake).with_args(args),
        ));
        config.recovery_budget = Duration::from_secs(1);
        config.second_readback_after = Duration::from_millis(100);
        (options.configure)(&mut config);
        let host = {
            let _inside = runtime.enter();
            StudioHost::new(StudioAdapter::new(config))
        };
        let sessions = Arc::new(SessionTable::new());
        let session = open_session(&sessions, project.path());
        let state = DaemonState::with_studio(sessions, host);
        let mut dispatcher =
            Dispatcher::with_state(options.registry, state, DEFAULT_IDEMPOTENCY_CAP);
        for (name, deadline) in options.deadlines {
            dispatcher = dispatcher.with_deadline(name, *deadline);
        }
        Self {
            runtime,
            project,
            holder,
            dispatcher,
            session,
            log,
        }
    }

    /// Stops the adapter's running fake by its process handle, as a crash would
    /// (`test_support::kill_server`); the adapter starts the next one on its next call.
    pub fn kill_server(&self) {
        let adapter = self.dispatcher.state().studio().adapter();
        self.runtime
            .block_on(betterstudio_adapter_studio::test_support::kill_server(
                adapter,
            ));
    }

    /// Has every server that the adapter stops from now on run for `time` more, as one that is slow
    /// to exit does (`test_support::linger`).
    pub fn linger(&self, time: Duration) {
        use betterstudio_adapter_studio::test_support::{connection, linger};
        let adapter = self.dispatcher.state().studio().adapter();
        linger(connection(adapter), time);
    }

    /// Has the servers that [`Harness::linger`] keeps running go now.
    pub fn linger_no_more(&self) {
        use betterstudio_adapter_studio::test_support::{connection, linger_no_more};
        let adapter = self.dispatcher.state().studio().adapter();
        linger_no_more(connection(adapter));
    }

    /// A person's edit in Studio, made in the fake's world file (needs `world`): stops the
    /// running fake first ([`Harness::kill_server`]), so it can't save over the edit, then applies
    /// `edit` to the file's `world`, each path's list of `{class, unique_id, properties}`. The
    /// next fake loads it.
    pub fn edit_world(&self, edit: impl FnOnce(&mut Map<String, Value>)) {
        self.kill_server();
        let file = self.holder.path().join("world.json");
        let text = std::fs::read_to_string(&file).expect("a world file: build with `world`");
        let mut saved: Value = serde_json::from_str(&text).unwrap();
        edit(
            saved["world"]
                .as_object_mut()
                .expect("the world file's world"),
        );
        std::fs::write(&file, saved.to_string()).unwrap();
    }

    /// Runs `name` with `input` and returns its result (checked by `validate()`) and how long it
    /// took.
    pub fn run(&self, name: &str, input: Value) -> (OperationResult, Duration) {
        self.run_with(name, json!({ "input": input }))
    }

    /// Another agent's session on the same project (roadmap 1.10).
    pub fn another_session(&self) -> Arc<Session> {
        open_session(self.dispatcher.state().sessions(), self.project.path())
    }

    /// [`Harness::run`], with `extra` envelope fields (`input` among them).
    pub fn run_with(&self, name: &str, extra: Value) -> (OperationResult, Duration) {
        self.run_as(&self.session, name, extra)
    }

    /// [`Harness::run_with`] in `session`, as another agent sends it.
    pub fn run_as(
        &self,
        session: &Session,
        name: &str,
        extra: Value,
    ) -> (OperationResult, Duration) {
        let mut request = json!({
            "envelope_version": 1,
            "project": session.project_id(),
            "session": session.id(),
            "operation": { "name": name, "version": self.version(name) },
        });
        if let (Value::Object(fields), Value::Object(extra)) = (&mut request, extra) {
            fields.extend(extra);
        }
        let started = Instant::now();
        let result = self
            .dispatcher
            .handle(session, request.to_string().as_bytes());
        let took = started.elapsed();
        if let Err(violations) = result.validate() {
            panic!("invalid result {violations:?}: {result:#?}");
        }
        (result, took)
    }

    /// The newest version of `name` the registry lists.
    pub fn version(&self, name: &str) -> u32 {
        self.dispatcher
            .registry()
            .list()
            .iter()
            .filter(|d| d.name.as_str() == name)
            .map(|d| d.version.get())
            .max()
            .unwrap()
    }

    fn descriptor(&self, name: &str) -> OperationDescriptor {
        let all = self.dispatcher.registry().list();
        all.into_iter().find(|d| d.name.as_str() == name).unwrap()
    }

    /// The descriptor's `deadline_seconds`.
    pub fn declared(&self, name: &str) -> Duration {
        let d = self.descriptor(name);
        Duration::from_secs(u64::from(d.deadline_seconds.expect("a deadline")))
    }

    /// Checks that `name`, just run on this thread, kept `deadline` and the descriptor's. Its
    /// handler must end by them (decision 0010 rule 16). `took`, the whole answer, may be longer
    /// only for an operation that changes the project: saving its evidence isn't part of the
    /// deadline (decision 0012 rule 8) and takes long on a slow disk, but the answer must still
    /// come before a front door gives up (0010 rule 18).
    pub fn in_time(&self, name: &str, took: Duration, deadline: Duration) {
        let deadline = deadline.min(self.declared(name));
        let (ran, _, handler) = last_handler().expect("an operation ran on this thread");
        assert_eq!(ran, name, "another operation ran since");
        assert!(
            handler <= deadline + SLACK,
            "{name}'s handler took {handler:?}, past its {deadline:?} deadline"
        );
        let margin = match self.descriptor(name).side_effects {
            SideEffects::ChangesProject => FRONT_DOOR_MARGIN,
            _ => SLACK,
        };
        assert!(
            took <= deadline + margin,
            "{name} took {took:?} in all ({handler:?} in its handler), more than {margin:?} past \
             its {deadline:?} deadline"
        );
    }

    /// The daemon's run (decision 0010 rule 17).
    pub fn daemon_run(&self) -> String {
        self.dispatcher.state().daemon_run().to_string()
    }

    /// The project folder.
    pub fn folder(&self) -> &Path {
        self.project.path()
    }

    /// Stops the adapter's server and checks no fake this test started still runs.
    pub fn finish(self) {
        drop(self.stop());
    }

    /// [`Harness::finish`], as a daemon stopping: hands back the project folder, so a new
    /// harness on it ([`Options::project`]) is the same project after a restart.
    pub fn stop(self) -> TempDir {
        let adapter = self.dispatcher.state().studio().adapter();
        self.runtime.block_on(adapter.shutdown());
        self.runtime.block_on(all_fakes_gone(&self.log));
        self.project
    }
}

/// A harness on the fake in `scenario` with a world file, and the timings the adapter's own 1.7
/// recovery tests use.
pub fn world(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        world: true,
        configure: |config| {
            config.call_timeout = Duration::from_secs(5);
            config.recovery_budget = Duration::from_secs(10);
            config.second_readback_after = Duration::from_millis(100);
            config.settle_after = Duration::from_millis(300);
        },
        ..Options::default()
    })
}

/// A harness whose fake has the sync tool on for [`SCRIPT`], which holds the fixture's source.
pub fn scripts(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        sync: true,
        ..Options::default()
    })
}

/// A `studio.read` of `path`, which must succeed.
pub fn read(h: &Harness, path: &str) -> OperationResult {
    let (result, _) = h.run("studio.read", json!({ "studio_id": STUDIO, "path": path }));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

/// The revision `read` returned.
pub fn revision_of(read: &OperationResult) -> Revision {
    Revision::parse(read.output.as_ref().unwrap()["revision"].as_str().unwrap()).unwrap()
}

/// The instance `read` names, as a resource.
pub fn instance(read: &OperationResult) -> ResourceRef {
    serde_json::from_value(read.output.as_ref().unwrap()["resource"].clone()).unwrap()
}

/// The project's evidence store.
pub fn store(h: &Harness) -> EvidenceStore {
    h.dispatcher.state().evidence(h.session.project().as_ref())
}

/// The saved evidence record with `id`.
pub fn stored(h: &Harness, id: &EvidenceId) -> Stored {
    store(h)
        .get(id)
        .unwrap()
        .unwrap_or_else(|| panic!("no record {id}"))
}

fn open_session(sessions: &SessionTable, project: &Path) -> Arc<Session> {
    let client = ClientInfo {
        name: "harness-test".into(),
        version: "0.0.0".into(),
    };
    let project = Arc::new(Project::open(project).unwrap());
    sessions
        .open(project, AccessLevel::ReadWrite, vec![], client)
        .unwrap()
}

fn path_arg(path: &Path) -> String {
    PathBuf::from(path).to_string_lossy().into_owned()
}
