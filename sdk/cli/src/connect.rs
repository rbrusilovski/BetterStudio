//! `betterstudio connect` (decision 0008 rule 8, spec §13.2): set up a game folder and choose
//! which Studio BetterStudio talks to, writing nothing anyone didn't agree to.
//!
//! In order: initialise the folder only with `--init` or a person's yes on a terminal (never
//! silently, never with `--json` alone); start the daemon if needed; open a `read_only` session
//! and show the roots outside the project; list the Studios with `studio.probe` (no
//! `studio_id`), and choose one only by `--studio` or a person's pick, never on its own; probe
//! the chosen Studio (one undo waypoint in it) and remember it in `.betterstudio/studio.json`;
//! show its operations as ready, unavailable or needing approval.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use betterstudio_core::project::{InitOptions, Project, ProjectError};
use betterstudio_protocol::{
    AccessLevel, ErrorCode, STUDIO_CHOICE_FORMAT_VERSION, SideEffects, Status, StudioChoice,
};
use betterstudio_sdk::client::{Client, ClientError};
use betterstudio_sdk::frontdoor::reports::{ConnectReport, ListedStudio, ProbeView, Readiness};
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, open_session, project_folder, studio};
use serde_json::json;

use crate::args::{ConnectArgs, MaxAccess};
use crate::daemon::{address, ensure_daemon};
use crate::doctor::{PROBE_WAIT, WAIT_FOR_STUDIO};
use crate::output::{Output, client_name};

/// `betterstudio connect`.
pub async fn run(out: Output, args: ConnectArgs) -> u8 {
    let folder = match project_folder(args.project.project.as_deref()) {
        Ok(folder) => folder,
        Err(err) => return out.fail(&err),
    };
    let mut report = ConnectReport {
        project: folder.display().to_string(),
        side_effects: SideEffects::ChangesProject,
        initialised: false,
        started_daemon: false,
        access: None,
        max_access: None,
        roots_outside_project: Vec::new(),
        studios: Vec::new(),
        studio: None,
        operations: Vec::new(),
        error: None,
    };
    match connect(out, &args, &folder, &mut report).await {
        Ok(()) => {
            if out.json {
                out.json(&report);
            }
            exit::SUCCESS
        }
        Err(err) => {
            if out.json {
                report.error = Some(err.report().error);
                out.json(&report);
            } else {
                eprintln!("betterstudio: {}", err.message);
            }
            err.exit
        }
    }
}

/// Whether connect may ask the person: not with `--json`, and only on a terminal.
pub(crate) fn can_ask(out: Output) -> bool {
    !out.json && std::io::stdin().is_terminal()
}

/// Asks on the terminal and reads one line.
pub(crate) fn ask(question: &str) -> Result<String, FrontDoorError> {
    eprint!("{question}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|err| FrontDoorError::local(format!("couldn't read your answer: {err}")))?;
    Ok(line.trim().to_string())
}

/// Whether a person can see all of a question and answer it. The question goes to the second output, so
/// that has to be on the screen too.
pub(crate) fn person_is_here(out: Output) -> bool {
    can_ask(out) && std::io::stdout().is_terminal() && std::io::stderr().is_terminal()
}

/// Whether the person at the terminal says yes, by typing a number. What they typed or pasted before
/// they saw the question can't count, so only the question has the number. `question` holds it as
/// `{number}`.
pub(crate) fn types_the_number(question: &str) -> Result<bool, FrontDoorError> {
    let number = 1000 + RandomState::new().build_hasher().finish() % 9000;
    let answer = ask(&question.replace("{number}", &number.to_string()))?;
    Ok(answer == number.to_string())
}

async fn connect(
    out: Output,
    args: &ConnectArgs,
    folder: &Path,
    report: &mut ConnectReport,
) -> Result<(), FrontDoorError> {
    // 1. Initialise only with permission (spec §13.2, decision 0006 rule 6).
    match Project::open(folder) {
        Ok(_) => {}
        Err(ProjectError::NotInitialised) => {
            let agreed = if args.init {
                true
            } else if can_ask(out) {
                let answer = ask(&format!(
                    "Initialise BetterStudio in {}? It writes only .betterstudio/ [y/N] ",
                    folder.display()
                ))?;
                matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes")
            } else {
                return Err(FrontDoorError::invalid(
                    "the folder isn't a BetterStudio project yet: pass --init to initialise it \
                     (it writes only .betterstudio/); nothing was written",
                ));
            };
            if !agreed {
                return Err(FrontDoorError::invalid(
                    "not initialised; nothing was written",
                ));
            }
            let options = InitOptions {
                roots: Vec::new(),
                max_access: match args.max_access {
                    MaxAccess::ReadOnly => AccessLevel::ReadOnly,
                    MaxAccess::ReadWrite => AccessLevel::ReadWrite,
                },
            };
            Project::init(folder, options).map_err(|err| match err {
                ProjectError::Io { .. } => FrontDoorError::local(err.to_string()),
                _ => FrontDoorError::invalid(err.to_string()),
            })?;
            report.initialised = true;
            out.human("Initialised BetterStudio here: wrote .betterstudio/ (Git ignores it).");
        }
        Err(err) => {
            return Err(FrontDoorError::invalid(format!(
                "{err}; fix it or remove .betterstudio/project.json, then run connect again"
            )));
        }
    }

    // 2. Start the daemon if needed, and open a read-only session.
    let address = address().await?;
    let ensured = ensure_daemon(&address).await?;
    report.started_daemon = ensured.started;
    if ensured.started {
        out.human(&format!(
            "Started the BetterStudio daemon {} (stop it with `betterstudio daemon stop`).",
            ensured.daemon_version
        ));
    }
    let mut client = open_session(&address, folder, AccessLevel::ReadOnly, client_name()).await?;
    report.access = Some(client.welcome().access);
    report.roots_outside_project = client.welcome().roots_outside_project.clone();
    let info = call(&mut client, "project.info", json!({})).await?;
    report.max_access = info
        .output
        .as_ref()
        .and_then(|o| serde_json::from_value(o["max_access"].clone()).ok());
    let max = report.max_access.map_or("unknown", |a| match a {
        AccessLevel::ReadOnly => "read_only (agents may only read)",
        AccessLevel::ReadWrite => "read_write",
    });
    let mut text = format!("Project max access: {max}.\n");
    if report.roots_outside_project.is_empty() {
        text.push_str("Agents can reach only this folder.");
    } else {
        text.push_str("The project file also lets agents reach these folders outside it:\n");
        for root in &report.roots_outside_project {
            text.push_str(&format!("  {root}\n"));
        }
    }
    out.human(&text);

    // 3. List the Studios, without a studio_id (no undo waypoint).
    let listed = call(&mut client, "studio.probe", json!({})).await?;
    let view = probe_view(&listed)?;
    couldnt_list(&view)?;
    report.studios = view.studios().to_vec();
    if report.studios.is_empty() {
        return Err(FrontDoorError {
            code: ErrorCode::NotConnected,
            message: "no Studio is open: open a place in Roblox Studio with its MCP server on, \
                      then run connect again"
                .to_string(),
            exit: exit::STUDIO_UNAVAILABLE,
            details: None,
        });
    }

    // 4. Choose a Studio: --studio, or the person's pick; never on its own.
    let chosen: ListedStudio = match &args.studio {
        Some(id) => match report.studios.iter().find(|s| &s.studio_id == id) {
            Some(studio) => studio.clone(),
            None => {
                return Err(FrontDoorError {
                    code: ErrorCode::NotConnected,
                    message: format!(
                        "Studio {id} isn't open; open Studios: {}",
                        list_ids(&report.studios)
                    ),
                    exit: exit::STUDIO_UNAVAILABLE,
                    details: None,
                });
            }
        },
        None if can_ask(out) => pick(&report.studios)?,
        None => {
            return Err(FrontDoorError::invalid(format!(
                "choose a Studio with --studio <id>; open Studios: {}",
                list_ids(&report.studios)
            )));
        }
    };

    // 5. Probe the chosen Studio (one undo waypoint in it) and remember the choice.
    out.human(&format!(
        "Probing Studio {} (this adds one undo waypoint in that Studio, if it answers)...",
        chosen.studio_id
    ));
    let probed = call(
        &mut client,
        "studio.probe",
        json!({ "studio_id": chosen.studio_id }),
    )
    .await?;
    let detail = probe_view(&probed)?;
    couldnt_list(&detail)?;
    let place_name = detail
        .studio
        .as_ref()
        .and_then(|part| part.value.as_ref())
        .and_then(|v| v["place_name"].as_str())
        .map(str::to_string)
        // One that doesn't answer still has the place it had: a Studio's id changes with its place.
        .or_else(|| {
            let before = studio::read_choice(folder).ok().flatten()?;
            before
                .place_name
                .filter(|_| before.studio_id == chosen.studio_id)
        });
    report.studios = detail.studios().to_vec();
    let state = (report.studios.iter())
        .find(|s| s.studio_id == chosen.studio_id)
        .map(|s| s.state.clone());
    let choice = StudioChoice {
        format_version: STUDIO_CHOICE_FORMAT_VERSION,
        studio_id: chosen.studio_id.clone(),
        studio_name: chosen.name.clone(),
        place_name,
    };
    studio::write_choice(folder, &choice)?;
    report.studio = Some(choice);
    report.operations = detail.operations.clone();

    let mut text = format!(
        "Chose Studio {}{}; remembered in .betterstudio/studio.json.\nOperations:\n",
        chosen.studio_id,
        chosen
            .name
            .as_ref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default()
    );
    for o in &report.operations {
        let status = match o.status {
            Readiness::Ready => "ready",
            Readiness::Unavailable => "unavailable",
            Readiness::NeedsApproval => "needs approval",
        };
        match &o.reason {
            Some(reason) => text.push_str(&format!("  {:<24} {status} ({reason})\n", o.operation)),
            None => text.push_str(&format!("  {:<24} {status}\n", o.operation)),
        }
    }
    match state.as_deref() {
        Some("not_answering") => text.push_str(&format!(
            "That Studio isn't answering, so nothing can be done in it now: {WAIT_FOR_STUDIO}."
        )),
        // Its id may be another one once it has a place, so the choice may not last.
        Some("starting") => text.push_str(
            "No place is open in that Studio, so nothing can be done in it now: open a place in \
             it, then run `betterstudio connect` again.",
        ),
        _ => text.push_str("Run `betterstudio doctor` any time to see what's ready."),
    }
    out.human(&text);
    Ok(())
}

async fn call(
    client: &mut Client,
    name: &str,
    input: serde_json::Value,
) -> Result<betterstudio_protocol::OperationResult, FrontDoorError> {
    let request = client.request(name, 1, input);
    let answer = client.call_raw_within(&request, PROBE_WAIT).await;
    let result = answer.map_err(|err| cut_off(&err))?.result;
    if result.status != Status::Succeeded {
        let first = result.errors.first();
        return Err(FrontDoorError {
            code: first.map_or(ErrorCode::Internal, |e| e.code),
            message: format!(
                "{name} failed: {}",
                first.map_or("no error given", |e| e.message.as_str())
            ),
            exit: exit::exit_code(&result),
            details: None,
        });
    }
    Ok(result)
}

/// What to say when the daemon didn't answer. A stopping one finishes what it is doing and then
/// closes its connections without a word, so the next request here finds only that.
fn cut_off(err: &ClientError) -> FrontDoorError {
    let mut said = FrontDoorError::client(err);
    if matches!(err, ClientError::Closed | ClientError::Io(_)) {
        said.message.push_str(
            ", as it does when it is being stopped. Nothing was chosen; run connect again",
        );
    }
    said
}

fn probe_view(
    result: &betterstudio_protocol::OperationResult,
) -> Result<ProbeView, FrontDoorError> {
    ProbeView::parse(result.output.as_ref())
        .ok_or_else(|| FrontDoorError::local("the daemon's probe output didn't read"))
}

/// An error if the open Studios couldn't be listed, which isn't the same as none being open.
fn couldnt_list(view: &ProbeView) -> Result<(), FrontDoorError> {
    let Some(error) = &view.instances.error else {
        return Ok(());
    };
    Err(FrontDoorError {
        code: ErrorCode::NotConnected,
        message: format!(
            "the open Studios couldn't be listed: {} Nothing was chosen; check that Roblox Studio \
             runs with its MCP server on, then run connect again",
            error.message
        ),
        exit: exit::STUDIO_UNAVAILABLE,
        details: None,
    })
}

fn list_ids(studios: &[ListedStudio]) -> String {
    studios
        .iter()
        .map(|s| match &s.name {
            Some(name) => format!("{} ({name})", s.studio_id),
            None if s.state == "starting" => format!("{} (no place open)", s.studio_id),
            None => s.studio_id.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the list of Studios says beside one that isn't ready.
fn state_note(state: &str) -> &'static str {
    match state {
        "ready" => "",
        "starting" => "  (no place open)",
        "not_answering" => "  (not answering now)",
        _ => "  (not ready)",
    }
}

/// One Studio in the numbered list.
fn choice_line(number: usize, s: &ListedStudio) -> String {
    let name = s.name.as_ref().map(|n| format!("  {n}"));
    format!(
        "  {number}. {}{}{}",
        s.studio_id,
        name.unwrap_or_default(),
        state_note(&s.state)
    )
}

/// A numbered list on the terminal; the person picks one, even when only one is open.
fn pick(studios: &[ListedStudio]) -> Result<ListedStudio, FrontDoorError> {
    eprintln!("Open Studios:");
    for (i, s) in studios.iter().enumerate() {
        eprintln!("{}", choice_line(i + 1, s));
    }
    let answer = ask(&format!(
        "Which Studio should BetterStudio talk to? [1-{}] ",
        studios.len()
    ))?;
    answer
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| studios.get(i))
        .cloned()
        .ok_or_else(|| FrontDoorError::invalid("no Studio was chosen; nothing was written"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lists_say_which_studio_has_no_place() {
        let studio = |id: &str, name: Option<&str>, state: &str| ListedStudio {
            studio_id: id.into(),
            name: name.map(str::to_string),
            mode: None,
            state: state.into(),
        };
        let studios = [
            studio("a", Some("Game"), "ready"),
            studio("b", None, "starting"),
            studio("c", None, "not_answering"),
        ];
        assert_eq!(list_ids(&studios), "a (Game), b (no place open), c");
        assert_eq!(choice_line(1, &studios[0]), "  1. a  Game");
        assert_eq!(choice_line(2, &studios[1]), "  2. b  (no place open)");
    }

    #[test]
    fn only_a_ready_studio_is_listed_without_a_note() {
        assert_eq!(state_note("ready"), "");
        assert!(state_note("starting").contains("no place open"));
        assert!(state_note("not_answering").contains("not answering"));
        assert!(state_note("something a newer daemon says").contains("not ready"));
    }
}
