//! `betterstudio doctor` (decision 0008 rule 9): what's ready, what isn't and what to do next.
//!
//! It only reads. It never starts the daemon, writes no file, and runs `studio.probe` without a
//! `studio_id`, which sends Studio no `execute_luau`, so it adds nothing to Studio's undo history
//! (decision 0007 rule 12). A failing check never stops the others (spec §13.6). Exit 0 when
//! every check is `ok`, 8 otherwise.

use std::path::Path;
use std::time::{Duration, Instant};

use betterstudio_core::project::{Project, ProjectError};
use betterstudio_core::tools::DAEMON_STOPPING;
use betterstudio_protocol::channel::PROTOCOL_VERSION;
use betterstudio_protocol::{
    ENVELOPE_VERSION, ErrorCode, OperationList, SideEffects, Status, StudioChoice,
};
use betterstudio_sdk::client::{Client, ClientError};
use betterstudio_sdk::frontdoor::reports::{
    CheckState, DoctorCheck, DoctorReport, OperationReadiness, ProbeView, Readiness,
};
use betterstudio_sdk::frontdoor::{
    FrontDoorError, exit, mcp_family, open_control, open_session, project_folder, studio,
};
use serde_json::{Value, json};

use crate::args::ProjectArgs;
use crate::daemon::address;
use crate::output::{Output, client_name};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn check(name: &str, state: CheckState, reason: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        name: name.into(),
        state,
        reason: reason.into(),
        details: None,
    }
}

fn with(mut check: DoctorCheck, details: Value) -> DoctorCheck {
    check.details = Some(details);
    check
}

/// `betterstudio doctor`.
pub async fn run(out: Output, args: ProjectArgs) -> u8 {
    let folder = match project_folder(args.project.as_deref()) {
        Ok(folder) => folder,
        Err(err) => return out.fail(&err),
    };
    let report = diagnose(&folder).await;
    let code = if report.checks.iter().all(|c| c.state == CheckState::Ok) {
        exit::SUCCESS
    } else {
        exit::NOT_READY
    };
    if out.json {
        out.json(&report);
    } else {
        out.human(&render(&report, code));
    }
    code
}

/// Runs every check on the project in `folder`.
async fn diagnose(folder: &Path) -> DoctorReport {
    let mut checks = vec![check(
        "cli_version",
        CheckState::Ok,
        format!("betterstudio {VERSION}"),
    )];
    let mut operations = Vec::new();

    // The daemon: reached over a control connection, never started (decision 0006 rule 5).
    let mut list: Option<OperationList> = None;
    let mut daemon_up = false;
    match address().await {
        Err(err) => checks.push(check(
            "daemon",
            CheckState::Failed,
            format!("{}; fix BETTERSTUDIO_DAEMON_ADDR or unset it", err.message),
        )),
        Ok(address) => match open_control(&address, client_name()).await {
            Err(ClientError::Io(_)) => checks.push(check(
                "daemon",
                CheckState::NotReady,
                "the daemon isn't running: run `betterstudio connect` (or `betterstudio daemon \
                 start`)",
            )),
            Err(err) => checks.push(check(
                "daemon",
                CheckState::Failed,
                format!(
                    "{}; run `betterstudio daemon stop`, then try again",
                    FrontDoorError::client(&err).message
                ),
            )),
            Ok(mut control) => {
                daemon_up = true;
                let welcome = control.welcome().clone();
                checks.push(check(
                    "daemon",
                    CheckState::Ok,
                    format!("the daemon {} is running", welcome.daemon_version),
                ));
                let versions_match = welcome.protocol_version == PROTOCOL_VERSION
                    && welcome.envelope_version == ENVELOPE_VERSION;
                let same_build = welcome.daemon_version == VERSION;
                let state = if !versions_match {
                    CheckState::Failed
                } else if !same_build {
                    CheckState::NotReady
                } else {
                    CheckState::Ok
                };
                let reason = match state {
                    CheckState::Ok => "protocol and envelope versions match this build".into(),
                    _ => format!(
                        "the daemon is {} (protocol {}, envelope {}) and this betterstudio is {VERSION} \
                         (protocol {PROTOCOL_VERSION}, envelope {ENVELOPE_VERSION}): run \
                         `betterstudio daemon stop`, then `betterstudio connect`",
                        welcome.daemon_version, welcome.protocol_version, welcome.envelope_version
                    ),
                };
                checks.push(with(
                    check("versions", state, reason),
                    json!({
                        "daemon_version": welcome.daemon_version,
                        "protocol_version": welcome.protocol_version,
                        "envelope_version": welcome.envelope_version,
                    }),
                ));
                let request = control.request("daemon.operations", 1, json!({}));
                if let Ok(result) = control.call(&request).await
                    && result.status == Status::Succeeded
                {
                    list = result
                        .output
                        .and_then(|output| serde_json::from_value(output).ok());
                }
            }
        },
    }
    if !daemon_up {
        checks.push(check(
            "versions",
            CheckState::NotReady,
            "not checked: the daemon isn't running",
        ));
    }

    // The project: from the daemon's hello when it runs, else read here (read only).
    let mut session: Option<Client> = None;
    if daemon_up {
        let address = address().await.ok();
        let opened = match &address {
            Some(address) => {
                open_session(
                    address,
                    folder,
                    betterstudio_protocol::AccessLevel::ReadOnly,
                    client_name(),
                )
                .await
            }
            None => Err(FrontDoorError::local("no address")),
        };
        match opened {
            Ok(client) => {
                let welcome = client.welcome();
                checks.push(with(
                    check(
                        "project",
                        CheckState::Ok,
                        format!(
                            "a BetterStudio project; this session's access is {}",
                            access_name(welcome.access)
                        ),
                    ),
                    json!({ "project": welcome.project, "access": welcome.access }),
                ));
                checks.push(roots_check(&welcome.roots_outside_project));
                session = Some(client);
            }
            Err(err) => {
                checks.push(project_problem(folder, Some(&err)));
                checks.push(check(
                    "roots_outside_project",
                    CheckState::NotReady,
                    "not checked: the project file isn't valid",
                ));
            }
        }
    } else {
        match Project::open(folder) {
            Ok(project) => {
                checks.push(check(
                    "project",
                    CheckState::Ok,
                    "a BetterStudio project (read here: the daemon isn't running)",
                ));
                checks.push(roots_check(&project.roots_outside_folder()));
            }
            Err(_) => {
                checks.push(project_problem(folder, None));
                checks.push(check(
                    "roots_outside_project",
                    CheckState::NotReady,
                    "not checked: the project file isn't valid",
                ));
            }
        }
    }

    // The remembered Studio, read here; whether Studio lists it comes from the probe.
    let choice = studio::read_choice(folder);

    // Studio, through the probe without a studio_id (no execute_luau, no undo waypoint).
    let probe = match session.as_mut() {
        Some(client) => probe_once_attached(client, &choice).await,
        None => Err(if daemon_up {
            "not checked: no project session".to_string()
        } else {
            "not checked: the daemon isn't running".to_string()
        }),
    };
    checks.extend(studio_checks(&probe, &choice));

    // Each operation's readiness, and which ones MCP clients don't see.
    if let Some(list) = &list {
        for d in &list.operations {
            let from_probe = probe
                .as_ref()
                .ok()
                .and_then(|p| p.operations.iter().find(|o| o.operation == d.name.as_str()));
            let readiness = match from_probe {
                Some(o) => o.clone(),
                None if d.needs_editor && probe.is_err() => OperationReadiness {
                    operation: d.name.as_str().into(),
                    status: Readiness::Unavailable,
                    reason: Some("not_checked".into()),
                },
                None => OperationReadiness {
                    operation: d.name.as_str().into(),
                    status: if d.side_effects.needs_approval() {
                        Readiness::NeedsApproval
                    } else {
                        Readiness::Ready
                    },
                    reason: None,
                },
            };
            let readiness = match &probe {
                Ok(view) if d.needs_editor => in_the_chosen_studio(readiness, view, &choice),
                _ => readiness,
            };
            if !operations
                .iter()
                .any(|o: &OperationReadiness| o.operation == readiness.operation)
            {
                operations.push(readiness);
            }
        }
        let unavailable: Vec<String> = operations
            .iter()
            .filter(|o| needs_something(o))
            .map(|o| {
                format!(
                    "{} ({})",
                    o.operation,
                    o.reason.as_deref().unwrap_or("no reason given")
                )
            })
            .collect();
        checks.push(if unavailable.is_empty() {
            let mut off = operations
                .iter()
                .filter(|o| o.status == Readiness::Unavailable);
            let reason = match off.next().map(|o| o.reason.as_deref()) {
                None => "every operation is ready",
                Some(Some("not_known")) => {
                    "every operation is ready, except studio.run_tests, which runs only in a copy \
                     of BetterStudio's own fixture place: Studio doesn't say whether the open place \
                     is one"
                }
                Some(_) => {
                    "every operation is ready, except studio.run_tests, which runs only in a copy \
                     of BetterStudio's own fixture place"
                }
            };
            check("operations", CheckState::Ok, reason)
        } else {
            check(
                "operations",
                CheckState::NotReady,
                format!(
                    "unavailable: {}; {}",
                    unavailable.join(", "),
                    next_steps(&operations, probe.as_ref().ok().and_then(why_no_list))
                ),
            )
        });
        let outside: Vec<&str> = list
            .operations
            .iter()
            .filter(|d| mcp_family(d).is_none())
            .map(|d| d.name.as_str())
            .collect();
        checks.push(with(
            check(
                "operations_outside_mcp",
                CheckState::Ok,
                if outside.is_empty() {
                    "MCP clients see every operation".to_string()
                } else {
                    format!(
                        "not offered to MCP clients (CLI only): {}",
                        outside.join(", ")
                    )
                },
            ),
            json!(outside),
        ));
    } else {
        checks.push(check(
            "operations",
            CheckState::NotReady,
            "not checked: the daemon isn't running",
        ));
    }

    DoctorReport {
        betterstudio_version: VERSION.into(),
        project: folder.display().to_string(),
        side_effects: SideEffects::ReadOnly,
        checks,
        operations,
    }
}

/// How long to wait for a probe: its deadline plus 10 s (decision 0010 rule 18). One that a frozen
/// Studio leaves waiting answers only at its deadline.
pub(crate) const PROBE_WAIT: Duration = Duration::from_secs(40);

/// How long Studio may take to attach to a server that has just started, and how often to look
/// meanwhile (decision 0010 rule 11).
const ATTACH_WAIT: Duration = Duration::from_secs(5);
const ATTACH_POLL: Duration = Duration::from_millis(250);

/// The probe, asked again for as long as the remembered Studio may only not have attached yet: this
/// can be the first request to a new server, and a probe that names no Studio doesn't wait for one.
/// Nothing says how old the server is, so a Studio that is really closed is waited for too.
async fn probe_once_attached(
    client: &mut Client,
    choice: &Result<Option<StudioChoice>, FrontDoorError>,
) -> Result<ProbeView, String> {
    let mut probe = ask_probe(client).await;
    let until = Instant::now() + ATTACH_WAIT;
    while let Ok(view) = &probe
        && view.instances.error.is_none()
        && match choice {
            Ok(Some(c)) => !view.studios().iter().any(|s| s.studio_id == c.studio_id),
            _ => view.studios().is_empty(),
        }
    {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        tokio::time::sleep(left.min(ATTACH_POLL)).await;
        probe = ask_probe(client).await;
    }
    probe
}

async fn ask_probe(client: &mut Client) -> Result<ProbeView, String> {
    let request = client.request("studio.probe", 1, json!({}));
    let answer = client.call_raw_within(&request, PROBE_WAIT).await;
    match answer.map(|raw| raw.result) {
        Ok(result) if result.status == Status::Succeeded => {
            ProbeView::parse(result.output.as_ref()).ok_or_else(|| {
                "the daemon's probe output didn't read; run `betterstudio daemon stop`, then \
                 `betterstudio connect`"
                    .to_string()
            })
        }
        Ok(result) => Err(format!(
            "the probe failed: {}",
            result
                .errors
                .first()
                .map_or("no error given", |e| e.message.as_str())
        )),
        Err(err) => Err(format!("the probe failed: {err}")),
    }
}

/// The probe's reason for a Studio that is open but doesn't answer.
const BUSY: &str = "busy";

/// What to do about one.
pub(crate) const WAIT_FOR_STUDIO: &str = "wait a moment, then run `betterstudio doctor` again; if Studio \
                               still doesn't answer, look at its window: it may be frozen";

/// What to do when no Studio is open, or none has a place open.
const OPEN_A_PLACE: &str = "open a place in Roblox Studio with its MCP server on";

/// What to do when Studio's tools aren't what BetterStudio was built against.
const UPDATE: &str = "update Studio and restart it once; if it is up to date, update BetterStudio";

/// The operations that need Studio but never ask for the list of open Studios, as the adapter's
/// `Feature::tools` has it. All others look their Studio up there first.
const WORK_WITHOUT_THE_LIST: [&str; 5] = [
    "studio.read",
    "studio.set_properties",
    "sync.check",
    "sync.read_script",
    "sync.write_script",
];

/// `readiness` of an operation that needs Studio, for the Studio it would go to: the remembered one,
/// when it is listed. The probe names none, so it speaks for whichever Studio could do it, and only
/// for four `studio.*` operations. It doesn't say which Studio has a fixture copy open, so a
/// `studio.run_tests` that is ready, playing or not known may still be so because of another one
/// (decision 0008 rule 9).
fn in_the_chosen_studio(
    mut readiness: OperationReadiness,
    probe: &ProbeView,
    choice: &Result<Option<StudioChoice>, FrontDoorError>,
) -> OperationReadiness {
    // Changed tools are the same for every Studio.
    if readiness.reason.as_deref() == Some("contract") {
        return readiness;
    }
    let listed = |state: &str| probe.studios().iter().any(|s| s.state == state);
    let chosen = choice.as_ref().ok().and_then(Option::as_ref);
    let chosen = chosen.and_then(|c| probe.studios().iter().find(|s| s.studio_id == c.studio_id));
    let reason = match chosen.map(|s| s.state.as_str()) {
        Some("not_answering") => BUSY,
        Some("starting") => "no_studio",
        // Only a test run is `busy` where a Studio answers: none of those that do has a fixture copy
        // open, and another one may.
        Some("ready") if readiness.reason.as_deref() == Some(BUSY) => "not_a_fixture",
        Some(_) => return readiness,
        // No Studio to go by: what holds for all of them counts.
        None if listed("ready") => return readiness,
        None if listed("not_answering") => BUSY,
        None if probe.instances.error.is_none() => "no_studio",
        None if (probe.operations.iter()).any(|o| o.reason.as_deref() == Some("os")) => "os",
        None if why_no_list(probe) == Some(NoList::Unusable) => {
            if WORK_WITHOUT_THE_LIST.contains(&readiness.operation.as_str()) {
                // The probe takes a list it can't use for a lost connection.
                if readiness.reason.take().is_some() {
                    readiness.status = Readiness::Ready;
                }
                return readiness;
            }
            let error = probe.instances.error.as_ref();
            let details = error.and_then(|e| e.details.as_ref());
            match details.and_then(|d| d["reason"].as_str()) {
                Some("contract") => "contract",
                _ => "not_checked",
            }
        }
        None => "not_connected",
    };
    readiness.status = Readiness::Unavailable;
    readiness.reason = Some(reason.into());
    readiness
}

/// Why Studio's server, once started, gave no list of the open Studios.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoList {
    /// It was asked and didn't answer, or went away. Its name and version are from before.
    Silent,
    /// It answers, but not with a list BetterStudio can use, or its list tool has changed.
    Unusable,
    /// The daemon is stopping, so nobody waited for the answer.
    Stopping,
}

/// `None` when there is a list or no server, or when time ran out before the server was asked.
fn why_no_list(view: &ProbeView) -> Option<NoList> {
    let error = view.instances.error.as_ref()?;
    view.server.value.as_ref()?;
    let detail = |name: &str| error.details.as_ref().and_then(|d| d.get(name));
    if detail("reason").and_then(Value::as_str) == Some(DAEMON_STOPPING) {
        Some(NoList::Stopping)
    } else if error.code == ErrorCode::CapabilityUnavailable {
        Some(NoList::Unusable)
    } else {
        let asked = detail("after_ms").or(detail("transport")).is_some();
        asked.then_some(NoList::Silent)
    }
}

/// Whether an operation can't run for a reason a person could do something about. A test run that
/// has no fixture copy open isn't one: in a real game that is how it should be (decision 0013
/// rule 3). Nor is one where Studio doesn't say whether it has.
fn needs_something(o: &OperationReadiness) -> bool {
    o.status == Readiness::Unavailable
        && !matches!(o.reason.as_deref(), Some("not_a_fixture" | "not_known"))
}

/// What to do about the unavailable operations, from their reasons.
fn next_steps(operations: &[OperationReadiness], no_list: Option<NoList>) -> String {
    let mut steps: Vec<&str> = Vec::new();
    for o in operations.iter().filter(|o| needs_something(o)) {
        let step = match o.reason.as_deref() {
            Some("contract") => UPDATE,
            Some("no_studio") => OPEN_A_PLACE,
            Some("os") => "use BetterStudio's Studio operations on Windows or macOS",
            Some("not_checked") if no_list == Some(NoList::Unusable) => UPDATE,
            Some("not_checked") => "fix the checks above (not checked yet)",
            Some("playing") => "stop the playtest in Studio",
            Some(BUSY) => WAIT_FOR_STUDIO,
            // `connect` needs that list too.
            Some("not_connected") if no_list == Some(NoList::Silent) => WAIT_FOR_STUDIO,
            _ => "run `betterstudio connect` to reconnect to Studio",
        };
        if !steps.contains(&step) {
            steps.push(step);
        }
    }
    steps.join("; ")
}

fn access_name(access: betterstudio_protocol::AccessLevel) -> &'static str {
    match access {
        betterstudio_protocol::AccessLevel::ReadOnly => "read_only",
        betterstudio_protocol::AccessLevel::ReadWrite => "read_write",
    }
}

fn roots_check(roots: &[String]) -> DoctorCheck {
    let reason = if roots.is_empty() {
        "agents reach only the project folder".to_string()
    } else {
        format!(
            "the project file also lets agents reach: {}",
            roots.join(", ")
        )
    };
    with(
        check("roots_outside_project", CheckState::Ok, reason),
        json!(roots),
    )
}

/// The project check when the daemon refused the folder, or it was read here and failed.
fn project_problem(folder: &Path, from_daemon: Option<&FrontDoorError>) -> DoctorCheck {
    match Project::open(folder) {
        Err(ProjectError::NotInitialised) => check(
            "project",
            CheckState::Failed,
            "the folder isn't a BetterStudio project yet: run `betterstudio connect --init` (it \
             writes only .betterstudio/)",
        ),
        Err(ProjectError::NotAFolder) => check(
            "project",
            CheckState::Failed,
            "the project folder doesn't exist: pass --project with a game folder",
        ),
        Err(err) => check(
            "project",
            CheckState::Failed,
            format!(
                "{err}: fix or remove .betterstudio/project.json, then run `betterstudio connect`"
            ),
        ),
        Ok(_) => check(
            "project",
            CheckState::Failed,
            format!(
                "the daemon refused the project: {}",
                from_daemon.map_or("no reason given", |e| e.message.as_str())
            ),
        ),
    }
}

/// The Studio checks from the probe (or why it didn't run) and the remembered Studio.
fn studio_checks(
    probe: &Result<ProbeView, String>,
    choice: &Result<Option<StudioChoice>, FrontDoorError>,
) -> Vec<DoctorCheck> {
    let mut checks = Vec::new();
    let view = match probe {
        Ok(view) => view,
        Err(why) => {
            let choice_check = match choice {
                Err(err) => check("studio_choice", CheckState::Failed, err.message.clone()),
                Ok(None) => check(
                    "studio_choice",
                    CheckState::NotReady,
                    "no Studio is chosen for this project: run `betterstudio connect`",
                ),
                Ok(Some(c)) => check(
                    "studio_choice",
                    CheckState::NotReady,
                    format!("{} is remembered; whether it is open is {why}", c.studio_id),
                ),
            };
            checks.push(choice_check);
            for name in ["studio_server", "studio_contract", "studio_instances"] {
                checks.push(check(name, CheckState::NotReady, why.clone()));
            }
            return checks;
        }
    };
    let studios = view.studios();
    let silent: Vec<_> = studios
        .iter()
        .filter(|s| s.state == "not_answering")
        .collect();
    // A Studio on its start page is listed too.
    let no_place = studios.iter().filter(|s| s.state == "starting").count();
    checks.push(match choice {
        Err(err) => check("studio_choice", CheckState::Failed, err.message.clone()),
        Ok(None) => check(
            "studio_choice",
            CheckState::NotReady,
            "no Studio is chosen for this project: run `betterstudio connect`",
        ),
        Ok(Some(c)) if silent.iter().any(|s| s.studio_id == c.studio_id) => with(
            check(
                "studio_choice",
                CheckState::NotReady,
                format!(
                    "the remembered Studio {} is open but isn't answering: {WAIT_FOR_STUDIO}",
                    c.studio_id
                ),
            ),
            json!(c),
        ),
        Ok(Some(c)) if studios.iter().any(|s| s.studio_id == c.studio_id) => with(
            check(
                "studio_choice",
                CheckState::Ok,
                format!("the remembered Studio {} is open", c.studio_id),
            ),
            json!(c),
        ),
        Ok(Some(c)) if view.instances.error.is_some() => with(
            check(
                "studio_choice",
                CheckState::NotReady,
                format!(
                    "whether the remembered Studio {} is open was not checked: the open Studios \
                     couldn't be listed",
                    c.studio_id
                ),
            ),
            json!(c),
        ),
        Ok(Some(c)) => with(
            check(
                "studio_choice",
                CheckState::NotReady,
                format!(
                    "the remembered Studio {} isn't open (Studio gives a new id when its place \
                     closes or it restarts): run `betterstudio connect` to choose a Studio again",
                    c.studio_id
                ),
            ),
            json!(c),
        ),
    });
    checks.push(match (&view.server.value, &view.server.error) {
        (Some(server), _) => {
            let (state, reason) = match why_no_list(view) {
                Some(NoList::Silent) => (
                    CheckState::NotReady,
                    format!(
                        "Studio's MCP server started, but didn't answer when asked for the open \
                         Studios: {WAIT_FOR_STUDIO}"
                    ),
                ),
                Some(NoList::Stopping) => (
                    CheckState::NotReady,
                    "not checked: the daemon is stopping; run `betterstudio connect` to start it \
                     again"
                        .into(),
                ),
                Some(NoList::Unusable) | None => {
                    (CheckState::Ok, "Studio's MCP server answers".into())
                }
            };
            with(check("studio_server", state, reason), server.clone())
        }
        (None, error) => check(
            "studio_server",
            CheckState::NotReady,
            format!(
                "{}: open Roblox Studio and turn its MCP server on",
                error
                    .as_ref()
                    .map_or("Studio's MCP server didn't answer", |e| e.message.as_str())
            ),
        ),
    });
    checks.push(match (&view.contract.value, &view.contract.error) {
        (Some(contract), _) if contract.disabled.is_empty() => check(
            "studio_contract",
            CheckState::Ok,
            "Studio's tools match what BetterStudio was built against",
        ),
        (Some(contract), _) => with(
            check(
                "studio_contract",
                CheckState::NotReady,
                "Studio's tools changed, so some features are off: update Studio and \
                 restart it once, or, if it is up to date, update BetterStudio",
            ),
            json!(contract.disabled),
        ),
        (None, error) => check(
            "studio_contract",
            CheckState::NotReady,
            format!(
                "not checked: {}",
                error
                    .as_ref()
                    .map_or("no contract report", |e| e.message.as_str())
            ),
        ),
    });
    checks.push(if let Some(error) = &view.instances.error {
        check(
            "studio_instances",
            CheckState::NotReady,
            format!("not checked: {}", error.message),
        )
    } else if studios.is_empty() {
        check(
            "studio_instances",
            CheckState::NotReady,
            format!("no Studio is open: {OPEN_A_PLACE}"),
        )
    } else {
        let (state, reason) = open_studios(studios.len(), silent.len(), no_place);
        with(check("studio_instances", state, reason), json!(studios))
    });
    checks
}

/// What the check of the open Studios says of `open` of them (at least one), of which `silent` don't
/// answer and `no_place` have no place open. It is `ok` when any other is left.
fn open_studios(open: usize, silent: usize, no_place: usize) -> (CheckState, String) {
    if no_place == open {
        let which = if open == 1 {
            "Studio is open, but no place is open in it".to_string()
        } else {
            format!("{open} Studio(s) open, but no place is open in any of them")
        };
        return (CheckState::NotReady, format!("{which}: {OPEN_A_PLACE}"));
    }
    if silent == open {
        let reason = format!("{open} Studio(s) open, but not answering: {WAIT_FOR_STUDIO}");
        return (CheckState::NotReady, reason);
    }
    let mut reason = format!("{open} Studio(s) open");
    if silent > 0 {
        reason.push_str(&format!(", {silent} of them not answering"));
    }
    if no_place > 0 {
        reason.push_str(&format!(", {no_place} of them with no place open"));
    }
    if silent + no_place < open {
        return (CheckState::Ok, reason);
    }
    let reason = format!("{reason}: {OPEN_A_PLACE}; {WAIT_FOR_STUDIO}");
    (CheckState::NotReady, reason)
}

fn render(report: &DoctorReport, code: u8) -> String {
    let mut text = format!(
        "betterstudio {} doctor for {}\n",
        report.betterstudio_version, report.project
    );
    for c in &report.checks {
        let state = match c.state {
            CheckState::Ok => "ok",
            CheckState::NotReady => "NOT READY",
            CheckState::Failed => "FAILED",
        };
        text.push_str(&format!("  {state:<10} {}: {}\n", c.name, c.reason));
    }
    if !report.operations.is_empty() {
        text.push_str("Operations:\n");
        for o in &report.operations {
            let status = match o.status {
                Readiness::Ready => "ready",
                Readiness::Unavailable => "unavailable",
                Readiness::NeedsApproval => "needs approval",
            };
            match &o.reason {
                Some(reason) => {
                    text.push_str(&format!("  {:<24} {status} ({reason})\n", o.operation))
                }
                None => text.push_str(&format!("  {:<24} {status}\n", o.operation)),
            }
        }
    }
    text.push_str(if code == exit::SUCCESS {
        "Everything is ready.\n"
    } else {
        "Something isn't ready yet; each line above says what to do.\n"
    });
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A probe by a server that answers, with this `instances` part, and `reason` for `studio.read`.
    fn probe(instances: Value, reason: Option<&str>) -> ProbeView {
        let status = if reason.is_some() {
            "unavailable"
        } else {
            "ready"
        };
        let view = json!({
            "server": { "value": { "name": "RobloxStudio" } },
            "contract": { "value": { "disabled": [] } },
            "instances": instances,
            "operations": [{ "operation": "studio.read", "status": status, "reason": reason }],
        });
        ProbeView::parse(Some(&view)).unwrap()
    }

    fn failed(code: &str, details: Value) -> Value {
        json!({ "error": { "code": code, "message": "m", "details": details, "retriable": true } })
    }

    /// Why an operation that the probe doesn't list, and that needs the list of open Studios, can't
    /// run, with no Studio chosen.
    fn reason_beside(probe: &ProbeView) -> Option<String> {
        let readiness = OperationReadiness {
            operation: "rig.inspect".into(),
            status: Readiness::Ready,
            reason: None,
        };
        in_the_chosen_studio(readiness, probe, &Ok(None)).reason
    }

    #[test]
    fn a_list_that_failed_is_told_apart_by_what_the_error_says() {
        let cases = [
            (
                "timeout",
                json!({ "after_ms": 30000 }),
                Some(NoList::Silent),
                "not_connected",
            ),
            (
                "not_connected",
                json!({ "transport": "closed" }),
                Some(NoList::Silent),
                "not_connected",
            ),
            // Time ran out before the server was asked.
            (
                "timeout",
                json!({ "reason": "deadline" }),
                None,
                "not_connected",
            ),
            (
                "capability_unavailable",
                json!({ "reason": DAEMON_STOPPING }),
                Some(NoList::Stopping),
                "not_connected",
            ),
            (
                "capability_unavailable",
                json!({ "reason": "unreadable_answer" }),
                Some(NoList::Unusable),
                "not_checked",
            ),
            // The list tool itself has changed.
            (
                "capability_unavailable",
                json!({ "reason": "contract" }),
                Some(NoList::Unusable),
                "contract",
            ),
        ];
        for (code, details, why, reason) in cases {
            let view = probe(failed(code, details.clone()), Some("not_connected"));
            assert_eq!(why_no_list(&view), why, "{details}");
            assert_eq!(reason_beside(&view).as_deref(), Some(reason), "{details}");
        }
    }

    #[test]
    fn a_system_without_studio_is_the_reason_for_everything_that_needs_studio() {
        let error = failed("capability_unavailable", json!({ "reason": "os" }));
        let mut view = probe(error.clone(), Some("os"));
        view.server = serde_json::from_value(error).unwrap();
        assert_eq!(why_no_list(&view), None);
        assert_eq!(reason_beside(&view).as_deref(), Some("os"));
    }

    #[test]
    fn the_open_studios_are_ok_only_when_one_has_a_place_and_answers() {
        let says = |open, silent, no_place| {
            let (state, reason) = open_studios(open, silent, no_place);
            (state == CheckState::Ok, reason)
        };
        assert_eq!(says(2, 0, 0), (true, "2 Studio(s) open".into()));
        assert_eq!(
            says(3, 1, 1),
            (
                true,
                "3 Studio(s) open, 1 of them not answering, 1 of them with no place open".into()
            )
        );
        assert!(says(1, 0, 1).1.starts_with("Studio is open, but no place"));
        assert!(
            says(2, 0, 2)
                .1
                .starts_with("2 Studio(s) open, but no place")
        );
        for (open, silent, no_place) in [(1, 0, 1), (2, 0, 2), (1, 1, 0), (2, 1, 1)] {
            let (ok, reason) = says(open, silent, no_place);
            assert!(!ok, "{reason}");
            assert_eq!(reason.contains(OPEN_A_PLACE), no_place > 0, "{reason}");
            assert_eq!(reason.contains(WAIT_FOR_STUDIO), silent > 0, "{reason}");
        }
    }

    #[test]
    fn with_no_studio_chosen_one_that_is_ready_counts_before_one_that_is_silent() {
        let studio = |id: &str, state: &str| json!({ "studio_id": id, "name": id, "state": state });
        let both = json!({ "value": [studio("a", "not_answering"), studio("b", "ready")] });
        assert_eq!(reason_beside(&probe(both, None)), None);
        let silent = json!({ "value": [studio("a", "not_answering"), studio("c", "starting")] });
        assert_eq!(reason_beside(&probe(silent, None)).as_deref(), Some(BUSY));
    }
}
