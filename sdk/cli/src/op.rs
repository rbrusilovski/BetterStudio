//! `betterstudio op list|describe|run` (decision 0008 rules 3–5): every registered operation,
//! reachable from the CLI, read-only unless `--write`.
//!
//! `daemon.*` operations need no project: they go over a control connection, which may run only
//! `daemon.*` operations (decision 0006 rules 4 and 8). A control connection may always send
//! `daemon.shutdown`, skipping the "only session open" check (0006 rule 5), so `op run` sends
//! only a read-only `daemon.*` operation the daemon lists, and refuses any other (exit 5), even
//! with `--write`: `betterstudio daemon stop` is the one way to stop the daemon. Every other
//! operation runs in a project session, `read_only` unless `--write`, so the daemon refuses a
//! changing one (exit 5). A change whose connection broke or timed out after it was sent exits 4
//! (the outcome needs a readback), not 3: it may have applied.

use std::io::Read;

use betterstudio_protocol::channel::is_control_operation;
use betterstudio_protocol::{
    AccessLevel, ErrorCode, OperationDescriptor, OperationList, SideEffects, Status,
};
use betterstudio_sdk::client::{Client, ControlClient, RawResult};
use betterstudio_sdk::frontdoor::studio::{self, Filled};
use betterstudio_sdk::frontdoor::{
    FrontDoorError, Invocation, exit, open_control, open_session, project_folder, read_timeout,
    summarize,
};
use serde_json::{Value, json};

use crate::args::{DescribeArgs, RunArgs};
use crate::daemon::address;
use crate::output::{Output, client_name};

/// The operations the daemon lists, through `daemon.operations` on a control connection.
async fn list_operations(control: &mut ControlClient) -> Result<OperationList, FrontDoorError> {
    let request = control.request("daemon.operations", 1, json!({}));
    let result = control
        .call(&request)
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    parse_list(&result.output, &result)
}

/// The operations the daemon lists, through `daemon.operations` in a project session.
pub async fn list_in_session(client: &mut Client) -> Result<OperationList, FrontDoorError> {
    let request = client.request("daemon.operations", 1, json!({}));
    let result = client
        .call(&request)
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    parse_list(&result.output, &result)
}

fn parse_list(
    output: &Option<Value>,
    result: &betterstudio_protocol::OperationResult,
) -> Result<OperationList, FrontDoorError> {
    if result.status != Status::Succeeded {
        return Err(FrontDoorError {
            code: result
                .errors
                .first()
                .map_or(ErrorCode::Internal, |e| e.code),
            message: summarize(result),
            exit: exit::exit_code(result),
            details: None,
        });
    }
    serde_json::from_value(output.clone().unwrap_or_default()).map_err(|err| {
        FrontDoorError::local(format!("the daemon's operation list didn't read: {err}"))
    })
}

async fn control() -> Result<ControlClient, FrontDoorError> {
    let address = address().await?;
    open_control(&address, client_name())
        .await
        .map_err(|err| FrontDoorError::client(&err))
}

/// `name` at `version`, or its newest version when `version` is `None`.
pub fn find<'a>(
    list: &'a OperationList,
    name: &str,
    version: Option<u32>,
) -> Option<&'a OperationDescriptor> {
    list.operations
        .iter()
        .filter(|d| d.name.as_str() == name)
        .filter(|d| version.is_none_or(|v| d.version.get() == v))
        .max_by_key(|d| d.version.get())
}

fn changes_something(descriptor: &OperationDescriptor) -> bool {
    descriptor.side_effects != SideEffects::ReadOnly
}

/// The `snake_case` name of a side-effects class.
pub fn effects_name(effects: SideEffects) -> String {
    serde_json::to_value(effects)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// One line per operation: name, version, side effects and description.
fn line_for(d: &OperationDescriptor) -> String {
    format!(
        "  {} v{}  [{}]  {}",
        d.name.as_str(),
        d.version.get(),
        effects_name(d.side_effects),
        d.description
    )
}

/// `betterstudio op list`.
pub async fn list(out: Output) -> u8 {
    let list = match control().await {
        Ok(mut control) => list_operations(&mut control).await,
        Err(err) => Err(err),
    };
    let list = match list {
        Ok(list) => list,
        Err(err) => return out.fail(&err),
    };
    if out.json {
        out.json(&list);
        return exit::SUCCESS;
    }
    let (read_only, changing): (Vec<_>, Vec<_>) =
        list.operations.iter().partition(|d| !changes_something(d));
    let mut text = String::from("Read-only (op run runs these without --write):\n");
    for d in read_only {
        text.push_str(&line_for(d));
        text.push('\n');
    }
    text.push_str("\nChanges something (op run needs --write):\n");
    for d in changing {
        text.push_str(&line_for(d));
        text.push('\n');
    }
    text.push_str("\nRun `betterstudio op describe <name>` for one operation's schemas.");
    out.human(&text);
    exit::SUCCESS
}

/// `betterstudio op describe <name>`.
pub async fn describe(out: Output, args: DescribeArgs) -> u8 {
    let list = match control().await {
        Ok(mut control) => list_operations(&mut control).await,
        Err(err) => Err(err),
    };
    let list = match list {
        Ok(list) => list,
        Err(err) => return out.fail(&err),
    };
    let Some(descriptor) = find(&list, &args.name, args.version) else {
        let err = FrontDoorError {
            code: ErrorCode::UnknownOperation,
            message: format!(
                "the daemon offers no operation {}{}; run `betterstudio op list`",
                args.name,
                args.version
                    .map(|v| format!(" version {v}"))
                    .unwrap_or_default()
            ),
            exit: exit::INVALID,
            details: None,
        };
        return out.fail(&err);
    };
    if out.json {
        out.json(descriptor);
        return exit::SUCCESS;
    }
    out.human(&describe_text(descriptor));
    exit::SUCCESS
}

/// One operation described for people: what `op describe` prints, and the text of the MCP
/// server's `describe_operation` result.
pub fn describe_text(d: &OperationDescriptor) -> String {
    let pretty = |v: &Value| serde_json::to_string_pretty(v).unwrap_or_default();
    format!(
        "{} v{}\n{}\n\nside effects: {}{}\naccess needed: {}\nneeds a person's approval: {}\n\
         duration: {}{}\ncost: {}\nneeds Studio open: {}\n\ninput schema:\n{}\n\noutput schema:\n{}",
        d.name.as_str(),
        d.version.get(),
        d.description,
        effects_name(d.side_effects),
        if changes_something(d) {
            " (op run needs --write)"
        } else {
            ""
        },
        serde_json::to_value(d.required_access)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
        if d.needs_approval { "yes" } else { "no" },
        serde_json::to_value(d.duration)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
        deadline_text(d),
        d.cost,
        if d.needs_editor { "yes" } else { "no" },
        pretty(&d.input_schema),
        pretty(&d.output_schema),
    )
}

/// The descriptor's deadline as `op describe` and the MCP tool descriptions show it (decision
/// 0010 rule 16): `; answers within N s`, or nothing when it has none.
pub fn deadline_text(d: &OperationDescriptor) -> String {
    d.deadline_seconds
        .map(|s| format!("; answers within {s} s"))
        .unwrap_or_default()
}

/// Reads `--input`: a JSON object, `@file`, or `@-` for stdin; `{}` when absent. A byte-order mark
/// at the start is skipped: Windows PowerShell 5.1 writes one into a UTF-8 file.
fn read_input(given: Option<&str>) -> Result<Value, FrontDoorError> {
    let Some(given) = given else {
        return Ok(json!({}));
    };
    let text = match given.strip_prefix('@') {
        Some("-") => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|err| FrontDoorError::invalid(format!("couldn't read stdin: {err}")))?;
            text
        }
        Some(file) => std::fs::read_to_string(file).map_err(|err| {
            FrontDoorError::invalid(format!("couldn't read the input file: {err}"))
        })?,
        None => given.to_string(),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let value: Value = serde_json::from_str(text)
        .map_err(|err| FrontDoorError::invalid(format!("--input isn't valid JSON: {err}")))?;
    if !value.is_object() {
        return Err(FrontDoorError::invalid("--input must be a JSON object"));
    }
    Ok(value)
}

/// `betterstudio op run <name>`.
pub async fn run(out: Output, args: RunArgs) -> u8 {
    match run_inner(out, args).await {
        Ok(code) => code,
        Err(err) => out.fail(&err),
    }
}

async fn run_inner(out: Output, args: RunArgs) -> Result<u8, FrontDoorError> {
    let input = read_input(args.input.as_deref())?;
    // Without --version, the newest version the daemon lists (decision 0010 rule 8, Rik's call
    // 2026-12-17), as `op describe` does; 1 only until the list says otherwise.
    let mut invocation = Invocation::new(&args.name, args.version.unwrap_or(1), input)?
        .with_expected_revision(args.expected_revision.as_deref())?
        .with_idempotency_key(args.idempotency_key.as_deref())?;
    invocation.dry_run = args.dry_run;

    if is_control_operation(&args.name) {
        return run_daemon_operation(out, &mut invocation, args.version).await;
    }

    let folder = project_folder(args.project.project.as_deref())?;
    let access = if args.write {
        AccessLevel::ReadWrite
    } else {
        AccessLevel::ReadOnly
    };
    let address = address().await?;
    let mut client = open_session(&address, &folder, access, client_name()).await?;
    let granted = client.welcome().access;

    // The descriptor gives the newest version when none was asked for, the deadline to wait
    // for (decision 0010 rule 18), whether a remembered studio_id is filled, and in a
    // read_write session whether the request changes something.
    let list = list_in_session(&mut client).await?;
    let descriptor = find(&list, &args.name, args.version).cloned();
    if let Some(d) = &descriptor {
        invocation.version = d.version;
    }
    // Only a listed operation that isn't read_only, in a session that may change things, can
    // have applied when its connection breaks: the daemon refuses a change in a read_only
    // session and answers an operation it doesn't list with an error.
    let changing =
        granted == AccessLevel::ReadWrite && descriptor.as_ref().is_some_and(changes_something);

    let mut filled = Filled::Given;
    if !invocation.names_studio() {
        let needs = descriptor.as_ref().is_some_and(studio::fills_studio_id);
        let choice = if needs {
            studio::read_choice(&folder)?
        } else {
            None
        };
        filled = studio::fill_studio_id(&mut invocation, descriptor.as_ref(), choice.as_ref());
    }
    if filled == Filled::NoChoice {
        out.note(studio::CHOOSE_FIRST);
    }

    let request = invocation.to_request(&client);
    // A change whose connection broke or timed out after sending may have applied: exit 4, with
    // the read that settles it (Rik's call, 2026-12-16; decision 0010 rule 20). The CLI never
    // sends it again. A read stays exit 3.
    // Wait as long as the daemon may take: the operation's deadline plus 10 s (rule 18).
    let raw = client
        .call_raw_within(&request, read_timeout(descriptor.as_ref()))
        .await
        .map_err(|err| {
            FrontDoorError::after_sending(&err, &args.name, &invocation.input, changing)
        })?;
    let hint = matches!(filled, Filled::FromChoice(_))
        && raw
            .result
            .errors
            .first()
            .is_some_and(|e| e.code == ErrorCode::NotConnected);
    print_result(out, &raw, Some(granted), hint);
    Ok(exit::exit_code(&raw.result))
}

/// A `daemon.*` operation over a control connection. Only a read-only one the daemon lists is
/// sent, `--write` or not: a control connection skips the "only session open" check that guards
/// `daemon.shutdown` from a project session (decision 0006 rule 5), so stopping the daemon is
/// left to `betterstudio daemon stop`, which a person runs on purpose.
async fn run_daemon_operation(
    out: Output,
    invocation: &mut Invocation,
    asked: Option<u32>,
) -> Result<u8, FrontDoorError> {
    let mut control = control().await?;
    let list = list_operations(&mut control).await?;
    let found = find(&list, invocation.operation.as_str(), asked);
    if let Some(d) = found {
        invocation.version = d.version;
    }
    let name = invocation.operation.as_str();
    let version = invocation.version.get();
    let refusal = match found {
        Some(d) if !changes_something(d) => None,
        Some(d) => Some(format!(
            "op run doesn't run {name} v{version}: it changes the daemon ({}); \
             to stop the daemon, run `betterstudio daemon stop`",
            effects_name(d.side_effects)
        )),
        None => Some(format!(
            "op run doesn't run {name} v{version}: the daemon doesn't list it, so it can't be \
             shown to only read; to stop the daemon, run `betterstudio daemon stop`"
        )),
    };
    if let Some(message) = refusal {
        return Err(FrontDoorError {
            code: ErrorCode::PermissionDenied,
            message,
            exit: exit::REFUSED,
            details: None,
        });
    }
    let request = invocation.to_control_request(&control);
    let raw = control
        .call_raw_within(&request, read_timeout(found))
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    print_result(out, &raw, None, false);
    Ok(exit::exit_code(&raw.result))
}

/// Prints a result: with `--json`, the envelope exactly as the daemon sent it; otherwise the
/// session's access and the summary.
fn print_result(out: Output, raw: &RawResult, granted: Option<AccessLevel>, choose_again: bool) {
    if choose_again {
        out.note(studio::CHOOSE_AGAIN);
    }
    if out.json {
        out.line(&raw.text);
        return;
    }
    let mut text = String::new();
    if let Some(access) = granted {
        text.push_str(match access {
            AccessLevel::ReadOnly => "session: read_only (pass --write to change anything)\n",
            AccessLevel::ReadWrite => "session: read_write\n",
        });
    }
    text.push_str(&summarize(&raw.result));
    out.human(&text);
}
